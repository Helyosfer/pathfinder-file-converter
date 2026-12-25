//! ODF grafiği → `c:chartSpace`. Veri, grafiğin içinde saklanan tablodan okunur.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::rc::Rc;

use roxmltree::Node;

use super::shape::{fill, stroke};
use super::style::{Bag, Scope, Style, Styles};
use super::{esc, len, number, repeat};
use crate::xml::{real, NodeExt};

const MAX_CELLS: usize = 200_000;
const MAX_SERIES: usize = 255;

#[derive(Clone, Debug, Default)]
struct Cell {
    text: String,
    value: Option<f64>,
}

/// Grafiğin kendi veri tablosu.
#[derive(Default)]
struct Data {
    rows: Vec<Vec<Cell>>,
    /// Elektronik tablodaki adres → tablodaki yeri (satır, sütun).
    home: HashMap<String, (usize, usize)>,
    /// Bir aralığın başladığı hücreler.
    starts: HashSet<(usize, usize)>,
}

/// Hücre aralığı: ilk ve son satır, sütun.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    top: usize,
    left: usize,
    bottom: usize,
    right: usize,
}

/// `Sayfa.$A$1:.$A$5` → sayfa adı ve aralık.
fn address(a: &str) -> Option<(String, Range)> {
    let a = a.trim();
    let (first, last) = split_range(a);
    let cell = |s: &str| -> Option<(String, usize, usize)> {
        let dot = s.rfind('.')?;
        let sheet = s[..dot]
            .trim_start_matches('$')
            .trim_matches('\'')
            .replace("''", "'");
        let (mut row, mut col) = (0usize, 0usize);
        for b in s[dot + 1..].bytes().filter(|b| *b != b'$') {
            match b {
                b'A'..=b'Z' if row == 0 => {
                    col = col
                        .checked_mul(26)?
                        .checked_add(usize::from(b - b'A') + 1)?;
                }
                b'0'..=b'9' => row = row.checked_mul(10)?.checked_add(usize::from(b - b'0'))?,
                _ => return None,
            }
        }
        (row > 0 && col > 0 && row < 2_000_000 && col < 20_000).then(|| (sheet, row - 1, col - 1))
    };
    let (sheet, r0, c0) = cell(first)?;
    let (r1, c1) = match last {
        Some(l) => {
            let c = if l.contains('.') {
                cell(l)
            } else {
                cell(&format!(".{l}"))
            }?;
            (c.1, c.2)
        }
        None => (r0, c0),
    };
    (r1 >= r0 && c1 >= c0).then_some((
        sheet,
        Range {
            top: r0,
            left: c0,
            bottom: r1,
            right: c1,
        },
    ))
}

/// Tırnaklı sayfa adındaki iki nokta ayraç değildir.
fn split_range(a: &str) -> (&str, Option<&str>) {
    let mut quoted = false;
    for (i, c) in a.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            ':' if !quoted => return (&a[..i], Some(&a[i + 1..])),
            _ => {}
        }
    }
    (a, None)
}

impl Data {
    fn read(t: Option<Node>) -> Data {
        let mut d = Data::default();
        let Some(t) = t else { return d };
        let mut cells = 0;
        for r in t
            .descendants()
            .filter(|n| n.is_element() && n.local() == "table-row")
        {
            let mut row = vec![];
            for c in r
                .children()
                .filter(|n| matches!(n.local(), "table-cell" | "covered-table-cell"))
            {
                let text = c.kid("p").map(|p| {
                    p.descendants()
                        .filter(|n| n.is_text())
                        .filter_map(|n| n.text())
                        .collect::<String>()
                });
                let value = c.attr("value").and_then(real);
                if let Some(a) = c
                    .descendants()
                    .find(|n| n.is_element() && n.local() == "desc")
                    .and_then(|n| n.text())
                {
                    let at = (d.rows.len(), row.len());
                    d.home.insert(a.replace('$', ""), at);
                    d.starts.insert(at);
                }
                let n = repeat(c, "number-columns-repeated", 1024);
                for _ in 0..n {
                    cells += 1;
                    if cells > MAX_CELLS {
                        return d;
                    }
                    row.push(Cell {
                        text: text.clone().unwrap_or_default(),
                        value,
                    });
                }
            }
            d.rows.push(row);
        }
        d
    }

