//! Sayfaların çizimi: zeminler, çizgiler, yazılar, şekiller, üst ve alt bilgi.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use super::cond::{Hit, Judge};
use super::draw::INSET;
use super::look::{Font, Line, Look, Looks, Side, Up};
use super::plan::{Page, Plan, HEADS};
use super::short::{shorten, slack};
use super::{letters, Cell, Row, Run, Sheet, Text, MAX_ITEMS};
use crate::odf::dark;
use crate::odf::style::Border;
use crate::typeset::{is_rtl, lit, map_font, pt, rgb};
use crate::warning::{Warning, Warnings};
use crate::{Fonts, OfficeError};

/// Kelime aralığının üst sınırı motora satırı LibreOffice gibi kırmasını söyler.
pub(super) const PRELUDE: &str = r##"#set page(margin: 0pt, header: none, footer: none)
#set text(hyphenate: false, fallback: true, kerning: false)
#set par(leading: 0pt, spacing: 0pt, linebreaks: "simple", justification-limits: (spacing: (min: 100%, max: 151%)))
#set block(spacing: 0pt)
#set underline(evade: false)
#let one(x, y, a, b) = place(top + left, dx: x - if a == right { 9000pt } else if a == center { 4500pt } else { 0pt }, dy: y, box(width: 9000pt, align(a, b)))
#let many(x, y, w, v, a, j, b) = place(top + left, dx: x, dy: y, box(width: w, height: 0pt, place(v + left, block(width: w, align(a, { set par(justify: j); b })))))
#let turn(x, y, v, a, d, b) = place(top + left, dx: x, dy: y, box(width: 0pt, height: 0pt, context {
  let m = measure(b)
  let (w, h, s, c) = (m.width + 0.1pt, m.height, calc.abs(calc.sin(d)), calc.abs(calc.cos(d)))
  let part = (left: 0.5, top: 0.5, right: -0.5, bottom: -0.5)
  let at(k, size) = part.at(repr(k), default: 0) * size
  place(top + left, dx: at(a, w * c + h * s), dy: at(v, w * s + h * c), rotate(d, origin: top + left, place(top + left, dx: -w / 2, dy: -h / 2, block(width: w, b))))
}))
#let cut(x, y, w, h, b) = place(top + left, dx: x, dy: y, box(width: w, height: h, clip: true, place(top + left, dx: -x, dy: -y, block(width: 9000pt, b))))
#let cutp(e, x, y, w, h, b) = place(top + left, dx: x, dy: y, box(width: w, height: h, clip: true, { metadata("pf-page " + e); place(top + left, dx: -x, dy: -y, block(width: 9000pt, b)) }))
#let area(x, y, w, h, c) = place(top + left, dx: x, dy: y, rect(width: w, height: h, fill: c, stroke: none))
#let rule(x, y, u, v, t, c, d: none, cap: "square") = place(top + left, line(start: (x, y), end: (u, v), stroke: (paint: c, thickness: t, cap: cap, dash: d)))
"##;

/// Yazının ölçüsü.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Ink {
    Points,
    /// 96 dpi ekran pikseli, tam sayıya yuvarlanmış.
    Pixels,
}

/// Yazı tipinin satır yüksekliği, punto. LibreOffice Calc satır arası boşluğu saymaz.
pub(super) fn tall(f: &Font, fonts: &Fonts) -> f64 {
    let (a, d) = edges(f, fonts, Ink::Points);
    a + d
}

/// Taban çizgisinin üstünde ve altında kalan yükseklik.
fn edges(f: &Font, fonts: &Fonts, ink: Ink) -> (f64, f64) {
    let (family, _) = map_font(&f.name, fonts);
    let (a, d, _) = fonts.hhea(&family, f.bold);
    match ink {
        Ink::Points => (a * f.size, d * f.size),
        Ink::Pixels => {
            let px = pixels(f.size);
            ((a * px).round(), (d * px).round())
        }
    }
}

fn pixels(size: f64) -> f64 {
    (size * 96.0 / 72.0).round().max(1.0)
}

/// Yazı parçaları → Typst kodu. `auto`: kendiliğinden renkli yazının rengi.
pub(super) fn runs(list: &[Run], fonts: &Fonts, ink: Ink, auto: Option<&str>) -> String {
    let mut out = String::new();
    for r in list {
        let f = &r.font;
        let (family, _) = map_font(&f.name, fonts);
        let (top, low) = edges(f, fonts, ink);
        let mut size = match ink {
            Ink::Points => f.size,
            Ink::Pixels => pixels(f.size),
        };
        let mut args = format!(
            "font: ({}, \"DejaVu Sans\"), top-edge: {}, bottom-edge: {}",
            lit(&family),
            pt(top),
            pt(-low)
        );
        if let Some((up, k)) = f.raise {
            let _ = write!(args, ", baseline: {}", pt(-up * size));
            size *= k;
        }
        let _ = write!(args, ", size: {}", pt(size));
        if f.bold {
            args.push_str(", weight: \"bold\"");
        }
        if f.italic {
            args.push_str(", style: \"italic\"");
        }
        if f.spacing != 0.0 {
            let _ = write!(args, ", tracking: {}", pt(f.spacing));
        }
        // Sağdan sola yazıda motor harf aralığı düzeltmesi kapalıyken sorunludur.
        if f.kerning || r.text.chars().any(is_rtl) {
            args.push_str(", kerning: true");
        }
        if let Some(c) = f.color.as_deref().or(auto).and_then(rgb) {
            let _ = write!(args, ", fill: {c}");
        }
        // `fo:text-transform` Calc'ta bir şey yapmaz (ölçülmüş).
        let mut body = String::new();
        for (i, l) in r.text.split('\n').enumerate() {
            if i > 0 {
                body.push_str("#linebreak()");
            }
            for (k, t) in l.split('\t').enumerate() {
                if k > 0 {
                    body.push_str("#h(2em)");
                }
                if !t.is_empty() {
                    let _ = write!(body, "#text({args}, {})", lit(t));
                }
            }
            if l.is_empty() {
                // Boş satır da yazı kadar yer tutar.
                let _ = write!(body, "#text({args}, \"\u{200b}\")");
            }
        }
        if let Some(u) = f.under {
            let stroke = match u {
                Line::Dotted => "(dash: \"dotted\")",
                Line::Dashed => "(dash: \"dashed\")",
                _ => "auto",
            };
            body = format!("#underline(stroke: {stroke})[{body}]");
            if u == Line::Double {
                body = format!("#underline(offset: {})[{body}]", pt(size * 0.2));
            }
        }
        if f.strike {
            body = format!("#strike[{body}]");
        }
        if let Some(l) = r.link.as_deref().filter(|l| !l.is_empty()) {
            body = format!("#link({})[{body}]", lit(l));
        }
        out += &body;
    }
    out
}

