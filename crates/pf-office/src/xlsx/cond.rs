//! Koşullu biçimlendirme. Formüllerin küçük bir alt kümesi, hücrelerin kayıtlı değerleriyle
//! hesaplanır. Anlaşılmayan kural uygulanmaz ve bildirilir.

use std::cell::{Cell as Count, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use roxmltree::Node;

use super::formula::{compare, each, from_value, same, show, truth, Ground, V};
use super::icons;
use super::styles::{dxf, mixed, Dxf, Styles};
use super::{area, Area, Value};
use crate::xml::{parse, real, NodeExt};

/// Eşik değeri: dosyada yazan sayı ya da formül.
#[derive(Clone, Debug)]
enum Level {
    Value(f64),
    Formula(String),
}

#[derive(Clone, Debug)]
enum Point {
    Min,
    Max,
    /// En küçük (en büyük) değer, ama sıfırdan yukarıda (aşağıda) değil.
    LowOrZero,
    HighOrZero,
    Num(Level),
    Percent(Level),
    Percentile(Level),
}

/// Veri çubuğu.
#[derive(Clone, Debug)]
struct Bar {
    lo: Point,
    hi: Point,
    color: String,
    /// Tek renk; değilse ucuna doğru açılır.
    solid: bool,
    edge: Option<String>,
    /// Eksi değerlerin rengi ve sıfır çizgisi: Excel 2010'un çubuklarında vardır.
    minus: Option<String>,
    axis: Option<String>,
    /// En kısa ve en uzun çubuk, hücreye oranla.
    ends: (f64, f64),
    leftward: bool,
}

#[derive(Debug)]
enum Test {
    CellIs(String, Vec<String>),
    Expression(String),
    Text(&'static str, String),
    Top {
        rank: f64,
        percent: bool,
        bottom: bool,
    },
    Average {
        above: bool,
        equal: bool,
        /// Ortalamadan kaç standart sapma ötede.
        away: f64,
    },
    Repeated(bool),
    Colors(Vec<(Point, String)>),
    Bar(Box<Bar>),
    /// Eşikler (değer eşiğe eşitken de geçer mi) ve her basamağın simgesi.
    Icons(Vec<(Point, bool)>, Vec<(String, usize)>),
}

#[derive(Debug)]
pub(crate) struct Rule {
    areas: Vec<Area>,
    priority: i64,
    stop: bool,
    style: Option<Dxf>,
    test: Test,
    /// Çubuk ve simgenin yanında değer de yazılır.
    shows: bool,
}

impl Rule {
    fn covers(&self, row: u32, col: u32) -> bool {
        self.areas
            .iter()
            .any(|a| (a.top..=a.bottom).contains(&row) && (a.left..=a.right).contains(&col))
    }

    /// Formüllerin yazıldığı hücre: alanın sol üstü.
    fn base(&self) -> (u32, u32) {
        let top = self.areas.iter().map(|a| a.top).min();
        let left = self.areas.iter().map(|a| a.left).min();
        (top.unwrap_or(0), left.unwrap_or(0))
    }
}

/// Bir sayfanın kuralları için okunacak en çok hücre. Aşılırsa kural hesaplanmaz ve bildirilir.
const MAX_GATHERED: usize = 20_000_000;

/// Bir alandaki değerlerin özeti. Aynı alana bakan kurallar ve hücreler için bir kez çıkarılır.
#[derive(Debug, Default)]
struct Digest {
    /// Sayılar, sıralı.
    sorted: Vec<f64>,
    mean: f64,
    /// Standart sapma.
    spread: f64,
    /// Her değerin kaç hücrede geçtiği.
    counts: HashMap<Key, u32>,
}

/// Eşitliği `same` ile aynı olan değer; boş hücrenin karşılığı yoktur.
#[derive(Debug, PartialEq, Eq, Hash)]
enum Key {
    Number(u64),
    Text(String),
    Truth(bool),
    Error,
}

impl Key {
    fn of(v: &V) -> Option<Self> {
        Some(match v {
            // Eksi sıfır da sıfırdır.
            V::Num(n) => Key::Number((n + 0.0).to_bits()),
            V::Text(t) => Key::Text(t.to_lowercase()),
            V::Bool(b) => Key::Truth(*b),
            V::Error => Key::Error,
            V::Empty => return None,
        })
    }
}

/// Hücreye çizilecek çubuk; yerler hücrenin içine oranla (0–1).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Strip {
    pub from: f64,
    pub to: f64,
    pub color: String,
    /// Renk bu uca doğru açılır: `Some(true)` sola doğru.
    pub fades: Option<bool>,
    pub edge: Option<String>,
    /// Sıfır çizgisinin yeri ve rengi.
    pub axis: Option<(f64, String)>,
}

/// Bir hücreye düşen biçim.
#[derive(Default, Debug, Clone)]
pub(crate) struct Hit {
    pub style: Dxf,
    pub bar: Option<Strip>,
    /// Simge takımı ve sırası.
    pub icon: Option<(String, usize)>,
    pub hides_value: bool,
}

/// Excel 2010'un sayfa sonuna yazdığı kural. Kimliği asıl kuralınkiyle aynıysa onun yerine geçer.
struct Later {
    id: Option<String>,
    rule: Rule,
}

/// Bir `cfRule`; anlaşılmayan tür `None`.
fn rule(r: Node, areas: Vec<Area>, st: &Styles, own: Option<Dxf>) -> Option<Rule> {
    let formulas: Vec<String> = r
        .children()
        .filter(|n| matches!(n.local(), "formula" | "f"))
        .filter_map(|f| f.text())
        .map(str::to_owned)
        .collect();
    let on = |k: &str| matches!(r.attr(k), Some("1" | "true"));
    let point = |n: Node| {
        let text = n
            .attr("val")
            .or_else(|| n.kid("f").and_then(|f| f.text()))
            .unwrap_or("");
        let level = || match real(text) {
            Some(v) => Level::Value(v),
            None => Level::Formula(text.to_owned()),
        };
        Some(match n.attr("type")? {
            "min" => Point::Min,
            "max" => Point::Max,
            "autoMin" => Point::LowOrZero,
            "autoMax" => Point::HighOrZero,
            "num" | "formula" => Point::Num(level()),
            "percent" => Point::Percent(level()),
            "percentile" => Point::Percentile(level()),
            _ => return None,
        })
    };
    let points = |n: Node| {
        n.children()
            .filter(|c| c.local() == "cfvo")
            .map(point)
            .collect::<Option<Vec<_>>>()
    };
    let text = || r.attr("text").unwrap_or("").to_lowercase();
    let mut shows = true;
    let test = match r.attr("type").unwrap_or("") {
        "cellIs" => Test::CellIs(r.attr("operator").unwrap_or("").to_owned(), formulas),
        // Tarih kuralının formülü dosyada hazırdır.
        "expression" | "timePeriod" => Test::Expression(formulas.into_iter().next()?),
        "containsText" => Test::Text("contains", text()),
        "notContainsText" => Test::Text("not", text()),
        "beginsWith" => Test::Text("begins", text()),
        "endsWith" => Test::Text("ends", text()),
        "containsBlanks" => Test::Text("blank", String::new()),
        "notContainsBlanks" => Test::Text("filled", String::new()),
        "containsErrors" => Test::Text("error", String::new()),
        "notContainsErrors" => Test::Text("fine", String::new()),
        "top10" => Test::Top {
            rank: r.attr("rank").and_then(real).unwrap_or(10.0),
            percent: on("percent"),
            bottom: on("bottom"),
        },
        "aboveAverage" => Test::Average {
            above: !matches!(r.attr("aboveAverage"), Some("0" | "false")),
            equal: on("equalAverage"),
            away: r.attr("stdDev").and_then(real).unwrap_or(0.0),
        },
        "duplicateValues" => Test::Repeated(true),
        "uniqueValues" => Test::Repeated(false),
        "colorScale" => {
            let c = r.kid("colorScale")?;
            let p = points(c)?;
            let k = c
                .children()
                .filter(|n| n.local() == "color")
                .map(|n| st.palette.resolve(n))
                .collect::<Option<Vec<_>>>()?;
            if p.len() != k.len() || p.len() < 2 {
                return None;
            }
            Test::Colors(p.into_iter().zip(k).collect())
        }
        "dataBar" => {
            let c = r.kid("dataBar")?;
            let color = |k: &str| c.kid(k).and_then(|n| st.palette.resolve(n));
            let share = |k: &str, auto: f64| c.attr(k).and_then(real).unwrap_or(auto) / 100.0;
            let mut p = points(c)?.into_iter();
            shows = !matches!(c.attr("showValue"), Some("0" | "false"));
            // Yeni biçim çubuğun rengini yalnız değiştirdiyse yazar.
            let new = c.kid("axisColor").is_some() || c.kid("negativeFillColor").is_some();
            Test::Bar(Box::new(Bar {
                lo: p.next()?,
                hi: p.next()?,
                color: color("color").or(color("fillColor")).unwrap_or_default(),
                solid: matches!(c.attr("gradient"), Some("0" | "false")),
                edge: matches!(c.attr("border"), Some("1" | "true"))
                    .then(|| color("borderColor"))
                    .flatten(),
                minus: color("negativeFillColor")
                    .filter(|_| c.attr("negativeBarColorSameAsPositive") != Some("1")),
                axis: (new && c.attr("axisPosition") != Some("none"))
                    .then(|| color("axisColor").unwrap_or("000000".into())),
                ends: (
                    share("minLength", 10.0).clamp(0.0, 1.0),
                    share("maxLength", 90.0).clamp(0.0, 1.0),
                ),
                leftward: c.attr("direction") == Some("rightToLeft"),
            }))
        }
        "iconSet" => {
            let c = r.kid("iconSet")?;
            let steps: Vec<(Point, bool)> = c
                .children()
                .filter(|n| n.local() == "cfvo")
                .map(|n| Some((point(n)?, !matches!(n.attr("gte"), Some("0" | "false")))))
                .collect::<Option<_>>()?;
            shows = !matches!(c.attr("showValue"), Some("0" | "false"));
            let set = c.attr("iconSet").unwrap_or("3TrafficLights1");
            let own: Vec<(String, usize)> = c
                .children()
                .filter(|n| n.local() == "cfIcon")
                .map(|n| {
                    let i = n.attr("iconId").and_then(|i| i.parse().ok()).unwrap_or(0);
                    (n.attr("iconSet").unwrap_or("").to_owned(), i)
                })
                .collect();
            let mut list = if own.is_empty() {
                let n = icons::count(set)?;
                (0..n).map(|i| (set.to_owned(), i)).collect()
            } else {
                own
            };
            if matches!(c.attr("reverse"), Some("1" | "true")) {
                list.reverse();
            }
            if steps.is_empty() || list.len() < steps.len() {
                return None;
            }
            Test::Icons(steps, list)
        }
        _ => return None,
    };
    let style = r
        .attr("dxfId")
        .and_then(|d| st.dxfs.get(d.parse::<usize>().ok()?).cloned());
    Some(Rule {
        areas,
        priority: r
            .attr("priority")
            .and_then(|p| p.parse().ok())
            .unwrap_or(i64::MAX),
        stop: on("stopIfTrue"),
        style: own.or(style),
        test,
        shows,
    })
}

fn areas(sqref: &str) -> Vec<Area> {
    sqref.split_whitespace().filter_map(area).collect()
}

/// `open` ile başlayan öğeler, kapanışlarına dek.
fn pieces<'x>(xml: &'x str, open: &'x str, close: &'x str) -> impl Iterator<Item = &'x str> {
    let mut rest = xml;
    std::iter::from_fn(move || {
        rest = &rest[rest.find(open)?..];
        let end = rest.find(close)? + close.len();
        let (piece, tail) = rest.split_at(end);
        rest = tail;
        Some(piece)
    })
}

