//! Şekil geometrisi: hazır şekillerin (`prstGeom`) ve serbest çizimlerin (`custGeom`) formülleri,
//! çizgileri ve yazı alanı. Tanımlar `presets.txt`tedir; onu `scripts/gen-presets.py` üretir.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::LazyLock;

use roxmltree::Node;

use super::EMU;
use crate::typeset::pt;
use crate::xml::{kids_of, real, NodeExt};

/// Bir şekilde okunan en çok formül ve çizgi adımı.
const MAX_GUIDES: usize = 20_000;
const MAX_STEPS: usize = 200_000;

static PRESETS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    include_str!("presets.txt")
        .lines()
        .filter_map(|l| l.split_once('|'))
        .collect()
});

/// Yazıyı büken eğriler (`warp.rs`).
static WARPS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    include_str!("warps.txt")
        .lines()
        .filter_map(|l| l.split_once('|'))
        .collect()
});

pub(crate) type Dot = (f64, f64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    Move(Dot),
    Line(Dot),
    Cubic(Dot, Dot, Dot),
    Close,
}

/// Yolun dolgusu: temel boyanın açığı ya da koyusu da olabilir.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shade {
    None,
    Base,
    /// Üstüne sürülen beyaz (artı) ya da siyah (eksi) örtünün payı.
    Mixed(f64),
}

#[derive(Clone, Debug)]
pub(crate) struct Path {
    pub steps: Vec<Step>,
    pub fill: Shade,
    pub stroke: bool,
}

/// Çizgiler ve yazı alanı (sol, üst, sağ, alt); punto, şeklin sol üst köşesinden.
#[derive(Clone, Debug)]
pub(crate) struct Geometry {
    pub paths: Vec<Path>,
    pub text: [f64; 4],
}

/// Formül değişkenleri; uzunluklar EMU, açılar 1/60000 derece.
struct Scope<'a> {
    own: HashMap<&'a str, f64>,
    w: f64,
    h: f64,
}

impl<'a> Scope<'a> {
    fn new(w: f64, h: f64) -> Self {
        Scope {
            own: HashMap::new(),
            w: w * EMU,
            h: h * EMU,
        }
    }

    fn get(&self, name: &str) -> f64 {
        if let Some(v) = self.own.get(name) {
            return *v;
        }
        let (w, h) = (self.w, self.h);
        let (short, long) = (w.min(h), w.max(h));
        match name {
            "l" | "t" => 0.0,
            "r" | "w" => w,
            "b" | "h" => h,
            "hc" => w / 2.0,
            "vc" => h / 2.0,
            "ss" => short,
            "ls" => long,
            "cd2" => 10_800_000.0,
            "cd4" => 5_400_000.0,
            "cd8" => 2_700_000.0,
            "3cd4" => 16_200_000.0,
            "3cd8" => 8_100_000.0,
            "5cd8" => 13_500_000.0,
            "7cd8" => 18_900_000.0,
            _ => {
                let part = |p: &str, of: f64| Some(of / name.strip_prefix(p)?.parse::<f64>().ok()?);
                part("wd", w)
                    .or_else(|| part("hd", h))
                    .or_else(|| part("ssd", short))
                    .or_else(|| part("lsd", long))
                    .or_else(|| real(name))
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0)
            }
        }
    }

    fn set(&mut self, name: &'a str, formula: &str) {
        if self.own.len() < MAX_GUIDES {
            let v = self.solve(formula);
            self.own.insert(name, v);
        }
    }

    fn solve(&self, formula: &str) -> f64 {
        let mut it = formula.split_whitespace();
        let op = it.next().unwrap_or("0");
        let v: Vec<f64> = it.take(3).map(|a| self.get(a)).collect();
        let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let (x, y, z) = (at(0), at(1), at(2));
        let turn = |a: f64| (a / 60_000.0).to_radians();
        let ratio = |a: f64, b: f64| if b == 0.0 { 0.0 } else { a / b };
        let r = match op {
            "*/" => ratio(x * y, z),
            "+-" => x + y - z,
            "+/" => ratio(x + y, z),
            "?:" => {
                if x > 0.0 {
                    y
                } else {
                    z
                }
            }
            "abs" => x.abs(),
            "at2" => y.atan2(x).to_degrees() * 60_000.0,
            "cat2" => x * z.atan2(y).cos(),
            "cos" => x * turn(y).cos(),
            "max" => x.max(y),
            "min" => x.min(y),
            "mod" => x.hypot(y).hypot(z),
            "pin" => {
                if y < x {
                    x
                } else if y > z {
                    z
                } else {
                    y
                }
            }
            "sat2" => x * z.atan2(y).sin(),
            "sin" => x * turn(y).sin(),
            "sqrt" => x.max(0.0).sqrt(),
            "tan" => x * turn(y).tan(),
            "val" => x,
            // `presets.txt`te sabit değer işlemsiz yazılır.
            other => self.get(other),
        };
        // Ok ve dişli formülleri uzunlukların dördüncü kuvvetine çıkar.
        if r.is_finite() {
            r.clamp(-1e100, 1e100)
        } else {
            0.0
        }
    }

    fn area(&self, sides: [&str; 4]) -> [f64; 4] {
        let [l, t, r, b] = sides.map(|s| self.get(s) / EMU);
        if r - l < 0.5 || b - t < 0.5 {
            return [0.0, 0.0, self.w / EMU, self.h / EMU];
        }
        [l, t, r, b]
    }
}

