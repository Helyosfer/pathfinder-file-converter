//! Biçimlendirilmiş yazı (WordArt, `prstTxWarp`): harflerin çizgileri iki eğrinin arasına gerilir
//! ya da bir eğri boyunca dizilir. Eğriler `warps.txt`tedir (ECMA-376, `scripts/gen-presets.py`).
//! Yazının kendisi, aranabilsin ve okunabilsin diye saydam olarak altta durur.

use std::fmt::Write;

use roxmltree::Node;

use super::color::Fill;
use super::geometry::{components, warp, Dot, Path, Step};
use super::paint::Painter;
use super::text::{Body, Levels, Piece, Run, Space, LINE};
use crate::typeset::{is_rtl, map_font, pt};
use crate::warning::Warning;
use crate::xml::NodeExt;

/// Bundan uzun yazı biçimlendirilmeden yazılır.
const MAX_LETTERS: usize = 2_000;
/// Bundan uzun yazının harfleri küçüktür: seçilmeyecek kıvrımları parçalara ayrılmaz.
const FINE: usize = 200;
/// Öyle bir çizginin asıl yerinden en çok uzaklığı, punto.
const SLACK: f64 = 0.02;

struct Letter {
    /// Satırın solundan, punto.
    x: f64,
    wide: f64,
    size: f64,
    /// Biçiminin sırası.
    run: usize,
    /// Em cinsinden çizgiler, taban çizgisinden yukarı.
    lines: Vec<Step>,
}

struct Row {
    letters: Vec<Letter>,
    wide: f64,
    tall: f64,
    /// Taban çizgisinin satırın üstünden uzaklığı.
    base: f64,
    side: f64,
}

/// Uzunluğa göre gezilen eğri.
struct Rail {
    dots: Vec<Dot>,
    far: Vec<f64>,
}

impl Rail {
    fn new(p: &Path) -> Option<Self> {
        let mut dots: Vec<Dot> = vec![];
        for s in &p.steps {
            match *s {
                Step::Move(d) => {
                    if dots.is_empty() {
                        dots.push(d);
                    }
                }
                Step::Line(d) => dots.push(d),
                Step::Cubic(a, b, d) => {
                    let from = *dots.last()?;
                    dots.extend((1..=32).map(|i| {
                        let t = f64::from(i) / 32.0;
                        let k = 1.0 - t;
                        let mix = |p: f64, a: f64, b: f64, d: f64| {
                            k * k * k * p
                                + 3.0 * k * k * t * a
                                + 3.0 * k * t * t * b
                                + t * t * t * d
                        };
                        (mix(from.0, a.0, b.0, d.0), mix(from.1, a.1, b.1, d.1))
                    }));
                }
                Step::Close => {}
            }
        }
        Rail::through(dots)
    }

    fn through(dots: Vec<Dot>) -> Option<Self> {
        let mut far = vec![0.0];
        for w in dots.windows(2) {
            far.push(far.last()? + (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1));
        }
        (dots.len() > 1 && *far.last()? > 0.1).then_some(Rail { dots, far })
    }

    /// Eğrinin yazıya göre `up` kadar yukarısından geçen eş eğri; harfler onun üstünde doğal
    /// aralıklarıyla durur.
    fn lifted(&self, up: f64) -> Option<Self> {
        let dots = (0..self.dots.len())
            .map(|i| {
                let (a, b) = (
                    self.dots[i.saturating_sub(1)],
                    self.dots[(i + 1).min(self.dots.len() - 1)],
                );
                let span = (b.0 - a.0).hypot(b.1 - a.1).max(1e-9);
                let p = self.dots[i];
                (p.0 + (b.1 - a.1) / span * up, p.1 - (b.0 - a.0) / span * up)
            })
            .collect();
        Rail::through(dots)
    }

    fn length(&self) -> f64 {
        self.far.last().copied().unwrap_or(0.0)
    }

    /// `s` uzaklığındaki nokta ve yön; uçların ötesi düz sürer.
    fn at(&self, s: f64) -> (Dot, Dot) {
        let i = self
            .far
            .partition_point(|f| *f <= s)
            .clamp(1, self.dots.len() - 1);
        let (a, b) = (self.dots[i - 1], self.dots[i]);
        let span = (self.far[i] - self.far[i - 1]).max(1e-9);
        let t = (s - self.far[i - 1]) / span;
        let way = ((b.0 - a.0) / span, (b.1 - a.1) / span);
        ((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), way)
    }
}

/// Yazı tipinden okunan çizgiler, em.
struct Pen {
    k: f64,
    at: Dot,
    out: Vec<Step>,
}

