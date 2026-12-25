//! ODF çizimleri → DrawingML. Özel şekillerin yolu ve formülleri burada hesaplanır; motora yalnız
//! sayılardan oluşan yollar gider.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::fmt::Write as _;

use roxmltree::Node;

use super::style::{Bag, Scope, Styles};
use super::{color, len, percent};
use crate::drawing::MAX_SIDE;
use crate::xml::{real, NodeExt};

const EMU: f64 = 12_700.0;
/// Bir şekilde en çok yol adımı ve denklem derinliği.
const MAX_STEPS: usize = 20_000;
const MAX_CALC: usize = 60;

type Point = (f64, f64);

/// Çizimin çerçevesi, punto; `turn` saat yönünde derece.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub turn: f64,
    pub flip: (bool, bool),
}

impl Rect {
    pub fn xfrm(&self, tag: &str) -> String {
        let mut o = format!("<a:{tag}");
        if self.turn.abs() > 0.01 {
            let _ = write!(o, " rot=\"{:.0}\"", self.turn.rem_euclid(360.0) * 60_000.0);
        }
        if self.flip.0 {
            o.push_str(" flipH=\"1\"");
        }
        if self.flip.1 {
            o.push_str(" flipV=\"1\"");
        }
        let e = |v: f64| v * EMU;
        let _ = write!(
            o,
            "><a:off x=\"{:.0}\" y=\"{:.0}\"/><a:ext cx=\"{:.0}\" cy=\"{:.0}\"/></a:{tag}>",
            e(self.x),
            e(self.y),
            e(self.w),
            e(self.h)
        );
        o
    }

    /// Dönmüş çerçevenin kapladığı dikdörtgen: sol, üst, sağ, alt.
    pub fn bounds(&self) -> [f64; 4] {
        let (s, c) = self.turn.to_radians().sin_cos();
        let (hw, hh) = (
            (self.w * c.abs() + self.h * s.abs()) / 2.0,
            (self.w * s.abs() + self.h * c.abs()) / 2.0,
        );
        let (cx, cy) = (self.x + self.w / 2.0, self.y + self.h / 2.0);
        [cx - hw, cy - hh, cx + hw, cy + hh]
    }
}

/// Bağlantının (`draw:a`) sardığı çizim; bağlantı değilse öğenin kendisi.
pub(crate) fn unlinked<'a>(mut n: Node<'a, 'a>) -> Node<'a, 'a> {
    while let Some(k) = n.first_element_child().filter(|_| n.local() == "a") {
        n = k;
    }
    n
}

/// Öğenin yeri ve boyutu: `svg:x…`, uç noktalar ya da `draw:transform`.
pub(crate) fn place(n: Node) -> Rect {
    let l = |k: &str| n.attr(k).and_then(len);
    if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (l("x1"), l("y1"), l("x2"), l("y2")) {
        return Rect {
            x: x1.min(x2),
            y: y1.min(y2),
            w: (x2 - x1).abs(),
            h: (y2 - y1).abs(),
            flip: (x2 < x1, y2 < y1),
            ..Default::default()
        };
    }
    let r = l("r").map_or(0.0, |r| r * 2.0);
    let (w, h) = (
        l("width").unwrap_or(r).clamp(0.0, MAX_SIDE),
        l("height").unwrap_or(r).clamp(0.0, MAX_SIDE),
    );
    let mut out = Rect {
        x: l("x").or(l("cx").map(|c| c - w / 2.0)).unwrap_or(0.0),
        y: l("y").or(l("cy").map(|c| c - h / 2.0)).unwrap_or(0.0),
        w,
        h,
        ..Default::default()
    };
    if let Some(t) = n.attr("transform") {
        let m = matrix(t);
        // Dönmüş çerçeve, aynı merkezli dik çerçeve ve açıyla anlatılır.
        let (cx, cy) = apply(m, (out.x + w / 2.0, out.y + h / 2.0));
        out.turn = m[1].atan2(m[0]).to_degrees();
        (out.x, out.y) = (cx - w / 2.0, cy - h / 2.0);
    }
    out
}

type Matrix = [f64; 6];

fn apply(m: Matrix, p: Point) -> Point {
    (
        m[0] * p.0 + m[2] * p.1 + m[4],
        m[1] * p.0 + m[3] * p.1 + m[5],
    )
}

