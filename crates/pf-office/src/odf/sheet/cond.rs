//! Koşullu biçimler. Kurallar Excel'in yazımına çevrilir ve onun hesaplayıcısıyla sınanır; tutan
//! kuralın adı değil sırası döner, biçemi buradadır.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::rc::Rc;

use roxmltree::Node;

use super::look::{Look, Op};
use super::read::{address, area};
use super::{letters, Area, Sheet};
use crate::odf::esc;
use crate::warning::{Warning, Warnings};
use crate::xlsx::formula::Ground;
use crate::xlsx::styles::{Palette, Styles as Dxfs};
use crate::xlsx::{cond, Cell, Row, Shared, Sheet as Values, Value};
use crate::xml::{real, NodeExt};
use crate::OfficeError;

/// Bir sayfada en çok kural.
const MAX_RULES: usize = 2000;
/// Hesaplayıcıya verilen en çok hücre ve satır: yinelenen hücreler ona tek tek yazılır.
const MAX_VALUES: usize = 1_000_000;
const MAX_VALUE_ROWS: usize = 200_000;

/// Sayfanın kuralları, `conditionalFormatting` yazımında.
#[derive(Default, Debug)]
pub(crate) struct Rules {
    xml: String,
    /// Kuralın uyguladığı hücre biçemi; sırası renk kılığında hesaplayıcıdan geri gelir.
    names: Vec<String>,
    /// Veri çubukları; LibreOffice'inkiler eksi değerleri de gösterir, burada hesaplanır.
    bars: Vec<(Vec<Area>, Bar)>,
}

impl Rules {
    pub fn is_empty(&self) -> bool {
        self.xml.is_empty() && self.bars.is_empty()
    }

    fn add(&mut self, areas: &[Area], rules: &str) {
        let list: Vec<String> = areas.iter().map(reference).collect();
        let _ = write!(
            self.xml,
            "<conditionalFormatting sqref=\"{}\">{rules}</conditionalFormatting>",
            list.join(" ")
        );
    }

    /// Kuralın uyguladığı biçem ve önceliği.
    fn style(&mut self, name: &str) -> String {
        self.names.push(name.to_owned());
        let n = self.names.len();
        format!("dxfId=\"{}\" priority=\"{n}\"", n - 1)
    }
}

fn reference(a: &Area) -> String {
    format!(
        "{}{}:{}{}",
        letters(a.left),
        a.top + 1,
        letters(a.right),
        a.bottom + 1
    )
}

/// `calcext:conditional-formats`.
pub(super) fn read(root: Node, sh: &mut Sheet, warn: &mut Warnings) {
    for f in root
        .descendants()
        .filter(|n| n.is_element() && n.local() == "conditional-format")
    {
        let mut quoted = false;
        let areas: Vec<Area> = f
            .attr("target-range-address")
            .unwrap_or("")
            .split(|c: char| {
                quoted ^= c == '\'';
                c.is_whitespace() && !quoted
            })
            .filter_map(|p| Some(area(p)?.1))
            .take(500)
            .collect();
        let (Some(top), Some(left)) = (
            areas.iter().map(|a| a.top).min(),
            areas.iter().map(|a| a.left).min(),
        ) else {
            continue;
        };
        let mut xml = String::new();
        for r in f.children().filter(Node::is_element) {
            if sh.rules.names.len() >= MAX_RULES {
                warn.add(Warning::ConditionalFormatting);
                break;
            }
            let made = match r.local() {
                "condition" => {
                    let base = r
                        .attr("base-cell-address")
                        .and_then(address)
                        .map_or((top, left), |a| a.1);
                    let shift = (
                        i64::from(top) - i64::from(base.0),
                        i64::from(left) - i64::from(base.1),
                    );
                    condition(r.attr("value").unwrap_or(""), shift).map(|(kind, body)| {
                        let s = sh.rules.style(r.attr("apply-style-name").unwrap_or(""));
                        // Bir biçimdeki koşullardan yalnız ilk tutan uygulanır.
                        format!("<cfRule {kind} {s} stopIfTrue=\"1\">{body}</cfRule>")
                    })
                }
                "color-scale" => scale(r),
                "data-bar" => Bar::read(r).map(|b| {
                    sh.rules.bars.push((areas.clone(), b));
                    String::new()
                }),
                _ => None,
            };
            match made {
                Some(m) => xml += &m,
                None => warn.add(Warning::ConditionalFormatting),
            }
        }
        if !xml.is_empty() {
            sh.rules.add(&areas, &xml);
        }
    }
}