/// Sayfanın kuralları ve bütün kuralların anlaşılıp anlaşılmadığı.
pub(crate) fn rules(xml: &str, st: &Styles) -> (Vec<Rule>, bool) {
    let mut out = vec![];
    let mut all = true;
    let mut found = false;
    let mut later: Vec<Later> = vec![];
    for piece in pieces(
        xml,
        "<x14:conditionalFormatting ",
        "</x14:conditionalFormatting>",
    ) {
        // Önekler sayfanın kökünde tanımlıdır; parçanın kendi başına okunması için yeniden verilir.
        let whole = format!(
            r#"<r xmlns:x14="x14" xmlns:xm="xm" xmlns:x14ac="a" xmlns:xr="xr" xmlns:mc="mc">{piece}</r>"#
        );
        found = true;
        let Ok(doc) = parse(&whole) else {
            all = false;
            continue;
        };
        let root = doc.root_element();
        let Some(root) = root.first_element_child() else {
            continue;
        };
        let at = root.kid("sqref").and_then(|s| s.text()).unwrap_or("");
        for r in root.kids("cfRule") {
            let own = r.kid("dxf").map(|d| dxf(&d, &st.palette));
            match rule(r, areas(at), st, own) {
                Some(rule) => later.push(Later {
                    id: r.attr("id").map(str::to_owned),
                    rule,
                }),
                None => all = false,
            }
        }
    }
    // Bütün öğeleri önekli (`<x:worksheet>`) yazan programlar vardır; önek kökte tanımlıdır.
    let prefix = prefix(xml);
    let (open, close) = (
        format!("<{prefix}conditionalFormatting"),
        format!("</{prefix}conditionalFormatting>"),
    );
    for piece in pieces(xml, &open, &close) {
        found = true;
        let own = prefix.trim_end_matches(':');
        let whole = format!(r#"<r xmlns:{own}="{own}">{piece}</r>"#);
        let text = if own.is_empty() { piece } else { &whole };
        let Ok(doc) = parse(text) else {
            all = false;
            continue;
        };
        let root = doc.root_element();
        let root = match own.is_empty() {
            true => Some(root),
            false => root.first_element_child(),
        };
        let Some(root) = root else { continue };
        for r in root.kids("cfRule") {
            let at = areas(root.attr("sqref").unwrap_or(""));
            let Some(mut made) = rule(r, at, st, None) else {
                all = false;
                continue;
            };
            let id = r.descendants().find(|n| n.local() == "id");
            let id = id.and_then(|n| n.text());
            if let Some(i) = later
                .iter()
                .position(|l| l.id.is_some() && l.id.as_deref() == id)
            {
                let new = later.swap_remove(i).rule;
                if let (Test::Bar(old), Test::Bar(mut b)) = (&made.test, new.test) {
                    if b.color.is_empty() {
                        b.color.clone_from(&old.color);
                    }
                    made.test = Test::Bar(b);
                }
            }
            out.push(made);
        }
    }
    out.extend(later.into_iter().map(|l| l.rule));
    out.sort_by_key(|r| r.priority);
    // Çağıran sayfada koşullu biçim gördü; burada hiçbiri bulunamadıysa bildirilmelidir.
    let none = !found && xml.contains("conditionalFormatting");
    (out, all && !none)
}

/// Sayfanın kök öğesinin öneki, iki noktasıyla (`x:`); yoksa boş.
fn prefix(xml: &str) -> &str {
    let name = xml.match_indices('<').map(|(i, _)| &xml[i + 1..]);
    let mut root = name.filter(|t| t.starts_with(|c: char| c.is_alphabetic() || c == '_'));
    let name = root.next().unwrap_or("");
    let name = &name[..name.find([' ', '>', '/', '\n', '\r', '\t']).unwrap_or(0)];
    name.find(':').map_or("", |i| &name[..=i])
}

pub(crate) struct Judge<'a> {
    rules: &'a [Rule],
    ground: Ground<'a>,
    /// Kuralların hesaplanmış eşikleri.
    levels: RefCell<HashMap<usize, Option<Vec<f64>>>>,
    /// Kural alanlarının özetleri ve okunan hücrelerin toplamı.
    digests: RefCell<HashMap<&'a [Area], Option<Rc<Digest>>>>,
    gathered: Count<usize>,
    /// Hesaplanamayan bir formülle karşılaşıldı.
    pub unclear: Count<bool>,
}