/// `rotate (a) translate (x y) …`; dönüşümler yazıldığı sırayla uygulanır.
fn matrix(t: &str) -> Matrix {
    let mut m: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut rest = t;
    for _ in 0..32 {
        let Some(open) = rest.find('(') else { break };
        let Some(end) = rest[open..].find(')') else {
            break;
        };
        let name = rest[..open].trim().trim_start_matches(',').trim();
        let args: Vec<&str> = rest[open + 1..open + end]
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|a| !a.is_empty())
            .collect();
        let l = |i: usize| args.get(i).and_then(|v| len(v).or_else(|| real(v)));
        let v = |i: usize| l(i).unwrap_or(0.0).clamp(-1e5, 1e5);
        let step: Matrix = match name {
            "rotate" => {
                // Pozitif açı saat yönünün tersidir; y ekseni aşağı bakar.
                let (s, c) = v(0).sin_cos();
                [c, -s, s, c, 0.0, 0.0]
            }
            "translate" => [1.0, 0.0, 0.0, 1.0, v(0), v(1)],
            "scale" => [v(0), 0.0, 0.0, l(1).unwrap_or(v(0)), 0.0, 0.0],
            "skewX" => [1.0, 0.0, v(0).tan().clamp(-1e3, 1e3), 1.0, 0.0, 0.0],
            "skewY" => [1.0, v(0).tan().clamp(-1e3, 1e3), 0.0, 1.0, 0.0, 0.0],
            "matrix" => [v(0), v(1), v(2), v(3), v(4), v(5)],
            _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        };
        m = [
            step[0] * m[0] + step[2] * m[1],
            step[1] * m[0] + step[3] * m[1],
            step[0] * m[2] + step[2] * m[3],
            step[1] * m[2] + step[3] * m[3],
            step[0] * m[4] + step[2] * m[5] + step[4],
            step[1] * m[4] + step[3] * m[5] + step[5],
        ];
        rest = &rest[open + end + 1..];
    }
    m
}

/// Yolun çizildiği iç koordinat alanı.
#[derive(Clone, Copy)]
struct View {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl View {
    fn read(n: Node, r: Rect) -> View {
        let v: Vec<f64> = n
            .attr("viewBox")
            .unwrap_or("")
            .split_whitespace()
            .filter_map(real)
            .collect();
        match v[..] {
            [x, y, w, h] if w > 0.0 || h > 0.0 => View {
                x,
                y,
                w: w.max(1e-6),
                h: h.max(1e-6),
            },
            // Yazılmamışsa şeklin 1/100 mm'deki boyu.
            _ => View {
                x: 0.0,
                y: 0.0,
                w: (r.w / 72.0 * 2540.0).max(1.0),
                h: (r.h / 72.0 * 2540.0).max(1.0),
            },
        }
    }
}

/// `a:custGeom` yazan yol toplayıcı.
struct Path {
    view: View,
    paths: Vec<(String, bool, bool)>,
    now: String,
    fill: bool,
    stroke: bool,
    at: Point,
    start: Point,
    steps: usize,
}

impl Path {
    fn new(view: View) -> Self {
        Path {
            view,
            paths: vec![],
            now: String::new(),
            fill: true,
            stroke: true,
            at: (0.0, 0.0),
            start: (0.0, 0.0),
            steps: 0,
        }
    }

    fn pt(&self, p: Point) -> String {
        let f = |v: f64| {
            if v.is_finite() {
                v.clamp(-1e9, 1e9)
            } else {
                0.0
            }
        };
        format!(
            "<a:pt x=\"{:.2}\" y=\"{:.2}\"/>",
            f(p.0 - self.view.x),
            f(p.1 - self.view.y)
        )
    }

    fn go(&mut self, p: Point) {
        let s = self.pt(p);
        let _ = write!(self.now, "<a:moveTo>{s}</a:moveTo>");
        (self.at, self.start) = (p, p);
        self.steps += 1;
    }

    fn line(&mut self, p: Point) {
        if self.now.is_empty() {
            self.go(self.at);
        }
        let s = self.pt(p);
        let _ = write!(self.now, "<a:lnTo>{s}</a:lnTo>");
        self.at = p;
        self.steps += 1;
    }

    fn cubic(&mut self, a: Point, b: Point, p: Point) {
        if self.now.is_empty() {
            self.go(self.at);
        }
        let s = [a, b, p].map(|q| self.pt(q)).concat();
        let _ = write!(self.now, "<a:cubicBezTo>{s}</a:cubicBezTo>");
        self.at = p;
        self.steps += 1;
    }

    fn quad(&mut self, a: Point, p: Point) {
        let q = |s: f64, e: f64, c: f64| (s + (c - s) * 2.0 / 3.0, e + (c - e) * 2.0 / 3.0);
        let ((x1, x2), (y1, y2)) = (q(self.at.0, p.0, a.0), q(self.at.1, p.1, a.1));
        self.cubic((x1, y1), (x2, y2), p);
    }

    fn close(&mut self) {
        if !self.now.is_empty() {
            self.now.push_str("<a:close/>");
            self.at = self.start;
        }
    }

    /// Merkezi, yarıçapları, başlangıç açısı ve süpürmesi (radyan, y aşağı) verilen yay.
    fn arc(&mut self, c: Point, r: Point, from: f64, sweep: f64, jump: bool) {
        let on = |a: f64| (c.0 + r.0 * a.cos(), c.1 + r.1 * a.sin());
        let p = on(from);
        if jump {
            self.go(p);
        } else {
            self.line(p);
        }
        let sweep = sweep.clamp(-2.0 * PI, 2.0 * PI);
        let n = (sweep.abs() / (PI / 2.0) - 1e-9).ceil().max(1.0);
        let step = sweep / n;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..n as usize {
            let (a, b) = (from + step * i as f64, from + step * (i as f64 + 1.0));
            let (p, q) = (on(a), on(b));
            self.cubic(
                (p.0 - k * r.0 * a.sin(), p.1 + k * r.1 * a.cos()),
                (q.0 + k * r.0 * b.sin(), q.1 - k * r.1 * b.cos()),
                q,
            );
        }
    }