/// Hücre biçemindeki koşullar (`style:map`): bu biçemi taşıyan hücrelerde geçerlidir.
fn mapped(l: &Look) -> (Rules, bool) {
    let mut out = Rules::default();
    let mut all = true;
    for m in l.style.maps.iter().take(100) {
        let base = m
            .attr("base-cell-address")
            .and_then(address)
            .map_or((0, 0), |a| a.1);
        let Some((kind, body)) = condition(m.attr("condition").unwrap_or(""), (0, 0)) else {
            all = false;
            continue;
        };
        let s = out.style(m.attr("apply-style-name").unwrap_or(""));
        let area = Area {
            top: base.0,
            left: base.1,
            bottom: super::MAX_ROW - 1,
            right: super::MAX_COL - 1,
        };
        out.add(
            &[area],
            &format!("<cfRule {kind} {s} stopIfTrue=\"1\">{body}</cfRule>"),
        );
    }
    (out, all)
}

/// Koşul → `cfRule` öznitelikleri ve içi. `shift`: göreli adreslerin kayması.
fn condition(t: &str, shift: (i64, i64)) -> Option<(String, String)> {
    let t = t.trim();
    // Eski yazım: `cell-content()>5`, `cell-content-is-between(1,5)`, `is-true-formula(…)`.
    let t = t
        .strip_prefix("cell-content()")
        .or_else(|| t.strip_prefix("cell_content()"))
        .unwrap_or(t)
        .trim_start();
    let cell = |op: &str, f: &[String]| {
        let body = f
            .iter()
            .map(|f| format!("<formula>{}</formula>", esc(f)))
            .collect();
        Some((format!("type=\"cellIs\" operator=\"{op}\""), body))
    };
    if let Some((op, rest)) = Op::read(t) {
        let op = match op {
            Op::Less => "lessThan",
            Op::LessEqual => "lessThanOrEqual",
            Op::More => "greaterThan",
            Op::MoreEqual => "greaterThanOrEqual",
            Op::Equal => "equal",
            Op::Other => "notEqual",
        };
        return cell(op, &[formula(rest, shift)?]);
    }
    let (name, inner) = match t.split_once('(') {
        Some((n, r)) => (n.trim(), r.strip_suffix(')')?),
        None => (t, ""),
    };
    let plain = |k: &str| Some((k.to_owned(), String::new()));
    let text = |k: &str| {
        // Yalnız düz yazı; formülle verilen anlaşılmaz.
        let q = inner.trim().strip_prefix('"')?.strip_suffix('"')?;
        let q = q.replace("\"\"", "\"");
        Some((format!("type=\"{k}\" text=\"{}\"", esc(&q)), String::new()))
    };
    let top = |rest: &str| {
        let n: u32 = inner.trim().parse().ok()?;
        Some((format!("type=\"top10\" rank=\"{n}\"{rest}"), String::new()))
    };
    match name {
        "between" | "not-between" | "cell-content-is-between" | "cell-content-is-not-between" => {
            let i = split(inner)?;
            let two = [
                formula(&inner[..i], shift)?,
                formula(&inner[i + 1..], shift)?,
            ];
            let op = if name.contains("not") {
                "notBetween"
            } else {
                "between"
            };
            cell(op, &two)
        }
        "formula-is" | "is-true-formula" => Some((
            "type=\"expression\"".into(),
            format!("<formula>{}</formula>", esc(&formula(inner, shift)?)),
        )),
        "duplicate" => plain("type=\"duplicateValues\""),
        "unique" => plain("type=\"uniqueValues\""),
        "begins-with" => text("beginsWith"),
        "ends-with" => text("endsWith"),
        "contains-text" => text("containsText"),
        "not-contains-text" => text("notContainsText"),
        "is-error" => plain("type=\"containsErrors\""),
        "is-no-error" => plain("type=\"notContainsErrors\""),
        "top-elements" => top(""),
        "bottom-elements" => top(" bottom=\"1\""),
        "top-percent" => top(" percent=\"1\""),
        "bottom-percent" => top(" percent=\"1\" bottom=\"1\""),
        "above-average" => plain("type=\"aboveAverage\""),
        "below-average" => plain("type=\"aboveAverage\" aboveAverage=\"0\""),
        "above-equal-average" => plain("type=\"aboveAverage\" equalAverage=\"1\""),
        "below-equal-average" => {
            plain("type=\"aboveAverage\" aboveAverage=\"0\" equalAverage=\"1\"")
        }
        _ => None,
    }
}