impl Pen {
    fn dot(&self, x: f32, y: f32) -> Dot {
        (f64::from(x) * self.k, f64::from(y) * self.k)
    }
}

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.dot(x, y);
        self.out.push(Step::Move(self.at));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.at = self.dot(x, y);
        self.out.push(Step::Line(self.at));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (c, d) = (self.dot(x1, y1), self.dot(x, y));
        let mix = |p: Dot| (p.0 + (c.0 - p.0) * 2.0 / 3.0, p.1 + (c.1 - p.1) * 2.0 / 3.0);
        self.out.push(Step::Cubic(mix(self.at), mix(d), d));
        self.at = d;
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let d = self.dot(x, y);
        self.out
            .push(Step::Cubic(self.dot(x1, y1), self.dot(x2, y2), d));
        self.at = d;
    }
    fn close(&mut self) {
        self.out.push(Step::Close);
    }
}

fn mix(a: Dot, b: Dot, t: f64) -> Dot {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn far(a: Dot, b: Dot) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// `line`ı ya da eğriyi parçalara ayırmadan yazar; bükülmüş hâlinden `SLACK`ten çok sapacaksa `false`.
/// `last`: son yazılan nokta.
fn whole(
    line: &Step,
    at: Dot,
    to: &impl Fn(Dot) -> Dot,
    last: &mut Dot,
    out: &mut Vec<Step>,
) -> bool {
    let from = to(at);
    let mut straight = |d: Dot| {
        if far(d, *last) > SLACK {
            out.push(Step::Line(d));
            *last = d;
        }
    };
    match *line {
        Step::Line(d) => {
            let end = to(d);
            let bent = [0.25, 0.5, 0.75].map(|t| far(to(mix(at, d, t)), mix(from, end, t)));
            let good = bent.iter().all(|v| *v <= SLACK);
            if good {
                straight(end);
            }
            good
        }
        Step::Cubic(a, b, d) => {
            let (p, q, end) = (to(a), to(b), to(d));
            // Tutma noktaları doğrunun üçte birlerindeyse eğri doğrunun kendisidir.
            if far(p, mix(from, end, 1.0 / 3.0)) <= SLACK
                && far(q, mix(from, end, 2.0 / 3.0)) <= SLACK
            {
                straight(end);
                return true;
            }
            let half = |a: Dot, b: Dot, c: Dot, d: Dot| {
                mix(
                    mix(mix(a, b, 0.5), mix(b, c, 0.5), 0.5),
                    mix(mix(b, c, 0.5), mix(c, d, 0.5), 0.5),
                    0.5,
                )
            };
            let good = far(to(half(at, a, b, d)), half(from, p, q, end)) <= SLACK;
            if good {
                out.push(Step::Cubic(p, q, end));
                *last = end;
            }
            good
        }
        _ => false,
    }
}

/// Çizgileri `to` ile bükerek yazar; düz çizgiler de bükülsün diye parçalara ayrılır. `rough`:
/// gözle seçilmeyecek kıvrım için ayrılmaz.
fn bend(lines: &[Step], to: impl Fn(Dot) -> Dot, rough: bool, out: &mut Vec<Step>) {
    let mut at = (0.0, 0.0);
    let mut start = at;
    let mut last = at;
    for s in lines {
        if rough {
            let (line, end) = match *s {
                Step::Close => (Step::Line(start), start),
                Step::Move(d) | Step::Line(d) | Step::Cubic(_, _, d) => (*s, d),
            };
            if whole(&line, at, &to, &mut last, out) {
                at = end;
                if *s == Step::Close {
                    out.push(Step::Close);
                }
                continue;
            }
            last = to(end);
        }
        match *s {
            Step::Move(d) => {
                out.push(Step::Move(to(d)));
                (at, start) = (d, d);
            }
            Step::Line(d) => {
                out.extend((1..=4).map(|i| Step::Line(to(mix(at, d, f64::from(i) / 4.0)))));
                at = d;
            }
            Step::Cubic(a, b, d) => {
                // Ortadan ikiye bölünür.
                let (p, q, r) = (mix(at, a, 0.5), mix(a, b, 0.5), mix(b, d, 0.5));
                let (s, t) = (mix(p, q, 0.5), mix(q, r, 0.5));
                let mid = mix(s, t, 0.5);
                out.push(Step::Cubic(to(p), to(s), to(mid)));
                out.push(Step::Cubic(to(t), to(r), to(d)));
                at = d;
            }
            Step::Close => {
                if at != start {
                    out.extend((1..4).map(|i| Step::Line(to(mix(at, start, f64::from(i) / 4.0)))));
                }
                out.push(Step::Close);
                at = start;
            }
        }
    }
}

impl Painter<'_, '_> {
    /// `area`: yazı alanının kenarları. Biçim tanınmıyor ya da yazı bükülemiyorsa `None`.
    pub(super) fn warped(
        &mut self,
        t: Node,
        levels: &Levels,
        body: &Body,
        [x0, y0, x1, y1]: [f64; 4],
        fit: (f64, f64),
    ) -> Option<String> {
        let kind = body.warp.as_ref().filter(|_| self.pkg.budget.bends())?;
        let adjust: Vec<(&str, &str)> = kind
            .adjust
            .iter()
            .map(|(n, f)| (n.as_str(), f.as_str()))
            .collect();
        let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
        let rails: Vec<Rail> = warp(&kind.name, &adjust, w, h)?
            .iter()
            .map(Rail::new)
            .collect::<Option<_>>()?;
        let (rows, runs) = self.rows(t, levels, fit)?;
        if rows.is_empty() {
            return None;
        }
        let wide = rows.iter().map(|r| r.wide).fold(0.1, f64::max);
        let rough = rows.iter().map(|r| r.letters.len()).sum::<usize>() > FINE;
        let mut shapes: Vec<Vec<Step>> = runs.iter().map(|_| vec![]).collect();
        if rails.len().is_multiple_of(2) {
            // Satırlar eğri çiftlerine paylaştırılır; her pay kendi çiftinin arasını doldurur.
            let share = rows.len().div_ceil(rails.len() / 2).max(1);
            for (group, pair) in rows.chunks(share).zip(rails.chunks(2)) {
                let tall = group.iter().map(|r| r.tall).sum::<f64>().max(0.1);
                let mut top = 0.0;
                for r in group {
                    let left = (wide - r.wide) * r.side;
                    for l in &r.letters {
                        let to = |(gx, gy): Dot| {
                            let u = (left + l.x + gx * l.size) / wide;
                            let v = (top + r.base - gy * l.size) / tall;
                            let a = pair[0].at(u * pair[0].length()).0;
                            let b = pair[1].at(u * pair[1].length()).0;
                            (a.0 + (b.0 - a.0) * v, a.1 + (b.1 - a.1) * v)
                        };
                        bend(&l.lines, to, rough, &mut shapes[l.run]);
                    }
                    top += r.tall;
                }
            }
        } else {
            // Yazının altı eğriye oturur; düğme biçiminde üst yay, orta çizgi ve alt yay ayrı satırdır.
            let single = rails.len() == 1;
            let total: f64 = rows.iter().map(|r| r.tall).sum();
            let mut top = 0.0;
            for (i, r) in rows.iter().enumerate() {
                let Some(rail) = rails.get(if single { 0 } else { i }) else {
                    break;
                };
                // Taban çizgisinin eğriden yukarı uzaklığı.
                let lift = match (single, i) {
                    // Alt yayda ilk satırdan sonrakiler eğrinin dışına iner.
                    (true, _) if kind.name.contains("Down") => rows[0].tall - top - r.base,
                    (true, _) => total - top - r.base,
                    (false, 1) => r.tall / 2.0 - r.base,
                    _ => r.tall - r.base,
                };
                let grown = kind.fills.then(|| rail.length() / wide);
                let line = rail.lifted(lift * grown.unwrap_or(1.0));
                let rail = line.as_ref().unwrap_or(rail);
                let k = grown.unwrap_or(1.0).min(rail.length() / r.wide.max(0.1));
                let begin = (rail.length() - r.wide * k) * r.side;
                for l in &r.letters {
                    let mid = l.wide / l.size / 2.0;
                    let (p, way) = rail.at(begin + (l.x + l.wide / 2.0) * k);
                    let to = |(gx, gy): Dot| {
                        let (along, up) = ((gx - mid) * l.size * k, gy * l.size * k);
                        (
                            p.0 + way.0 * along + way.1 * up,
                            p.1 + way.1 * along - way.0 * up,
                        )
                    };
                    bend(&l.lines, to, rough, &mut shapes[l.run]);
                }
                top += r.tall;
            }
        }
        if !self.pkg.budget.bend(shapes.iter().map(Vec::len).sum()) {
            return None;
        }
        let mut code = String::new();
        for (steps, r) in shapes.iter().zip(&runs) {
            if steps.is_empty() {
                continue;
            }
            let paint = match &r.paint {
                Some(Fill::Paint(p)) => p.as_str(),
                Some(Fill::None) => "none",
                _ => "black",
            };
            let line = match &r.outline {
                Some(Some(l)) => l.as_str(),
                _ => "none",
            };
            let _ = write!(
                code,
                "#place(top + left, curve(fill: {paint}, stroke: {line}, fill-rule: \"non-zero\"{}))",
                components(steps)
            );
        }
        Some(format!(
            "#place(top + left, dx: {}, dy: {}, block(width: {}, height: {})[{code}])",
            pt(x0),
            pt(y0),
            pt(w),
            pt(h)
        ))
    }

    /// Satırlar ve biçimler. Biçimlendirilmiş yazı kendiliğinden satıra bölünmez.
    fn rows(&mut self, t: Node, levels: &Levels, fit: (f64, f64)) -> Option<(Vec<Row>, Vec<Run>)> {
        let mut own = levels.clone();
        own.over(&self.levels(t.kid("lstStyle")));
        let (mut rows, mut runs) = (vec![], vec![]);
        let mut letters = 0;
        for p in t.kids("p").take(200) {
            let (para, base) = self.style_of(p, &own, fit.0);
            let mut pieces = vec![];
            self.inline(p, &base, fit.0, &mut pieces, 0);
            let side = match para.align {
                Some("center") => 0.5,
                Some("right") => 1.0,
                _ => 0.0,
            };
            let line = match para.line {
                Some(Space::Times(k)) => (k - fit.1).max(0.1),
                _ => 1.0,
            };
            let mut all = vec![vec![]];
            for x in pieces {
                match x {
                    Piece::Text(s, r, _) => all.last_mut()?.push((s, *r)),
                    Piece::Number(r) => {
                        let n = self.number.trim_matches('"').to_owned();
                        all.last_mut()?.push((n, *r));
                    }
                    // Formül bükülmez; yazı düz dizilir.
                    Piece::Math(..) => return None,
                    Piece::Tab => {}
                    Piece::Break(_) => all.push(vec![]),
                }
            }
            for parts in all {
                let size = |r: &Run| r.size.unwrap_or(18.0);
                let most = parts.iter().map(|p| size(&p.1)).fold(0.0, f64::max);
                let most = if most > 0.0 { most } else { size(&base) };
                let face = self.face(parts.first().map_or(&base, |p| &p.1).font.as_deref());
                let tall = LINE * most * line;
                let mut row = Row {
                    letters: vec![],
                    wide: 0.0,
                    tall,
                    base: tall - (1.0 - self.share(&face)) * LINE * most,
                    side,
                };
                for (s, r) in parts {
                    let s = if r.caps.is_some_and(|c| !c.is_empty()) {
                        s.to_uppercase()
                    } else {
                        s
                    };
                    letters += s.chars().count();
                    // Arapça harfler komşusuna göre biçim değiştirir; tek tek dizilemez.
                    let joined = |c: char| ('\u{600}'..='\u{8FF}').contains(&c);
                    if letters > MAX_LETTERS || s.chars().any(joined) {
                        return None;
                    }
                    let face = self.face(r.font.as_deref());
                    let (family, exact) = map_font(&face, self.kit.fonts);
                    if !exact {
                        self.warn.add(Warning::FontSubstituted);
                    }
                    let full = size(&r);
                    for c in s.chars() {
                        let mut pen = Pen {
                            k: 1.0,
                            at: (0.0, 0.0),
                            out: vec![],
                        };
                        let bold = r.bold == Some(true);
                        let slanted = r.italic == Some(true);
                        let found = self.kit.fonts.outline(&family, bold, slanted, c, &mut pen);
                        let Some((wide, em)) = found else {
                            self.warn.add(Warning::MissingLetters);
                            continue;
                        };
                        let k = 1.0 / em;
                        let fix = |d: Dot| (d.0 * k, d.1 * k);
                        let lines = pen
                            .out
                            .into_iter()
                            .map(|s| match s {
                                Step::Move(d) => Step::Move(fix(d)),
                                Step::Line(d) => Step::Line(fix(d)),
                                Step::Cubic(a, b, d) => Step::Cubic(fix(a), fix(b), fix(d)),
                                Step::Close => Step::Close,
                            })
                            .collect();
                        let wide = wide * k * full;
                        row.letters.push(Letter {
                            x: row.wide,
                            wide,
                            size: full,
                            run: runs.len(),
                            lines,
                        });
                        row.wide += wide + r.spacing.unwrap_or(0.0);
                    }
                    runs.push(r);
                }
                // İbranice sağdan dizilir.
                if row.letters.len() > 1 && self.rtl_line(p) {
                    for l in &mut row.letters {
                        l.x = row.wide - l.x - l.wide;
                    }
                }
                rows.push(row);
            }
        }
        // Sondaki boş satırlar yer kaplamaz.
        while rows.last().is_some_and(|r: &Row| r.letters.is_empty()) {
            rows.pop();
        }
        Some((rows, runs))
    }

    fn rtl_line(&self, p: Node) -> bool {
        p.descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .flat_map(str::chars)
            .any(is_rtl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_curve_of_the_standard_can_be_walked() {
        for line in include_str!("warps.txt").lines() {
            let name = line.split('|').next().unwrap();
            if name == "textNoShape" {
                continue;
            }
            for (w, h) in [(300.0, 100.0), (1.0, 1.0), (50.0, 900.0)] {
                let paths = warp(name, &[], w, h).unwrap();
                assert!(!paths.is_empty(), "{name}");
                let rails: Vec<Rail> = paths.iter().filter_map(Rail::new).collect();
                assert!(rails.len() == paths.len() || w < 2.0, "{name}");
                for r in &rails {
                    let ((x, y), way) = r.at(r.length() / 2.0);
                    assert!(x.is_finite() && y.is_finite(), "{name}");
                    assert!((way.0.hypot(way.1) - 1.0).abs() < 1e-6, "{name}");
                }
            }
        }
    }

    /// Uzun yazının küçük harflerinde her çizgi parçalara ayrılınca 2 KB'lık sunum 1,9 GB tutuyordu.
    #[test]
    fn long_text_is_bent_with_fewer_pieces() {
        // Kare içinde yuvarlak: düz ve eğri çizgiler, kapanışı yazılmamış kenar.
        let k = 0.5523;
        let lines = [
            Step::Move((0.0, 0.0)),
            Step::Line((1.0, 0.0)),
            Step::Line((1.0, 1.0)),
            Step::Line((0.0, 1.0)),
            Step::Close,
            Step::Move((0.8, 0.5)),
            Step::Cubic((0.8, 0.5 + 0.3 * k), (0.5 + 0.3 * k, 0.8), (0.5, 0.8)),
            Step::Cubic((0.5 - 0.3 * k, 0.8), (0.2, 0.5 + 0.3 * k), (0.2, 0.5)),
            Step::Line((0.8, 0.5)),
            Step::Close,
        ];
        let made = |size: f64, rough: bool| {
            // Yarıçapı 200 punto olan yayın üstünde.
            let to = |(x, y): Dot| {
                let (a, r) = (x * size / 200.0, 200.0 + y * size);
                (r * a.sin(), 200.0 - r * a.cos())
            };
            let mut out = vec![];
            bend(&lines, to, rough, &mut out);
            out
        };
        let ends = |steps: &[Step]| -> Vec<Dot> {
            let end = |s: &Step| match *s {
                Step::Move(d) | Step::Line(d) | Step::Cubic(_, _, d) => Some(d),
                Step::Close => None,
            };
            steps.iter().filter_map(end).collect()
        };
        assert_eq!(made(8.0, false).len(), 27);
        for (size, most) in [(8.0, 17), (4.0, 11), (0.01, 4)] {
            let (fine, few) = (made(size, false), made(size, true));
            assert!(few.len() <= most, "{size}: {few:?}");
            // Köşelerin hepsi yerinde kalır.
            for d in ends(&few) {
                assert!(ends(&fine).iter().any(|f| far(*f, d) <= SLACK), "{size}");
            }
            let corner = made(size, false)[4];
            let Step::Line(corner) = corner else { panic!() };
            assert!(ends(&few).iter().any(|f| far(*f, corner) <= 2.0 * SLACK));
        }
        // Büyük harf yine bükülür: 100 puntoluk kenar düz kalmaz.
        assert!(made(100.0, true).len() > 20);
    }

    #[test]
    fn a_lifted_curve_keeps_its_distance() {
        let up = Rail::new(&warp("textArchUp", &[], 100.0, 100.0).unwrap()[0]).unwrap();
        let out = up.lifted(10.0).unwrap();
        // Yarım daire: yarıçap 50 yerine 60.
        assert!((up.length() - 157.08).abs() < 0.1);
        assert!((out.length() - 188.5).abs() < 1.0, "{}", out.length());
        let (top, _) = out.at(out.length() / 2.0);
        assert!((top.0 - 50.0).abs() < 0.1 && (top.1 + 10.0).abs() < 0.1);
    }
}