/// Yolu adım adım kurar; koordinatlar yolun kendi biriminden puntoya çevrilir.
struct Tracer<'s, 'a> {
    scope: &'s Scope<'a>,
    /// Yolun kendi koordinat boyutu varsa ölçeği.
    scale: Option<(f64, f64)>,
    at: Dot,
    start: Dot,
    out: Vec<Step>,
}

impl<'s, 'a> Tracer<'s, 'a> {
    fn new(scope: &'s Scope<'a>, w: Option<f64>, h: Option<f64>) -> Self {
        let k = |own: Option<f64>, full: f64| own.filter(|v| *v > 0.0).map(|v| full / v);
        let scale = match (k(w, scope.w), k(h, scope.h)) {
            (None, None) => None,
            (x, y) => Some((x.unwrap_or(1.0), y.unwrap_or(1.0))),
        };
        Tracer {
            scope,
            scale,
            at: (0.0, 0.0),
            start: (0.0, 0.0),
            out: vec![],
        }
    }

    fn length(&self, v: &str, tall: bool) -> f64 {
        let raw = self.scope.get(v);
        let named = matches!(v, "l" | "t" | "r" | "b" | "hc" | "vc" | "w" | "h");
        let k = match self.scale {
            // Kenar adları yolun boyutundan bağımsız, şeklin kenarlarıdır.
            Some((x, y)) if !named => {
                if tall {
                    y
                } else {
                    x
                }
            }
            _ => 1.0,
        };
        (raw * k / EMU).clamp(-1e6, 1e6)
    }

    fn dot(&self, x: &str, y: &str) -> Dot {
        (self.length(x, false), self.length(y, true))
    }

    fn to(&mut self, d: Dot) {
        self.at = d;
    }

    fn begin(&mut self, d: Dot) {
        self.out.push(Step::Move(d));
        (self.at, self.start) = (d, d);
    }

    fn line(&mut self, d: Dot) {
        self.out.push(Step::Line(d));
        self.to(d);
    }

    fn cubic(&mut self, a: Dot, b: Dot, d: Dot) {
        self.out.push(Step::Cubic(a, b, d));
        self.to(d);
    }

    fn quad(&mut self, c: Dot, d: Dot) {
        let mix = |p: Dot| (p.0 + (c.0 - p.0) * 2.0 / 3.0, p.1 + (c.1 - p.1) * 2.0 / 3.0);
        let (a, b) = (mix(self.at), mix(d));
        self.cubic(a, b, d);
    }

