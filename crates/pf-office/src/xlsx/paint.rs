//! Bir kâğıdın çizilmesi. Dolgu, kenarlık ve yazının yeri burada kesinleşir; dizgi motoru yalnız
//! yerleştirir. Bütün konumlar kâğıdın sol üst köşesinden puntodur.

use std::collections::HashMap;
use std::fmt::Write;
use std::ops::Range;

use super::cond::{Hit, Judge, Strip};
use super::csv::boolean;
use super::numfmt;
use super::pdf::Writer;
use super::plan::{edge, Page, Plan, Track, HEADING};
use super::styles::{mixed, Borders, FontStyle, Line as Stroke};
use super::text::{baselines, drawn_size, fit_number, wrap, Line, Run};
use super::{Area, Cell, Sheet, Value};
use crate::typeset::{is_rtl, lit, pt, rgb};
use crate::warning::Warning;

// `T` köşeden döndürür: dar kesme kutusunda motor `center`ı yazının değil kutunun ortası sayar.
const PRELUDE: &str = r##"#set text(lang: "tr", hyphenate: false, top-edge: "ascender", bottom-edge: "descender", fallback: true, ligatures: false, cjk-latin-spacing: none)
#set par(leading: 0.1em, spacing: 0pt)
#set table(inset: 0pt, stroke: none)
#let L(x, y, b) = place(top + left, dx: x * 1pt, dy: y * 1pt, box(width: 9000pt, b))
#let R(x, y, b) = place(top + left, dx: (x - 9000) * 1pt, dy: y * 1pt, box(width: 9000pt, align(right, b)))
#let M(x, y, b) = place(top + left, dx: (x - 4500) * 1pt, dy: y * 1pt, box(width: 9000pt, align(center, b)))
#let K(x, y, w, h, b) = place(top + left, dx: x * 1pt, dy: y * 1pt, block(width: w * 1pt, height: h * 1pt, clip: true, b))
#let T(x, y, w, h, a, b) = place(top + left, dx: (x + w / 2) * 1pt, dy: (y + h / 2) * 1pt, rotate(a * 1deg, origin: top + left, place(top + left, dx: w * -0.5pt, dy: h * -0.5pt, block(width: w * 1pt, height: h * 1pt, b))))
#let F(x, y, w, h, c) = place(top + left, dx: x * 1pt, dy: y * 1pt, rect(width: w * 1pt, height: h * 1pt, fill: c, stroke: none))
#let S(a, b, c, d, s) = place(top + left, line(start: (a * 1pt, b * 1pt), end: (c * 1pt, d * 1pt), stroke: s))
"##;

/// Bir arada dizilecek sayfaların kaynağı; yinelenen yazı biçimleri bir kez tanımlanır.
#[derive(Default)]
pub(super) struct Sheaf {
    pub body: String,
    fonts: Vec<String>,
    index: HashMap<String, usize>,
}

impl Sheaf {
    fn font(&mut self, code: String) -> usize {
        if let Some(i) = self.index.get(&code) {
            return *i;
        }
        self.index.insert(code.clone(), self.fonts.len());
        self.fonts.push(code);
        self.fonts.len() - 1
    }

    pub fn source(self) -> String {
        let mut out = String::from(PRELUDE);
        for (i, f) in self.fonts.iter().enumerate() {
            let _ = writeln!(out, "#let f{i} = ({f})");
        }
        out + &self.body
    }
}

/// Kâğıdın belgedeki yeri.
#[derive(Clone, Copy)]
pub(super) struct Folio {
    /// Basılan sayfa numarası.
    pub number: usize,
    /// Çalışma sayfasının kaçıncı kâğıdı (0'dan).
    pub nth: usize,
    pub total: usize,
}

/// Sayfanın bir bölmesi: gövde ya da yinelenen başlık satırları ve sütunları.
struct Pane<'p> {
    cols: &'p [Track],
    rows: &'p [Track],
    /// Sütun ve satır sınırlarının kâğıttaki yeri; şeritlerden bir fazla.
    xs: Vec<f64>,
    ys: Vec<f64>,
    /// Sağdan sola sayfada yerler `mirror - x` olur.
    mirror: Option<f64>,
}

impl Pane<'_> {
    /// Sütun sırasıyla hesaplanan yatay aralığın kâğıttaki yeri.
    fn across(&self, x0: f64, x1: f64) -> (f64, f64) {
        self.mirror.map_or((x0, x1), |m| (m - x1, m - x0))
    }
}

/// Birleşik alanın bölmede görünen kısmı (şerit sıraları, son hariç).
struct Joined {
    x: Range<usize>,
    y: Range<usize>,
    area: Area,
}

/// Bir hücrenin son görünüşü: kendi biçimi, tablo stili ve koşullu biçim birlikte.
#[derive(Default, Clone)]
struct Look {
    style: usize,
    font: FontStyle,
    fill: Option<String>,
    borders: Borders,
    bar: Option<Strip>,
    /// Koşullu biçimin simgesi: takımı ve sırası.
    icon: Option<(String, usize)>,
    /// Yalnız çubuk ya da simge görünür, değer yazılmaz.
    mute: bool,
    /// Koşullu biçimin sayı biçimi.
    code: Option<String>,
}

impl Look {
    /// Simgenin kenarı (ölçeksiz punto); yoksa 0.
    fn badge(&self) -> f64 {
        self.icon.as_ref().map_or(0.0, |_| self.font.size * 1.1)
    }
}

/// Yazının sığabileceği yer.
struct Spot {
    x: (f64, f64),
    /// Ölçeksiz genişliği.
    wide: f64,
    y: (f64, f64),
    /// Komşu boş hücrelerle birlikte görünebileceği aralık.
    reach: (f64, f64),
    /// Bu kâğıtta görünen satırlar; birleşik alan birkaç kâğıda yayılabilir.
    shown: (f64, f64),
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Center,
    Right,
    Both,
}

/// Yazının ilk harfi sağdan sola yazılan bir alfabeden mi? "Genel" hizada böyle yazı sağa yaslanır.
fn leftward(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(is_rtl)
}