/// İki bağımsız değişkenin arasındaki virgülün yeri.
fn split(t: &str) -> Option<usize> {
    let (mut depth, mut quoted) = (0i32, false);
    t.char_indices().find_map(|(i, c)| {
        match c {
            '"' => quoted = !quoted,
            '(' | '[' if !quoted => depth += 1,
            ')' | ']' if !quoted => depth -= 1,
            ',' | ';' if !quoted && depth == 0 => return Some(i),
            _ => {}
        }
        None
    })
}

/// OpenFormula → Excel yazımı: `[.$A1]` → `$A1`. Başka sayfaya bakan formül çevrilmez.
fn formula(t: &str, shift: (i64, i64)) -> Option<String> {
    let t = t.trim();
    let t = t.strip_prefix("of:").unwrap_or(t);
    let mut out = String::new();
    let mut quoted = false;
    let mut rest = t.strip_prefix('=').unwrap_or(t);
    while let Some(c) = rest.chars().next() {
        if c == '"' {
            quoted = !quoted;
        }
        if c != '[' || quoted {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let end = rest.find(']')?;
        let parts: Vec<String> = rest[1..end]
            .split(':')
            .map(|p| moved(p.strip_prefix('.')?, shift))
            .collect::<Option<_>>()?;
        out += &parts.join(":");
        rest = &rest[end + 1..];
    }
    Some(out)
}

/// Göreli satır ve sütun kaydırılır.
fn moved(a: &str, shift: (i64, i64)) -> Option<String> {
    let whole = format!(".{a}");
    let (_, (row, col), rest) = address(&whole)?;
    if !rest.is_empty() {
        return None;
    }
    let fixed = (a.trim_start_matches('$').contains('$'), a.starts_with('$'));
    let go = |v: u32, by: i64, fixed: bool| {
        u32::try_from(i64::from(v) + if fixed { 0 } else { by }).ok()
    };
    let (row, col) = (go(row, shift.0, fixed.0)?, go(col, shift.1, fixed.1)?);
    let mark = |on: bool| if on { "$" } else { "" };
    Some(format!(
        "{}{}{}{}",
        mark(fixed.1),
        letters(col),
        mark(fixed.0),
        row + 1
    ))
}

fn point(n: Node) -> Option<String> {
    let kind = match n.attr("type")? {
        "minimum" | "auto-minimum" => "min",
        "maximum" | "auto-maximum" => "max",
        "number" => "num",
        "percent" => "percent",
        "percentile" => "percentile",
        _ => return None,
    };
    let v = n.attr("value").unwrap_or("0");
    Some(format!("<cfvo type=\"{kind}\" val=\"{}\"/>", esc(v)))
}

fn paint(v: Option<&str>) -> Option<String> {
    Some(format!("<color rgb=\"FF{}\"/>", crate::odf::color(v?)?))
}

fn scale(n: Node) -> Option<String> {
    let mut points = String::new();
    let mut colors = String::new();
    for e in n.kids("color-scale-entry") {
        points += &point(e)?;
        colors += &paint(e.attr("color"))?;
    }
    Some(format!(
        "<cfRule type=\"colorScale\"><colorScale>{points}{colors}</colorScale></cfRule>"
    ))
}

/// Veri çubuğunun ucu.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Limit {
    /// En küçük ya da en büyük değer; sıfırı da kapsar.
    Auto,
    /// En küçük ya da en büyük değer.
    Edge,
    Number(f64),
    /// İki uç arasının yüzdesi.
    Percent(f64),
    Percentile(f64),
}

impl Limit {
    fn read(n: Node, edge: &str) -> Option<Limit> {
        let kind = n.attr("type")?;
        let v = n.attr("value").and_then(real).unwrap_or(0.0);
        Some(match kind {
            "number" => Limit::Number(v),
            "percent" => Limit::Percent(v.clamp(0.0, 100.0)),
            "percentile" => Limit::Percentile(v.clamp(0.0, 100.0)),
            k if k.strip_prefix("auto-") == Some(edge) => Limit::Auto,
            k if k == edge => Limit::Edge,
            _ => return None,
        })
    }