    fn arc(&mut self, rx: &str, ry: &str, start: &str, sweep: &str) {
        let (rx, ry) = (self.length(rx, false).abs(), self.length(ry, true).abs());
        let from = self.scope.get(start) / 60_000.0;
        let sweep = (self.scope.get(sweep) / 60_000.0).clamp(-360.0, 360.0);
        // Açılar elipsin değil çemberin açısıdır; elipsin parametresine çevrilir.
        let skew = |deg: f64| {
            let a = deg.to_radians();
            let base = (rx * a.sin()).atan2(ry * a.cos());
            let turns = ((deg - base.to_degrees()) / 360.0).round();
            base + turns * std::f64::consts::TAU
        };
        if rx < 1e-6 || ry < 1e-6 || sweep == 0.0 {
            return;
        }
        let (a, b) = if rx == ry {
            (from.to_radians(), (from + sweep).to_radians())
        } else {
            (skew(from), skew(from + sweep))
        };
        let center = (self.at.0 - rx * a.cos(), self.at.1 - ry * a.sin());
        let n = ((b - a).abs() / std::f64::consts::FRAC_PI_2 - 1e-9)
            .ceil()
            .clamp(1.0, 8.0);
        let step = (b - a) / n;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..n as usize {
            let (p, q) = (a + step * i as f64, a + step * (i + 1) as f64);
            let on = |t: f64| (center.0 + rx * t.cos(), center.1 + ry * t.sin());
            let slope = |t: f64| (-rx * t.sin() * k, ry * t.cos() * k);
            let (s, e, ds, de) = (on(p), on(q), slope(p), slope(q));
            self.cubic((s.0 + ds.0, s.1 + ds.1), (e.0 - de.0, e.1 - de.1), e);
        }
    }

    fn close(&mut self) {
        if !self.out.is_empty() {
            self.out.push(Step::Close);
            self.at = self.start;
        }
    }
}

/// Hazır şekil. `adjust`: dosyada yazılı ayarlar (ad, formül). Tanınmayan ad `None`.
pub(crate) fn preset(name: &str, adjust: &[(&str, &str)], w: f64, h: f64) -> Option<Geometry> {
    build(PRESETS.get(name)?, adjust, w, h)
}

/// Yazının büküleceği eğriler: üst ve alt çiftler ya da yazının izleyeceği tek eğri.
pub(crate) fn warp(name: &str, adjust: &[(&str, &str)], w: f64, h: f64) -> Option<Vec<Path>> {
    Some(build(WARPS.get(name)?, adjust, w, h)?.paths)
}

fn build(line: &'static str, adjust: &[(&str, &str)], w: f64, h: f64) -> Option<Geometry> {
    let mut fields = line.split('|');
    let mut scope = Scope::new(w, h);
    let pairs = |f: Option<&'static str>| {
        f.unwrap_or("")
            .split(';')
            .filter_map(|p| p.split_once('='))
            .collect::<Vec<_>>()
    };
    for (n, v) in pairs(fields.next()) {
        let own = adjust.iter().find(|a| a.0 == n).map(|a| a.1);
        scope.set(n, own.unwrap_or(v));
    }
    for (n, f) in pairs(fields.next()) {
        scope.set(n, f);
    }
    let mut sides = ["l", "t", "r", "b"];
    for (s, v) in sides.iter_mut().zip(
        fields
            .next()
            .unwrap_or("")
            .split(' ')
            .filter(|v| !v.is_empty()),
    ) {
        *s = v;
    }
    let paths = fields
        .map(|f| {
            let (head, body) = f.split_once(':').unwrap_or(("", f));
            let get = |k: &str| {
                head.split(',')
                    .filter_map(|p| p.split_once('='))
                    .find(|p| p.0 == k)
                    .map(|p| p.1)
            };
            let mut t = Tracer::new(&scope, get("w").and_then(real), get("h").and_then(real));
            let mut it = body.split(' ');
            while let Some(c) = it.next() {
                let mut next = || it.next().unwrap_or("0");
                match c {
                    "M" => {
                        let d = t.dot(next(), next());
                        t.begin(d);
                    }
                    "L" => {
                        let d = t.dot(next(), next());
                        t.line(d);
                    }
                    "Q" => {
                        let (c, d) = (t.dot(next(), next()), t.dot(next(), next()));
                        t.quad(c, d);
                    }
                    "C" => {
                        let (a, b, d) = (
                            t.dot(next(), next()),
                            t.dot(next(), next()),
                            t.dot(next(), next()),
                        );
                        t.cubic(a, b, d);
                    }
                    "A" => t.arc(next(), next(), next(), next()),
                    _ => t.close(),
                }
            }
            Path {
                steps: t.out,
                fill: match get("f") {
                    Some("n") => Shade::None,
                    Some("D") => Shade::Mixed(-0.4),
                    Some("d") => Shade::Mixed(-0.2),
                    Some("L") => Shade::Mixed(0.4),
                    Some("l") => Shade::Mixed(0.2),
                    _ => Shade::Base,
                },
                stroke: get("s").is_none(),
            }
        })
        .collect();
    Some(Geometry {
        paths,
        text: scope.area(sides),
    })
}