impl<'a> Judge<'a> {
    pub fn new(ground: Ground<'a>) -> Self {
        let rules = &ground.sheet.rules;
        Self::with(ground, rules)
    }

    /// Kuralları sayfanın dışından gelen hesap (ODS'de biçemlerdedir).
    pub fn with(ground: Ground<'a>, rules: &'a [Rule]) -> Self {
        Judge {
            rules,
            ground,
            levels: Default::default(),
            digests: Default::default(),
            gathered: Count::new(0),
            unclear: Count::new(false),
        }
    }

    /// Kuralın alanındaki değerlerin özeti; okunacak hücre kalmadıysa `None`.
    fn digest(&self, r: &'a Rule) -> Option<Rc<Digest>> {
        if let Some(d) = self.digests.borrow().get(&r.areas[..]) {
            return d.clone();
        }
        let mut d = Digest::default();
        let mut n = self.gathered.get();
        for a in &r.areas {
            each(self.ground.sheet, a, |v| {
                n += 1;
                if n > MAX_GATHERED {
                    return;
                }
                if let Value::Number(n) = v {
                    d.sorted.push(*n);
                }
                if let Some(k) = Key::of(&from_value(v)) {
                    *d.counts.entry(k).or_default() += 1;
                }
            });
        }
        self.gathered.set(n);
        d.sorted.sort_by(f64::total_cmp);
        let len = d.sorted.len();
        d.mean = d.sorted.iter().sum::<f64>() / len.max(1) as f64;
        let off = d.sorted.iter().map(|x| (x - d.mean).powi(2)).sum::<f64>();
        d.spread = (off / (len.max(2) - 1) as f64).sqrt();
        let made = (n <= MAX_GATHERED).then(|| Rc::new(d));
        self.digests.borrow_mut().insert(&r.areas, made.clone());
        made
    }