/// Sütun sırası → harfleri (0 → A, 26 → AA).
fn letters(mut i: u32) -> String {
    let mut out = vec![];
    loop {
        out.push(char::from(b'A' + (i % 26) as u8));
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    out.iter().rev().collect()
}

/// Kaynağı küçük tutan kısa sayı yazımı.
pub(super) fn num(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Writer<'_, '_> {
    pub(super) fn page(
        &mut self,
        out: &mut Sheaf,
        p: &Plan,
        judge: &Judge,
        page: &Page,
        folio: Folio,
    ) {
        let k = p.scale;
        let s = &p.sheet.setup;
        let m = p.margins;
        let size = |t: &[Track], r: &[Range<usize>; 2]| -> f64 {
            r.iter()
                .flat_map(|r| &t[r.clone()])
                .map(|t| self.grid.scaled(t.size, k))
                .sum()
        };
        let (w, h) = (size(&p.cols, &page.cols), size(&p.rows, &page.rows));
        let head = if s.headings {
            (HEADING.0 * k, HEADING.1 * k)
        } else {
            (0.0, 0.0)
        };
        let middle = |on: bool, room: f64, used: f64| {
            if on {
                ((room - used) / 2.0).max(0.0)
            } else {
                0.0
            }
        };
        let x0 = m[0] + middle(s.center.0, p.paper.0 - m[0] - m[1], w + head.0) + head.0;
        let y0 = m[2] + middle(s.center.1, p.paper.1 - m[2] - m[3], h + head.1) + head.1;
        let _ = writeln!(
            out.body,
            "#page(width: {}, height: {}, margin: 0pt)[#{{",
            pt(p.paper.0),
            pt(p.paper.1)
        );
        self.banners(out, p, folio);

        // Aynalanan sayfa sağ kenara yaslanır; ortalanmışsa yerinde kalır.
        let mirror = p.sheet.leftward.then(|| match s.center.0 {
            true => 2.0 * x0 - head.0 + w,
            false => p.paper.0 - m[1] + x0 - head.0,
        });
        let mut y = y0;
        for r in &page.rows {
            let rows = &p.rows[r.clone()];
            let ys = self.offsets(rows, y, k);
            y = ys[rows.len()];
            let mut x = x0;
            for c in &page.cols {
                let cols = &p.cols[c.clone()];
                let xs = self.offsets(cols, x, k);
                x = xs[cols.len()];
                if rows.is_empty() || cols.is_empty() {
                    continue;
                }
                let pane = Pane {
                    cols,
                    rows,
                    xs,
                    ys: ys.clone(),
                    mirror,
                };
                if s.headings {
                    self.headings(out, &pane, (x0 - head.0, y0 - head.1), head, k);
                }
                self.pane(out, p, judge, &pane);
            }
        }
        out.body.push_str("}]\n");
    }

    /// Şeritlerin sınırları; `from`dan başlar.
    fn offsets(&self, t: &[Track], from: f64, k: f64) -> Vec<f64> {
        let mut at = from;
        std::iter::once(from)
            .chain(t.iter().map(|t| {
                at += self.grid.scaled(t.size, k);
                at
            }))
            .collect()
    }

    fn headings(&mut self, out: &mut Sheaf, p: &Pane, at: (f64, f64), size: (f64, f64), k: f64) {
        let font = self.wb.styles.font(0);
        let face = self.env.face(&font.name);
        let f = self.font_code(out, &font, k, false);
        let line = "0.4pt + black";
        let down = font.size * k * (face.over - face.under) / 2.0;
        let mut cell = |x: (f64, f64), y: (f64, f64), t: &str| {
            let x = p.across(x.0, x.1);
            let _ = writeln!(
                out.body,
                "place(top + left, dx: {}, dy: {}, rect(width: {}, height: {}, stroke: {line}))\nM({}, {}, text(..f{f}, {}))",
                pt(x.0), pt(y.0), pt(x.1 - x.0), pt(y.1 - y.0),
                num((x.0 + x.1) / 2.0), num((y.0 + y.1) / 2.0 + down), lit(t)
            );
        };
        let first_row = p.ys[0] - size.1 <= at.1 + 0.01;
        let first_col = p.xs[0] - size.0 <= at.0 + 0.01;
        if first_row {
            for (i, c) in p.cols.iter().enumerate() {
                cell(
                    (p.xs[i], p.xs[i + 1]),
                    (at.1, at.1 + size.1),
                    &letters(c.index),
                );
            }
        }
        if first_col {
            for (i, r) in p.rows.iter().enumerate() {
                cell(
                    (at.0, at.0 + size.0),
                    (p.ys[i], p.ys[i + 1]),
                    &(r.index + 1).to_string(),
                );
            }
        }
        if first_row && first_col {
            cell((at.0, at.0 + size.0), (at.1, at.1 + size.1), "");
        }
    }

    fn pane(&mut self, out: &mut Sheaf, plan: &Plan, judge: &Judge, p: &Pane) {
        let sh = &plan.sheet;
        let k = plan.scale;
        let (nx, ny) = (p.cols.len(), p.rows.len());
        let (first_col, last_col) = (p.cols[0].index, p.cols[nx - 1].index);
        let (first_row, last_row) = (p.rows[0].index, p.rows[ny - 1].index);

        let mut owner: Vec<Option<usize>> = vec![None; nx * ny];
        let mut joined: Vec<Joined> = vec![];
        for a in &sh.merges {
            if a.left > last_col || a.right < first_col || a.top > last_row || a.bottom < first_row
            {
                continue;
            }
            let x = p.cols.partition_point(|t| t.index < a.left)
                ..p.cols.partition_point(|t| t.index <= a.right);
            let y = p.rows.partition_point(|t| t.index < a.top)
                ..p.rows.partition_point(|t| t.index <= a.bottom);
            let mut spots = y.clone().flat_map(|y| x.clone().map(move |x| y * nx + x));
            // Çakışan birleşimler yalnız bozuk dosyada olur; ilki geçerlidir.
            if x.is_empty() || y.is_empty() || spots.any(|i| owner[i].is_some()) {
                continue;
            }
            for y in y.clone() {
                for x in x.clone() {
                    owner[y * nx + x] = Some(joined.len());
                }
            }
            joined.push(Joined { x, y, area: *a });
        }

        let columns = &plan.columns;
        let style_of = |row: u32, col: u32, cell: Option<&Cell>| match cell {
            Some(c) => c.style,
            None => sh
                .row(row)
                .and_then(|r| r.style)
                .unwrap_or_else(|| columns.get(col as usize).map_or(0, |c| c.style)),
        };
        let cell_at = |row: u32, col: u32| {
            let r = sh.row(row)?;
            let i = r.cells.binary_search_by_key(&col, |c| c.col).ok()?;
            Some(&r.cells[i])
        };
        let mut looks: Vec<Look> = Vec::with_capacity(nx * ny);
        for r in p.rows {
            for c in p.cols {
                let cell = cell_at(r.index, c.index);
                let style = style_of(r.index, c.index, cell);
                looks.push(self.look(plan, judge, r.index, c.index, style));
            }
        }
        let masters: Vec<Look> = joined
            .iter()
            .map(|j| {
                let (r, c) = (j.area.top, j.area.left);
                self.look(plan, judge, r, c, style_of(r, c, cell_at(r, c)))
            })
            .collect();

        // Dolgular: yan yana ve alt alta aynı renkler tek dikdörtgen olur.
        let color = |i: usize| match owner[i] {
            Some(j) => masters[j].fill.as_deref(),
            None => looks[i].fill.as_deref(),
        };
        let mut open: Vec<(usize, usize, usize, &str)> = vec![];
        let mut fills: Vec<(usize, usize, usize, usize, &str)> = vec![];
        for y in 0..=ny {
            let mut now = vec![];
            let mut x = 0;
            while y < ny && x < nx {
                let c = color(y * nx + x);
                let from = x;
                while x < nx && color(y * nx + x) == c {
                    x += 1;
                }
                if let Some(c) = c {
                    now.push((from, x, y, c));
                }
            }
            for r in &mut now {
                if let Some(i) = open.iter().position(|o| (o.0, o.1, o.3) == (r.0, r.1, r.3)) {
                    r.2 = open.swap_remove(i).2;
                }
            }
            fills.extend(open.drain(..).map(|(a, b, top, c)| (a, b, top, y, c)));
            open = now;
        }
        fills.sort_unstable();
        for (a, b, top, bottom, c) in fills {
            let Some(c) = rgb(c) else { continue };
            let ((x, x1), y) = (p.across(p.xs[a], p.xs[b]), p.ys[top]);
            let _ = writeln!(
                out.body,
                "F({}, {}, {}, {}, {c})",
                num(x),
                num(y),
                num(x1 - x),
                num(p.ys[bottom] - y)
            );
        }
        let area = |i: usize| match owner[i] {
            Some(j) => (joined[j].x.clone(), joined[j].y.clone()),
            None => (i % nx..i % nx + 1, i / nx..i / nx + 1),
        };
        for (i, l) in looks.iter().enumerate() {
            if l.bar.is_none() && l.icon.is_none() {
                continue;
            }
            let (x, y) = area(i);
            if (x.start, y.start) != (i % nx, i / nx) {
                continue;
            }
            let (x0, x1) = p.across(p.xs[x.start], p.xs[x.end]);
            let (left, top) = (x0 + 1.0, p.ys[y.start] + 1.0);
            let (w, h) = (
                (x1 - left - 1.0).max(0.0),
                (p.ys[y.end] - top - 1.0).max(0.0),
            );
            if let Some(b) = &l.bar {
                strip(&mut out.body, b, (left, top, w, h));
            }
            if let Some((set, step)) = &l.icon {
                let side = (l.badge() * k).min(h);
                let down = match self.wb.styles.xf(l.style).vertical.as_deref() {
                    Some("top") => 0.0,
                    Some("center") => (h - side) / 2.0,
                    _ => h - side,
                };
                let _ = writeln!(
                    out.body,
                    "place(top + left, dx: {}, dy: {}, block(width: {side:.2}pt, height: {side:.2}pt)[{}])",
                    pt(match p.mirror {
                        Some(_) => x1 - 1.0 - k * 0.5 - side,
                        None => left + k * 0.5,
                    }),
                    pt(top + down),
                    super::icons::icon(set, *step, side)
                );
            }
        }

        self.lines(out, plan, p, &looks, &joined, &owner, &style_of, &cell_at);

        // Yazılar.
        let empty = |x: usize, y: usize| {
            owner[y * nx + x].is_none()
                && cell_at(p.rows[y].index, p.cols[x].index).is_none_or(|c| c.value == Value::Empty)
        };
        let span = |y: usize, x: Range<usize>| {
            // Yazı, sağındaki ve solundaki boş hücrelere taşabilir.
            let left = (0..x.start).rev().take_while(|i| empty(*i, y)).last();
            let right = (x.end..nx).take_while(|i| empty(*i, y)).last();
            (
                left.map_or(p.xs[x.start], |i| p.xs[i]),
                right.map_or(p.xs[x.end], |i| p.xs[i + 1]),
            )
        };
        for y in 0..ny {
            for x in 0..nx {
                if owner[y * nx + x].is_some() {
                    continue;
                }
                let Some(c) = cell_at(p.rows[y].index, p.cols[x].index) else {
                    continue;
                };
                let mut end = x + 1;
                let spread = |x: usize| {
                    let xf = self.wb.styles.xf(looks[y * nx + x].style);
                    xf.horizontal.as_deref() == Some("centerContinuous")
                };
                // "Seçimin ortasına": aynı hizalı boş hücreler tek alan sayılır.
                while spread(x) && end < nx && empty(end, y) && spread(end) {
                    end += 1;
                }
                let look = &looks[y * nx + x];
                let badge = look.badge() * k;
                let reach = span(y, x..end);
                let spot = Spot {
                    x: p.across(p.xs[x] + badge, p.xs[end]),
                    wide: p.cols[x..end].iter().map(|t| t.size).sum::<f64>() - look.badge(),
                    y: (p.ys[y], p.ys[y + 1]),
                    reach: p.across(reach.0, reach.1),
                    shown: (p.ys[y], p.ys[y + 1]),
                };
                self.write(out, sh, look, &c.value, &spot, k, false);
            }
            self.spilled(out, plan, judge, p, y, &empty);
        }
        for (j, look) in joined.iter().zip(&masters) {
            let Some(c) = cell_at(j.area.top, j.area.left) else {
                continue;
            };
            // Alan birkaç kâğıda yayılıyorsa yazı bütününe yerleşir; bu kâğıda düşen kısmı görünür.
            let x = (
                p.xs[0] + (edge(&plan.cols, j.area.left) - p.cols[0].at) * k,
                p.xs[0] + (edge(&plan.cols, j.area.right + 1) - p.cols[0].at) * k,
            );
            let y = (
                p.ys[0] + (edge(&plan.rows, j.area.top) - p.rows[0].at) * k,
                p.ys[0] + (edge(&plan.rows, j.area.bottom + 1) - p.rows[0].at) * k,
            );
            let spot = Spot {
                x: p.across(x.0, x.1),
                wide: edge(&plan.cols, j.area.right + 1) - edge(&plan.cols, j.area.left),
                y,
                reach: p.across(p.xs[j.x.start], p.xs[j.x.end]),
                shown: (p.ys[j.y.start], p.ys[j.y.end]),
            };
            self.write(out, sh, look, &c.value, &spot, k, true);
        }

        // Çizimler hücrelerin üstündedir, bölmenin kenarında kesilir.
        let (px, py) = (p.cols[0].at, p.rows[0].at);
        let (pw, ph) = (p.xs[nx] - p.xs[0], p.ys[ny] - p.ys[0]);
        for a in &plan.arts {
            let (w, h) = (a.w * k, a.h * k);
            let (x, y) = ((a.x - px) * k, (a.y - py) * k);
            let x = if p.mirror.is_some() { pw - x - w } else { x };
            if x >= pw || y >= ph || x + w <= 0.0 && w > 0.0 || y + h <= 0.0 && h > 0.0 {
                continue;
            }
            let body = format!(
                "place(top + left, dx: {}, dy: {}, scale({:.3}%, origin: top + left)[{}])",
                pt(x),
                pt(y),
                k * 100.0,
                a.code
            );
            // Çizginin kendisi kenardan taşabilir; yalnız sayfadan taşan çizim kesilir.
            let inside = x > -1.0 && y > -1.0 && x + w < pw + 1.0 && y + h < ph + 1.0;
            let _ = if inside {
                writeln!(
                    out.body,
                    "place(top + left, dx: {}, dy: {}, block(width: {}, height: {}, {body}))",
                    pt(p.across(p.xs[0], p.xs[nx]).0),
                    pt(p.ys[0]),
                    pt(pw),
                    pt(ph)
                )
            } else {
                writeln!(
                    out.body,
                    "K({}, {}, {}, {}, {body})",
                    num(p.across(p.xs[0], p.xs[nx]).0),
                    num(p.ys[0]),
                    num(pw),
                    num(ph)
                )
            };
        }
    }

    /// Bu kâğıda komşu kâğıttaki bir hücreden taşan yazı.
    fn spilled(
        &mut self,
        out: &mut Sheaf,
        plan: &Plan,
        judge: &Judge,
        p: &Pane,
        y: usize,
        empty: &dyn Fn(usize, usize) -> bool,
    ) {
        let sh = &plan.sheet;
        let nx = p.cols.len();
        let Some(row) = sh.row(p.rows[y].index) else {
            return;
        };
        let k = plan.scale;
        let before = row.cells.partition_point(|c| c.col < p.cols[0].index);
        let after = row.cells.partition_point(|c| c.col <= p.cols[nx - 1].index);
        let left = (empty(0, y))
            .then(|| {
                row.cells[..before]
                    .iter()
                    .rev()
                    .find(|c| c.value != Value::Empty)
            })
            .flatten();
        let right = (empty(nx - 1, y))
            .then(|| row.cells[after..].iter().find(|c| c.value != Value::Empty))
            .flatten();
        for (c, from_left) in [(left, true), (right, false)] {
            let Some(c) = c else { continue };
            let xf = self.wb.styles.xf(c.style);
            let Value::Text(t) = &c.value else { continue };
            // Sola yaslı yazı kâğıtta sağa taşar; aynalanan sayfada orada önceki sütunlar vardır.
            let forward = from_left != p.mirror.is_some();
            let toward = match xf.horizontal.as_deref() {
                None | Some("general") => forward != leftward(&t.text),
                Some("left") => forward,
                Some("right") => !forward,
                Some("center") => true,
                _ => false,
            };
            if !toward || xf.wraps() || xf.rotation != 0 || sh.merged.contains(&(row.index, c.col))
            {
                continue;
            }
            let at = edge(&plan.cols, c.col);
            let Ok(i) = plan.cols.binary_search_by_key(&c.col, |t| t.index) else {
                continue;
            };
            let x0 = p.xs[0] + (at - p.cols[0].at) * k;
            let spot_x = (x0, x0 + plan.cols[i].size * k);
            let style = c.style;
            let look = self.look(plan, judge, row.index, c.col, style);
            let long = self
                .env
                .width(&look.font, &t.text.chars().take(2000).collect::<String>())
                * k;
            // Yazı bu kâğıda ulaşmıyorsa yazılmaz.
            let reaches = if from_left {
                let start = if xf.horizontal.as_deref() == Some("center") {
                    (spot_x.0 + spot_x.1 - long) / 2.0
                } else {
                    spot_x.0 + self.grid.sides(false, k).0
                };
                start + long > p.xs[0] + 0.5
            } else {
                let end = if xf.horizontal.as_deref() == Some("center") {
                    (spot_x.0 + spot_x.1 + long) / 2.0
                } else {
                    spot_x.1 - self.grid.sides(false, k).1
                };
                end - long < p.xs[nx] - 0.5
            };
            if !reaches {
                continue;
            }
            let reach = if from_left {
                let n = (0..nx).take_while(|x| empty(*x, y)).count();
                (p.xs[0], p.xs[n])
            } else {
                let n = (0..nx).rev().take_while(|x| empty(*x, y)).count();
                (p.xs[nx - n], p.xs[nx])
            };
            let spot = Spot {
                x: p.across(spot_x.0, spot_x.1),
                wide: plan.cols[i].size,
                y: (p.ys[y], p.ys[y + 1]),
                reach: p.across(reach.0, reach.1),
                shown: (p.ys[y], p.ys[y + 1]),
            };
            self.write(out, sh, &look, &c.value, &spot, k, false);
        }
    }

    /// Hücrenin biçimi, tablo stili ve koşullu biçimle birlikte.
    fn look(&self, plan: &Plan, judge: &Judge, row: u32, col: u32, style: usize) -> Look {
        let st = &self.wb.styles;
        let xf = st.xf(style);
        let mut l = Look {
            style,
            font: st.font(xf.font),
            fill: st.fills.get(xf.fill).cloned().flatten(),
            borders: st.borders.get(xf.border).cloned().unwrap_or_default(),
            code: None,
            ..Default::default()
        };
        if let Some(d) = plan.tables.iter().find_map(|(t, s)| s.look(t, row, col)) {
            // Hücrenin kendi biçimi tablonunkinden önce gelir; varsayılan yazı rengi kendi sayılmaz.
            if l.font.color == st.font(0).color {
                l.font.color = d.color.clone().or(l.font.color);
            }
            l.font.bold |= d.bold == Some(true);
            l.font.italic |= d.italic == Some(true);
            l.fill = l.fill.or(d.fill);
            let t = d.borders.unwrap_or_default();
            let b = &mut l.borders;
            b.left = b.left.take().or(t.left);
            b.right = b.right.take().or(t.right);
            b.top = b.top.take().or(t.top);
            b.bottom = b.bottom.take().or(t.bottom);
        }
        let hit: Option<Hit> = if plan.sheet.rules.is_empty() {
            None
        } else {
            judge.hit(row, col)
        };
        if let Some(h) = hit {
            let d = h.style;
            l.fill = d.fill.or(l.fill);
            l.font.bold = d.bold.unwrap_or(l.font.bold);
            l.font.italic = d.italic.unwrap_or(l.font.italic);
            l.font.strike = d.strike.unwrap_or(l.font.strike);
            l.font.underline = d.underline.unwrap_or(l.font.underline);
            l.font.color = d.color.or(l.font.color);
            if let Some(b) = d.borders {
                l.borders.left = b.left.or(l.borders.left);
                l.borders.right = b.right.or(l.borders.right);
                l.borders.top = b.top.or(l.borders.top);
                l.borders.bottom = b.bottom.or(l.borders.bottom);
            }
            (l.bar, l.icon, l.mute) = (h.bar, h.icon, h.hides_value);
            l.code = d.code;
        }
        l
    }

    /// Kenarlıklar. Birleşik alanın dış çizgileri, örttüğü hücrelerin kendi kenarlıklarıdır.
    #[allow(clippy::too_many_arguments)]
    fn lines<'c>(
        &self,
        out: &mut Sheaf,
        plan: &Plan,
        p: &Pane,
        looks: &[Look],
        joined: &[Joined],
        owner: &[Option<usize>],
        style_of: &dyn Fn(u32, u32, Option<&Cell>) -> usize,
        cell_at: &dyn Fn(u32, u32) -> Option<&'c Cell>,
    ) {
        let (nx, ny) = (p.cols.len(), p.rows.len());
        let k = plan.scale;
        let mut across: Vec<Option<Stroke>> = vec![None; (ny + 1) * nx];
        let mut down: Vec<Option<Stroke>> = vec![None; ny * (nx + 1)];
        let put = |at: &mut Option<Stroke>, l: &Option<Stroke>| {
            if let Some(l) = l {
                if at.as_ref().is_none_or(|o| l.weight() > o.weight()) {
                    *at = Some(l.clone());
                }
            }
        };
        for (i, l) in looks.iter().enumerate() {
            let (x, y) = (i % nx, i / nx);
            let b = &l.borders;
            put(&mut down[y * (nx + 1) + x], &b.left);
            put(&mut down[y * (nx + 1) + x + 1], &b.right);
            put(&mut across[y * nx + x], &b.top);
            put(&mut across[(y + 1) * nx + x], &b.bottom);
        }
        // Kâğıdın kenarındaki çizgi, komşu kâğıttaki hücrenin çizgisi de olabilir.
        let st = &self.wb.styles;
        let own = |row: u32, col: u32| {
            st.borders
                .get(st.xf(style_of(row, col, cell_at(row, col))).border)
        };
        let next = |t: &[Track], i: u32, step: i64| {
            let at = t.binary_search_by_key(&i, |t| t.index).ok()? as i64 + step;
            t.get(usize::try_from(at).ok()?).map(|t| t.index)
        };
        let (west, east) = (
            next(&plan.cols, p.cols[0].index, -1),
            next(&plan.cols, p.cols[nx - 1].index, 1),
        );
        for (y, r) in p.rows.iter().enumerate() {
            if let Some(b) = west.and_then(|c| own(r.index, c)) {
                put(&mut down[y * (nx + 1)], &b.right);
            }
            if let Some(b) = east.and_then(|c| own(r.index, c)) {
                put(&mut down[y * (nx + 1) + nx], &b.left);
            }
        }
        let (north, south) = (
            next(&plan.rows, p.rows[0].index, -1),
            next(&plan.rows, p.rows[ny - 1].index, 1),
        );
        for (x, c) in p.cols.iter().enumerate() {
            if let Some(b) = north.and_then(|r| own(r, c.index)) {
                put(&mut across[x], &b.bottom);
            }
            if let Some(b) = south.and_then(|r| own(r, c.index)) {
                put(&mut across[ny * nx + x], &b.top);
            }
        }
        if plan.sheet.setup.gridlines {
            let grid = Some(Stroke {
                width: 0.1,
                dash: None,
                double: false,
                color: "000000".into(),
            });
            across.iter_mut().for_each(|l| put(l, &grid));
            down.iter_mut().for_each(|l| put(l, &grid));
        }
        for j in joined {
            for y in j.y.clone() {
                for x in j.x.start + 1..j.x.end {
                    down[y * (nx + 1) + x] = None;
                }
            }
            for y in j.y.start + 1..j.y.end {
                for x in j.x.clone() {
                    across[y * nx + x] = None;
                }
            }
        }
        let (excel, drop) = (self.grid.excel(), self.grid.drop());
        // Aynı çizginin ardışık parçaları tek çizgi olur.
        let mut draw = |list: &[Option<Stroke>], to: &dyn Fn(usize) -> (f64, f64), flat: bool| {
            let mut i = 0;
            while i < list.len() {
                let from = i;
                while i < list.len() && list[i] == list[from] {
                    i += 1;
                }
                let Some(l) = &list[from] else { continue };
                let (one, two) = (to(from), to(i - 1));
                let (a, b) = (one.0.min(two.0) + drop, one.1.max(two.1) + drop);
                for (off, code) in l.code(k, excel) {
                    let (at, _) = to(usize::MAX);
                    let at = at + off + drop;
                    let _ = if flat {
                        writeln!(
                            out.body,
                            "S({}, {}, {}, {}, {code})",
                            num(a),
                            num(at),
                            num(b),
                            num(at)
                        )
                    } else {
                        writeln!(
                            out.body,
                            "S({}, {}, {}, {}, {code})",
                            num(at),
                            num(a),
                            num(at),
                            num(b)
                        )
                    };
                }
            }
        };
        for y in 0..=ny {
            let to = |x: usize| match x {
                usize::MAX => (p.ys[y], 0.0),
                x => p.across(p.xs[x], p.xs[x + 1]),
            };
            draw(&across[y * nx..(y + 1) * nx], &to, true);
        }
        for x in 0..=nx {
            let to = |y: usize| match y {
                usize::MAX => p.across(p.xs[x], p.xs[x]),
                y => (p.ys[y], p.ys[y + 1]),
            };
            let list: Vec<_> = (0..ny).map(|y| down[y * (nx + 1) + x].clone()).collect();
            draw(&list, &to, false);
        }
        // Köşegenler.
        for (i, l) in looks.iter().enumerate() {
            let Some((line, up, dn)) = &l.borders.diagonal else {
                continue;
            };
            let (x, y) = match owner[i] {
                Some(j) => (joined[j].x.clone(), joined[j].y.clone()),
                None => (i % nx..i % nx + 1, i / nx..i / nx + 1),
            };
            if (x.start, y.start) != (i % nx, i / nx) {
                continue;
            }
            let (x0, x1) = p.across(p.xs[x.start], p.xs[x.end]);
            let (y0, y1) = (p.ys[y.start], p.ys[y.end]);
            for (_, code) in line.code(k, excel).into_iter().take(1) {
                if *dn {
                    let _ = writeln!(
                        out.body,
                        "S({}, {}, {}, {}, {code})",
                        num(x0),
                        num(y0),
                        num(x1),
                        num(y1)
                    );
                }
                if *up {
                    let _ = writeln!(
                        out.body,
                        "S({}, {}, {}, {}, {code})",
                        num(x0),
                        num(y1),
                        num(x1),
                        num(y0)
                    );
                }
            }
        }
    }

    /// Hücrenin değeri, sayı biçimi uygulanmış olarak.
    #[allow(clippy::too_many_arguments)]
    fn write(
        &mut self,
        out: &mut Sheaf,
        sh: &Sheet,
        look: &Look,
        value: &Value,
        spot: &Spot,
        k: f64,
        merged: bool,
    ) {
        if look.mute {
            return;
        }
        let st = &self.wb.styles;
        let xf = st.xf(look.style).clone();
        let code = match &look.code {
            Some(c) => c.clone(),
            None => st.code(look.style, self.env.locale).into_owned(),
        };
        let mut font = look.font.clone();
        // Excel yazıyı küçültülmüş boyuyla ölçer: satır sonları ölçekle değişebilir.
        let zoom = k;
        let k = if self.grid.excel() { 1.0 } else { zoom };
        let full = k;
        font.size *= zoom / k;
        let mut natural = Side::Left;
        let mut number = None;
        let mut fill = None;
        let mut rich = None;
        let mut text = match value {
            Value::Empty => return,
            Value::Bool(b) => {
                natural = Side::Center;
                number = Some((0.0, false));
                boolean(*b, self.env.locale).to_owned()
            }
            Value::Error(e) => {
                natural = Side::Center;
                number = Some((0.0, false));
                e.clone()
            }
            Value::Text(t) => {
                if leftward(&t.text) {
                    natural = Side::Right;
                }
                let s = numfmt::text(&t.text, &code);
                (rich, fill) = ((!t.runs.is_empty()).then(|| t.clone()), s.fill);
                if let Some(ink) = s.color {
                    font.color = Some(self.wb.styles.palette.ink(ink));
                }
                s.text
            }
            Value::Number(v) => {
                if *v == 0.0 && sh.hide_zeros {
                    return;
                }
                let s = numfmt::number(*v, &code, self.env.locale, self.wb.date1904);
                // "Metin" biçimli sayı yazı gibi sola yaslanır.
                natural = if s.as_text { Side::Left } else { Side::Right };
                if let Some(ink) = s.color {
                    font.color = Some(self.wb.styles.palette.ink(ink));
                }
                (number, fill) = (Some((*v, s.general)), s.fill);
                s.text
            }
        };
        if text.is_empty() {
            return;
        }
        if !self.env.face(&font.name).exact {
            self.warn.add(Warning::FontSubstituted);
        }
        let side = match xf.horizontal.as_deref() {
            Some("center" | "centerContinuous") => Side::Center,
            Some("right") => Side::Right,
            Some("left" | "fill") => Side::Left,
            Some("justify" | "distributed") => Side::Both,
            _ => natural,
        };
        // Sayı kaydırılmaz; sığmazsa kısalır.
        let wraps = xf.wraps() && number.is_none();
        let pad = self.grid.sides(wraps, zoom);
        let indent = xf.indent * self.indent() * zoom;
        let (x0, x1) = spot.x;
        let room = (x1 - x0 - pad.0 - pad.1 - indent).max(0.1) / k;
        let clean = |t: &str| {
            if wraps || xf.rotation == 255 {
                t.to_owned()
            } else {
                t.replace('\n', "")
            }
        };
        let mut runs: Vec<Run> = match &rich {
            Some(s) => s
                .runs
                .iter()
                .map(|(t, f)| Run {
                    text: clean(t),
                    font: match f {
                        Some(f) => FontStyle {
                            size: f.size * zoom / k,
                            ..f.clone()
                        },
                        None => font.clone(),
                    },
                })
                .collect(),
            None => {
                text = clean(&text);
                vec![Run {
                    text: text.clone(),
                    font: font.clone(),
                }]
            }
        };
        if xf.rotation != 0 {
            return self.turned(out, &runs, spot, side, &xf, wraps, (k, zoom));
        }
        let mut k = k;
        if rich.is_none() {
            // Sayının sığıp sığmadığına Excel ölçeksiz boyda bakar ve satırlara bölünen yazı kadar yer
            // bırakır: %85'te basılan bir sayı, ölçekli kâğıtta payı kalmadığı hâlde `###` olmamış.
            // Genel biçimin basamak sayısı ekrandaki gibi kalır (varsayılan sütunda 0,333333).
            let plain = FontStyle {
                size: look.font.size,
                ..font.clone()
            };
            let space = |wraps: bool| {
                let pad = self.grid.sides(wraps, 1.0);
                (spot.wide - pad.0 - pad.1 - xf.indent * self.indent()).max(0.1)
            };
            let (font, room) = match number {
                Some((_, general)) if !xf.shrink => (&plain, space(!general)),
                _ => (&font, room),
            };
            let long = self.env.width(font, &text);
            if long > room + 0.05 {
                if xf.shrink && !wraps {
                    k *= (room / long).max(0.1);
                } else if let Some((v, general)) = number {
                    // Yerine konan yazı tipi asıldan geniş olabilir; az taşan sayı küçülür.
                    let slack = if self.env.face(&font.name).exact {
                        1.0
                    } else {
                        1.15
                    };
                    if !general && long <= room * slack {
                        k *= room / long;
                    } else {
                        runs[0].text = fit_number(&self.env, font, v, general, room);
                        fill = None;
                    }
                }
            } else if xf.horizontal.as_deref() == Some("fill") {
                let times = (room / long.max(0.1)).floor().clamp(1.0, 500.0);
                runs[0].text = text.repeat(times as usize);
            }
        } else if xf.shrink && !wraps {
            let long: f64 = runs.iter().map(|r| self.env.width(&r.font, &r.text)).sum();
            if long > room + 0.05 {
                k *= (room / long).max(0.1);
            }
        }
        let height = |r: &Run| {
            let f = self.env.face(&r.font.name);
            (f.over * r.font.size, f.under * r.font.size)
        };
        let (over, under) = runs
            .iter()
            .map(height)
            .fold((0.0, 0.0), |a, b| (f64::max(a.0, b.0), f64::max(a.1, b.1)));
        let (y0, y1) = spot.y;
        let gap = self.grid.gap(zoom);
        // `h` yüksekliğindeki yazının ilk taban çizgisi.
        let base = |h: f64, ascent: f64| match xf.vertical.as_deref() {
            Some("top" | "justify") => y0 + gap.0 + ascent,
            Some("center" | "distributed") => (y0 + y1 - h) / 2.0 + self.grid.sink(zoom) + ascent,
            _ => y1 - gap.1 - h + ascent,
        };
        let left = x0 + pad.0 + indent;
        let right = x1 - pad.1 - indent;

        if let (Some((at, c)), false) = (fill, wraps) {
            // `*x`: aradaki boşluk ya da karakter hücreyi doldurur.
            let y = base((over + under) * k, over * k);
            let t = &runs[0].text;
            let (a, b) = t.split_at(at.min(t.len()));
            if c != ' ' {
                let space = room - self.env.width(&font, t);
                let n = (space / self.env.width(&font, &c.to_string()).max(0.1)).floor();
                let mid = c.to_string().repeat(n.clamp(0.0, 1000.0) as usize);
                let all = self.run_code(out, &font, &format!("{a}{mid}{b}"), k);
                let _ = writeln!(out.body, "L({}, {}, {all})", num(x0 + pad.0), num(y));
                return;
            }
            let (a, b) = (a.to_owned(), b.to_owned());
            if !a.is_empty() {
                let code = self.run_code(out, &font, &a, k);
                let _ = writeln!(out.body, "L({}, {}, {code})", num(x0 + pad.0), num(y));
            }
            if !b.is_empty() {
                let code = self.run_code(out, &font, &b, k);
                let _ = writeln!(out.body, "R({}, {}, {code})", num(x1 - pad.1), num(y));
            }
            return;
        }

        let reach = if (number.is_some() || wraps) && !merged {
            spot.x
        } else {
            spot.reach
        };
        // Excel hücreye sığmayan yazının bütününü PDF'e koyar, yalnız çizimi keser.
        if !self.grid.excel() && rich.is_none() && number.is_none() && !wraps {
            self.cut(&mut runs[0], side, (left, right), reach, k);
        }
        let room = if wraps { room } else { f64::INFINITY };
        let lines = wrap(&self.env, &runs, room, zoom / full);
        let mut body = String::new();
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        let at = baselines(&lines);
        let h = at[lines.len()] * k;
        let top = base(h, 0.0);
        let bottom = top + h;
        for (l, y) in lines.iter().zip(&at) {
            let y = top + y * k;
            // Üstten hizalı yazıda hücrenin altında kalan satırlar görünmez.
            if y - l.over * k > y1 && y > top + l.over * k + 0.1 {
                break;
            }
            self.line(
                out,
                &mut body,
                l,
                &runs,
                side,
                (left, right),
                y,
                k,
                &mut (&mut low, &mut high),
            );
        }
        // Görünebileceği yere sığmayan yazı orada kesilir.
        let (y0, y1) = spot.shown;
        if bottom < y0 || top > y1 || high < reach.0 || low > reach.1 {
            return;
        }
        let wide = low < reach.0 - 0.3 || high > reach.1 + 0.3;
        let tall = top < y0 - 0.5 || bottom > y1 + 0.5;
        if wide || tall {
            let (cx, cw) = if wide { reach } else { (low - 3.0, high + 3.0) };
            let (cy, ch) = if tall { (y0, y1) } else { (y0 - 3.0, y1 + 3.0) };
            let _ = writeln!(
                out.body,
                "K({}, {}, {}, {}, {{place(top + left, dx: {}, dy: {}, {{\n{body}}})}})",
                num(cx),
                num(cy),
                num(cw - cx),
                num(ch - cy),
                pt(-cx),
                pt(-cy)
            );
        } else {
            out.body.push_str(&body);
        }
    }

    /// LibreOffice hücrenin dışında kalan harfleri PDF'e koymaz.
    fn cut(&self, run: &mut Run, side: Side, (left, right): (f64, f64), reach: (f64, f64), k: f64) {
        let width = |c: char| self.env.width(&run.font, c.encode_utf8(&mut [0; 4])) * k;
        let room = match side {
            Side::Left | Side::Both => reach.1 - left,
            Side::Right => right - reach.0,
            // Ortalanan yazı iki yandan da taşabilir; yeri kaymasın diye kısaltılmaz.
            Side::Center => return,
        };
        let mut used = 0.0;
        let mut fits = |c: &char| {
            let yes = used < room;
            used += width(*c);
            yes
        };
        if run.text.chars().count() as f64 * run.font.size * k * 1.3 < room {
            return;
        }
        run.text = if side == Side::Right {
            let tail: Vec<char> = run.text.chars().rev().take_while(&mut fits).collect();
            tail.into_iter().rev().collect()
        } else {
            run.text.chars().take_while(&mut fits).collect()
        };
    }

    /// Bir satırı yazar; kapladığı yatay aralığı `span`a ekler.
    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        out: &mut Sheaf,
        body: &mut String,
        l: &Line,
        runs: &[Run],
        side: Side,
        (left, right): (f64, f64),
        y: f64,
        k: f64,
        span: &mut (&mut f64, &mut f64),
    ) {
        if l.parts.is_empty() {
            return;
        }
        let long = l.width * k;
        let (from, call, x) = match side {
            Side::Right => (right - long, "R", right),
            Side::Center => {
                let m = (left + right) / 2.0;
                (m - long / 2.0, "M", m)
            }
            _ => (left, "L", left),
        };
        *span.0 = span.0.min(from);
        *span.1 = span.1.max(from + long);
        if side == Side::Both && !l.last {
            // İki yana yaslama: artan yer sözcük aralarına paylaştırılır.
            let words: Vec<(usize, &str)> = l
                .parts
                .iter()
                .flat_map(|(i, t)| t.split_inclusive(' ').map(move |w| (*i, w)))
                .collect();
            let gaps = words
                .iter()
                .rev()
                .skip(1)
                .filter(|w| w.1.ends_with(' '))
                .count();
            let extra = (right - left - long).max(0.0) / gaps.max(1) as f64;
            let mut x = left;
            for (i, w) in words {
                let f = &runs[i].font;
                let code = self.run_code(out, f, w, k);
                let _ = writeln!(body, "L({}, {}, {code})", num(x), num(y));
                x += self.env.width(f, w) * k + if w.ends_with(' ') { extra } else { 0.0 };
            }
            *span.1 = span.1.max(right);
            return;
        }
        let code = if let [(i, t)] = &l.parts[..] {
            self.run_code(out, &runs[*i].font, t, k)
        } else {
            let all: String = l
                .parts
                .iter()
                .map(|(i, t)| format!("#{}", self.run_code(out, &runs[*i].font, t, k)))
                .collect();
            format!("[{all}]")
        };
        let _ = writeln!(body, "{call}({}, {}, {code})", num(x), num(y));
    }

    /// Döndürülmüş ya da harfleri alt alta dizilmiş yazı.
    #[allow(clippy::too_many_arguments)]
    fn turned(
        &mut self,
        out: &mut Sheaf,
        runs: &[Run],
        spot: &Spot,
        side: Side,
        xf: &super::styles::Xf,
        wraps: bool,
        (k, zoom): (f64, f64),
    ) {
        let pad = self.grid.sides(false, zoom);
        let gap = self.grid.gap(zoom);
        let (x0, x1) = spot.x;
        let (y0, y1) = spot.y;
        let mut runs = runs.to_vec();
        let stacked = xf.rotation == 255;
        if stacked {
            for r in &mut runs {
                let list: Vec<String> = r.text.chars().map(String::from).collect();
                r.text = list.join("\n");
            }
        }
        let angle = match xf.rotation {
            255 => 0.0,
            r if r > 90 => f64::from(90 - r.min(180)),
            r => f64::from(r.max(0)),
        };
        let room = if wraps && angle.abs() == 90.0 {
            ((y1 - y0 - gap.0 - gap.1) / k).max(1.0)
        } else {
            f64::INFINITY
        };
        let lines = wrap(&self.env, &runs, room, zoom / k);
        let w = lines.iter().map(|l| l.width).fold(0.0, f64::max) * k;
        let at = baselines(&lines);
        let h = at[lines.len()] * k;
        let (sin, cos) = angle.to_radians().sin_cos();
        let (bw, bh) = (w * cos.abs() + h * sin.abs(), w * sin.abs() + h * cos.abs());
        let cx = match side {
            Side::Left | Side::Both => x0 + pad.0 + bw / 2.0,
            Side::Right => x1 - pad.1 - bw / 2.0,
            Side::Center => (x0 + x1) / 2.0,
        };
        let cy = match xf.vertical.as_deref() {
            Some("top" | "justify") => y0 + gap.0 + bh / 2.0,
            Some("center" | "distributed") => (y0 + y1) / 2.0 + self.grid.sink(zoom),
            _ => y1 - gap.1 - bh / 2.0,
        };
        let mut body = String::new();
        // Alt alta harfler ortalanır; döndürülen satırlar hücrenin düşey hizasını izler.
        let inner = match (stacked, xf.vertical.as_deref()) {
            (true, _) | (_, Some("center" | "distributed")) => Side::Center,
            (_, Some("top")) if angle > 0.0 => Side::Right,
            (_, None | Some("bottom")) if angle < 0.0 => Side::Right,
            _ => Side::Left,
        };
        for (l, y) in lines.iter().zip(&at) {
            self.line(
                out,
                &mut body,
                l,
                &runs,
                inner,
                (0.0, w),
                y * k,
                k,
                &mut (&mut 0.0, &mut 0.0),
            );
        }
        let code = format!(
            "T({}, {}, {}, {}, {}, {{\n{body}}})\n",
            num(cx - w / 2.0),
            num(cy - h / 2.0),
            num(w),
            num(h),
            num(-angle)
        );
        let split = spot.reach.0 > x0 + 0.5
            || spot.reach.1 < x1 - 0.5
            || spot.shown.0 > y0 + 0.5
            || spot.shown.1 < y1 - 0.5;
        if bw > x1 - x0 + 0.5 || bh > y1 - y0 + 0.5 || split {
            // Eğik yazı yana taşabilir, satırdan taşamaz.
            let (cx, cw) = if angle.abs() == 90.0 || stacked {
                (spot.reach.0.max(x0), spot.reach.1.min(x1))
            } else {
                (x0 - bw, x1 + bw)
            };
            let (y0, y1) = spot.shown;
            let _ = writeln!(
                out.body,
                "K({}, {}, {}, {}, {{place(top + left, dx: {}, dy: {}, {{\n{code}}})}})",
                num(cx),
                num(y0),
                num(cw - cx),
                num(y1 - y0),
                pt(-cx),
                pt(-y0)
            );
        } else {
            out.body.push_str(&code);
        }
    }

    /// Tek biçimli yazının kodu.
    pub(super) fn run_code(&self, out: &mut Sheaf, f: &FontStyle, text: &str, k: f64) -> String {
        // Harf çifti ayarı kapalıdır; sağdan sola yazıda motor bu ayarla sorunludur.
        let i = self.font_code(out, f, k, text.chars().any(is_rtl));
        let mut code = format!("text(..f{i}, {})", lit(text));
        if f.underline {
            code = format!("underline({code})");
        }
        if f.strike {
            code = format!("strike({code})");
        }
        code
    }

    fn font_code(&self, out: &mut Sheaf, f: &FontStyle, k: f64, kerning: bool) -> usize {
        let face = self.env.face(&f.name);
        let mut args = format!(
            "font: ({}, \"DejaVu Sans\"), size: {}, top-edge: \"baseline\", bottom-edge: \"baseline\"",
            lit(&face.family),
            pt(self.grid.font(drawn_size(f) * k))
        );
        if !kerning {
            args += ", kerning: false";
        }
        if f.raise != 0 {
            let up = if f.raise > 0 { -0.33 } else { 0.14 };
            let _ = write!(args, ", baseline: {}", pt(f.size * k * up));
        }
        if f.bold {
            args += ", weight: \"bold\"";
        }
        if f.italic {
            args += ", style: \"italic\"";
        }
        if let Some(c) = f.color.as_deref().and_then(rgb) {
            let _ = write!(args, ", fill: {c}");
        }
        out.font(args)
    }
}