/// `a:custGeom`.
pub(crate) fn custom(c: Node, w: f64, h: f64) -> Geometry {
    let mut scope = Scope::new(w, h);
    for list in ["avLst", "gdLst"] {
        for g in kids_of(c.kid(list), "gd") {
            if let (Some(n), Some(f)) = (g.attr("name"), g.attr("fmla")) {
                scope.set(n, f);
            }
        }
    }
    let rect = c.kid("rect");
    let side = |k: &str, d: &'static str| rect.and_then(|r| r.attr(k)).unwrap_or(d);
    let sides = [
        side("l", "l"),
        side("t", "t"),
        side("r", "r"),
        side("b", "b"),
    ];
    let mut left = MAX_STEPS;
    let mut paths = vec![];
    for p in kids_of(c.kid("pathLst"), "path") {
        let size = |k: &str| p.attr(k).and_then(real);
        let mut t = Tracer::new(&scope, size("w"), size("h"));
        for s in p.children().filter(Node::is_element) {
            left = left.saturating_sub(1);
            if left == 0 {
                break;
            }
            let dots: Vec<Dot> = s
                .kids("pt")
                .take(3)
                .map(|d| t.dot(d.attr("x").unwrap_or("0"), d.attr("y").unwrap_or("0")))
                .collect();
            match (s.local(), dots.as_slice()) {
                ("moveTo", [d, ..]) => t.begin(*d),
                // Başlangıç noktası yazılmamış yol köşeden başlar.
                (_, _) if t.out.is_empty() && s.local() != "moveTo" => {
                    t.begin((0.0, 0.0));
                    if let ("lnTo", [d, ..]) = (s.local(), dots.as_slice()) {
                        t.line(*d);
                    }
                }
                ("lnTo", [d, ..]) => t.line(*d),
                ("cubicBezTo", [a, b, d]) => t.cubic(*a, *b, *d),
                ("quadBezTo", [a, d, ..]) => t.quad(*a, *d),
                ("arcTo", _) => {
                    let v = |k: &str| s.attr(k).unwrap_or("0");
                    t.arc(v("wR"), v("hR"), v("stAng"), v("swAng"));
                }
                ("close", _) => t.close(),
                _ => {}
            }
        }
        if t.out.is_empty() {
            continue;
        }
        paths.push(Path {
            steps: t.out,
            fill: match p.attr("fill") {
                Some("none") => Shade::None,
                Some("darken") => Shade::Mixed(-0.4),
                Some("darkenLess") => Shade::Mixed(-0.2),
                Some("lighten") => Shade::Mixed(0.4),
                Some("lightenLess") => Shade::Mixed(0.2),
                _ => Shade::Base,
            },
            stroke: !matches!(p.attr("stroke"), Some("0" | "false")),
        });
    }
    Geometry {
        paths,
        text: scope.area(sides),
    }
}

impl Geometry {
    /// Aynalama: her nokta ve yazı alanı çerçevenin içinde ters çevrilir.
    pub fn flip(&mut self, (across, down): (bool, bool), w: f64, h: f64) {
        if !across && !down {
            return;
        }
        let turn = |d: &mut Dot| {
            if across {
                d.0 = w - d.0;
            }
            if down {
                d.1 = h - d.1;
            }
        };
        for s in self.paths.iter_mut().flat_map(|p| &mut p.steps) {
            match s {
                Step::Move(d) | Step::Line(d) => turn(d),
                Step::Cubic(a, b, d) => {
                    turn(a);
                    turn(b);
                    turn(d);
                }
                Step::Close => {}
            }
        }
        let [l, t, r, b] = self.text;
        if across {
            (self.text[0], self.text[2]) = (w - r, w - l);
        }
        if down {
            (self.text[1], self.text[3]) = (h - b, h - t);
        }
    }
}

fn show(d: Dot) -> String {
    format!("({}, {})", pt(d.0), pt(d.1))
}