    pub fn hit(&self, row: u32, col: u32) -> Option<Hit> {
        let mut out: Option<Hit> = None;
        let own = self.ground.value(row, col);
        for (i, r) in self.rules.iter().enumerate() {
            if !r.covers(row, col) {
                continue;
            }
            let yes = match &r.test {
                Test::Colors(_) | Test::Bar(_) | Test::Icons(..) => {
                    if !r.shows && !matches!(r.test, Test::Colors(_)) {
                        out.get_or_insert_with(Hit::default).hides_value = true;
                    }
                    match (&own, self.levels(i, r)) {
                        (V::Num(v), Some(at)) => {
                            gauge(&r.test, *v, &at, out.get_or_insert_with(Hit::default));
                        }
                        (V::Num(_), None) => self.unclear.set(true),
                        _ => {}
                    }
                    if r.stop && matches!(own, V::Num(_)) {
                        break;
                    }
                    continue;
                }
                _ => self.holds(&own, r, row, col),
            };
            match yes {
                None => self.unclear.set(true),
                Some(false) => {}
                Some(true) => {
                    if let Some(d) = &r.style {
                        // Önceliği yüksek kuralın söylediği alan kalır.
                        out.get_or_insert_with(Hit::default).style.fill_gaps(d);
                    }
                    if r.stop {
                        break;
                    }
                }
            }
        }
        out
    }