fn stroke(b: &Border) -> (String, f64, &'static str) {
    let color = rgb(&b.color).unwrap_or("black".into());
    let dash = match b.kind.as_str() {
        "dotted" => ", d: \"dotted\", cap: \"butt\"",
        k if k.contains("dash") => ", d: \"dashed\", cap: \"butt\"",
        _ => "",
    };
    // En ince çizgi de görünür.
    (color, b.width.clamp(0.1, 30.0), dash)
}

/// Tek bir çizgi; çift çizgide iki ince çizgi.
fn rule(o: &mut String, from: (f64, f64), to: (f64, f64), b: &Border) {
    let (color, w, dash) = stroke(b);
    let mut put = |shift: f64, w: f64| {
        let (dx, dy) = if from.0 == to.0 {
            (shift, 0.0)
        } else {
            (0.0, shift)
        };
        let _ = writeln!(
            o,
            "#rule({}, {}, {}, {}, {}, {color}{dash})",
            pt(from.0 + dx),
            pt(from.1 + dy),
            pt(to.0 + dx),
            pt(to.1 + dy),
            pt(w)
        );
    };
    if b.kind == "double" || b.kind.contains("thin") {
        let t = (w / 3.0).max(0.25);
        put(-(w - t) / 2.0, t);
        put((w - t) / 2.0, t);
    } else {
        put(0.0, w);
    }
}

/// Zemini ve kenarlığı olan kutu; `r`: sol, üst, sağ, alt.
pub(super) fn box_of(r: [f64; 4], back: Option<&str>, lines: &[Option<Border>; 4]) -> String {
    let mut o = String::new();
    let [x0, y0, x1, y1] = r;
    if let Some(c) = back.and_then(rgb) {
        let _ = writeln!(
            o,
            "#area({}, {}, {}, {}, {c})",
            pt(x0),
            pt(y0),
            pt(x1 - x0),
            pt(y1 - y0)
        );
    }
    let ends = [
        ((x0, y0), (x1, y0)),
        ((x1, y0), (x1, y1)),
        ((x0, y1), (x1, y1)),
        ((x0, y0), (x0, y1)),
    ];
    for (l, (a, b)) in lines.iter().zip(ends) {
        if let Some(l) = l {
            rule(&mut o, a, b, l);
        }
    }
    o
}

/// Sayfadaki bir sütun ya da satır; yerler punto, hücrelerin başladığı köşeden.
#[derive(Clone, Copy, Debug)]
struct Track {
    index: u32,
    from: f64,
    to: f64,
}

/// Sayfanın üstüne konacak çizim; yerler sayfanın köşesinden, punto.
pub(super) struct Over {
    /// `Plan::arts` içindeki sırası.
    pub art: usize,
    pub at: (f64, f64),
    pub zoom: f64,
    /// Görünen alanın sol üst ve sağ alt köşesi.
    pub clip: ((f64, f64), (f64, f64)),
}

pub(super) struct Writer<'w, 'a> {
    pub looks: &'w Looks<'w, 'a>,
    pub fonts: &'w Fonts,
    pub warn: Warnings,
    pub sheets: &'w [Sheet<'a>],
    pub title: &'w str,
    /// Belgenin sayfa sayısı.
    pub total: usize,
    pub items: usize,
    /// Basılan sayfadaki hücrelerin toplam genişliği.
    pub edge: f64,
}

/// Sayfanın hücre ızgarası.
struct Grid<'g, 'a> {
    sh: &'g Sheet<'a>,
    xs: Vec<Track>,
    ys: Vec<Track>,
    rows: Vec<Option<&'g Row<'a>>>,
    /// Yinelenenlerden sonra gelen asıl satır ve sütunların ilki.
    start: (usize, usize),
}

impl<'g, 'a> Grid<'g, 'a> {
    fn new(sh: &'g Sheet<'a>, p: &Page) -> Self {
        // Basımda her satır ve sütun 1/100 mm'ye aşağı yuvarlanır.
        let zoom = f64::from(p.zoom) / 100.0;
        let shown = |twips: f64| (twips * 127.0 / 72.0 * zoom).floor() * 72.0 / 2540.0 / zoom;
        let mut xs = vec![];
        let mut at = 0.0;
        let mut add = |list: &mut Vec<Track>, a: u32, b: u32| {
            for i in a..=b {
                let w = shown(sh.width(i));
                if w > 0.0 {
                    list.push(Track {
                        index: i,
                        from: at,
                        to: at + w,
                    });
                    at += w;
                }
            }
        };
        let a = p.area;
        if let Some((from, to)) = sh.head_cols.filter(|h| a.left > h.1) {
            add(&mut xs, from, to);
        }
        let left = xs.len();
        add(&mut xs, a.left, a.right);

        let (mut ys, mut rows) = (vec![], vec![]);
        let mut at = 0.0;
        let mut add = |ys: &mut Vec<Track>, from: u32, to: u32| {
            let mut i = from;
            while i <= to {
                let r = sh.row(i);
                let h = shown(r.map_or(super::ROW, Row::tall));
                if h <= 0.0 {
                    // Gizli satırlar topluca geçilir.
                    i = r.map_or(i, |r| r.last) + 1;
                    continue;
                }
                ys.push(Track {
                    index: i,
                    from: at,
                    to: at + h,
                });
                rows.push(r);
                at += h;
                i += 1;
            }
        };
        if let Some((from, to)) = sh.head_rows.filter(|h| a.top > h.1) {
            add(&mut ys, from, to);
        }
        let top = ys.len();
        add(&mut ys, a.top, a.bottom);
        Grid {
            sh,
            xs,
            ys,
            rows,
            start: (left, top),
        }
    }