    /// `(row, col)`dan başlayarak aşağı ya da sağa, tablo ya da başka bir aralık başlayana dek kaç hücre var.
    fn run(&self, (row, col): (usize, usize), down: bool) -> usize {
        let next = |i: usize| {
            if down {
                (row + i, col)
            } else {
                (row, col + i)
            }
        };
        let has = |(y, x): (usize, usize)| self.rows.get(y).is_some_and(|r| x < r.len());
        1 + (1..)
            .map(next)
            .take_while(|p| has(*p) && !self.starts.contains(p))
            .count()
    }

    /// Adresteki hücreler, sırayla.
    fn cells(&self, a: &str) -> Option<Vec<Cell>> {
        let (sheet, r) = address(a)?;
        let (count, down) = if r.bottom > r.top {
            (r.bottom - r.top + 1, true)
        } else {
            (r.right - r.left + 1, r.right == r.left)
        };
        let mut count = count.min(MAX_CELLS);
        let (row, col, down) = if sheet == "local-table" || sheet.is_empty() {
            (r.top, r.left, down)
        } else {
            // Aralık grafiğin tablosunda bir sütun ya da bir satırdır; elektronik tablodaki yönünü
            // tutmayabilir. Gizli hücreler tabloya yazılmaz, aralık adresinden kısa olabilir.
            let at = *self.home.get(&a.replace('$', ""))?;
            let (below, right) = (self.run(at, true), self.run(at, false));
            let down = match (below >= count, right >= count) {
                (true, false) => true,
                (false, true) => false,
                _ => below >= right,
            };
            count = count.min(if down { below } else { right });
            (at.0, at.1, down)
        };
        Some(
            (0..count)
                .map(|i| {
                    let (y, x) = if down { (row + i, col) } else { (row, col + i) };
                    self.rows
                        .get(y)
                        .and_then(|r| r.get(x))
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        )
    }
}

/// `Sayfa.B2:.B9` → `'Sayfa'!$B$2:$B$9`: değerler elektronik tablodan okunur.
fn formula(a: &str) -> String {
    let Some((sheet, r)) = address(a) else {
        return String::new();
    };
    let col = |mut c: usize| {
        let mut out = vec![];
        loop {
            out.push(char::from(b'A' + (c % 26) as u8));
            if c < 26 {
                break;
            }
            c = c / 26 - 1;
        }
        out.iter().rev().collect::<String>()
    };
    format!(
        "'{}'!${}${}:${}${}",
        sheet.replace('\'', "''"),
        col(r.left),
        r.top + 1,
        col(r.right),
        r.bottom + 1
    )
}

struct Maker<'a> {
    st: Styles<'a>,
    data: Data,
    base: f64,
    base_family: Option<String>,
}

/// Grafik belgesinin kökü ve varsa ayrı biçem bölümü. Tanınmayan grafik `None`.
pub(crate) fn convert<'a>(root: Node<'a, 'a>, styles: Option<Node<'a, 'a>>) -> Option<String> {
    let c = root.kid("body")?.kid("chart")?.kid("chart")?;
    let plot = c.kid("plot-area")?;
    let st = Styles::load(root, styles);
    let look = st.resolve("chart", c.attr("style-name").unwrap_or(""), Scope::Body);
    let base = look.text.len("font-size").unwrap_or(10.0);
    let base_family = st.font(&look.text, "");
    let m = Maker {
        data: Data::read(c.kid("table")),
        base,
        base_family,
        st,
    };
    let size = (
        c.attr("width").and_then(len).unwrap_or(400.0).max(1.0),
        c.attr("height").and_then(len).unwrap_or(300.0).max(1.0),
    );
    let mut o = String::from("<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart>");
    let title: Vec<String> = [c.kid("title"), c.kid("subtitle")]
        .into_iter()
        .flatten()
        .filter_map(|t| m.title(t))
        .collect();
    if title.is_empty() {
        o.push_str("<c:autoTitleDeleted val=\"1\"/>");
    } else {
        let _ = write!(
            o,
            "<c:title><c:tx><c:rich>{}</c:rich></c:tx></c:title>",
            title.concat()
        );
    }
    o.push_str("<c:plotArea>");
    // LibreOffice eksenlerin arasındaki alanı da yazar.
    let region = plot.kid("coordinate-region");
    let at =
        |n: Node, k: &str, full: f64| n.attr(k).and_then(len).map(|v| (v / full).clamp(0.0, 1.0));
    if let Some((n, inner)) = region.map(|r| (r, true)).or(Some((plot, false))) {
        if let (Some(x), Some(y), Some(w), Some(h)) = (
            at(n, "x", size.0),
            at(n, "y", size.1),
            at(n, "width", size.0),
            at(n, "height", size.1),
        ) {
            let _ = write!(
                o,
                "<c:layout><c:manualLayout><c:layoutTarget val=\"{}\"/><c:x val=\"{x:.4}\"/><c:y val=\"{y:.4}\"/><c:w val=\"{w:.4}\"/><c:h val=\"{h:.4}\"/></c:manualLayout></c:layout>",
                if inner { "inner" } else { "outer" }
            );
        }
    }
    let kind = class(c.attr("class").unwrap_or("bar"));
    o += &m.groups(plot, kind, &m.own(plot).own)?;
    let wall = plot.kid("wall").map(|w| m.own(w));
    if let Some(w) = wall {
        let _ = write!(
            o,
            "<c:spPr>{}{}</c:spPr>",
            fill(&m.st, &w.own, Scope::Body),
            stroke(&m.st, &w.own, Scope::Body)
        );
    }
    o.push_str("</c:plotArea>");
    if let Some(l) = c.kid("legend") {
        let pos = match l.attr("legend-position") {
            Some("top") => "t",
            Some("bottom") => "b",
            Some("start") => "l",
            Some(p) if p.starts_with("top-") => "tr",
            _ => "r",
        };
        let s = m.own(l);
        let _ = write!(
            o,
            "<c:legend><c:legendPos val=\"{pos}\"/>{}</c:legend>",
            m.text(&s.text, "txPr")
        );
    }
    let _ = write!(
        o,
        "</c:chart><c:spPr>{}{}</c:spPr>{}</c:chartSpace>",
        fill(&m.st, &look.own, Scope::Body),
        stroke(&m.st, &look.own, Scope::Body),
        m.text(&look.text, "txPr")
    );
    Some(o)
}