/// Yolun Typst karşılığı: `curve` bileşenleri.
pub(crate) fn components(steps: &[Step]) -> String {
    let mut out = String::new();
    for s in steps {
        let _ = match s {
            Step::Move(d) => write!(out, ", curve.move({})", show(*d)),
            Step::Line(d) => write!(out, ", curve.line({})", show(*d)),
            Step::Cubic(a, b, d) => write!(
                out,
                ", curve.cubic({}, {}, {})",
                show(*a),
                show(*b),
                show(*d)
            ),
            Step::Close => write!(out, ", curve.close(mode: \"straight\")"),
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    #[test]
    fn every_preset_has_a_drawing_inside_reason() {
        assert_eq!(PRESETS.len(), 187);
        for name in PRESETS.keys() {
            for (w, h) in [(100.0, 60.0), (40.0, 200.0), (0.0, 50.0), (0.0, 0.0)] {
                let g = preset(name, &[], w, h).unwrap();
                assert!(!g.paths.is_empty(), "{name}");
                for s in g.paths.iter().flat_map(|p| &p.steps) {
                    let dots = match s {
                        Step::Move(d) | Step::Line(d) => vec![*d],
                        Step::Cubic(a, b, d) => vec![*a, *b, *d],
                        Step::Close => vec![],
                    };
                    for d in dots {
                        // Konuşma balonlarının ucu çerçevenin dışındadır.
                        let far = 2.0 * (w + h) + 1.0;
                        assert!(
                            d.0.abs() <= far && d.1.abs() <= far,
                            "{name} {w}x{h}: {d:?}"
                        );
                    }
                }
                let [l, t, r, b] = g.text;
                assert!(l <= r && t <= b, "{name}: {:?}", g.text);
            }
        }
        assert!(preset("yok", &[], 1.0, 1.0).is_none());
    }

    #[test]
    fn known_shapes_have_known_corners() {
        // Üçgenin tepesi ayara göre kayar.
        let g = preset("triangle", &[("adj", "val 25000")], 100.0, 80.0).unwrap();
        assert!(g.paths[0].steps.contains(&Step::Line((25.0, 0.0))));
        // Elipsin yazı alanı içine çizilen dikdörtgendir.
        let g = preset("ellipse", &[], 100.0, 100.0).unwrap();
        for (v, want) in g.text.iter().zip([14.645, 14.645, 85.355, 85.355]) {
            assert!((v - want).abs() < 0.01, "{:?}", g.text);
        }
        // Yay başladığı yere döner.
        let Some(Step::Cubic(_, _, end)) = g.paths[0]
            .steps
            .iter()
            .rev()
            .find(|s| matches!(s, Step::Cubic(..)))
        else {
            panic!("eğri yok")
        };
        assert!((end.0).abs() < 1e-6 && (end.1 - 50.0).abs() < 1e-6);
    }

    #[test]
    fn custom_paths_read_formulas_and_their_own_scale() {
        let xml = r#"<a:custGeom xmlns:a="a"><a:gdLst><a:gd name="x1" fmla="*/ w 1 4"/></a:gdLst>
            <a:rect l="x1" t="t" r="r" b="b"/><a:pathLst>
            <a:path><a:moveTo><a:pt x="x1" y="0"/></a:moveTo><a:lnTo><a:pt x="r" y="b"/></a:lnTo><a:close/></a:path>
            <a:path w="10" h="10" fill="none"><a:moveTo><a:pt x="5" y="5"/></a:moveTo>
              <a:arcTo wR="5" hR="5" stAng="0" swAng="5400000"/><a:quadBezTo><a:pt x="0" y="0"/><a:pt x="10" y="0"/></a:quadBezTo></a:path>
            <a:path w="NaN"><a:lnTo><a:pt x="yok" y="1e300"/></a:lnTo></a:path></a:pathLst></a:custGeom>"#;
        let doc = parse(xml).unwrap();
        let mut g = custom(doc.root_element(), 100.0, 40.0);
        assert_eq!(g.text, [25.0, 0.0, 100.0, 40.0]);
        assert_eq!(
            g.paths[0].steps,
            [
                Step::Move((25.0, 0.0)),
                Step::Line((100.0, 40.0)),
                Step::Close
            ]
        );
        assert_eq!(g.paths[1].steps[0], Step::Move((50.0, 20.0)));
        assert_eq!(g.paths[1].fill, Shade::None);
        let Step::Cubic(_, _, d) = g.paths[1].steps[1] else {
            panic!()
        };
        assert!(
            (d.0 - 0.0).abs() < 1e-6 && (d.1 - 40.0).abs() < 1e-6,
            "{d:?}"
        );
        g.flip((true, false), 100.0, 40.0);
        assert_eq!(g.text, [0.0, 0.0, 75.0, 40.0]);
        assert_eq!(g.paths[0].steps[0], Step::Move((75.0, 0.0)));
    }
}