    fn size(&self) -> (f64, f64) {
        (
            self.xs.last().map_or(0.0, |t| t.to),
            self.ys.last().map_or(0.0, |t| t.to),
        )
    }

    /// Hesap soldan sağa yapılır; sağdan sola tabloda sütunların yeri çizerken aynalanır.
    fn at(&self, x: f64) -> f64 {
        if self.sh.mirrored {
            self.size().0 - x
        } else {
            x
        }
    }

    /// Alanın (sol, üst, sağ, alt) sayfadaki yeri.
    fn seen(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        let (a, b) = (self.at(x0), self.at(x1));
        [a.min(b), y0, a.max(b), y1]
    }

    fn cell(&self, i: usize, j: usize) -> Option<&'g Cell<'a>> {
        let r = self.rows[j]?;
        let col = self.xs[i].index;
        let at = r.cells.partition_point(|c| c.last < col);
        r.cells.get(at).filter(|c| c.first <= col)
    }

    /// Birleşik hücrenin sayfada kapladığı sütun ve satırlar (son dahil).
    fn reach(&self, i: usize, j: usize, span: (u32, u32)) -> (usize, usize) {
        let end = |t: &[Track], k: usize, n: u32, stop: usize| {
            let last = t[k].index.saturating_add(n - 1);
            let mut e = k;
            while e + 1 < t.len() && e + 1 != stop && t[e + 1].index <= last {
                e += 1;
            }
            e
        };
        (
            end(&self.xs, i, span.0, self.start.0),
            end(&self.ys, j, span.1, self.start.1),
        )
    }

    /// Birleşik hücrenin bütün alanı: bu sayfaya sığmayan sütun ve satırları da sayılır.
    fn whole(&self, [i, j, e, f]: [usize; 4], span: (u32, u32)) -> [f64; 4] {
        let mut r = [
            self.xs[i].from,
            self.ys[j].from,
            self.xs[e].to,
            self.ys[f].to,
        ];
        let last = self.xs[i].index.saturating_add(span.0 - 1);
        for k in self.xs[e].index + 1..=last {
            r[2] += self.sh.width(k) / 20.0;
        }
        let last = self.ys[j].index.saturating_add(span.1 - 1);
        for k in (self.ys[f].index + 1..=last).take(5000) {
            r[3] += self.sh.row(k).map_or(super::ROW, Row::tall) / 20.0;
        }
        r
    }

    /// Taşan yazı bu hücreden geçebilir mi?
    fn free(&self, i: usize, j: usize) -> bool {
        self.cell(i, j)
            .is_none_or(|c| !c.filled() && !c.covered && c.span == (1, 1))
    }
}

type Edges = HashMap<(usize, usize), Border>;

fn stronger(map: &mut Edges, at: (usize, usize), b: &Border) {
    match map.get(&at) {
        Some(o) if o.width >= b.width => {}
        _ => {
            map.insert(at, b.clone());
        }
    }
}