fn class(c: &str) -> &str {
    c.rsplit(':').next().unwrap_or(c)
}

impl<'a> Maker<'a> {
    fn own(&self, n: Node<'a, 'a>) -> Rc<Style<'a>> {
        self.st
            .resolve("chart", n.attr("style-name").unwrap_or(""), Scope::Body)
    }

    /// Yazı biçimi (`a:defRPr`).
    fn run(&self, t: &Bag, tag: &str) -> String {
        let size = t.len("font-size").unwrap_or(self.base);
        let on = |k: &str, v: &str| u8::from(t.is(k, v));
        let mut o = format!(
            "<a:{tag} sz=\"{:.0}\" b=\"{}\" i=\"{}\">",
            size * 100.0,
            on("font-weight", "bold"),
            on("font-style", "italic")
        );
        let c = t.color("color").unwrap_or("000000".into());
        let _ = write!(o, "<a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill>");
        if let Some(f) = self.st.font(t, "").or_else(|| self.base_family.clone()) {
            let _ = write!(o, "<a:latin typeface=\"{}\"/>", esc(&f));
        }
        let _ = write!(o, "</a:{tag}>");
        o
    }

    fn text(&self, t: &Bag, tag: &str) -> String {
        format!(
            "<c:{tag}><a:p><a:pPr>{}</a:pPr></a:p></c:{tag}>",
            self.run(t, "defRPr")
        )
    }

    fn title(&self, t: Node<'a, 'a>) -> Option<String> {
        let s = self.own(t);
        let lines: Vec<String> = t
            .kids("p")
            .map(|p| {
                let text: String = p
                    .descendants()
                    .filter(|n| n.is_text())
                    .filter_map(|n| n.text())
                    .collect();
                format!(
                    "<a:p><a:r>{}<a:t>{}</a:t></a:r></a:p>",
                    self.run(&s.text, "rPr"),
                    esc(&text)
                )
            })
            .collect();
        let any = t
            .descendants()
            .any(|n| n.text().is_some_and(|t| !t.trim().is_empty()));
        any.then(|| lines.concat())
    }

    fn points(&self, cells: &[Cell], numbers: bool) -> String {
        let mut o = format!("<c:ptCount val=\"{}\"/>", cells.len());
        for (i, c) in cells.iter().enumerate() {
            let v = match (numbers, c.value) {
                (true, Some(v)) => v.to_string(),
                (true, None) => continue,
                _ if c.text.is_empty() => continue,
                _ => esc(&c.text).into_owned(),
            };
            let _ = write!(o, "<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>");
        }
        o
    }

    /// Sayı dizisi: grafiğin tablosundan, orada yoksa elektronik tablonun hücrelerinden.
    fn numbers(&self, a: &str, code: &str) -> String {
        match self.data.cells(a) {
            Some(c) => format!(
                "<c:numRef><c:numCache><c:formatCode>{}</c:formatCode>{}</c:numCache></c:numRef>",
                esc(code),
                self.points(&c, true)
            ),
            None => format!("<c:numRef><c:f>{}</c:f></c:numRef>", esc(&formula(a))),
        }
    }

    fn strings(&self, a: &str) -> String {
        match self.data.cells(a) {
            Some(c) => format!(
                "<c:strRef><c:strCache>{}</c:strCache></c:strRef>",
                self.points(&c, false)
            ),
            None => format!("<c:strRef><c:f>{}</c:f></c:strRef>", esc(&formula(a))),
        }
    }

    /// Grafiğin kendi tablosundaki `i`. serinin değerleri, adı ve kategorileri.
    fn implied(&self, i: usize, rows: bool) -> Option<[String; 3]> {
        let (tall, wide) = (
            self.data.rows.len(),
            self.data.rows.iter().map(Vec::len).max().unwrap_or(0),
        );
        let at = |row: usize, col: usize| {
            let mut c = col;
            let mut name = vec![];
            loop {
                name.push(char::from(b'A' + (c % 26) as u8));
                if c < 26 {
                    break;
                }
                c = c / 26 - 1;
            }
            format!("{}{}", name.iter().rev().collect::<String>(), row + 1)
        };
        let k = i + 1;
        let (count, line) = if rows { (tall, wide) } else { (wide, tall) };
        (k < count && line > 1).then(|| {
            let part = |k: usize| {
                let (a, b) = if rows {
                    (at(k, 1), at(k, line - 1))
                } else {
                    (at(1, k), at(line - 1, k))
                };
                format!("local-table.{a}:.{b}")
            };
            let name = if rows { at(k, 0) } else { at(0, k) };
            [part(k), format!("local-table.{name}"), part(0)]
        })
    }

    fn groups(&self, plot: Node<'a, 'a>, main: &'a str, look: &Bag<'a>) -> Option<String> {
        let axes: Vec<Node> = plot.kids("axis").collect();
        let cats = axes
            .iter()
            .find_map(|a| a.kid("categories")?.attr("cell-range-address"));
        // Aynı türde ve aynı eksendeki seriler bir gruptur.
        type Group<'x, 'a> = (&'x str, bool, Vec<(usize, Node<'a, 'a>)>);
        let mut groups: Vec<Group> = vec![];
        for (i, s) in plot.kids("series").take(MAX_SERIES).enumerate() {
            let kind = s.attr("class").map_or(main, class);
            let second = s.attr("attached-axis") == Some("secondary-y");
            match groups.iter_mut().find(|g| g.0 == kind && g.1 == second) {
                Some(g) => g.2.push((i, s)),
                None => groups.push((kind, second, vec![(i, s)])),
            }
        }
        let on = |k: &str| look.is(k, "true");
        let mut o = String::new();
        let two = groups.iter().any(|g| g.1);
        for (kind, second, list) in &groups {
            let tag = match *kind {
                "bar" | "gantt" => "barChart",
                "line" => "lineChart",
                "area" => "areaChart",
                "circle" => "pieChart",
                "ring" => "doughnutChart",
                "scatter" | "bubble" => "scatterChart",
                "radar" | "filled-radar" => "radarChart",
                "stock" => "stockChart",
                _ => return None,
            };
            let _ = write!(o, "<c:{tag}>");
            let lines = matches!(
                tag,
                "lineChart" | "scatterChart" | "radarChart" | "stockChart"
            );
            if tag == "barChart" {
                let dir = if on("vertical") { "bar" } else { "col" };
                let _ = write!(o, "<c:barDir val=\"{dir}\"/>");
            }
            let grouping = if on("percentage") {
                "percentStacked"
            } else if on("stacked") {
                "stacked"
            } else {
                "clustered"
            };
            let _ = write!(o, "<c:grouping val=\"{grouping}\"/>");
            let axis = axes.iter().find(|a| {
                a.attr("dimension") == Some("y")
                    && (a.attr("name").unwrap_or("").starts_with("secondary") == *second)
            });
            let axis = axis.map(|a| self.own(*a));
            for (i, s) in list {
                o += &self.series(*s, *i, cats, lines, tag, look);
            }
            if tag == "barChart" {
                let get = |k: &str, d: f64| {
                    axis.as_ref()
                        .and_then(|a| a.own.get(k))
                        .and_then(real)
                        .unwrap_or(d)
                };
                let _ = write!(
                    o,
                    "<c:gapWidth val=\"{:.0}\"/><c:overlap val=\"{:.0}\"/>",
                    get("gap-width", 100.0),
                    if grouping == "clustered" {
                        get("overlap", 0.0)
                    } else {
                        100.0
                    }
                );
            }
            if lines {
                o.push_str("<c:marker val=\"1\"/>");
            }
            if matches!(tag, "pieChart" | "doughnutChart") {
                // ODF açısı saat 3'ten, saat yönünün tersine; DrawingML 12'den, saat yönünde.
                let a = look.get("angle-offset").and_then(real).unwrap_or(90.0);
                let _ = write!(
                    o,
                    "<c:firstSliceAng val=\"{:.0}\"/><c:holeSize val=\"50\"/>",
                    (90.0 - a).rem_euclid(360.0)
                );
            }
            let id = if *second { (3, 4) } else { (1, 2) };
            let _ = write!(
                o,
                "<c:axId val=\"{}\"/><c:axId val=\"{}\"/></c:{tag}>",
                id.0, id.1
            );
        }
        if groups.is_empty() {
            return Some(o);
        }
        let first = groups[0].0;
        if matches!(first, "circle" | "ring") {
            return Some(o);
        }
        let flat = on("vertical");
        let scatter = matches!(first, "scatter" | "bubble");
        for second in [false, true] {
            if second && !two {
                continue;
            }
            for dim in ["x", "y"] {
                let found = axes.iter().find(|a| {
                    a.attr("dimension") == Some(dim)
                        && a.attr("name").unwrap_or("").starts_with("secondary") == second
                });
                o += &self.axis(found.copied(), dim, second, flat, scatter);
            }
        }
        Some(o)
    }

    fn axis(
        &self,
        n: Option<Node<'a, 'a>>,
        dim: &str,
        second: bool,
        flat: bool,
        scatter: bool,
    ) -> String {
        let value = dim == "y" || scatter;
        let tag = if value { "valAx" } else { "catAx" };
        let id = match (dim, second) {
            ("x", false) => 1,
            ("y", false) => 2,
            ("x", true) => 3,
            _ => 4,
        };
        let s = n.map(|n| self.own(n));
        let empty = Bag::default();
        let g = s.as_ref().map_or(&empty, |s| &s.own);
        let mut o = format!("<c:{tag}><c:axId val=\"{id}\"/><c:scaling>");
        let num = |k: &str| g.get(k).and_then(real);
        if g.is("logarithmic", "true") {
            o.push_str("<c:logBase val=\"10\"/>");
        }
        let _ = write!(
            o,
            "<c:orientation val=\"{}\"/>",
            if g.is("reverse-direction", "true") {
                "maxMin"
            } else {
                "minMax"
            }
        );
        for (k, t) in [("minimum", "min"), ("maximum", "max")] {
            if let Some(v) = num(k) {
                let _ = write!(o, "<c:{t} val=\"{v}\"/>");
            }
        }
        let hidden = n.is_none() || g.is("visible", "false");
        let side = match (dim == "x", flat, second) {
            (true, false, _) | (false, true, false) => "b",
            (false, true, true) => "t",
            (_, _, true) => "r",
            _ => "l",
        };
        let _ = write!(
            o,
            "</c:scaling><c:delete val=\"{}\"/><c:axPos val=\"{side}\"/>",
            u8::from(hidden)
        );
        if let Some(n) = n {
            let grid = n
                .kids("grid")
                .find(|g| g.attr("class").is_none_or(|c| c.ends_with("major")));
            if let Some(g) = grid {
                let s = self.own(g);
                // Rengi yazılı ama türü yazılı olmayan kılavuz düz çizgidir.
                let mut b = s.own.clone();
                if b.get("stroke").is_none() {
                    b.set("stroke", "solid");
                }
                let _ = write!(
                    o,
                    "<c:majorGridlines><c:spPr>{}</c:spPr></c:majorGridlines>",
                    stroke(&self.st, &b, Scope::Body)
                );
            }
            if let Some(t) = n.kid("title").and_then(|t| self.title(t)) {
                let _ = write!(o, "<c:title><c:tx><c:rich>{t}</c:rich></c:tx></c:title>");
            }
        }
        if let Some(c) = s
            .as_ref()
            .and_then(|s| s.number)
            .and_then(|d| number::code(&self.st, d, Scope::Body))
        {
            let linked = g.is("link-data-style-to-source", "true") && !value;
            let _ = write!(
                o,
                "<c:numFmt formatCode=\"{}\" sourceLinked=\"{}\"/>",
                esc(&c),
                u8::from(linked)
            );
        }
        let label = !g.is("display-label", "false");
        let low = g
            .get("axis-label-position")
            .is_some_and(|p| p.starts_with("outside"));
        let _ = write!(
            o,
            "<c:tickLblPos val=\"{}\"/>",
            match (label, low) {
                (false, _) => "none",
                (_, true) => "low",
                _ => "nextTo",
            }
        );
        let mut b = g.clone();
        if b.get("stroke").is_none() {
            b.set("stroke", "solid");
        }
        let _ = write!(o, "<c:spPr>{}</c:spPr>", stroke(&self.st, &b, Scope::Body));
        if let Some(s) = &s {
            o += &self.text(&s.text, "txPr");
        }
        if second {
            o.push_str("<c:crosses val=\"max\"/>");
        }
        if let Some(u) = num("interval-major").filter(|u| *u > 0.0) {
            let _ = write!(o, "<c:majorUnit val=\"{u}\"/>");
        }
        o + &format!("</c:{tag}>")
    }

    fn series(
        &self,
        s: Node<'a, 'a>,
        i: usize,
        cats: Option<&str>,
        lines: bool,
        tag: &str,
        plot: &Bag<'a>,
    ) -> String {
        let st = self.own(s);
        let g = &st.own;
        let code = st
            .number
            .and_then(|d| number::code(&self.st, d, Scope::Body))
            .unwrap_or("General".into());
        // Eski belgelerde serinin adresi yazılmaz: sıradaki satır ya da sütundur.
        let implied = s
            .attr("values-cell-range-address")
            .is_none()
            .then(|| self.implied(i, plot.is("series-source", "rows")))
            .flatten();
        let cats = implied.as_ref().map_or(cats, |m| Some(m[2].as_str()));
        let mut o = format!("<c:ser><c:idx val=\"{i}\"/>");
        if let Some(l) = s
            .attr("label-cell-address")
            .or(implied.as_ref().map(|m| m[1].as_str()))
        {
            // Birden çok hücre bir araya getirilir.
            let _ = write!(o, "<c:tx>{}</c:tx>", self.strings(l));
        } else if let Some(t) = s.attr("label-string") {
            let _ = write!(o, "<c:tx><c:v>{}</c:v></c:tx>", esc(t));
        }
        let look = |g: &Bag| {
            let mut b = g.clone();
            if lines && tag != "radarChart" && b.get("stroke").is_none() {
                b.set("stroke", "solid");
            }
            format!(
                "{}{}",
                series_fill(&self.st, g),
                stroke(&self.st, &b, Scope::Body)
            )
        };
        let _ = write!(o, "<c:spPr>{}</c:spPr>", look(g));
        if lines {
            let symbol = g
                .get("symbol-type")
                .or_else(|| plot.get("symbol-type"))
                .unwrap_or("none");
            let _ = write!(
                o,
                "<c:marker><c:symbol val=\"{}\"/></c:marker>",
                if symbol == "none" { "none" } else { "auto" }
            );
        }
        // Dilimlerin kendi renkleri.
        let mut k = 0;
        for p in s.kids("data-point") {
            let n = repeat(p, "repeated", 100_000);
            if p.attr("style-name").is_some() {
                let own = self.own(p);
                for j in 0..n.min(2000) {
                    let _ = write!(
                        o,
                        "<c:dPt><c:idx val=\"{}\"/><c:spPr>{}</c:spPr></c:dPt>",
                        k + j,
                        look(&own.own)
                    );
                }
            }
            k += n;
        }
        let show = g.get("data-label-number").unwrap_or("none");
        let words = g.is("data-label-text", "true");
        if show != "none" || words {
            let _ = write!(
                o,
                "<c:dLbls>{}<c:showVal val=\"{}\"/><c:showPercent val=\"{}\"/><c:showCatName val=\"{}\"/></c:dLbls>",
                self.text(&st.text, "txPr"),
                u8::from(show.contains("value")),
                u8::from(show.contains("percentage")),
                u8::from(words)
            );
        }
        let values = s
            .attr("values-cell-range-address")
            .or(implied.as_ref().map(|m| m[0].as_str()))
            .unwrap_or("");
        let domain = s.kid("domain").and_then(|d| d.attr("cell-range-address"));
        if tag == "scatterChart" {
            if let Some(d) = domain {
                let _ = write!(o, "<c:xVal>{}</c:xVal>", self.numbers(d, "General"));
            } else if let Some(c) = cats {
                let _ = write!(o, "<c:xVal>{}</c:xVal>", self.numbers(c, "General"));
            }
            let _ = write!(o, "<c:yVal>{}</c:yVal>", self.numbers(values, &code));
        } else {
            if let Some(c) = cats {
                let _ = write!(o, "<c:cat>{}</c:cat>", self.strings(c));
            }
            let _ = write!(o, "<c:val>{}</c:val>", self.numbers(values, &code));
        }
        o + "</c:ser>"
    }
}