    /// `v`: sıralı değerler; `edge`: bu ucun değeri.
    fn at(self, v: &[f64], edge: f64) -> f64 {
        let (low, high) = (v[0], v[v.len() - 1]);
        match self {
            Limit::Auto | Limit::Edge => edge,
            Limit::Number(n) => n,
            Limit::Percent(p) => low + (high - low) * p / 100.0,
            Limit::Percentile(p) => {
                let at = p / 100.0 * (v.len() - 1) as f64;
                let i = at as usize;
                let next = v[(i + 1).min(v.len() - 1)];
                v[i] + (next - v[i]) * (at - i as f64)
            }
        }
    }
}

/// Sıfır çizgisinin yeri.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Axis {
    Auto,
    Middle,
    None,
}

/// `calcext:data-bar`.
#[derive(Clone, Debug)]
struct Bar {
    low: Limit,
    high: Limit,
    /// Artı ve eksi değerlerin rengi.
    colors: [String; 2],
    axis: Axis,
    /// En kısa ve en uzun çubuk; yalnız eksensiz çubukta.
    lengths: (f64, f64),
    fades: bool,
    value: bool,
}

/// Hücredeki çubuk; yerler hücrenin genişliğine oranla.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Drawn {
    pub from: f64,
    pub to: f64,
    pub color: String,
    /// Sıfırdan uca doğru beyaza döner.
    pub fades: bool,
    /// Sıfırın soluna uzanır.
    pub back: bool,
    /// Çizilecek sıfır çizgisi.
    pub zero: Option<f64>,
    /// Hücrenin yazısı da gösterilir.
    pub value: bool,
}

impl Bar {
    fn read(n: Node) -> Option<Bar> {
        let entries = n.kids("formatting-entry").chain(n.kids("data-bar-entry"));
        let points: Vec<Node> = entries.collect();
        let [low, high] = points[..] else {
            return None;
        };
        let color = |k: &str| n.attr(k).and_then(crate::odf::color);
        let positive = color("positive-color")?;
        let length = |k: &str, unsaid: f64| {
            let v = n.attr(k).and_then(real).unwrap_or(unsaid);
            v.clamp(0.0, 100.0) / 100.0
        };
        Some(Bar {
            low: Limit::read(low, "minimum")?,
            high: Limit::read(high, "maximum")?,
            colors: [
                positive.clone(),
                color("negative-color").unwrap_or(positive),
            ],
            axis: match n.attr("axis-position") {
                Some("middle") => Axis::Middle,
                Some("none") => Axis::None,
                _ => Axis::Auto,
            },
            lengths: (length("min-length", 0.0), length("max-length", 100.0)),
            fades: n.attr("gradient") != Some("false"),
            value: n.attr("show-value") != Some("false"),
        })
    }

    /// Alandaki değerlere göre iki uç.
    fn ends(&self, sorted: &[f64]) -> (f64, f64) {
        let (first, last) = (sorted[0], sorted[sorted.len() - 1]);
        let mut low = self.low.at(sorted, first);
        let mut high = self.high.at(sorted, last);
        // Eksenli çubuk sıfırdan başlar.
        if self.axis != Axis::None {
            if self.low == Limit::Auto {
                low = low.min(0.0);
            }
            if self.high == Limit::Auto {
                high = high.max(0.0);
            }
        }
        (low, high)
    }

    /// LibreOffice'in hesabı (`ScDataBarFormat`), oran olarak.
    fn draw(&self, v: f64, (low, high): (f64, f64)) -> Option<Drawn> {
        let share = |a: f64, b: f64| {
            if b == 0.0 {
                0.0
            } else {
                (a / b).clamp(0.0, 1.0)
            }
        };
        let done = |from: f64, to: f64, zero: Option<f64>, back: bool| {
            // Boş çubuk da yazıyı gizleyebilir.
            (to - from > 0.001 || !self.value).then(|| Drawn {
                from,
                to,
                color: self.colors[usize::from(v < 0.0)].clone(),
                fades: self.fades,
                back,
                zero: zero.filter(|z| *z > 0.0 && *z < 1.0),
                value: self.value,
            })
        };
        if self.axis == Axis::None {
            let (short, long) = self.lengths;
            let t = share(v - low, high - low);
            return done(0.0, short + (long - short) * t, None, false);
        }
        let zero = match self.axis {
            Axis::Middle => 0.5,
            _ if low < 0.0 && high <= 0.0 => 1.0,
            _ if low >= 0.0 => 0.0,
            _ => share(-low, high - low),
        };
        if v < 0.0 && low < 0.0 {
            let near = high.min(0.0);
            done(
                zero - zero * share(near - v, near - low),
                zero,
                Some(zero),
                true,
            )
        } else {
            let near = low.max(0.0);
            let t = share(v - near, high - near);
            done(zero, zero + (1.0 - zero) * t, Some(zero), false)
        }
    }
}