impl<'a> Writer<'_, 'a> {
    /// Bir sayfayı yazar; çizilen parça sayısını ve üstüne konacak çizimleri verir.
    pub fn page(
        &mut self,
        out: &mut String,
        p: &Plan,
        k: usize,
        judge: &Judge,
    ) -> Result<(usize, Vec<Over>), OfficeError> {
        let sheets = self.sheets;
        let sh = &sheets[p.sheet];
        let page = &p.pages[k];
        let st = &p.style;
        let z = f64::from(page.zoom) / 100.0;
        let [mt, mr, mb, ml] = st.margins;
        let wide = ((st.size.0 - ml - mr) / z).max(1.0);
        let high = ((st.size.1 - mt - mb) / z).max(1.0);
        let grid = Grid::new(sh, page);
        let (gw, gh) = grid.size();
        self.edge = gw;
        let heads = if st.heads {
            (HEADS.0 as f64 / 20.0, HEADS.1 as f64 / 20.0)
        } else {
            (0.0, 0.0)
        };
        let top = st.bands[0].tall;
        let room = high - top - st.bands[1].tall;
        let mut x0 = heads.0;
        let mut y0 = top + heads.1;
        let free = (wide - gw - heads.0).max(0.0);
        if st.center.0 {
            x0 += free / 2.0;
        } else if sh.mirrored {
            x0 += free;
        }
        if sh.mirrored {
            // Satır numaraları sağdadır.
            x0 -= heads.0;
        }
        if st.center.1 {
            y0 += ((room - gh - heads.1) / 2.0).max(0.0);
        }

        let mut body = String::new();
        let mut n = self.cells(&mut body, &grid, judge, st.zeros);
        // Çizimler sayfa dizildikten sonra, hazır görüntü olarak üstüne konur.
        let (left, up) = (
            grid.xs.get(grid.start.0).map_or(0.0, |t| t.from),
            grid.ys.get(grid.start.1).map_or(0.0, |t| t.from),
        );
        let (sx, sy) = super::draw::corner(sh, &page.area);
        let mut over = vec![];
        for (i, a) in p.arts.iter().enumerate() {
            let area = &page.area;
            let hit = a.start.0 <= area.bottom
                && a.end.0 >= area.top
                && a.start.1 <= area.right
                && a.end.1 >= area.left;
            if hit {
                let at = |x: f64, y: f64| (ml + z * (x0 + x), mt + z * (y0 + y));
                let x = a.x - sx + left;
                let own = grid.seen([x, 0.0, x + a.wide, 0.0]);
                let area = grid.seen([left, up, gw, gh]);
                over.push(Over {
                    art: i,
                    at: at(own[0] - INSET, a.y - sy + up - INSET),
                    zoom: z,
                    clip: (at(area[0], area[1]), at(area[2], area[3])),
                });
                n += 20;
            }
        }
        if st.grid {
            n += lines(&mut body, &grid);
        }
        if st.heads {
            n += headings(&mut body, &grid, heads);
        }

        let place = p.from + k;
        let number = place + st.first.max(1) as usize;
        let total = self.total;
        let title = self.title;
        let fill = |c: char| match c {
            '\u{1}' => number.to_string(),
            '\u{2}' => total.to_string(),
            '\u{3}' => sh.name.clone(),
            _ => title.to_owned(),
        };
        let mut bands = String::new();
        for (i, b) in st.bands.iter().enumerate() {
            let at = if i == 0 { 0.0 } else { high - b.tall };
            let which = (place == 0, number.is_multiple_of(2));
            let (code, m) = b.draw((0.0, at), wide, i == 0, which, &fill, self.fonts);
            bands += &code;
            n += m;
        }

        let back = st
            .back
            .as_deref()
            .and_then(rgb)
            .map_or(String::new(), |c| format!(", fill: {c}"));
        let _ = writeln!(
            out,
            "#page(width: {}, height: {}{back})[#place(top + left, dx: {}, dy: {}, scale(x: {:.0}%, y: {:.0}%, origin: top + left, block(width: {}, height: {})[\n{bands}#place(top + left, dx: {}, dy: {}, block(width: {}, height: {})[\n{body}])]))]",
            pt(st.size.0),
            pt(st.size.1),
            pt(ml),
            pt(mt),
            z * 100.0,
            z * 100.0,
            pt(wide),
            pt(high),
            pt(x0),
            pt(y0),
            pt(gw.max(1.0)),
            pt(gh.max(1.0)),
        );
        self.items += n;
        if self.items > MAX_ITEMS {
            return Err(OfficeError::TooLarge);
        }
        Ok((n + 5, over))
    }

    fn cells(&mut self, out: &mut String, g: &Grid<'_, 'a>, judge: &Judge, zeros: bool) -> usize {
        let mut fills: Vec<([usize; 4], String)> = vec![];
        let (mut across, mut down) = (Edges::new(), Edges::new());
        let mut extra = String::new();
        let mut texts = String::new();
        let mut n = 0;
        for j in 0..g.ys.len() {
            let mut i = 0;
            // Sağdaki sayfada başlayıp bu sayfaya taşan yazı. Soldan sağa taşan yazının kalanı ise
            // LibreOffice'te sonraki sayfada görünmez.
            if let Some(code) = self.spilled_back(g, j) {
                texts += &code;
                n += 1;
            }
            while i < g.xs.len() {
                let c = g.cell(i, j);
                let (row, col) = (g.ys[j].index, g.xs[i].index);
                let bare;
                let mut look = match c {
                    Some(c) if c.covered => {
                        i += 1;
                        continue;
                    }
                    Some(c) => &c.look,
                    None if judge.is_empty() => {
                        i += 1;
                        continue;
                    }
                    None => {
                        bare = self.looks.cell("Default");
                        &bare
                    }
                };
                let hit = if judge.is_empty() {
                    None
                } else {
                    judge.hit(row, col, look, c.and_then(|c| c.value))
                };
                let mixed;
                if let Some(s) = hit.as_ref().and_then(|h| h.style.as_ref()) {
                    mixed = self.looks.with(look, s);
                    look = &mixed;
                }
                // Birleşik hücrenin başı satırın bu sütunundadır; yinelenen hücre her sütunda ayrı.
                let span = c.map_or((1, 1), |c| c.span);
                let (e, f) = g.reach(i, j, span);
                n += self.cell(
                    g,
                    (i, j, e, f),
                    c,
                    look,
                    hit.as_ref(),
                    zeros,
                    &mut fills,
                    (&mut across, &mut down),
                    (&mut extra, &mut texts),
                );
                i = e + 1;
            }
        }
        n += self.merged(g, &mut fills, (&mut across, &mut down), &mut texts);
        n += paint(out, g, fills);
        n += edges_code(out, g, &across, &down);
        out.push_str(&extra);
        out.push_str(&texts);
        n
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(
        &mut self,
        g: &Grid<'_, 'a>,
        (i, j, e, f): (usize, usize, usize, usize),
        c: Option<&Cell<'a>>,
        look: &Rc<Look<'a>>,
        hit: Option<&Hit>,
        zeros: bool,
        fills: &mut Vec<([usize; 4], String)>,
        (across, down): (&mut Edges, &mut Edges),
        (extra, texts): (&mut String, &mut String),
    ) -> usize {
        let mut n = 0;
        let back = hit.and_then(|h| h.fill.as_ref()).or(look.fill.as_ref());
        if let Some(b) = back {
            fills.push(([i, j, e, f], b.clone()));
        }
        frame(look, (i, j, e, f), across, down);
        let own = [g.xs[i].from, g.ys[j].from, g.xs[e].to, g.ys[f].to];
        let r = g.seen(own);
        for (k, l) in look.cross.iter().enumerate() {
            if let Some(l) = l {
                let (a, b) = if k == 0 {
                    ((r[0], r[1]), (r[2], r[3]))
                } else {
                    ((r[0], r[3]), (r[2], r[1]))
                };
                let (color, w, _) = stroke(l);
                let _ = writeln!(
                    extra,
                    "#rule({}, {}, {}, {}, {}, {color}, cap: \"butt\")",
                    pt(a.0),
                    pt(a.1),
                    pt(b.0),
                    pt(b.1),
                    pt(w)
                );
                n += 1;
            }
        }
        let bar = hit.and_then(|h| h.bar.as_ref());
        let long = bar.filter(|b| b.to - b.from > 0.001);
        if let Some((b, c)) = long.and_then(|b| Some((b, rgb(&b.color)?))) {
            let at = |t: f64| r[0] + (r[2] - r[0]) * t;
            // Renk sıfır çizgisinden uca doğru açılır.
            let ink = match (b.fades, b.back) {
                (false, _) => c,
                (true, true) => format!("gradient.linear(white, {c}, space: std.rgb)"),
                (true, false) => format!("gradient.linear({c}, white, space: std.rgb)"),
            };
            let _ = writeln!(
                extra,
                "#area({}, {}, {}, {}, {ink})",
                pt(at(b.from)),
                pt(r[1]),
                pt(at(b.to) - at(b.from)),
                pt(r[3] - r[1])
            );
            if let Some(z) = b.zero {
                let thin = Border {
                    width: 0.1,
                    kind: "solid".into(),
                    color: "000000".into(),
                };
                rule(extra, (at(z), r[1]), (at(z), r[3]), &thin);
            }
            n += 2;
        }
        let Some((c, t)) = c.and_then(|c| Some((c, c.text.as_deref()?))) else {
            return n;
        };
        if !look.printed || !zeros && c.value == Some(0.0) || bar.is_some_and(|b| !b.value) {
            return n;
        }
        let reach = |to: &mut dyn Iterator<Item = usize>| to.take_while(|i| g.free(*i, j)).last();
        // Taşabileceği yer: komşu boş hücreler, sayfanın kenarına kadar.
        let left = reach(&mut (0..i).rev()).map_or(own[0], |i| g.xs[i].from);
        let right = reach(&mut (e + 1..g.xs.len())).map_or(own[2], |i| g.xs[i].to);
        let fixed = g.rows[j].is_some_and(|r| r.height.is_some());
        let back = back.map(String::as_str);
        let all = g.whole([i, j, e, f], c.span);
        let [a, _, b, _] = g.seen([left, 0.0, right.max(all[2]), 0.0]);
        let (all, room) = (g.seen(all), (a, b));
        let code = self.text(t, c.value, look, all, room, back, fixed);
        if all == r {
            *texts += &code;
        } else {
            *texts += &self.cut(&code, r);
        }
        n + 1
    }

    /// Hücrenin yazısı. `r`: hücrenin yeri; `room`: yazının taşabileceği sol ve sağ sınır.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        t: &Text,
        value: Option<f64>,
        look: &Look,
        r: [f64; 4],
        room: (f64, f64),
        back: Option<&str>,
        fixed: bool,
    ) -> String {
        let auto = back
            .or(look.fill.as_deref())
            .is_some_and(dark)
            .then_some("FFFFFF");
        let part = look.format.of(value);
        let tint = part.color.as_deref();
        let mut paras: Vec<Vec<Run>> = t.paras.clone();
        // Koşullu biçim ve sayı biçiminin rengi, hücrenin kendi yazısındadır.
        for run in paras.iter_mut().flatten() {
            if !map_font(&run.font.name, self.fonts).1 {
                self.warn.add(Warning::FontSubstituted);
            }
        }
        if let (Some(c), [p]) = (tint, paras.as_mut_slice()) {
            for run in p {
                let mut f = (*run.font).clone();
                f.color = Some(c.to_owned());
                run.font = Rc::new(f);
            }
        }
        let [x0, y0, x1, y1] = r;
        let [pt_, pr, pb, pl] = look.pad;
        // Kendiliğinden hizalama: sayı sağda; yazı, ilk harfinin yönüne göre solda ya da sağda.
        let side = look.side.unwrap_or_else(|| {
            let right = match value {
                Some(_) => !look.format.text,
                None => paras
                    .iter()
                    .flatten()
                    .flat_map(|r| r.text.chars())
                    .find(|c| c.is_alphabetic())
                    .is_some_and(is_rtl),
            };
            if right {
                Side::End
            } else {
                Side::Start
            }
        });
        let breaks = look.breaks(value);
        let align = match side {
            Side::Start | Side::Justify => "left",
            Side::Center => "center",
            Side::End => "right",
        };
        let indent = match side {
            Side::Center => (0.0, 0.0),
            Side::End => (0.0, look.indent),
            _ => (look.indent, 0.0),
        };
        let (ax, aw) = (x0 + pl + indent.0, x1 - x0 - pl - pr - indent.0 - indent.1);
        let (v, ay) = match look.up {
            Up::Top => ("top", y0 + pt_),
            Up::Middle => ("horizon", (y0 + pt_ + y1 - pb) / 2.0),
            Up::Bottom => ("bottom", y1 - pb),
        };
        let code = |paras: &[Vec<Run>], fonts: &Fonts| {
            let mut o = String::new();
            for (i, p) in paras.iter().enumerate() {
                if i > 0 {
                    o.push_str("#parbreak()");
                }
                if p.is_empty() {
                    o += &runs(
                        &[Run {
                            text: "\u{200b}".into(),
                            font: look.fonts[0].clone(),
                            link: None,
                        }],
                        fonts,
                        Ink::Points,
                        None,
                    );
                }
                o += &runs(p, fonts, Ink::Points, auto);
            }
            o
        };

        if look.stacked {
            let mut one = String::new();
            for (k, run) in paras.iter().flatten().enumerate() {
                for (m, ch) in run.text.chars().enumerate() {
                    if k + m > 0 {
                        one.push_str("#linebreak()");
                    }
                    let c = Run {
                        text: ch.to_string(),
                        ..run.clone()
                    };
                    one += &runs(&[c], self.fonts, Ink::Points, auto);
                }
            }
            let (h, x) = anchor(align, ax, aw);
            return format!(
                "#turn({}, {}, {v}, {h}, 0deg)[#set align(center)\n{one}]\n",
                pt(x),
                pt(ay)
            );
        }
        if look.turn != 0.0 {
            let straight = look.turn % 90.0 == 0.0;
            let body = code(&paras, self.fonts);
            // Dik yazı hücrenin yüksekliğinde kaydırılır.
            let body = if breaks && straight && look.turn != 180.0 {
                format!("#box(width: {})[{body}]", pt((y1 - y0 - pt_ - pb).max(1.0)))
            } else {
                body
            };
            let h = if straight || look.side.is_some() {
                align
            } else {
                "center"
            };
            let (h, x) = anchor(h, ax, aw);
            return format!(
                "#turn({}, {}, {v}, {h}, {:.2}deg)[{body}]\n",
                pt(x),
                pt(ay),
                -look.turn
            );
        }
        if breaks {
            let body = format!(
                "#many({}, {}, {}, {v}, {align}, {}, [{}])",
                pt(ax),
                pt(ay),
                pt(aw.max(1.0)),
                side == Side::Justify,
                code(&paras, self.fonts)
            );
            return self.cut(&body, r);
        }

        let line = |paras: &[Vec<Run>], fonts: &Fonts| {
            paras
                .iter()
                .map(|p| p.iter().map(|r| wide(r, fonts)).sum::<f64>())
                .fold(0.0, f64::max)
        };
        let mut w = line(&paras, self.fonts);
        // Muhasebe biçimi: işaret solda, sayı sağda kalacak kadar boşluk konur.
        if let (Some((before, c)), Some(_), [p]) = (&part.fill, value, paras.as_mut_slice()) {
            fill_in(p, before, *c, aw - w, self.fonts);
            w = line(&paras, self.fonts);
        }
        if look.repeat && w > 0.5 {
            // Hücreyi dolduracak kadar yinelenir.
            let n = ((aw / w) as usize).clamp(1, 1000);
            if let [p] = paras.as_mut_slice() {
                *p = std::iter::repeat_n(p.clone(), n).flatten().collect();
            }
            w *= n as f64;
        }
        if look.shrink && w > aw && w > 0.0 {
            let k = (aw / w).max(0.05);
            for run in paras.iter_mut().flatten() {
                let mut f = (*run.font).clone();
                f.size *= k;
                run.font = Rc::new(f);
            }
            w = aw;
        }
        if let Some(v) = value {
            let shown: String = paras.iter().flatten().map(|r| r.text.as_str()).collect();
            let general = look.format.general;
            let first = paras.iter().flatten().next().cloned();
            if let Some(run) = first.filter(|_| w > aw + slack(&shown, general)) {
                // Sığmayan sayı kesilmez: biçimi yoksa kısaltılır, varsa yerine ### yazılır.
                let with = |t: &str| Run {
                    text: t.to_owned(),
                    ..run.clone()
                };
                let short = general
                    .then(|| shorten(v, &shown, aw, |t| wide(&with(t), self.fonts)))
                    .flatten();
                paras = vec![vec![with(short.as_deref().unwrap_or("###"))]];
                w = line(&paras, self.fonts);
            }
        }
        let tallest = paras
            .iter()
            .flatten()
            .map(|r| tall(&r.font, self.fonts))
            .fold(0.0, f64::max);
        let count = paras.iter().map(|p| {
            1 + p
                .iter()
                .map(|r| r.text.matches('\n').count())
                .sum::<usize>()
        });
        let count = count.sum::<usize>();
        let h = tallest * count as f64;
        let y = match look.up {
            Up::Top => ay,
            Up::Middle => ay - h / 2.0,
            Up::Bottom => ay - h,
        };
        let x = match side {
            Side::Center => ax + aw / 2.0,
            Side::End => ax + aw,
            _ => ax,
        };
        let body = format!(
            "#one({}, {}, {align})[{}]\n",
            pt(x),
            pt(y),
            code(&paras, self.fonts)
        );
        let (from, to) = match side {
            Side::Center => (x - w / 2.0, x + w / 2.0),
            Side::End => (x - w, x),
            _ => (x, x + w),
        };
        let (mut a, mut b) = (x0, x1);
        if from < x0 {
            a = room.0;
        }
        if to > x1 {
            b = room.1;
        }
        let over = from < a - 0.3 || to > b + 0.3 || fixed && h > y1 - y0 + 0.5;
        if over {
            self.cut(&body, [a, y0, b, y1])
        } else {
            body
        }
    }

    /// Hücresinin ya da sayfanın kenarında kesilen yazı ([`super::trim`]).
    fn cut(&self, body: &str, r: [f64; 4]) -> String {
        let edge = match (r[0] < 0.1, r[2] > self.edge - 0.1) {
            (false, false) => "cut(",
            (true, false) => "cutp(\"l\", ",
            (false, true) => "cutp(\"r\", ",
            (true, true) => "cutp(\"lr\", ",
        };
        format!(
            "#{edge}{}, {}, {}, {})[{body}]\n",
            pt(r[0]),
            pt(r[1]),
            pt((r[2] - r[0]).max(0.0)),
            pt((r[3] - r[1]).max(0.0))
        )
    }

    /// Sağdaki sayfada duran, sağa dayalı uzun yazının bu sayfaya taşan başı.
    fn spilled_back(&mut self, g: &Grid<'_, 'a>, j: usize) -> Option<String> {
        let last = g.xs.last().filter(|_| !g.sh.mirrored)?;
        let r = g.rows[j]?;
        let at = r.cells.partition_point(|c| c.last <= last.index);
        let c = r.cells[at..].iter().find(|c| c.filled() || c.covered)?;
        let t = c.text.as_deref().filter(|_| c.value.is_none())?;
        let share = match c.look.side? {
            Side::End => 1.0,
            Side::Center => 0.5,
            _ => return None,
        };
        let w = c.wide(self.fonts)?;
        if c.covered || c.first <= last.index {
            return None;
        }
        let wide = |from: u32, n: u32| -> f64 {
            (from..from.saturating_add(n))
                .map(|k| g.sh.width(k) / 20.0)
                .sum()
        };
        let gap = wide(last.index + 1, c.first - last.index - 1);
        let own = wide(c.first, c.span.0);
        // Gizli sütundaki yazı taşmaz.
        if own <= 0.0 {
            return None;
        }
        let pads = c.look.pad[1] + c.look.pad[3] + c.look.indent;
        if (w + pads - own) * share <= gap {
            return None;
        }
        let left = (g.start.0..g.xs.len())
            .rev()
            .take_while(|k| g.free(*k, j))
            .last()
            .map(|k| g.xs[k].from)?;
        let x = last.to + gap;
        let (top, low) = (g.ys[j].from, g.ys[j].to);
        let code = self.text(
            t,
            None,
            &c.look,
            [x, top, x + own, low],
            (left, x + own),
            None,
            false,
        );
        Some(self.cut(&code, [left, top, last.to, low]))
    }

    /// Başka sayfada başlayıp buraya uzanan birleşik hücreler.
    fn merged(
        &mut self,
        g: &Grid<'_, 'a>,
        fills: &mut Vec<([usize; 4], String)>,
        (across, down): (&mut Edges, &mut Edges),
        texts: &mut String,
    ) -> usize {
        let (Some(x), Some(y)) = (g.xs.get(g.start.0), g.ys.get(g.start.1)) else {
            return 0;
        };
        let (right, bottom) = (
            g.xs.last().map_or(0, |t| t.index),
            g.ys.last().map_or(0, |t| t.index),
        );
        let mut n = 0;
        for &(i, k) in &g.sh.merged {
            let r = &g.sh.rows[i];
            if r.first > bottom {
                break;
            }
            let c = &r.cells[k];
            let (c1, r1) = (c.first + c.span.0 - 1, r.first + c.span.1 - 1);
            // İlk satırı ya da sütunu gizli olan alanın yazısı da görünen kısmına yazılır.
            let shown = |t: &[Track], v: u32| t.binary_search_by_key(&v, |t| t.index).is_ok();
            let starts = shown(&g.xs[g.start.0..], c.first) && shown(&g.ys[g.start.1..], r.first);
            if starts || c.first > right || c1 < x.index || r1 < y.index {
                continue;
            }
            let find = |t: &[Track], from: usize, v: u32| {
                from + t[from..].partition_point(|t| t.index < v)
            };
            let i = find(&g.xs, g.start.0, c.first);
            let j = find(&g.ys, g.start.1, r.first);
            let e = find(&g.xs, g.start.0, c1.saturating_add(1));
            let f = find(&g.ys, g.start.1, r1.saturating_add(1));
            if i >= e || j >= f {
                continue;
            }
            let at = [i, j, e - 1, f - 1];
            if let Some(b) = &c.look.fill {
                fills.push((at, b.clone()));
            }
            frame(&c.look, (i, j, e - 1, f - 1), across, down);
            if let Some(t) = &c.text {
                let before: f64 = (c.first..g.xs[i].index).map(|k| g.sh.width(k)).sum();
                let above = g.sh.tall(r.first, g.ys[j].index);
                let wide: f64 = (c.first..=c1).map(|k| g.sh.width(k)).sum();
                let high = g.sh.tall(r.first, r1.min(r.first + 5000) + 1);
                let (x0, y0) = (g.xs[i].from - before / 20.0, g.ys[j].from - above / 20.0);
                let cell = [x0, y0, x0 + wide / 20.0, y0 + high / 20.0];
                let cell = g.seen(cell);
                let code = self.text(t, c.value, &c.look, cell, (cell[0], cell[2]), None, true);
                let seen = [g.xs[i].from, g.ys[j].from, g.xs[e - 1].to, g.ys[f - 1].to];
                *texts += &self.cut(&code, g.seen(seen));
            }
            n += 2;
        }
        n
    }
}