    /// Renk, çubuk ve simge kurallarının eşikleri; bir kez hesaplanır.
    fn levels(&self, i: usize, r: &'a Rule) -> Option<Vec<f64>> {
        if let Some(l) = self.levels.borrow().get(&i) {
            return l.clone();
        }
        let level = |l: &Level| match l {
            Level::Value(v) => Some(*v),
            Level::Formula(f) => {
                let base = r.base();
                super::formula::number(&self.ground.eval(f, base, base)?)
            }
        };
        let digest = self.digest(r);
        let sorted = digest.as_ref().map_or(&[][..], |d| &d.sorted);
        let (lo, hi) = (
            sorted.first().copied().unwrap_or(0.0),
            sorted.last().copied().unwrap_or(0.0),
        );
        let one = |p: &Point| {
            Some(match p {
                Point::Min => lo,
                Point::Max => hi,
                Point::LowOrZero => lo.min(0.0),
                Point::HighOrZero => hi.max(0.0),
                Point::Num(v) => level(v)?,
                Point::Percent(v) => lo + (hi - lo) * level(v)? / 100.0,
                Point::Percentile(v) => {
                    let n = sorted.len().max(1) - 1;
                    let x = n as f64 * (level(v)? / 100.0).clamp(0.0, 1.0);
                    let i = x.floor() as usize;
                    let at = |i: usize| sorted.get(i.min(n)).copied().unwrap_or(0.0);
                    at(i) + (at(i + 1) - at(i)) * x.fract()
                }
            })
        };
        let all: Option<Vec<f64>> = match &r.test {
            Test::Colors(s) => s.iter().map(|s| one(&s.0)).collect(),
            Test::Bar(b) => [&b.lo, &b.hi].into_iter().map(one).collect(),
            Test::Icons(s, _) => s.iter().map(|s| one(&s.0)).collect(),
            _ => None,
        };
        let all = all.filter(|_| digest.is_some());
        self.levels.borrow_mut().insert(i, all.clone());
        all
    }