/// Alanlardaki sayılar, sıralı. Yinelenen hücre ağırlığınca, ama sınırlı sayılır.
fn numbers(sh: &Sheet, areas: &[Area]) -> Vec<f64> {
    let mut out = vec![];
    for a in areas {
        let i = sh.rows.partition_point(|r| r.last < a.top);
        for r in sh.rows[i..].iter().take_while(|r| r.first <= a.bottom) {
            let tall = r.last.min(a.bottom) - r.first.max(a.top) + 1;
            let k = r.cells.partition_point(|c| c.last < a.left);
            for c in r.cells[k..].iter().take_while(|c| c.first <= a.right) {
                let wide = c.last.min(a.right) - c.first.max(a.left) + 1;
                let Some(v) = c.value.filter(|_| !c.covered) else {
                    continue;
                };
                let n = (tall as usize).saturating_mul(wide as usize).min(1000);
                if out.len() + n > MAX_VALUES {
                    return out;
                }
                out.extend(std::iter::repeat_n(v, n));
            }
        }
    }
    out.sort_by(f64::total_cmp);
    out
}

/// Hücreye düşen biçim.
#[derive(Default, Debug)]
pub(super) struct Hit {
    pub style: Option<String>,
    pub fill: Option<String>,
    pub bar: Option<Drawn>,
}

/// Hesaplanmaya hazır kurallar; `look`: yalnız bu biçemi taşıyan hücrelerde.
struct Ready {
    look: Option<*const ()>,
    rules: Vec<cond::Rule>,
    names: Vec<String>,
}

#[derive(Default)]
pub(super) struct Prepared {
    values: Values,
    sets: Vec<Ready>,
    /// Veri çubukları ve iki ucu.
    bars: Vec<(Vec<Area>, Bar, (f64, f64))>,
    /// Anlaşılmayan kural var.
    unclear: bool,
}

fn id(l: &Rc<Look>) -> *const () {
    Rc::as_ptr(l).cast()
}

impl Prepared {
    pub fn new(sh: &Sheet) -> Result<Self, OfficeError> {
        let mut looks = vec![];
        let mut seen = HashSet::new();
        for c in sh.rows.iter().flat_map(|r| &r.cells) {
            if !c.look.style.maps.is_empty() && seen.insert(id(&c.look)) {
                looks.push(&c.look);
            }
        }
        let mut out = Prepared::default();
        if looks.is_empty() && sh.rules.is_empty() {
            return Ok(out);
        }
        for (areas, b) in &sh.rules.bars {
            let v = numbers(sh, areas);
            if !v.is_empty() {
                let ends = b.ends(&v);
                out.bars.push((areas.clone(), b.clone(), ends));
            }
        }
        if looks.is_empty() && sh.rules.xml.is_empty() {
            return Ok(out);
        }
        (out.values, out.unclear) = values(sh);
        if !sh.rules.xml.is_empty() {
            out.add(&sh.rules, None)?;
        }
        for l in looks {
            let (r, all) = mapped(l);
            out.unclear |= !all;
            out.add(&r, Some(id(l)))?;
        }
        Ok(out)
    }

    fn add(&mut self, r: &Rules, look: Option<*const ()>) -> Result<(), OfficeError> {
        let dxfs: String = (0..r.names.len())
            .map(|i| format!("<dxf><font><color rgb=\"FF{i:06X}\"/></font></dxf>"))
            .collect();
        let styles = Dxfs::load(
            Some(&format!("<styleSheet><dxfs>{dxfs}</dxfs></styleSheet>")),
            Palette::with_theme(None)?,
        )?;
        let (rules, all) = cond::rules(&r.xml, &styles);
        self.unclear |= !all;
        self.sets.push(Ready {
            look,
            rules,
            names: r.names.clone(),
        });
        Ok(())
    }