/// Yalnız `r` (sol, üst, sağ, alt) içinde görünen kod.
/// `before`den sonrasını sağa itmek için araya `c`den sığdığı kadar koyar.
fn fill_in(p: &mut Vec<Run>, before: &str, c: char, room: f64, fonts: &Fonts) {
    let (Some(first), true) = (p.first().cloned(), room > 0.0) else {
        return;
    };
    let one = |t: String| Run {
        text: t,
        ..first.clone()
    };
    // Tek harfin ölçüsü yuvarlak kalmasın diye bir dizi harf ölçülür.
    let unit = wide(&one(String::from(c).repeat(50)), fonts) / 50.0;
    let n = (room / unit.max(0.2)).min(2000.0) as usize;
    let all: String = p.iter().map(|r| r.text.as_str()).collect();
    let at = if all.starts_with(before) {
        before.len()
    } else {
        0
    };
    let mut text = all;
    text.insert_str(at, &String::from(c).repeat(n));
    *p = vec![one(text)];
}

fn anchor(align: &str, x: f64, w: f64) -> (&'static str, f64) {
    match align {
        "center" => ("center", x + w / 2.0),
        "right" => ("right", x + w),
        _ => ("left", x),
    }
}

fn wide(r: &Run, fonts: &Fonts) -> f64 {
    let (family, _) = map_font(&r.font.name, fonts);
    let k = r.font.raise.map_or(1.0, |r| r.1);
    r.text
        .split('\n')
        .map(|l| {
            fonts.width(&family, r.font.bold, l) * r.font.size * k
                + r.font.spacing * l.chars().count() as f64
        })
        .fold(0.0, f64::max)
}