    fn holds(&self, own: &V, r: &'a Rule, row: u32, col: u32) -> Option<bool> {
        Some(match &r.test {
            Test::CellIs(op, f) => return self.cell_is(own, op, f, r, row, col),
            Test::Expression(f) => truth(&self.ground.eval(f, r.base(), (row, col))?)?,
            Test::Text(kind, t) => {
                let s = show(own).to_lowercase();
                match *kind {
                    "contains" => s.contains(t.as_str()),
                    "not" => !s.contains(t.as_str()),
                    "begins" => s.starts_with(t.as_str()),
                    "ends" => s.ends_with(t.as_str()),
                    "blank" => s.trim().is_empty(),
                    "filled" => !s.trim().is_empty(),
                    "error" => *own == V::Error,
                    _ => *own != V::Error,
                }
            }
            Test::Top {
                rank,
                percent,
                bottom,
            } => {
                let V::Num(v) = own else { return Some(false) };
                let d = self.digest(r)?;
                let n = d.sorted.len();
                let k = if *percent {
                    (n as f64 * rank / 100.0).floor().max(1.0)
                } else {
                    *rank
                } as usize;
                let k = k.clamp(1, n.max(1));
                n > 0
                    && if *bottom {
                        *v <= d.sorted[k - 1]
                    } else {
                        *v >= d.sorted[n - k]
                    }
            }
            Test::Average { above, equal, away } => {
                let V::Num(v) = own else { return Some(false) };
                let d = self.digest(r)?;
                let (mean, limit) = (d.mean, away * d.spread);
                if *above {
                    *v > mean + limit || *equal && *v == mean + limit
                } else {
                    *v < mean - limit || *equal && *v == mean - limit
                }
            }
            Test::Repeated(want) => {
                // Boş hücre ne yinelenir ne de tektir.
                let Some(key) = Key::of(own) else {
                    return Some(false);
                };
                let n = self.digest(r)?.counts.get(&key).copied().unwrap_or(0);
                (n > 1) == *want
            }
            Test::Colors(_) | Test::Bar(_) | Test::Icons(..) => false,
        })
    }

    fn cell_is(
        &self,
        own: &V,
        op: &str,
        f: &[String],
        r: &Rule,
        row: u32,
        col: u32,
    ) -> Option<bool> {
        let eval = |i: usize| self.ground.eval(f.get(i)?, r.base(), (row, col));
        let a = eval(0)?;
        if a == V::Error || *own == V::Error {
            return Some(false);
        }
        let c = |b: &V| compare(own, b);
        use std::cmp::Ordering::{Greater, Less};
        Some(match op {
            "equal" => same(own, &a)?,
            "notEqual" => !same(own, &a)?,
            "greaterThan" => c(&a) == Greater,
            "lessThan" => c(&a) == Less,
            "greaterThanOrEqual" => c(&a) != Less,
            "lessThanOrEqual" => c(&a) != Greater,
            "between" | "notBetween" => {
                let b = eval(1)?;
                let (lo, hi) = if compare(&a, &b) == Greater {
                    (b, a)
                } else {
                    (a, b)
                };
                let inside = c(&lo) != Less && c(&hi) != Greater;
                inside == (op == "between")
            }
            _ => return None,
        })
    }
}

/// Sayının renk, çubuk ya da simge karşılığı. `at`: kuralın eşikleri.
fn gauge(test: &Test, v: f64, at: &[f64], out: &mut Hit) {
    match test {
        Test::Colors(stops) => {
            let i = (1..at.len() - 1)
                .find(|i| v < at[*i])
                .unwrap_or(at.len() - 1);
            let t = if at[i] > at[i - 1] {
                ((v - at[i - 1]) / (at[i] - at[i - 1])).clamp(0.0, 1.0)
            } else {
                1.0
            };
            if out.style.fill.is_none() {
                out.style.fill = Some(mixed(&stops[i - 1].1, &stops[i].1, t));
            }
        }
        Test::Bar(b) if out.bar.is_none() => out.bar = Some(strip(b, v, at[0], at[1])),
        Test::Icons(steps, list) if out.icon.is_none() => {
            let i = (0..steps.len())
                .rev()
                .find(|i| v > at[*i] || steps[*i].1 && v == at[*i])
                .unwrap_or(0);
            out.icon = Some(list[i].clone()).filter(|l| icons::count(&l.0).is_some());
        }
        _ => {}
    }
}