    fn end(&mut self) {
        let s = std::mem::take(&mut self.now);
        if !s.is_empty() {
            self.paths.push((s, self.fill, self.stroke));
        }
        (self.fill, self.stroke) = (true, true);
    }

    fn finish(mut self) -> Option<String> {
        self.end();
        if self.paths.is_empty() {
            return None;
        }
        let mut o = String::from("<a:custGeom><a:pathLst>");
        for (p, fill, stroke) in &self.paths {
            let _ = write!(
                o,
                "<a:path w=\"{:.2}\" h=\"{:.2}\"{}{}>{p}</a:path>",
                self.view.w,
                self.view.h,
                if *fill { "" } else { " fill=\"none\"" },
                if *stroke { "" } else { " stroke=\"0\"" }
            );
        }
        Some(o + "</a:pathLst></a:custGeom>")
    }
}

/// Öğenin geometrisi (`a:prstGeom` ya da `a:custGeom`); tanınmayan öğe `None`.
pub(crate) fn geometry(n: Node, r: Rect) -> Option<String> {
    let preset = |name: &str| format!("<a:prstGeom prst=\"{name}\"><a:avLst/></a:prstGeom>");
    match n.local() {
        "frame" | "caption" | "annotation" | "control" | "page-thumbnail" => Some(preset("rect")),
        "rect" => {
            let c = n.attr("corner-radius").and_then(len).unwrap_or(0.0);
            Some(if c > 0.0 && r.w.min(r.h) > 0.0 {
                format!(
                    "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {:.0}\"/></a:avLst></a:prstGeom>",
                    (c / r.w.min(r.h) * 1e5).min(50_000.0)
                )
            } else {
                preset("rect")
            })
        }
        "ellipse" | "circle" => {
            let kind = n.attr("kind").unwrap_or("full");
            if kind == "full" {
                return Some(preset("ellipse"));
            }
            let a = |k: &str, d: f64| {
                n.attr(k)
                    .and_then(|v| real(v.trim_end_matches("deg")))
                    .unwrap_or(d)
                    .to_radians()
            };
            // Açılar saat yönünün tersinedir.
            let (from, to) = (-a("start-angle", 0.0), -a("end-angle", 360.0));
            let mut sweep = to - from;
            if sweep > 0.0 {
                sweep -= (sweep / (2.0 * PI)).ceil() * 2.0 * PI;
            }
            let view = View::read(n, r);
            let (c, rad) = ((view.w / 2.0, view.h / 2.0), (view.w / 2.0, view.h / 2.0));
            let mut p = Path::new(View {
                x: 0.0,
                y: 0.0,
                ..view
            });
            p.fill = kind != "arc";
            p.arc(c, rad, from, sweep, true);
            match kind {
                "section" => {
                    p.line(c);
                    p.close();
                }
                "cut" => p.close(),
                _ => {}
            }
            p.finish()
        }
        "line" | "measure" => Some(preset("line")),
        "connector" if n.attr("d").is_none() => Some(preset("line")),
        "path" | "connector" => {
            let mut p = Path::new(View::read(n, r));
            svg_path(n.attr("d")?, &mut p);
            p.finish()
        }
        "polyline" | "polygon" | "contour-polygon" => {
            let mut p = Path::new(View::read(n, r));
            let v: Vec<f64> = n
                .attr("points")?
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter_map(real)
                .take(MAX_STEPS)
                .collect();
            for (i, q) in v.as_chunks::<2>().0.iter().enumerate() {
                if i == 0 {
                    p.go((q[0], q[1]));
                } else {
                    p.line((q[0], q[1]));
                }
            }
            if n.local() == "polygon" {
                p.close();
            } else {
                p.fill = false;
            }
            p.finish()
        }
        "regular-polygon" => {
            let k = n
                .attr("corners")
                .and_then(|c| c.parse::<usize>().ok())
                .unwrap_or(5)
                .clamp(3, 200);
            let sharp = n
                .attr("sharpness")
                .and_then(percent)
                .filter(|_| n.attr("concave") == Some("true"));
            let steps = if sharp.is_some() { k * 2 } else { k };
            let mut p = Path::new(View {
                x: 0.0,
                y: 0.0,
                w: 2.0,
                h: 2.0,
            });
            for i in 0..steps {
                let a = 2.0 * PI * i as f64 / steps as f64 - PI / 2.0;
                let k = match sharp {
                    Some(s) if i % 2 == 1 => (1.0 - s).clamp(0.0, 1.0),
                    _ => 1.0,
                };
                let q = (1.0 + k * a.cos(), 1.0 + k * a.sin());
                if i == 0 {
                    p.go(q);
                } else {
                    p.line(q);
                }
            }
            p.close();
            p.finish()
        }
        "custom-shape" => {
            let g = n.kid("enhanced-geometry")?;
            let path = g.attr("enhanced-path");
            match (path, g.attr("type")) {
                (Some(p), _) => enhanced(g, p, r),
                (None, Some("rectangle")) => Some(preset("rect")),
                (None, Some("ellipse")) => Some(preset("ellipse")),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Özel şeklin yazı alanı: çerçevenin içinde sol, üst, sağ, alt boşluk.
pub(crate) fn text_area(n: Node, r: Rect) -> [f64; 4] {
    let Some(g) = n.kid("enhanced-geometry") else {
        return [0.0; 4];
    };
    let view = View::read(g, r);
    let mut calc = Calc::new(g, view, r);
    let first = g.attr("text-areas").unwrap_or("");
    let v: Vec<f64> = first
        .split_whitespace()
        .take(4)
        .filter_map(|a| calc.arg(a))
        .collect();
    let [x1, y1, x2, y2] = v[..] else {
        return [0.0; 4];
    };
    let (kx, ky) = (r.w / view.w, r.h / view.h);
    [
        (x1 - view.x) * kx,
        (y1 - view.y) * ky,
        r.w - (x2 - view.x) * kx,
        r.h - (y2 - view.y) * ky,
    ]
    .map(|v| if v.is_finite() { v } else { 0.0 })
}

/// Denklemler ve ayar değerleri (`?f0`, `$1`).
struct Calc<'a> {
    formulas: HashMap<&'a str, &'a str>,
    known: HashMap<&'a str, f64>,
    mods: Vec<f64>,
    view: View,
    size: Rect,
    depth: usize,
}

impl<'a> Calc<'a> {
    fn new(g: Node<'a, 'a>, view: View, size: Rect) -> Self {
        Calc {
            formulas: g
                .kids("equation")
                .filter_map(|e| Some((e.attr("name")?, e.attr("formula")?)))
                .collect(),
            known: HashMap::new(),
            mods: g
                .attr("modifiers")
                .unwrap_or("")
                .split_whitespace()
                .map(|v| real(v).unwrap_or(0.0))
                .collect(),
            view,
            size,
            depth: 0,
        }
    }

    fn equation(&mut self, name: &str) -> Option<f64> {
        let (key, f) = self.formulas.get_key_value(name).map(|(k, f)| (*k, *f))?;
        if let Some(v) = self.known.get(key) {
            return Some(*v);
        }
        if self.depth > MAX_CALC {
            return None;
        }
        self.depth += 1;
        let v = Parser {
            text: f.as_bytes(),
            at: 0,
            calc: self,
            depth: 0,
        }
        .all();
        self.depth -= 1;
        let v = v.filter(|v| v.is_finite()).unwrap_or(0.0);
        self.known.insert(key, v);
        Some(v)
    }

    fn arg(&mut self, a: &str) -> Option<f64> {
        if let Some(n) = a.strip_prefix('?') {
            return self.equation(n);
        }
        if let Some(n) = a.strip_prefix('$') {
            return self.mods.get(n.parse::<usize>().ok()?).copied();
        }
        real(a).or_else(|| self.name(a))
    }

    fn name(&self, n: &str) -> Option<f64> {
        let v = self.view;
        Some(match n {
            "left" => v.x,
            "top" => v.y,
            "right" => v.x + v.w,
            "bottom" => v.y + v.h,
            "width" => v.w,
            "height" => v.h,
            "logwidth" => self.size.w / 72.0 * 2540.0,
            "logheight" => self.size.h / 72.0 * 2540.0,
            "xstretch" => v.x + v.w / 2.0,
            "ystretch" => v.y + v.h / 2.0,
            "hasstroke" | "hasfill" => 1.0,
            "pi" => PI,
            _ => return None,
        })
    }
}

/// `draw:formula` ifadeleri: dört işlem, işlevler, adlar.
struct Parser<'t, 'c, 'a> {
    text: &'t [u8],
    at: usize,
    calc: &'c mut Calc<'a>,
    depth: usize,
}

impl Parser<'_, '_, '_> {
    fn all(mut self) -> Option<f64> {
        self.sum()
    }

    fn peek(&mut self) -> Option<u8> {
        while self.text.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
        self.text.get(self.at).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        let hit = self.peek() == Some(c);
        self.at += usize::from(hit);
        hit
    }

    fn sum(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > MAX_CALC {
            return None;
        }
        let mut v = self.product()?;
        loop {
            if self.eat(b'+') {
                v += self.product()?;
            } else if self.eat(b'-') {
                v -= self.product()?;
            } else {
                self.depth -= 1;
                return Some(v);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.factor()?;
        loop {
            if self.eat(b'*') {
                v *= self.factor()?;
            } else if self.eat(b'/') {
                let d = self.factor()?;
                v = if d == 0.0 { 0.0 } else { v / d };
            } else {
                return Some(v);
            }
        }
    }

    fn factor(&mut self) -> Option<f64> {
        let c = self.peek()?;
        if c == b'-' || c == b'+' {
            self.at += 1;
            self.depth += 1;
            if self.depth > MAX_CALC {
                return None;
            }
            let v = self.factor()?;
            self.depth -= 1;
            return Some(if c == b'-' { -v } else { v });
        }
        if self.eat(b'(') {
            let v = self.sum()?;
            self.eat(b')');
            return Some(v);
        }
        let from = self.at;
        if c.is_ascii_digit() || c == b'.' {
            while let Some(d) = self.text.get(self.at) {
                let exp = matches!(d, b'e' | b'E')
                    || matches!(d, b'+' | b'-')
                        && matches!(self.text.get(self.at - 1), Some(b'e' | b'E'));
                if !(d.is_ascii_digit() || *d == b'.' || exp) {
                    break;
                }
                self.at += 1;
            }
            return real(std::str::from_utf8(&self.text[from..self.at]).ok()?);
        }
        self.at += 1;
        while self
            .text
            .get(self.at)
            .is_some_and(|d| d.is_ascii_alphanumeric() || *d == b'_')
        {
            self.at += 1;
        }
        let word = std::str::from_utf8(&self.text[from..self.at]).ok()?;
        if matches!(c, b'?' | b'$') {
            return Some(self.calc.arg(word).unwrap_or(0.0));
        }
        if self.eat(b'(') {
            let mut a = vec![];
            loop {
                a.push(self.sum()?);
                if !self.eat(b',') || a.len() > 8 {
                    break;
                }
            }
            self.eat(b')');
            let g = |i: usize| a.get(i).copied().unwrap_or(0.0);
            return Some(match word {
                "abs" => g(0).abs(),
                "sqrt" => g(0).max(0.0).sqrt(),
                "sin" => g(0).sin(),
                "cos" => g(0).cos(),
                "tan" => g(0).tan(),
                "atan" => g(0).atan(),
                "atan2" => g(0).atan2(g(1)),
                "min" => g(0).min(g(1)),
                "max" => g(0).max(g(1)),
                "if" => {
                    if g(0) > 0.0 {
                        g(1)
                    } else {
                        g(2)
                    }
                }
                _ => return None,
            });
        }
        self.calc.name(word)
    }
}

/// `draw:enhanced-path`.
fn enhanced(g: Node, path: &str, r: Rect) -> Option<String> {
    let view = View::read(g, r);
    let mut calc = Calc::new(g, view, r);
    let mut p = Path::new(view);
    // Harfler ve değerler bitişik yazılabilir: "M0,0L?f1 10".
    let mut words: Vec<String> = vec![];
    for c in path.chars() {
        if c.is_ascii_uppercase() {
            words.push(c.into());
            words.push(String::new());
        } else if c.is_whitespace() || c == ',' {
            words.push(String::new());
        } else {
            if matches!(c, '?' | '$') {
                words.push(String::new());
            }
            match words.last_mut() {
                Some(w) => w.push(c),
                None => words.push(c.into()),
            }
        }
    }
    words.retain(|w| !w.is_empty());
    let mut i = 0;
    let mut cmd = ' ';
    while i < words.len() && p.steps < MAX_STEPS {
        let w = &words[i];
        if w.len() == 1 && w.as_bytes()[0].is_ascii_uppercase() {
            cmd = char::from(w.as_bytes()[0]);
            i += 1;
            match cmd {
                'Z' => p.close(),
                'N' => p.end(),
                'F' => p.fill = false,
                'S' => p.stroke = false,
                _ => {}
            }
            continue;
        }
        let need = match cmd {
            'M' | 'L' | 'X' | 'Y' => 2,
            'C' | 'T' | 'U' => 6,
            'Q' | 'G' => 4,
            'A' | 'B' | 'W' | 'V' => 8,
            _ => {
                i += 1;
                continue;
            }
        };
        let mut a = [0.0; 8];
        for (k, v) in a.iter_mut().enumerate().take(need) {
            let Some(w) = words.get(i + k) else {
                return p.finish();
            };
            *v = calc.arg(w).unwrap_or(0.0).clamp(-1e9, 1e9);
        }
        i += need;
        match cmd {
            'M' => {
                p.go((a[0], a[1]));
                // Ardından gelen çiftler çizgidir.
                cmd = 'L';
            }
            'L' => p.line((a[0], a[1])),
            'C' => p.cubic((a[0], a[1]), (a[2], a[3]), (a[4], a[5])),
            'Q' => p.quad((a[0], a[1]), (a[2], a[3])),
            'T' | 'U' => {
                let (from, to) = (a[4].to_radians(), a[5].to_radians());
                let sweep = if (to - from).abs() < 1e-9 {
                    2.0 * PI
                } else {
                    to - from
                };
                p.arc((a[0], a[1]), (a[2], a[3]), from, sweep, cmd == 'U');
            }
            'G' => {
                // Şimdiki nokta yayın başıdır.
                let (from, sweep) = (a[2].to_radians(), a[3].to_radians());
                let c = (p.at.0 - a[0] * from.cos(), p.at.1 - a[1] * from.sin());
                p.arc(c, (a[0], a[1]), from, sweep, false);
            }
            'A' | 'B' | 'W' | 'V' => {
                let c = ((a[0] + a[2]) / 2.0, (a[1] + a[3]) / 2.0);
                let rad = ((a[2] - a[0]).abs() / 2.0, (a[3] - a[1]).abs() / 2.0);
                if rad.0 <= 0.0 || rad.1 <= 0.0 {
                    continue;
                }
                let on = |x: f64, y: f64| ((y - c.1) / rad.1).atan2((x - c.0) / rad.0);
                let (from, to) = (on(a[4], a[5]), on(a[6], a[7]));
                let clockwise = matches!(cmd, 'W' | 'V');
                let mut sweep = to - from;
                if clockwise {
                    while sweep <= 0.0 {
                        sweep += 2.0 * PI;
                    }
                } else {
                    while sweep >= 0.0 {
                        sweep -= 2.0 * PI;
                    }
                }
                p.arc(c, rad, from, sweep, matches!(cmd, 'B' | 'V'));
            }
            'X' | 'Y' => {
                // Çeyrek elips; `X` yatay, `Y` düşey başlar, ardışık çiftler dönüşümlüdür.
                let (s, e) = (p.at, (a[0], a[1]));
                const K: f64 = 0.552_284_75;
                let (dx, dy) = (e.0 - s.0, e.1 - s.1);
                let (c1, c2) = if cmd == 'X' {
                    ((s.0 + dx * K, s.1), (e.0, e.1 - dy * K))
                } else {
                    ((s.0, s.1 + dy * K), (e.0 - dx * K, e.1))
                };
                p.cubic(c1, c2, e);
                cmd = if cmd == 'X' { 'Y' } else { 'X' };
            }
            _ => {}
        }
    }
    p.finish()
}

/// `svg:d`.
fn svg_path(d: &str, p: &mut Path) {
    let b = d.as_bytes();
    let mut i = 0;
    let mut cmd = b' ';
    let mut last: Option<Point> = None;
    let number = |i: &mut usize| -> Option<f64> {
        while b
            .get(*i)
            .is_some_and(|c| c.is_ascii_whitespace() || *c == b',')
        {
            *i += 1;
        }
        let from = *i;
        let mut dot = false;
        while let Some(c) = b.get(*i) {
            let first = *i == from;
            let exp = *i > from && matches!(b[*i - 1], b'e' | b'E');
            let ok = c.is_ascii_digit()
                || matches!(c, b'e' | b'E') && !first
                || matches!(c, b'-' | b'+') && (first || exp)
                || *c == b'.' && !dot;
            if !ok {
                break;
            }
            dot |= *c == b'.';
            *i += 1;
        }
        real(std::str::from_utf8(&b[from..*i]).ok()?)
    };
    while p.steps < MAX_STEPS {
        while b
            .get(i)
            .is_some_and(|c| c.is_ascii_whitespace() || *c == b',')
        {
            i += 1;
        }
        let Some(c) = b.get(i) else { break };
        if c.is_ascii_alphabetic() {
            cmd = *c;
            i += 1;
            if matches!(cmd, b'z' | b'Z') {
                p.close();
                last = None;
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        let need = match cmd.to_ascii_uppercase() {
            b'M' | b'L' | b'T' => 2,
            b'H' | b'V' => 1,
            b'C' => 6,
            b'S' | b'Q' => 4,
            b'A' => 7,
            _ => break,
        };
        let mut a = [0.0; 7];
        for v in a.iter_mut().take(need) {
            let Some(x) = number(&mut i) else { return };
            *v = x;
        }
        let o = if rel { p.at } else { (0.0, 0.0) };
        let q = |k: usize| (a[k] + o.0, a[k + 1] + o.1);
        let mirror =
            |l: Option<Point>, at: Point| l.map_or(at, |l| (2.0 * at.0 - l.0, 2.0 * at.1 - l.1));
        let mut ctrl = None;
        match cmd.to_ascii_uppercase() {
            b'M' => {
                p.go(q(0));
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => p.line(q(0)),
            b'H' => p.line((a[0] + o.0, p.at.1)),
            b'V' => p.line((p.at.0, a[0] + o.1)),
            b'C' => {
                ctrl = Some(q(2));
                p.cubic(q(0), q(2), q(4));
            }
            b'S' => {
                let c = mirror(last, p.at);
                ctrl = Some(q(0));
                p.cubic(c, q(0), q(2));
            }
            b'Q' => {
                ctrl = Some(q(0));
                p.quad(q(0), q(2));
            }
            b'T' => {
                let c = mirror(last, p.at);
                ctrl = Some(c);
                p.quad(c, q(0));
            }
            // Eliptik yay düz çizgiyle geçilir; LibreOffice bunu yazmaz.
            _ => p.line((a[5] + o.0, a[6] + o.1)),
        }
        last = ctrl;
    }
}

/// Dolgu ve çizgi (`a:solidFill`, `a:ln` …).
/// Şeklin yazılmamış zemini ve çizgisi "yok" değildir: LibreOffice'in varsayılanı mavi dolgu ve
/// ince mavi çizgidir. `open`: çizgi, bağlayıcı … (doldurulmaz).
pub(crate) fn usual<'a>(g: &Bag<'a>, open: bool) -> Bag<'a> {
    let mut b = g.clone();
    for (k, v) in [
        ("fill", if open { "none" } else { "solid" }),
        ("fill-color", "#729fcf"),
        ("stroke", "solid"),
        ("stroke-color", "#3465a4"),
    ] {
        if b.get(k).is_none() {
            b.set(k, v.to_owned());
        }
    }
    b
}

pub(crate) fn paint(st: &Styles, g: &Bag, scope: Scope, line: bool) -> String {
    let mut o = fill(st, g, scope);
    if line {
        o += &stroke(st, g, scope);
    }
    o
}

fn solid(hex: &str, opacity: f64) -> String {
    if opacity >= 0.999 {
        format!("<a:solidFill><a:srgbClr val=\"{hex}\"/></a:solidFill>")
    } else {
        format!(
            "<a:solidFill><a:srgbClr val=\"{hex}\"><a:alpha val=\"{:.0}\"/></a:srgbClr></a:solidFill>",
            opacity.clamp(0.0, 1.0) * 1e5
        )
    }
}

pub(crate) fn fill(st: &Styles, g: &Bag, scope: Scope) -> String {
    const NONE: &str = "<a:noFill/>";
    let opacity = g
        .get("opacity")
        .and_then(percent)
        .or_else(|| {
            g.get("background-transparency")
                .and_then(percent)
                .map(|t| 1.0 - t)
        })
        .unwrap_or(1.0);
    let back = g.color("background-color");
    match g.get("fill") {
        Some("none") => NONE.into(),
        Some("gradient") => g
            .get("fill-gradient-name")
            .and_then(|n| st.node("gradient", n, scope))
            .map_or_else(|| NONE.into(), |n| gradient(n, opacity)),
        // Zeminsiz taramadan geriye çizgilerinin seyrek rengi kalır.
        Some("hatch") if !g.is("fill-hatch-solid", "true") => g
            .get("fill-hatch-name")
            .and_then(|n| st.node("hatch", n, scope))
            .and_then(|n| n.attr("color").and_then(color))
            .map_or_else(|| NONE.into(), |c| solid(&c, opacity * 0.25)),
        Some("solid" | "hatch" | "bitmap") => {
            let c = g.color("fill-color").or(back);
            c.map_or(NONE.into(), |c| solid(&c, opacity))
        }
        _ => back.map_or(NONE.into(), |c| solid(&c, opacity)),
    }
}

fn gradient(n: Node, opacity: f64) -> String {
    let border = n
        .attr("border")
        .and_then(percent)
        .unwrap_or(0.0)
        .clamp(0.0, 0.95);
    let kind = n.attr("style").unwrap_or("linear");
    let mut stops: Vec<(f64, String)> = n
        .kids("gradient-stop")
        .filter_map(|s| {
            let at = s.attr("offset").and_then(real)?;
            Some((at.clamp(0.0, 1.0), s.attr("color-value").and_then(color)?))
        })
        .collect();
    if stops.len() < 2 {
        let c = |k: &str| n.attr(k).and_then(color).unwrap_or("FFFFFF".into());
        stops = vec![(0.0, c("start-color")), (1.0, c("end-color"))];
    }
    // Kenar payı kadar düz başlangıç rengi.
    for s in &mut stops {
        s.0 = border + s.0 * (1.0 - border);
    }
    let radial = matches!(kind, "radial" | "ellipsoid" | "square" | "rectangular");
    if radial {
        // ODF dıştan içe, DrawingML içten dışa sayar.
        stops = stops.into_iter().rev().map(|(a, c)| (1.0 - a, c)).collect();
    }
    if kind == "axial" {
        let half: Vec<_> = stops
            .iter()
            .map(|(a, c)| (0.5 + a / 2.0, c.clone()))
            .collect();
        stops = half
            .iter()
            .rev()
            .map(|(a, c)| (1.0 - a, c.clone()))
            .chain(half.iter().cloned())
            .collect();
    }
    let mut o = String::from("<a:gradFill><a:gsLst>");
    for (at, c) in &stops {
        let _ = write!(
            o,
            "<a:gs pos=\"{:.0}\"><a:srgbClr val=\"{c}\"><a:alpha val=\"{:.0}\"/></a:srgbClr></a:gs>",
            at * 1e5,
            opacity.clamp(0.0, 1.0) * 1e5
        );
    }
    o.push_str("</a:gsLst>");
    if radial {
        o.push_str("<a:path path=\"circle\"/>");
    } else {
        // ODF açısı onda bir derece ya da "30deg"; sıfırda yukarıdan aşağı, saat yönünün tersine.
        let a = n.attr("angle").unwrap_or("0");
        let deg = match a.strip_suffix("deg") {
            Some(d) => real(d).unwrap_or(0.0),
            None => real(a).unwrap_or(0.0) / 10.0,
        };
        let _ = write!(
            o,
            "<a:lin ang=\"{:.0}\"/>",
            (90.0 - deg).rem_euclid(360.0) * 60_000.0
        );
    }
    o + "</a:gradFill>"
}

pub(crate) fn stroke(st: &Styles, g: &Bag, scope: Scope) -> String {
    let kind = g.get("stroke").unwrap_or("none");
    if kind == "none" {
        return "<a:ln><a:noFill/></a:ln>".into();
    }
    // Sıfır kalınlık "en ince" demektir.
    let w = g.len("stroke-width").unwrap_or(0.0).max(0.1);
    let c = g.color("stroke-color").unwrap_or("000000".into());
    let opacity = g.get("stroke-opacity").and_then(percent).unwrap_or(1.0);
    let mut o = format!("<a:ln w=\"{:.0}\">{}", w * EMU, solid(&c, opacity));
    if kind == "dash" {
        let d = g
            .get("stroke-dash")
            .and_then(|n| st.node("stroke-dash", n, scope));
        let dots = d.is_some_and(|d| {
            let l = d
                .attr("dots1-length")
                .and_then(|v| len(v).or_else(|| Some(percent(v)? * w)));
            l.is_none_or(|l| l <= w * 1.5) && d.attr("dots2").is_none()
        });
        let _ = write!(
            o,
            "<a:prstDash val=\"{}\"/>",
            if dots { "sysDot" } else { "dash" }
        );
    }
    let has = |k: &str| g.get(k).is_some_and(|m| !m.is_empty());
    if has("marker-start") {
        o.push_str("<a:headEnd type=\"triangle\"/>");
    }
    if has("marker-end") {
        o.push_str("<a:tailEnd type=\"triangle\"/>");
    }
    o + "</a:ln>"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn shape(xml: &str) -> String {
        let d = parse(xml).unwrap();
        let r = Rect {
            w: 100.0,
            h: 50.0,
            ..Default::default()
        };
        geometry(d.root_element(), r).unwrap_or_default()
    }

    fn points(x: &str) -> Vec<(f64, f64)> {
        x.split("<a:pt x=\"")
            .skip(1)
            .map(|p| {
                let mut v = p.split('"');
                let a = v.next().unwrap().parse().unwrap();
                (a, v.nth(1).unwrap().parse().unwrap())
            })
            .collect()
    }

    #[test]
    fn enhanced_paths_are_computed() {
        // Ayar 5400, `f0 = $0 / 2`, `f1 = right - f0`.
        let x = shape(
            r#"<custom-shape><enhanced-geometry viewBox="0 0 21600 21600" modifiers="5400" enhanced-path="M ?f0 0 L?f1,0 21600 21600 0 21600 Z N">
               <equation name="f0" formula="$0 / 2"/><equation name="f1" formula="right-?f0 *1"/></enhanced-geometry></custom-shape>"#,
        );
        assert_eq!(
            points(&x),
            [
                (2700.0, 0.0),
                (18900.0, 0.0),
                (21600.0, 21600.0),
                (0.0, 21600.0)
            ]
        );
        assert!(x.contains("<a:close/>"));
    }

    #[test]
    fn arcs_end_where_they_should() {
        let circle = shape(
            r#"<custom-shape><enhanced-geometry viewBox="0 0 200 200" enhanced-path="U 100 100 100 100 0 360 Z N"/></custom-shape>"#,
        );
        let p = points(&circle);
        assert_eq!((p[0], *p.last().unwrap()), ((200.0, 100.0), (200.0, 100.0)));
        assert_eq!(p.len(), 13);
        // Köşesi yuvarlak: (0,50)'den dikey başlayıp (50,0)'a varan çeyrek.
        let round = shape(
            r#"<custom-shape><enhanced-geometry viewBox="0 0 200 200" enhanced-path="M 0 50 Y 50 0 N"/></custom-shape>"#,
        );
        let p = points(&round);
        assert_eq!(p[0], (0.0, 50.0));
        assert_eq!(p[3], (50.0, 0.0));
        assert_eq!(p[1].0, 0.0);
    }

    #[test]
    fn broken_formulas_do_not_hang() {
        for f in [
            "?f0",
            "?f1+?f1",
            "((((",
            "1/0",
            "sin(",
            "abs(1,2,3",
            "%%",
            "",
            "--5",
            "if(1",
        ] {
            let x = format!(
                r#"<custom-shape><enhanced-geometry viewBox="0 0 10 10" enhanced-path="M ?f0 ?f1 L ?f9 $7 Q 1 2 C" modifiers="NaN x">
                <equation name="f0" formula="{f}"/><equation name="f1" formula="?f0 +?f0"/></enhanced-geometry></custom-shape>"#
            );
            shape(&x);
        }
        shape(r#"<ellipse kind="arc" start-angle="9e9" end-angle="-9e9"/>"#);
        let deep = "(".repeat(5000);
        shape(&format!(
            r#"<custom-shape><enhanced-geometry enhanced-path="M ?a 0"><equation name="a" formula="{deep}"/></enhanced-geometry></custom-shape>"#
        ));
        let minus = "-".repeat(5000);
        shape(&format!(
            r#"<custom-shape><enhanced-geometry enhanced-path="M ?a 0"><equation name="a" formula="{minus}1"/></enhanced-geometry></custom-shape>"#
        ));
    }

    #[test]
    fn svg_paths_and_polygons() {
        let x = shape(r#"<path viewBox="0 0 10 10" d="M0 0l5-5h3v2c1 1 2 2 3 3zm1 1"/>"#);
        assert_eq!(
            points(&x)[..4],
            [(0.0, 0.0), (5.0, -5.0), (8.0, -5.0), (8.0, -3.0)]
        );
        let x = shape(r#"<polygon viewBox="0 0 10 10" points="0,0 10,0 5,10"/>"#);
        assert_eq!(points(&x).len(), 3);
        assert!(shape(r#"<path viewBox="0 0 10 10" d="M"/>"#).is_empty());
    }

    #[test]
    fn rotated_frames_keep_their_centre() {
        // 90° (ters yön): 100×50'lik çerçevenin köşesi orijinde döner.
        let d = parse(r#"<frame width="100pt" height="50pt" transform="rotate (1.5707963267949) translate (10pt 120pt)"/>"#).unwrap();
        let r = place(d.root_element());
        assert!((r.turn + 90.0).abs() < 0.01, "{r:?}");
        let b = r.bounds().map(f64::round);
        assert_eq!(b, [10.0, 20.0, 60.0, 120.0]);
    }
}