/// Hücrenin çizgileri ortak kenarlara yazılır; kalın olan kalır.
fn frame(
    l: &Look,
    (i, j, e, f): (usize, usize, usize, usize),
    across: &mut Edges,
    down: &mut Edges,
) {
    let [top, right, bottom, left] = &l.lines;
    for k in i..=e {
        if let Some(b) = top {
            stronger(across, (j, k), b);
        }
        if let Some(b) = bottom {
            stronger(across, (f + 1, k), b);
        }
    }
    for k in j..=f {
        if let Some(b) = left {
            stronger(down, (i, k), b);
        }
        if let Some(b) = right {
            stronger(down, (e + 1, k), b);
        }
    }
}

/// Zeminler: yan yana ve alt alta aynı renkte olanlar tek dikdörtgendir.
fn paint(out: &mut String, g: &Grid, fills: Vec<([usize; 4], String)>) -> usize {
    let mut rows: Vec<([usize; 4], String)> = vec![];
    for (r, c) in fills {
        match rows.last_mut() {
            Some((p, d)) if *d == c && p[2] + 1 == r[0] && p[1] == r[1] && p[3] == r[3] => {
                p[2] = r[2];
            }
            _ => rows.push((r, c)),
        }
    }
    let mut done: Vec<([usize; 4], String)> = vec![];
    let mut open: HashMap<(usize, usize, usize), usize> = HashMap::new();
    for (r, c) in rows {
        // Üstündeki aynı genişlikteki alanı uzatır.
        if let Some(&k) = open.get(&(r[0], r[2], r[1])) {
            if done[k].1 == c {
                done[k].0[3] = r[3];
                open.insert((r[0], r[2], r[3] + 1), k);
                continue;
            }
        }
        open.insert((r[0], r[2], r[3] + 1), done.len());
        done.push((r, c));
    }
    for (r, c) in &done {
        let Some(c) = rgb(c) else { continue };
        let own = [
            g.xs[r[0]].from,
            g.ys[r[1]].from,
            g.xs[r[2]].to,
            g.ys[r[3]].to,
        ];
        let [x0, y0, x1, y1] = g.seen(own);
        let _ = writeln!(
            out,
            "#area({}, {}, {}, {}, {c})",
            pt(x0),
            pt(y0),
            pt(x1 - x0),
            pt(y1 - y0)
        );
    }
    done.len()
}