fn strip(b: &Bar, v: f64, lo: f64, hi: f64) -> Strip {
    let wide = hi - lo;
    let part = |x: f64| {
        if wide > 0.0 {
            ((x - lo) / wide).clamp(0.0, 1.0)
        } else {
            0.5
        }
    };
    let (mut from, mut to, mut line) = match &b.axis {
        // Eksi değer varsa sıfır çizgisi hücrenin içindedir; çubuklar ondan iki yana uzar.
        Some(c) if lo < 0.0 => {
            let zero = part(0.0);
            let ends = (zero.min(part(v)), zero.max(part(v)));
            (ends.0, ends.1, Some((zero, c.clone())))
        }
        _ => (0.0, b.ends.0 + (b.ends.1 - b.ends.0) * part(v), None),
    };
    let minus = v < 0.0 && line.is_some();
    let mut left = minus;
    if b.leftward {
        (from, to) = (1.0 - to, 1.0 - from);
        line = line.map(|(x, c)| (1.0 - x, c));
        left = !left;
    }
    Strip {
        from,
        to,
        color: b
            .minus
            .clone()
            .filter(|_| minus)
            .unwrap_or_else(|| b.color.clone()),
        fades: (!b.solid).then_some(left),
        edge: b.edge.clone(),
        axis: line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::{Cell, Row, Sheet};

    /// A sütununda `values`.
    fn sheet(values: &[f64], xml: &str) -> Sheet {
        let mut s = Sheet {
            rows: values
                .iter()
                .enumerate()
                .map(|(i, v)| Row {
                    index: i as u32,
                    cells: vec![Cell {
                        col: 0,
                        style: 0,
                        value: Value::Number(*v),
                    }],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let (rules, all) = rules(xml, &Styles::default());
        assert!(all, "{xml}");
        s.rules = rules;
        s
    }

    fn hits(values: &[f64], xml: &str) -> Vec<Option<Hit>> {
        let s = sheet(values, xml);
        let j = Judge::new(Ground::new(&s));
        let all = (0..values.len()).map(|i| j.hit(i as u32, 0)).collect();
        assert!(!j.unclear.get());
        all
    }

    fn wrap(rule: &str) -> String {
        format!(r#"<conditionalFormatting sqref="A1:A9">{rule}</conditionalFormatting>"#)
    }

    #[test]
    fn icons_follow_their_thresholds() {
        let set = r#"<cfRule type="iconSet" priority="1"><iconSet iconSet="3Arrows" showValue="0"><cfvo type="percent" val="0"/><cfvo type="num" val="A1*5"/><cfvo type="percent" val="50" gte="0"/></iconSet></cfRule>"#;
        let got = hits(&[1.0, 5.0, 6.0, 11.0], &wrap(set));
        let icons: Vec<_> = got
            .iter()
            .map(|h| h.as_ref().unwrap().icon.clone().unwrap().1)
            .collect();
        // 6 tam yarıdadır ama `gte="0"` eşitliği saymaz.
        assert_eq!(icons, [0, 1, 1, 2]);
        assert!(got.iter().all(|h| h.as_ref().unwrap().hides_value));
    }

    #[test]
    fn bars_grow_from_the_zero_line() {
        let old =
            r#"<dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF63C384"/></dataBar>"#;
        let plain = format!(r#"<cfRule type="dataBar" priority="1">{old}</cfRule>"#);
        let b = hits(&[-10.0, 0.0, 30.0], &wrap(&plain));
        let bar = |h: &Option<Hit>| h.clone().unwrap().bar.unwrap();
        assert_eq!((bar(&b[0]).from, bar(&b[0]).to), (0.0, 0.1));
        assert_eq!((bar(&b[2]).to, bar(&b[2]).fades), (0.9, Some(false)));

        let linked = format!(
            r#"<cfRule type="dataBar" priority="1">{old}<extLst><ext xmlns:x14="u"><x14:id>{{K}}</x14:id></ext></extLst></cfRule>"#
        );
        let xml = wrap(&linked)
            + r#"<x14:conditionalFormatting xmlns:xm="m"><x14:cfRule type="dataBar" id="{K}"><x14:dataBar minLength="0" maxLength="100" gradient="0"><x14:cfvo type="autoMin"/><x14:cfvo type="num"><xm:f>30</xm:f></x14:cfvo><x14:negativeFillColor rgb="FFFF0000"/><x14:axisColor rgb="FF000000"/></x14:dataBar></x14:cfRule><xm:sqref>A1:A3</xm:sqref></x14:conditionalFormatting>"#;
        let b = hits(&[-10.0, 0.0, 30.0], &xml);
        let (low, top) = (bar(&b[0]), bar(&b[2]));
        assert_eq!(
            (low.from, low.to, low.color.as_str()),
            (0.0, 0.25, "FF0000")
        );
        assert_eq!(
            (top.from, top.to, top.color.as_str()),
            (0.25, 1.0, "63C384")
        );
        assert_eq!((low.fades, low.axis), (None, Some((0.25, "000000".into()))));
    }

    /// Uzun listede renk yarıda kesilmez; ölçüt değeri her hücre için yeniden toplanmaz (eskisi bu
    /// testte dakikalar sürerdi). Boş hücre ne sıfırın yinelenmişi ne de tek değerdir.
    #[test]
    fn long_lists_are_judged_whole_and_once() {
        let rows = 60_000;
        let kind = |k: &str| wrap(&format!(r#"<cfRule type="{k}" priority="1" dxfId="0"/>"#));
        let judged = |values: &[f64], xml: &str| -> Vec<bool> {
            let mut s = sheet(values, &xml.replace("A1:A9", "A1:A1048576"));
            s.rules[0].style = Some(Dxf::default());
            let j = Judge::new(Ground::new(&s));
            let all = (0..values.len()).map(|i| j.hit(i as u32, 0).is_some());
            let all = all.collect();
            assert!(!j.unclear.get());
            all
        };
        let same = vec![7.0; rows];
        assert!(judged(&same, &kind("duplicateValues")).iter().all(|y| *y));
        assert!(judged(&same, &kind("uniqueValues")).iter().all(|y| !*y));
        let steps: Vec<f64> = (0..rows).map(|i| i as f64).collect();
        assert!(judged(&steps, &kind("uniqueValues")).iter().all(|y| *y));
        for k in ["aboveAverage", "top10"] {
            let got = judged(&steps, &kind(k));
            let want = if k == "top10" { 10 } else { rows / 2 };
            assert_eq!(got.iter().filter(|y| **y).count(), want, "{k}");
            assert!(got[rows - 1] && !got[0], "{k}");
        }

        let mut s = sheet(&[0.0, 0.0], &kind("duplicateValues"));
        s.rows[1].cells[0].value = Value::Empty;
        s.rules[0].style = Some(Dxf::default());
        let j = Judge::new(Ground::new(&s));
        assert!(j.hit(0, 0).is_none() && j.hit(1, 0).is_none());
    }

    /// Okunacak hücre kalmadıysa sonuç sessizce değişmez: kural hesaplanmadı diye bildirilir.
    #[test]
    fn a_rule_that_is_not_worked_out_is_reported() {
        for kind in ["duplicateValues", "aboveAverage", "top10"] {
            let xml = wrap(&format!(
                r#"<cfRule type="{kind}" priority="1" dxfId="0"/>"#
            ));
            let s = sheet(&[1.0, 1.0], &xml);
            let j = Judge::new(Ground::new(&s));
            j.gathered.set(MAX_GATHERED);
            assert!(j.hit(0, 0).is_none() && j.unclear.get(), "{kind}");
        }
    }

    /// Open XML SDK kullanan programlar bütün öğeleri `x:` önekiyle yazabiliyor.
    #[test]
    fn prefixed_sheets_keep_their_rules() {
        let rule = r#"<cfRule type="cellIs" operator="greaterThan" priority="1"><formula>2</formula></cfRule>"#;
        let plain = format!("<worksheet>{}</worksheet>", wrap(rule));
        let mut named = plain.replace("</", "</x:").replace('<', "<x:");
        named = format!("<?xml version=\"1.0\"?>{}", named.replace("<x:/x:", "</x:"));
        assert!(
            named.contains("<x:worksheet><x:conditionalFormatting"),
            "{named}"
        );
        for xml in [&plain, &named] {
            let mut s = sheet(&[1.0, 3.0], xml);
            assert_eq!(s.rules.len(), 1);
            s.rules[0].style = Some(Dxf::default());
            let j = Judge::new(Ground::new(&s));
            assert!(j.hit(0, 0).is_none() && j.hit(1, 0).is_some());
        }
        // Parçası bulunamayan koşullu biçim bildirilir.
        let odd = "<worksheet><y:conditionalFormatting sqref=\"A1\"/></worksheet>";
        assert!(!rules(odd, &Styles::default()).1);
        assert!(rules("<worksheet/>", &Styles::default()).1);
    }

    #[test]
    fn a_rule_only_in_the_new_format_counts() {
        let xml = r#"<x14:conditionalFormatting xmlns:xm="m"><x14:cfRule type="expression" priority="1"><xm:f>A1&gt;2</xm:f><x14:dxf><font><b/></font></x14:dxf></x14:cfRule><xm:sqref>A1:A3</xm:sqref></x14:conditionalFormatting>"#;
        let got = hits(&[1.0, 3.0], xml);
        assert!(got[0].is_none() && got[1].as_ref().unwrap().style.bold == Some(true));
    }
}