/// Serinin dolgusu; türü yazılmamış ama rengi yazılı dolgu düzdür.
fn series_fill(st: &Styles, g: &Bag) -> String {
    let mut b = g.clone();
    if b.get("fill").is_none() && b.get("fill-color").is_some() {
        b.set("fill", "solid");
    }
    // Resimle doldurulan sütun görünmez olmasın: kendiliğinden rengi alır.
    let picture = b.is("fill", "bitmap") && b.get("fill-color").is_none();
    if b.get("fill").is_none() || picture {
        return String::new();
    }
    fill(st, &b, Scope::Body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    #[test]
    fn addresses_are_read_and_turned_into_formulas() {
        let r = |top, left, bottom, right| Range {
            top,
            left,
            bottom,
            right,
        };
        assert_eq!(
            address("local-table.$B$2:.$B$5"),
            Some(("local-table".into(), r(1, 1, 4, 1)))
        );
        assert_eq!(
            address("$'Bir: Sayfa''sı'.A1:B2"),
            Some(("Bir: Sayfa'sı".into(), r(0, 0, 1, 1)))
        );
        for bad in [
            "",
            "A1",
            ".",
            "S.A",
            "S.1",
            "S.B5:.B2",
            "S.A99999999999999999999",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
        assert_eq!(formula("S.$AA$3:.$AB$4"), "'S'!$AA$3:$AB$4");
    }

    #[test]
    fn a_bar_chart_keeps_data_titles_and_colours() {
        let doc = parse(
            r##"<document-content><automatic-styles><style name="c1" family="chart"><graphic-properties fill="none" stroke="none"/><text-properties font-size="9pt"/></style>
            <style name="c2" family="chart"><graphic-properties fill-color="#004586"/></style></automatic-styles>
            <body><chart><chart class="chart:bar" width="8cm" height="6cm" style-name="c1"><title><p>Satış &amp; kâr</p></title><legend legend-position="bottom"/>
            <plot-area><axis dimension="x" name="primary-x"><categories cell-range-address="local-table.$A$2:.$A$3"/></axis><axis dimension="y" name="primary-y"><grid class="major"/></axis>
            <series style-name="c2" values-cell-range-address="local-table.$B$2:.$B$3" label-cell-address="local-table.$B$1"/></plot-area>
            <table name="local-table"><table-row><table-cell/><table-cell><p>2025</p></table-cell></table-row>
            <table-row><table-cell><p>Ocak</p></table-cell><table-cell value="4.5"><p>4,5</p></table-cell></table-row>
            <table-row><table-cell><p>Şubat</p></table-cell><table-cell value="6"><p>6</p></table-cell></table-row></table></chart></chart></body></document-content>"##,
        )
        .unwrap();
        let x = convert(doc.root_element(), None).unwrap();
        parse(&x).unwrap();
        for want in [
            "<c:barDir val=\"col\"/>",
            "Satış &amp; kâr",
            "<c:pt idx=\"1\"><c:v>Şubat</c:v></c:pt>",
            "<c:pt idx=\"0\"><c:v>4.5</c:v></c:pt>",
            "<c:legendPos val=\"b\"/>",
            "004586",
            "<c:v>2025</c:v>",
        ] {
            assert!(x.contains(want), "{want} yok: {x}");
        }
    }

    /// LibreOffice grafiğin verisini sütun sütun da satır satır da yazar; yönü tablo söyler.
    #[test]
    fn a_range_is_a_row_or_a_column_of_the_table() {
        let cell = |v: &str, a: &str| {
            let a = match a {
                "" => String::new(),
                a => format!("<g><desc>S.{a}</desc></g>"),
            };
            match v.parse::<f64>() {
                Ok(_) => format!("<table-cell value=\"{v}\"><p>{v}</p>{a}</table-cell>"),
                Err(_) => format!("<table-cell><p>{v}</p>{a}</table-cell>"),
            }
        };
        let table = |rows: &[&[(&str, &str)]]| {
            let rows: String = rows
                .iter()
                .map(|r| {
                    let r: String = r.iter().map(|(v, a)| cell(v, a)).collect();
                    format!("<table-row>{r}</table-row>")
                })
                .collect();
            format!("<table>{rows}</table>")
        };
        let read = |x: &str, a: &str| -> Vec<String> {
            let doc = parse(x).unwrap();
            let c = Data::read(Some(doc.root_element())).cells(a).unwrap();
            c.into_iter().map(|c| c.text).collect()
        };
        let across = table(&[
            &[("", ""), ("Q1", "C1:S.E1"), ("Q2", ""), ("Q3", "")],
            &[("Gelir", "B2"), ("10", "C2:S.E2"), ("11", ""), ("12", "")],
            &[("Gider", "B3"), ("20", "C3:S.E3"), ("21", ""), ("22", "")],
        ]);
        assert_eq!(read(&across, "S.C1:S.E1"), ["Q1", "Q2", "Q3"]);
        assert_eq!(read(&across, "S.C2:S.E2"), ["10", "11", "12"]);
        assert_eq!(read(&across, "S.$C$3:S.$E$3"), ["20", "21", "22"]);
        assert_eq!(read(&across, "S.B3"), ["Gider"]);
        // Elektronik tabloda yan yana duran veri, grafiğin tablosunda sütun olabilir.
        let down = table(&[
            &[("", ""), ("Gelir", "B2"), ("Gider", "B3")],
            &[("Q1", "C1:S.E1"), ("10", "C2:S.E2"), ("20", "C3:S.E3")],
            &[("Q2", ""), ("11", ""), ("21", "")],
            &[("Q3", ""), ("12", ""), ("22", "")],
        ]);
        assert_eq!(read(&down, "S.C1:S.E1"), ["Q1", "Q2", "Q3"]);
        assert_eq!(read(&down, "S.C2:S.E2"), ["10", "11", "12"]);
        assert_eq!(read(&down, "S.C3:S.E3"), ["20", "21", "22"]);
        // Aralığın iki satırı gizli.
        let short = table(&[
            &[("", ""), ("Gelir", "B1")],
            &[("a", "A2:S.A5"), ("1", "B2:S.B5")],
            &[("b", ""), ("2", "")],
        ]);
        assert_eq!(read(&short, "S.B2:S.B5"), ["1", "2"]);
    }

    /// Eski belgelerde seriler adres taşımaz; satır düzeninde her satır bir seridir.
    #[test]
    fn series_without_addresses_follow_the_table() {
        let row = |a: &str, v: [u8; 2]| {
            format!(
                "<table-row><table-cell><p>{a}</p></table-cell><table-cell value=\"{}\"><p>{0}</p></table-cell><table-cell value=\"{}\"><p>{1}</p></table-cell></table-row>",
                v[0], v[1]
            )
        };
        let xml = |rows: &str| {
            format!(
                "<document-content><automatic-styles><style name=\"p\" family=\"chart\"><chart-properties {rows}/></style></automatic-styles><body><chart><chart class=\"chart:line\"><plot-area style-name=\"p\"><axis dimension=\"x\"><categories cell-range-address=\"local-table.A2:.A13\"/></axis><series/><series/></plot-area><table name=\"local-table\">{}{}{}</table></chart></chart></body></document-content>",
                row("", [1, 2]), row("Gelir", [30, 40]), row("Gider", [50, 60])
            )
        };
        let get = |rows: &str| {
            let x = xml(rows);
            convert(parse(&x).unwrap().root_element(), None).unwrap()
        };
        let one = |n: &str, v: [u8; 2]| {
            format!(
                "<c:v>{n}</c:v></c:pt></c:strCache></c:strRef></c:tx>|{}|{}",
                v[0], v[1]
            )
        };
        for (rows, want) in [
            ("series-source=\"rows\"", one("Gelir", [30, 40])),
            ("", one("1", [30, 50])),
        ] {
            let x = get(rows);
            for part in want.split('|') {
                assert!(x.contains(part), "{part} yok: {x}");
            }
        }
    }
}