/// Çizgiler: uç uca gelen aynı çizgiler tek parçadır.
fn edges_code(out: &mut String, g: &Grid, across: &Edges, down: &Edges) -> usize {
    let mut n = 0;
    let place = |t: &[Track], i: usize| {
        t.get(i)
            .map_or_else(|| t.last().map_or(0.0, |t| t.to), |t| t.from)
    };
    let mut draw = |map: &Edges, flat: bool| {
        let mut keys: Vec<_> = map.keys().copied().collect();
        keys.sort_unstable();
        let mut at = 0;
        while at < keys.len() {
            let (line, from) = keys[at];
            let b = &map[&keys[at]];
            let mut to = from;
            while keys.get(at + 1) == Some(&(line, to + 1)) && map[&(line, to + 1)] == *b {
                to += 1;
                at += 1;
            }
            at += 1;
            let (a, z) = if flat {
                let y = place(&g.ys, line);
                let [a, _, b, _] = g.seen([g.xs[from].from, y, g.xs[to].to, y]);
                ((a, y), (b, y))
            } else {
                let x = g.at(place(&g.xs, line));
                ((x, g.ys[from].from), (x, g.ys[to].to))
            };
            rule(out, a, z, b);
            n += 1;
        }
    };
    draw(across, true);
    draw(down, false);
    n
}