    pub fn judge(&self) -> Judge<'_> {
        Judge {
            sets: self
                .sets
                .iter()
                .map(|r| (r, cond::Judge::with(Ground::new(&self.values), &r.rules)))
                .collect(),
            bars: &self.bars,
            unclear: self.unclear,
        }
    }
}

pub(super) struct Judge<'p> {
    sets: Vec<(&'p Ready, cond::Judge<'p>)>,
    bars: &'p [(Vec<Area>, Bar, (f64, f64))],
    unclear: bool,
}

impl Judge<'_> {
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty() && self.bars.is_empty()
    }

    /// Bütün kurallar anlaşıldı ve hesaplanabildi mi?
    pub fn clear(&self) -> bool {
        !self.unclear && self.sets.iter().all(|(_, j)| !j.unclear.get())
    }

    pub fn hit(&self, row: u32, col: u32, look: &Rc<Look>, value: Option<f64>) -> Option<Hit> {
        let mut out: Option<Hit> = None;
        let inside =
            |a: &Area| (a.top..=a.bottom).contains(&row) && (a.left..=a.right).contains(&col);
        if let Some(v) = value {
            let bar = self
                .bars
                .iter()
                .find(|(areas, ..)| areas.iter().any(inside))
                .and_then(|(_, b, ends)| b.draw(v, *ends));
            if bar.is_some() {
                out.get_or_insert_default().bar = bar;
            }
        }
        for (r, judge) in &self.sets {
            if r.look.is_some_and(|l| l != id(look)) {
                continue;
            }
            let Some(h) = judge.hit(row, col) else {
                continue;
            };
            let to = out.get_or_insert_with(Hit::default);
            let name = h
                .style
                .color
                .and_then(|c| usize::from_str_radix(&c, 16).ok())
                .and_then(|i| r.names.get(i));
            to.style = to.style.take().or(name.cloned());
            to.fill = to.fill.take().or(h.style.fill);
        }
        out
    }
}

/// Hesaplayıcının okuduğu hücreler; sığmayan varsa `true`.
fn values(sh: &Sheet) -> (Values, bool) {
    let mut rows = vec![];
    let mut room = MAX_VALUES;
    let mut cut = false;
    'rows: for r in &sh.rows {
        let mut cells: Vec<Cell> = vec![];
        let filled = r.cells.iter();
        for c in filled.filter(|c| c.text.is_some() || c.value.is_some()) {
            let value = match (c.value, &c.text) {
                (Some(v), _) => Value::Number(v),
                (None, Some(t)) => Value::Text(Rc::new(Shared {
                    text: t.plain(),
                    ..Default::default()
                })),
                _ => Value::Empty,
            };
            let left = room.saturating_sub(cells.len());
            cut |= (c.last - c.first) as usize >= left;
            cells.extend((c.first..=c.last).take(left).map(|x| Cell {
                col: x,
                value: value.clone(),
                ..Default::default()
            }));
        }
        if cells.is_empty() {
            continue;
        }
        for y in r.first..=r.last {
            if rows.len() >= MAX_VALUE_ROWS || cells.len() > room {
                cut = true;
                break 'rows;
            }
            room -= cells.len();
            rows.push(Row {
                index: y,
                cells: cells.clone(),
                ..Default::default()
            });
        }
    }
    let values = Values {
        rows,
        ..Default::default()
    };
    (values, cut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_become_excel_rules() {
        let c = |t: &str| condition(t, (1, 0));
        assert_eq!(
            c("cell-content()>=[.$B2]"),
            Some((
                "type=\"cellIs\" operator=\"greaterThanOrEqual\"".into(),
                "<formula>$B3</formula>".into()
            ))
        );
        assert_eq!(
            c("between(1,SUM([.A$1:.A3];2))").unwrap().1,
            "<formula>1</formula><formula>SUM(A$1:A4;2)</formula>"
        );
        assert_eq!(
            c("formula-is([.A1]=\"[x&y]\")").unwrap().1,
            "<formula>A2=&quot;[x&amp;y]&quot;</formula>"
        );
        assert_eq!(
            c("begins-with(\"a\"\"b\")").unwrap().0,
            "type=\"beginsWith\" text=\"a&quot;b\""
        );
        for bad in [
            "",
            "between(1)",
            "formula-is([$Öteki.A1]>1)",
            "=[.A1",
            "yok()",
        ] {
            assert_eq!(c(bad), None, "{bad}");
        }
    }
}