/// Veri çubuğu ve sıfır çizgisi; `(left, top, w, h)` hücrenin içi.
fn strip(out: &mut String, b: &Strip, (left, top, w, h): (f64, f64, f64, f64)) {
    let color = |c: &str| rgb(c).unwrap_or("gray".into());
    let (from, wide) = (left + w * b.from, w * (b.to - b.from));
    if wide > 0.02 {
        let paint = match b.fades {
            None => color(&b.color),
            Some(leftward) => format!(
                "gradient.linear({}, {}, angle: {}deg)",
                color(&b.color),
                color(&mixed(&b.color, "FFFFFF", 0.85)),
                if leftward { 180 } else { 0 }
            ),
        };
        let edge = b.edge.as_ref();
        let _ = writeln!(
            out,
            "place(top + left, dx: {}, dy: {}, rect(width: {}, height: {}, fill: {paint}, stroke: {}))",
            pt(from),
            pt(top),
            pt(wide),
            pt(h),
            edge.map_or("none".into(), |c| format!("0.5pt + {}", color(c)))
        );
    }
    if let Some((at, c)) = &b.axis {
        let x = num(left + w * at);
        let _ = writeln!(
            out,
            "S({x}, {}, {x}, {}, (paint: {}, thickness: 0.5pt, dash: \"dashed\"))",
            num(top - 1.0),
            num(top + h + 1.0),
            color(c)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::formula::Ground;
    use crate::xlsx::kit;

    /// Excel Çince ya da Japonca harfle yanındaki sayının arasını açmaz.
    #[test]
    fn letters_of_two_scripts_touch() {
        let wide = |t: &str| {
            let source = format!(
                "{PRELUDE}#set page(width: auto, height: auto, margin: 0pt)\n#text(font: \"Carlito\", \"{t}\")"
            );
            let doc = crate::typeset::layout(source, kit::fonts(), &Default::default()).unwrap();
            doc.pages()[0].frame.width().to_pt()
        };
        let (both, letter, digit) = (wide("列1"), wide("列"), wide("1"));
        assert!(
            letter > 4.0 && (both - letter - digit).abs() < 0.01,
            "{both} {letter} {digit}"
        );
    }

    #[test]
    fn column_letters() {
        for (i, want) in [
            (0, "A"),
            (25, "Z"),
            (26, "AA"),
            (701, "ZZ"),
            (16_383, "XFD"),
        ] {
            assert_eq!(letters(i), want);
        }
    }

    /// İlk satır Excel'in kendi PDF'inden: Arial 10 kitapta Arial 8 kalın sayı %85'te tam görünür.
    #[test]
    fn numbers_fit_by_their_unscaled_size() {
        let (arial, mono, calibri) = (
            r#"<fonts><font><sz val="10"/><name val="Arial"/></font><font><b/><sz val="8"/><name val="Arial"/></font></fonts>"#,
            r#"<fonts><font><sz val="10"/><name val="Courier New"/></font><font><sz val="10"/><name val="Courier New"/></font></fonts>"#,
            r#"<fonts><font><sz val="11"/><name val="Calibri"/></font><font><sz val="11"/><name val="Calibri"/></font></fonts>"#,
        );
        for (fonts, format, width, scale, v, want) in [
            (arial, "#,##0", 5.906_25, 85, "117627", "117,627\""),
            (arial, "#,##0", 5.906_25, 100, "117627", "117,627\""),
            (arial, "#,##0", 5.0, 85, "117627", "##"),
            (mono, r"\(0.0\)", 5.75, 60, "0.31", "(0.3)\""),
            (mono, r"\(0.0\)", 4.0, 60, "0.31", "##"),
            (
                calibri,
                "General",
                9.140_625,
                100,
                "0.333333333333",
                "0.333333\"",
            ),
        ] {
            let styles = format!(
                r#"<numFmts><numFmt numFmtId="170" formatCode="{format}"/></numFmts>{fonts}<cellXfs><xf/><xf numFmtId="170" fontId="1"/></cellXfs>"#
            );
            let sheet = format!(
                r#"<cols><col min="1" max="1" width="{width}"/></cols><sheetData><row r="1"><c r="A1" s="1"><v>{v}</v></c></row></sheetData><pageSetup scale="{scale}"/>"#
            );
            let body = kit::with_plan(&kit::book(&sheet, &styles, ""), |w, p| {
                let mut out = Sheaf::default();
                let folio = Folio {
                    number: 1,
                    nth: 0,
                    total: 1,
                };
                let judge = Judge::new(Ground::new(&p.sheet));
                w.page(&mut out, p, &judge, &p.pages[0], folio);
                out.body
            });
            assert!(body.contains(&format!("\"{want}")), "{want}: {body}");
        }
    }
}