/// Kılavuz çizgileri.
fn lines(out: &mut String, g: &Grid) -> usize {
    let (w, h) = g.size();
    let thin = Border {
        width: 0.1,
        kind: "solid".into(),
        color: "000000".into(),
    };
    for t in &g.xs {
        let x = g.at(t.to);
        rule(out, (x, 0.0), (x, h), &thin);
    }
    for t in &g.ys {
        rule(out, (0.0, t.to), (w, t.to), &thin);
    }
    g.xs.len() + g.ys.len()
}

/// Sütun harfleri ve satır numaraları.
fn headings(out: &mut String, g: &Grid, (hw, hh): (f64, f64)) -> usize {
    let thin = || {
        Some(Border {
            width: 0.1,
            kind: "solid".into(),
            color: "000000".into(),
        })
    };
    let mut one = |r: [f64; 4], t: String| {
        *out += &box_of(r, None, &[thin(), thin(), thin(), thin()]);
        let _ = writeln!(
            out,
            "#one({}, {}, center)[#text(font: \"Liberation Sans\", size: 10pt, top-edge: 9.05pt, bottom-edge: -2.12pt, {})]",
            pt((r[0] + r[2]) / 2.0),
            pt((r[1] + r[3]) / 2.0 - 5.6),
            lit(&t)
        );
    };
    for t in &g.xs {
        one(g.seen([t.from, -hh, t.to, 0.0]), letters(t.index));
    }
    for t in &g.ys {
        one(g.seen([-hw, t.from, 0.0, t.to]), (t.index + 1).to_string());
    }
    (g.xs.len() + g.ys.len()) * 5
}
