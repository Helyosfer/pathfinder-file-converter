//! Grafikler (`c:chartSpace`). Veri, dosyada kayıtlı son değerlerden (`numCache`) okunur;
//! hesaplama yapılmaz. 3B türler düz çizilir. Dosyanın söylemediği renk, boy ve yerler Excel'in
//! kendi verdikleridir; ölçüler gerçek Excel görüntülerinden alındı.

mod below;
mod cartesian;
mod round;
mod scale;

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write;

use roxmltree::Node;

use super::color::{fill, from_hsl, gamma, hex, line, linear, to_hsl, Fill, Stroke};
use super::shape::restyle;
use super::{label, At, Kit, Type};
use crate::typeset::{map_font, pt, rgb};
use crate::xlsx::numfmt;
use crate::xml::{real, NodeExt};
use crate::Locale;

/// Bu sayıdan çok noktalı seriler seyreltilir; çıktı büyümesin.
const MAX_POINTS: usize = 4000;
const MAX_SERIES: usize = 255;

/// Eksen yazısının grafiğin yan kenarına uzaklığı (punto; aşağıdakiler de).
const EDGE: f64 = 8.4;
/// Alttaki (üstteki) eksen yazısının satırının kenara uzaklığı.
const FOOT: f64 = 6.2;
/// Yazısı olmayan yanda çizim alanının kenara uzaklığı.
const FREE: f64 = 14.4;
/// Başlığın, kendi satırından başka kapladığı yer.
const TITLE: f64 = 12.8;
/// Eksen çizgilerinin ve kılavuzların kendiliğinden rengi.
const GREY: &str = "rgb(\"#868686\")";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
    Scatter,
    Bubble,
    Radar,
}

impl Kind {
    fn lined(self) -> bool {
        matches!(self, Kind::Line | Kind::Scatter | Kind::Radar)
    }
    fn round(self) -> bool {
        matches!(self, Kind::Pie | Kind::Doughnut)
    }
    fn free(self) -> bool {
        matches!(self, Kind::Scatter | Kind::Bubble)
    }
}

/// Veri yazısının noktaya göre yeri.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Spot {
    #[default]
    Auto,
    Out,
    In,
    Base,
    Center,
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Default, Clone)]
struct Labels {
    /// Etiketin başında, seçilen hücrenin yazısı.
    range: bool,
    value: bool,
    percent: bool,
    category: bool,
    series: bool,
    code: Option<String>,
    style: Option<Type>,
    spot: Spot,
    join: Option<String>,
}

/// Tek noktaya özel veri yazısı.
struct Tag {
    labels: Labels,
    text: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Symbol {
    Diamond,
    Square,
    Triangle,
    X,
    Star,
    Circle,
    Plus,
    Dot,
    Dash,
}

#[derive(Clone)]
struct Mark {
    symbol: Symbol,
    size: f64,
    fill: String,
    line: Option<Stroke>,
}

struct Series {
    name: String,
    /// Adı dosyada yazılı; tek seride grafiğin başlığı olur.
    named: bool,
    cats: Vec<String>,
    xs: Vec<Option<f64>>,
    vals: Vec<Option<f64>>,
    sizes: Vec<Option<f64>>,
    code: String,
    cat_code: Option<String>,
    fill: String,
    line: Option<Stroke>,
    points: HashMap<usize, String>,
    mark: Option<Mark>,
    smooth: bool,
    labels: Labels,
    tags: HashMap<usize, Tag>,
    /// Hücrelerden alınan etiketler ("hücrelerdeki değer").
    range: Vec<String>,
}

impl Series {
    fn paint(&self, i: usize) -> &str {
        self.points.get(&i).unwrap_or(&self.fill)
    }
}

/// Açılış ve kapanış arasındaki kutu (borsa grafikleri).
struct Candles {
    gap: f64,
    up: (String, String),
    down: (String, String),
}

struct Group {
    kind: Kind,
    stacked: bool,
    percent: bool,
    gap: f64,
    overlap: f64,
    hole: f64,
    first_angle: f64,
    filled: bool,
    /// Her nokta ayrı renkte; gösterge noktaları sayar.
    vary: bool,
    series: Vec<Series>,
    axes: Vec<String>,
    high_low: Option<Stroke>,
    drop: Option<Stroke>,
    candles: Option<Candles>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tick {
    None,
    In,
    Out,
    Cross,
}

/// Eksenin karşı ekseni kestiği yer.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Cross {
    Auto,
    Min,
    Max,
    At(f64),
}

/// Eksen yazılarının yeri.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Beside {
    Next,
    Low,
    High,
    Hidden,
}

struct Axis {
    id: String,
    value: bool,
    date: bool,
    side: char,
    deleted: bool,
    min: Option<f64>,
    max: Option<f64>,
    unit: Option<f64>,
    minor_unit: Option<f64>,
    log: Option<f64>,
    reversed: bool,
    grid: Option<Stroke>,
    minor_grid: Option<Stroke>,
    line: Option<Stroke>,
    beside: Beside,
    code: Option<String>,
    title: Option<Title>,
    style: Type,
    cross: Cross,
    /// Değer ekseni kategorilerin arasından mı, üstünden mi geçer.
    between: Option<bool>,
    major: Tick,
    minor: Tick,
    skip: Option<usize>,
    /// Yazıların elle verilmiş dönüşü (derece).
    turn: Option<f64>,
    /// Tarih ekseninin birimi ve yazı aralığının birimi: gün, ay, yıl.
    base: Option<char>,
    step: Option<char>,
}

impl Axis {
    fn shown(&self) -> bool {
        !self.deleted && self.beside != Beside::Hidden
    }

    fn head(&self) -> Option<&Title> {
        self.title.as_ref().filter(|_| !self.deleted)
    }
}

#[derive(Clone)]
struct Title {
    text: String,
    style: Type,
    overlay: bool,
    turn: Option<f64>,
    place: Option<Place>,
}

/// `c:manualLayout`: grafiğin boyuna oranla yer.
#[derive(Clone, Copy, Debug)]
struct Place {
    x: Option<f64>,
    y: Option<f64>,
    w: Option<f64>,
    h: Option<f64>,
    /// Yer kendiliğinden verilene göre kayma mı.
    shift: (bool, bool),
    inner: bool,
}

/// Çizim alanına ayrılan yer; sıra sol, üst, sağ, alt.
#[derive(Clone, Copy, Debug)]
struct Field {
    rect: [f64; 4],
    /// Yanda yazı yoksa ve varsa kenarda kalan boşluk.
    free: [f64; 4],
    foot: [f64; 4],
    /// `rect` yalnız çizim alanıdır, yazılar dışındadır.
    exact: bool,
}

/// Grafik biçeminin (`c:style`, 1–48) kendiliğinden verdiği renkler.
#[derive(Clone, Copy)]
struct Look(usize);

fn rgb_of(c: &str) -> [f64; 3] {
    let v = u32::from_str_radix(c, 16).unwrap_or(0);
    [16, 8, 0].map(|s| f64::from((v >> s) & 0xFF) / 255.0)
}

/// Rengi siyaha (−1) ya da beyaza (1) yaklaştırır; Excel'in seri renkleri böyle türer.
fn tone(c: &str, t: f64) -> String {
    hex(rgb_of(c).map(|v| {
        let v = linear(v);
        gamma(if t < 0.0 {
            v * (1.0 + t)
        } else {
            v + (1.0 - v) * t
        })
    }))
}

/// Temanın ince çizgi biçimi: renk biraz koyu ve doygun (4F81BD → 4A7EBB).
fn lined(c: &str) -> String {
    let dark = rgb_of(c).map(|v| gamma(linear(v) * 0.95));
    let [h, s, l] = to_hsl(dark);
    hex(from_hsl([h, (s * 1.05).min(1.0), l]))
}

impl Look {
    /// `last`: grafikteki en büyük sıra. Altıdan çok seride renkler koyudan açığa yinelenir.
    fn color(self, i: usize, last: usize, kit: Kit) -> String {
        let theme = |k: usize| {
            let c = kit.palette.theme.get(k);
            c.cloned().unwrap_or("4472C4".into())
        };
        let (base, round, rounds) = match self.0.saturating_sub(1) % 8 {
            0 => {
                const TINT: [f64; 6] = [0.885, 0.55, 0.78, 0.925, 0.7, 0.3];
                (tone(&theme(1), 1.0 - TINT[i % 6]), i / 6, last / 6)
            }
            1 => (theme(4 + i % 6), i / 6, last / 6),
            k => (theme(2 + k), i, last.max(i)),
        };
        let t = (round + 1) as f64 / (rounds.max(round) + 2) as f64 * 1.4 - 0.7;
        if t.abs() < 1e-9 {
            base
        } else {
            tone(&base, t)
        }
    }

    fn line(self) -> f64 {
        match self.0 {
            1..=8 => 2.25,
            25..=32 => 5.25,
            _ => 3.75,
        }
    }
}

struct Cx<'a> {
    kit: Kit<'a>,
    out: String,
    base: Type,
    look: Look,
    /// Grafiğin boyu.
    w: f64,
    h: f64,
}

/// Grafikteki değer. `real`den farkı: büyüklüğü sınırsızdır.
fn value(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn cache(n: Option<Node>, kit: Kit) -> Vec<(usize, String)> {
    let Some(n) = n else { return vec![] };
    let holder = n.descendants().find(|c| {
        matches!(
            c.local(),
            "numCache" | "strCache" | "numLit" | "strLit" | "lvl"
        )
    });
    let Some(c) = holder.filter(|h| h.kid("pt").is_some()) else {
        let f = n
            .descendants()
            .find(|c| c.local() == "f")
            .and_then(|f| f.text());
        return f.zip(kit.cells).map_or(vec![], |(f, look)| look(f));
    };
    c.kids("pt")
        .filter_map(|p| {
            let i = p.attr("idx")?.parse().ok().filter(|i| *i < 100_000)?;
            Some((
                i,
                p.kid("v").and_then(|v| v.text()).unwrap_or("").to_owned(),
            ))
        })
        .collect()
}

fn dense<T: Clone>(v: Vec<(usize, T)>, count: usize, empty: T) -> Vec<T> {
    let n = v
        .iter()
        .map(|x| x.0 + 1)
        .max()
        .unwrap_or(0)
        .max(count.min(100_000));
    let mut out = vec![empty; n];
    for (i, x) in v {
        out[i] = x;
    }
    out
}

fn count(n: Option<Node>) -> usize {
    n.and_then(|n| n.descendants().find(|c| c.local() == "ptCount"))
        .and_then(|c| c.attr("val")?.parse().ok())
        .unwrap_or(0)
}

fn format_code(n: Option<Node>) -> Option<String> {
    n.and_then(|n| n.descendants().find(|c| c.local() == "formatCode"))
        .and_then(|c| c.text())
        .map(str::to_owned)
}

fn on(n: Node, k: &str) -> bool {
    n.kid(k)
        .is_some_and(|c| !matches!(c.attr("val"), Some("0" | "false")))
}

/// Yazının elle verilmiş dönüşü; Excel'in "kendin seç" değeri dönüş sayılmaz.
fn turn_of(n: Option<Node>) -> Option<f64> {
    let rot = n?.find("bodyPr")?.attr("rot").and_then(real)? / 60_000.0;
    (rot.abs() <= 360.0).then_some(rot)
}

fn place(n: Option<Node>) -> Option<Place> {
    let m = n?.kid("layout")?.kid("manualLayout")?;
    let v = |k: &str| m.val(k).and_then(real).filter(|v| v.abs() <= 2.0);
    let edge = |k: &str| m.val(k) == Some("edge");
    let (x, y) = (v("x"), v("y"));
    // `edge` kipinde boy yerine karşı kenar yazılır.
    let size = |k: &str, mode: &str, from: Option<f64>| {
        v(k).map(|w| {
            if edge(mode) {
                w - from.unwrap_or(0.0)
            } else {
                w
            }
        })
        .filter(|w| *w > 0.0)
    };
    Some(Place {
        w: size("w", "wMode", x),
        h: size("h", "hMode", y),
        shift: (!edge("xMode"), !edge("yMode")),
        inner: m.val("layoutTarget") == Some("inner"),
        x,
        y,
    })
}

/// Zengin yazı: paragraflar satır, koşuların biçimi ilkinden.
fn rich(r: Node, style: &mut Type, kit: Kit) -> String {
    let mut lines = vec![];
    for p in r.kids("p") {
        if let (Some(d), true) = (p.kid("pPr").and_then(|n| n.kid("defRPr")), lines.is_empty()) {
            restyle(style, d, kit);
        }
        let mut l = String::new();
        for run in p.children().filter(Node::is_element) {
            match run.local() {
                "r" | "fld" => {
                    if let (Some(rp), true, true) = (run.kid("rPr"), l.is_empty(), lines.is_empty())
                    {
                        restyle(style, rp, kit);
                    }
                    // Alanın kayıtlı yazısı Office'in dilindedir ("[WERT]"); türü değildir.
                    l += match run.attr("type").filter(|_| run.local() == "fld") {
                        Some("CELLRANGE") => "[CELLRANGE]",
                        Some("VALUE") => "[VALUE]",
                        Some("XVALUE") => "[X VALUE]",
                        Some("YVALUE") => "[Y VALUE]",
                        Some("CATEGORYNAME") => "[CATEGORY NAME]",
                        Some("SERIESNAME") => "[SERIES NAME]",
                        Some("PERCENTAGE") => "[PERCENTAGE]",
                        _ => run.kid("t").and_then(|t| t.text()).unwrap_or(""),
                    };
                }
                "br" => l.push('\n'),
                _ => {}
            }
        }
        lines.push(l);
    }
    lines.join("\n")
}

impl Cx<'_> {
    fn show(&self, v: f64, code: &str) -> String {
        numfmt::number(v, code, self.kit.locale, false).text
    }

    fn width(&self, t: &Type, s: &str) -> f64 {
        let family = map_font(&t.family, self.kit.fonts).0;
        self.kit.fonts.width(&family, t.bold, s) * t.size
    }

    /// Satır yüksekliği ve satırın üstünden harflerin ortasına uzaklık.
    fn line(&self, t: &Type) -> (f64, f64) {
        let m = self
            .kit
            .fonts
            .line_metrics(&map_font(&t.family, self.kit.fonts).0);
        ((m.ascent + m.descent) * t.size, (m.ascent - 0.32) * t.size)
    }

    fn styled(&self, base: &Type, n: Option<Node>) -> Type {
        let mut t = base.clone();
        if let Some(d) = n.and_then(|n| n.kid("txPr")).and_then(|n| n.find("defRPr")) {
            restyle(&mut t, d, self.kit);
        }
        t
    }

    fn labels(&self, d: Node) -> Labels {
        if on(d, "delete") {
            return Labels::default();
        }
        let ext = d.kid("extLst");
        let ranged = ext.and_then(|e| e.find("showDataLabelsRange"));
        Labels {
            range: ranged.is_some_and(|r| !matches!(r.attr("val"), Some("0" | "false"))),
            value: on(d, "showVal"),
            percent: on(d, "showPercent"),
            category: on(d, "showCatName"),
            series: on(d, "showSerName"),
            code: d
                .kid("numFmt")
                .filter(|n| n.attr("sourceLinked") != Some("1"))
                .and_then(|n| n.attr("formatCode"))
                .map(str::to_owned),
            style: d.kid("txPr").map(|_| self.styled(&self.base, Some(d))),
            spot: match d.val("dLblPos") {
                Some("outEnd") => Spot::Out,
                Some("inEnd") => Spot::In,
                Some("inBase") => Spot::Base,
                Some("ctr") => Spot::Center,
                Some("t") => Spot::Top,
                Some("b") => Spot::Bottom,
                Some("l") => Spot::Left,
                Some("r") => Spot::Right,
                _ => Spot::Auto,
            },
            join: d.kid("separator").and_then(|s| s.text()).map(str::to_owned),
        }
    }

    fn tag(&self, d: Node, all: &Labels) -> Option<(usize, Tag)> {
        let i = d.val("idx")?.parse().ok()?;
        let mut labels = self.labels(d);
        let mut style = labels
            .style
            .take()
            .or(all.style.clone())
            .unwrap_or(self.base.clone());
        let text = d
            .kid("tx")
            .and_then(|t| t.kid("rich"))
            .map(|r| rich(r, &mut style, self.kit))
            .filter(|t| !t.is_empty() && !on(d, "delete"));
        labels.style = Some(style);
        labels.code = labels.code.or(all.code.clone());
        labels.join = labels.join.or(all.join.clone());
        if labels.spot == Spot::Auto {
            labels.spot = all.spot;
        }
        Some((i, Tag { labels, text }))
    }

    /// Noktanın veri yazısı, biçimi ve yeri. `share`: noktanın toplamdaki payı.
    fn caption(
        &self,
        s: &Series,
        i: usize,
        v: f64,
        cat: &str,
        share: Option<f64>,
    ) -> Option<(String, Type, Spot)> {
        let tag = s.tags.get(&i);
        let l = tag.map_or(&s.labels, |t| &t.labels);
        let style = l.style.clone().unwrap_or_else(|| self.base.clone());
        let shown = |c: Option<&str>| self.show(v, c.unwrap_or(&s.code));
        let part = || {
            let code = l.code.as_deref().filter(|c| c.contains('%'));
            let code = code.map_or_else(|| numfmt::builtin(9, self.kit.locale), Cow::from);
            self.show(share.unwrap_or(0.0), &code)
        };
        if let Some(t) = tag.and_then(|t| t.text.as_ref()) {
            let t = t
                .replace("[VALUE]", &shown(None))
                .replace("[Y VALUE]", &shown(None))
                .replace("[X VALUE]", cat)
                .replace("[CATEGORY NAME]", cat)
                .replace("[SERIES NAME]", &s.name)
                .replace("[PERCENTAGE]", &part())
                .replace("[CELLRANGE]", s.range.get(i).map_or("", |r| r));
            return (!t.trim().is_empty()).then_some((t, style, l.spot));
        }
        let mut words = vec![];
        if let Some(r) = s.range.get(i).filter(|r| l.range && !r.is_empty()) {
            words.push(r.clone());
        }
        if l.series {
            words.push(s.name.clone());
        }
        if l.category {
            words.push(cat.to_owned());
        }
        if l.value {
            words.push(shown(l.code.as_deref()));
        }
        if l.percent && share.is_some() {
            words.push(part());
        }
        // Yalnız ad ve yüzde alt alta yazılır (ECMA-376 21.2.2.166).
        let join = match (&l.join, self.kit.locale) {
            (Some(j), _) => j,
            (None, _) if l.category && l.percent && words.len() == 2 => "\n",
            (None, Locale::Tr) => "; ",
            (None, Locale::Other(r)) if r.list == ';' => "; ",
            (None, Locale::En | Locale::Other(_)) => ", ",
        };
        (!words.is_empty()).then(|| (words.join(join), style, l.spot))
    }

    fn mark(&self, s: Node, auto: bool, i: usize, color: &str) -> Option<Mark> {
        const ORDER: [Symbol; 9] = [
            Symbol::Diamond,
            Symbol::Square,
            Symbol::Triangle,
            Symbol::X,
            Symbol::Star,
            Symbol::Circle,
            Symbol::Plus,
            Symbol::Dot,
            Symbol::Dash,
        ];
        let m = s.kid("marker");
        if m.is_none() && !auto {
            return None;
        }
        let symbol = match m.and_then(|m| m.val("symbol")) {
            Some("none") => return None,
            Some("diamond") => Symbol::Diamond,
            Some("square" | "picture") => Symbol::Square,
            Some("triangle") => Symbol::Triangle,
            Some("x") => Symbol::X,
            Some("star") => Symbol::Star,
            Some("circle") => Symbol::Circle,
            Some("plus") => Symbol::Plus,
            Some("dot") => Symbol::Dot,
            Some("dash") => Symbol::Dash,
            _ => ORDER[i % 9],
        };
        let own = m.and_then(|m| m.kid("spPr"));
        let auto = rgb(color).unwrap_or("gray".into());
        Some(Mark {
            symbol,
            size: m
                .and_then(|m| m.val("size"))
                .and_then(real)
                .unwrap_or(7.0)
                .clamp(2.0, 72.0),
            fill: match own.map_or(Fill::Unset, |n| fill(n, self.kit.palette, None)) {
                Fill::Unset => auto.clone(),
                Fill::None => "none".into(),
                Fill::Paint(p) => p,
            },
            line: line(
                own.and_then(|n| n.kid("ln")),
                self.kit.palette,
                Some((0.75, auto)),
            ),
        })
    }

    fn series(&self, s: Node, group: Option<&Labels>, kind: Kind, i: usize, last: usize) -> Series {
        let p = self.kit.palette;
        let props = s.kid("spPr");
        let val = s.kid("val").or_else(|| s.kid("yVal"));
        let cat = s.kid("cat").or_else(|| s.kid("xVal"));
        let numbers = |n: Option<Node>| {
            let v = cache(n, self.kit).into_iter().map(|(i, v)| (i, value(&v)));
            dense(v.collect(), count(n), None)
        };
        let cat_code = format_code(cat);
        let raw = cache(cat, self.kit);
        let xs = dense(raw.iter().map(|(i, v)| (*i, value(v))).collect(), 0, None);
        let numeric =
            cat.is_some_and(|c| c.find("numCache").or_else(|| c.find("numLit")).is_some());
        let cats = raw
            .into_iter()
            .map(|(i, v)| {
                let v = match (numeric, value(&v), &cat_code) {
                    (true, Some(x), Some(c)) => self.show(x, c),
                    _ => v,
                };
                (i, v)
            })
            .collect();
        let name = s.kid("tx").map_or(String::new(), |t| {
            let c = cache(Some(t), self.kit);
            if c.is_empty() {
                t.kid("v").and_then(|v| v.text()).unwrap_or("").to_owned()
            } else {
                c.into_iter().map(|x| x.1).collect::<Vec<_>>().join(" ")
            }
        });
        let color = self.look.color(i, last, self.kit);
        let own = |n: Option<Node>| match n.map_or(Fill::Unset, |n| fill(n, p, None)) {
            Fill::Unset => None,
            Fill::None => Some("none".to_owned()),
            Fill::Paint(p) => Some(p),
        };
        let auto_line = if kind.lined() {
            rgb(&lined(&color)).map(|c| (self.look.line(), c))
        } else {
            matches!(self.look.0, 9..=16).then(|| (0.75, "white".into()))
        };
        let labels = s.kid("dLbls");
        let shared = labels.map(|d| self.labels(d));
        let shared = shared.or_else(|| group.cloned()).unwrap_or_default();
        Series {
            named: !name.is_empty(),
            name: if name.is_empty() {
                format!("Series{}", i + 1)
            } else {
                name
            },
            cats: dense(cats, count(cat), String::new()),
            xs,
            vals: numbers(val),
            sizes: numbers(s.kid("bubbleSize")),
            code: format_code(val).unwrap_or("General".into()),
            cat_code,
            line: line(props.and_then(|n| n.kid("ln")), p, auto_line),
            fill: own(props).unwrap_or_else(|| rgb(&color).unwrap_or("gray".into())),
            points: s
                .kids("dPt")
                .filter_map(|d| Some((d.val("idx")?.parse().ok()?, own(d.kid("spPr"))?)))
                .collect(),
            mark: self.mark(s, true, i, &color),
            smooth: on(s, "smooth"),
            tags: labels
                .into_iter()
                .flat_map(|d| d.children().filter(|n| n.local() == "dLbl"))
                .filter_map(|d| self.tag(d, &shared))
                .collect(),
            labels: shared,
            range: {
                let all = s.kid("extLst").and_then(|e| e.find("dlblRangeCache"));
                let pts = all.into_iter().flat_map(|c| c.children());
                let pts = pts.filter(|p| p.local() == "pt").take(MAX_POINTS);
                let pts = pts.filter_map(|p| {
                    let i = p.attr("idx")?.parse().ok().filter(|i| *i < 100_000)?;
                    Some((i, p.kid("v")?.text()?.to_owned()))
                });
                dense(pts.collect(), 0, String::new())
            },
        }
    }

    fn axis(&self, n: Node) -> Axis {
        let p = self.kit.palette;
        let scaling = n.kid("scaling");
        let get = |k: &str| scaling.and_then(|s| s.val(k)).and_then(value);
        let props = n.kid("spPr");
        let tick = |k: &str, auto: Tick| match n.val(k) {
            Some("in") => Tick::In,
            Some("out") => Tick::Out,
            Some("cross") => Tick::Cross,
            Some("none") => Tick::None,
            _ => auto,
        };
        let grid = |k: &str| {
            let ln = n.kid(k)?.kid("spPr").and_then(|s| s.kid("ln"));
            line(ln, p, Some((0.75, GREY.into())))
        };
        let time = |k: &str| n.val(k).and_then(|u| u.chars().next());
        Axis {
            id: n.val("axId").unwrap_or("").to_owned(),
            value: n.local() == "valAx",
            date: n.local() == "dateAx",
            side: n.val("axPos").and_then(|s| s.chars().next()).unwrap_or('l'),
            deleted: on(n, "delete"),
            min: get("min"),
            max: get("max"),
            unit: n.val("majorUnit").and_then(value),
            minor_unit: n.val("minorUnit").and_then(value),
            log: get("logBase").map(|b| b.clamp(2.0, 1000.0)),
            reversed: scaling.and_then(|s| s.val("orientation")) == Some("maxMin"),
            grid: grid("majorGridlines"),
            minor_grid: grid("minorGridlines"),
            line: line(
                props.and_then(|s| s.kid("ln")),
                p,
                Some((0.75, GREY.into())),
            ),
            beside: match n.val("tickLblPos") {
                Some("none") => Beside::Hidden,
                Some("low") => Beside::Low,
                Some("high") => Beside::High,
                _ => Beside::Next,
            },
            code: n
                .kid("numFmt")
                .filter(|f| f.attr("sourceLinked") != Some("1"))
                .and_then(|f| f.attr("formatCode"))
                .map(str::to_owned),
            title: n.kid("title").and_then(|t| {
                let auto = match self.kit.locale {
                    Locale::Tr => "Eksen Başlığı",
                    Locale::En | Locale::Other(_) => "Axis Title",
                };
                self.title(t, self.base.size, Some(auto))
            }),
            style: self.styled(&self.base, Some(n)),
            cross: match (n.val("crosses"), n.val("crossesAt").and_then(value)) {
                (Some("max"), _) => Cross::Max,
                (Some("min"), _) => Cross::Min,
                (None, Some(v)) => Cross::At(v),
                _ => Cross::Auto,
            },
            between: n.val("crossBetween").map(|v| v != "midCat"),
            major: tick("majorTickMark", Tick::Out),
            minor: tick("minorTickMark", Tick::None),
            skip: n
                .val("tickLblSkip")
                .and_then(|v| v.parse().ok())
                .filter(|v| *v > 0),
            turn: turn_of(n.kid("txPr")),
            base: time("baseTimeUnit"),
            step: time("majorTimeUnit"),
        }
    }

    /// Başlık yazısı ve biçimi; yazısı yoksa `auto`.
    fn title(&self, t: Node, size: f64, auto: Option<&str>) -> Option<Title> {
        let mut style = Type {
            size,
            bold: true,
            ..self.base.clone()
        };
        let body = t.kid("tx").and_then(|x| x.kid("rich"));
        let text = match body {
            Some(r) => rich(r, &mut style, self.kit),
            None => {
                style = self.styled(&style, Some(t));
                let c = cache(t.kid("tx"), self.kit);
                match c.first() {
                    Some(c) => c.1.clone(),
                    None => auto.unwrap_or("").to_owned(),
                }
            }
        };
        (!text.trim().is_empty()).then_some(Title {
            text,
            style,
            overlay: on(t, "overlay"),
            turn: turn_of(body.or_else(|| t.kid("txPr"))),
            place: place(Some(t)),
        })
    }

    /// Yazının ortası `y`de; satırlar alt alta.
    fn text(&mut self, x: f64, y: f64, at: At, turn: f64, s: &str, t: &Type) {
        let pitch = self.line(t).0;
        let n = s.split('\n').count() as f64;
        let (sin, cos) = turn.to_radians().sin_cos();
        for (i, l) in s.split('\n').enumerate() {
            let off = (i as f64 - (n - 1.0) / 2.0) * pitch;
            self.out += &label(
                x - off * sin,
                y + off * cos,
                at,
                turn,
                &t.code(l, self.kit.fonts),
            );
        }
    }

    fn segment(&mut self, a: (f64, f64), b: (f64, f64), s: &str) {
        // Çizgisi olmayan `x`, artı ya da yıldız işareti: çizecek bir şey yok.
        if s == "none" {
            return;
        }
        let _ = write!(
            self.out,
            "#place(top + left, line(start: ({}, {}), end: ({}, {}), stroke: {s}))",
            pt(a.0),
            pt(a.1),
            pt(b.0),
            pt(b.1)
        );
    }

    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, fill: &str, line: &str) {
        let _ = write!(
            self.out,
            "#place(top + left, dx: {}, dy: {}, rect(width: {}, height: {}, fill: {fill}, stroke: {line}))",
            pt(x), pt(y), pt(w.max(0.0)), pt(h.max(0.0))
        );
    }

    fn poly(&mut self, pts: &[(f64, f64)], fill: &str, line: &str) {
        let l: Vec<_> = pts
            .iter()
            .map(|p| format!("({}, {})", pt(p.0), pt(p.1)))
            .collect();
        let _ = write!(
            self.out,
            "#place(top + left, polygon(fill: {fill}, stroke: {line}, {}))",
            l.join(", ")
        );
    }

    fn path(&mut self, pts: &[(f64, f64)], smooth: bool, s: &str) {
        if pts.len() < 2 {
            return;
        }
        let at = |p: (f64, f64)| format!("({}, {})", pt(p.0), pt(p.1));
        let mut c = format!("curve.move({})", at(pts[0]));
        for (i, p) in pts.iter().enumerate().skip(1) {
            if smooth {
                // Eğri noktalardan geçer; eğimi komşu iki noktanınkidir.
                let (a, b) = (pts[i - 1], *p);
                let before = pts[i.saturating_sub(2)];
                let after = pts[(i + 1).min(pts.len() - 1)];
                let first = (a.0 + (b.0 - before.0) / 6.0, a.1 + (b.1 - before.1) / 6.0);
                let second = (b.0 - (after.0 - a.0) / 6.0, b.1 - (after.1 - a.1) / 6.0);
                let _ = write!(c, ", curve.cubic({}, {}, {})", at(first), at(second), at(b));
            } else {
                let _ = write!(c, ", curve.line({})", at(*p));
            }
        }
        let _ = write!(self.out, "#place(top + left, curve(stroke: {s}, {c}))");
    }

    fn dot(&mut self, x: f64, y: f64, m: &Mark) {
        let r = m.size / 2.0;
        let line = m.line.as_ref().map_or("none", |l| &l.code).to_owned();
        let fill = m.fill.clone();
        let mut strokes = |parts: &[[(f64, f64); 2]]| {
            for [a, b] in parts {
                self.segment(
                    (x + a.0 * r, y + a.1 * r),
                    (x + b.0 * r, y + b.1 * r),
                    &line,
                );
            }
        };
        const CROSS: [[(f64, f64); 2]; 2] =
            [[(-1.0, -1.0), (1.0, 1.0)], [(-1.0, 1.0), (1.0, -1.0)]];
        match m.symbol {
            Symbol::Diamond => self.poly(
                &[(x, y - r), (x + r, y), (x, y + r), (x - r, y)],
                &fill,
                &line,
            ),
            Symbol::Square => self.rect(x - r, y - r, 2.0 * r, 2.0 * r, &fill, &line),
            Symbol::Triangle => {
                self.poly(&[(x, y - r), (x + r, y + r), (x - r, y + r)], &fill, &line);
            }
            Symbol::Circle => {
                let _ = write!(
                    self.out,
                    "#place(top + left, dx: {}, dy: {}, circle(radius: {}, fill: {fill}, stroke: {line}))",
                    pt(x - r), pt(y - r), pt(r)
                );
            }
            Symbol::Dot => self.rect(x, y - r * 0.2, r, r * 0.4, &fill, &line),
            Symbol::Dash => self.rect(x - r, y - r * 0.2, 2.0 * r, r * 0.4, &fill, &line),
            Symbol::X => strokes(&CROSS),
            Symbol::Plus => strokes(&[[(-1.0, 0.0), (1.0, 0.0)], [(0.0, -1.0), (0.0, 1.0)]]),
            Symbol::Star => {
                strokes(&CROSS);
                strokes(&[[(0.0, -1.0), (0.0, 1.0)]]);
            }
        }
    }

    /// Yazıyı boşluklarından `w` genişliğe böler.
    fn fold(&self, s: &str, t: &Type, w: f64) -> String {
        let mut out: Vec<String> = vec![];
        for l in s.split('\n') {
            let mut now = String::new();
            for word in l.split(' ') {
                let next = if now.is_empty() {
                    word.to_owned()
                } else {
                    format!("{now} {word}")
                };
                if self.width(t, &next) > w && !now.is_empty() {
                    out.push(std::mem::replace(&mut now, word.to_owned()));
                } else {
                    now = next;
                }
            }
            out.push(now);
        }
        out.join("\n")
    }
}

fn group(cx: &Cx, n: Node, last: usize, order: &mut usize) -> Option<Result<Group, ()>> {
    let kind = match n.local() {
        "barChart" | "bar3DChart" if n.val("barDir") == Some("bar") => Kind::Bar,
        "barChart" | "bar3DChart" => Kind::Column,
        "lineChart" | "line3DChart" | "stockChart" => Kind::Line,
        "areaChart" | "area3DChart" => Kind::Area,
        "pieChart" | "pie3DChart" | "ofPieChart" => Kind::Pie,
        "doughnutChart" => Kind::Doughnut,
        "scatterChart" => Kind::Scatter,
        "bubbleChart" => Kind::Bubble,
        "radarChart" => Kind::Radar,
        k if k.ends_with("Chart") => return Some(Err(())),
        _ => return None,
    };
    let shared = n.kid("dLbls").map(|d| cx.labels(d));
    let grouping = n.val("grouping").unwrap_or("");
    let stacked = matches!(grouping, "stacked" | "percentStacked");
    let style = n.val("radarStyle").or(n.val("scatterStyle")).unwrap_or("");
    // Çizgi ve radarda işaret ancak grup isterse kendiliğinden konur.
    let markers = match kind {
        Kind::Line => on(n, "marker"),
        Kind::Radar => style == "marker",
        k => k == Kind::Scatter,
    };
    let mut list: Vec<(usize, Series)> = n
        .kids("ser")
        .take(MAX_SERIES)
        .map(|s| {
            let i = s.val("idx").and_then(|i| i.parse().ok()).unwrap_or(*order);
            let place = s.val("order").and_then(|i| i.parse().ok());
            *order += 1;
            let mut out = cx.series(s, shared.as_ref(), kind, i % 1000, last);
            if !markers && s.kid("marker").is_none() || kind.round() || kind == Kind::Area {
                out.mark = None;
            }
            (place.unwrap_or(*order), out)
        })
        .collect();
    list.sort_by_key(|s| s.0);
    let mut series: Vec<Series> = list.into_iter().map(|s| s.1).collect();
    let vary = match kind {
        Kind::Pie | Kind::Doughnut => n.val("varyColors") != Some("0"),
        Kind::Column | Kind::Bar => on(n, "varyColors") && series.len() == 1,
        _ => false,
    };
    if vary {
        for (s, node) in series.iter_mut().zip(n.kids("ser")) {
            // Serinin kendi dolgusu varsa noktalar onu alır.
            if node
                .kid("spPr")
                .is_some_and(|p| fill(p, cx.kit.palette, None) != Fill::Unset)
            {
                continue;
            }
            let count = s.vals.len().min(MAX_POINTS);
            for i in 0..count {
                if let Some(c) = rgb(&cx.look.color(i, count - 1, cx.kit)) {
                    s.points.entry(i).or_insert(c);
                }
            }
        }
    }
    let num = |n: Node, k: &str, d: f64| {
        n.val(k)
            .and_then(|v| real(v.trim_end_matches('%')))
            .unwrap_or(d)
    };
    let extra = |k: &str| {
        let ln = n.kid(k)?.kid("spPr").and_then(|s| s.kid("ln"));
        line(ln, cx.kit.palette, Some((0.75, "black".into())))
    };
    let candles = n.kid("upDownBars").map(|b| {
        let side = |k: &str, auto: &str| {
            let p = b.kid(k).and_then(|k| k.kid("spPr"));
            let f = p.map_or(Fill::Unset, |p| fill(p, cx.kit.palette, None));
            let l = line(
                p.and_then(|p| p.kid("ln")),
                cx.kit.palette,
                Some((0.75, "black".into())),
            );
            (
                match f {
                    Fill::Unset => auto.to_owned(),
                    Fill::None => "none".into(),
                    Fill::Paint(p) => p,
                },
                l.map_or("none".into(), |l| l.code),
            )
        };
        Candles {
            gap: num(b, "gapWidth", 150.0).clamp(0.0, 500.0) / 100.0,
            up: side("upBars", "white"),
            down: side("downBars", "rgb(\"#404040\")"),
        }
    });
    Some(Ok(Group {
        kind,
        stacked,
        percent: grouping == "percentStacked",
        gap: num(n, "gapWidth", 150.0).clamp(0.0, 500.0) / 100.0,
        overlap: num(n, "overlap", if stacked { 100.0 } else { 0.0 }).clamp(-100.0, 100.0) / 100.0,
        hole: num(n, "holeSize", 50.0).clamp(1.0, 90.0) / 100.0,
        first_angle: num(n, "firstSliceAng", 0.0),
        filled: style == "filled",
        vary,
        series,
        axes: n
            .kids("axId")
            .filter_map(|a| a.attr("val"))
            .map(str::to_owned)
            .collect(),
        high_low: extra("hiLowLines"),
        drop: extra("dropLines"),
        candles,
    }))
}

/// Göstergedeki bir satır.
struct Key {
    name: String,
    fill: Option<(String, String)>,
    line: Option<String>,
    mark: Option<Mark>,
}

fn keys(groups: &[Group], side: bool) -> Vec<Key> {
    let mut out = vec![];
    for g in groups {
        let border = |s: &Series| s.line.as_ref().map_or("none".into(), |l| l.code.clone());
        if g.vary {
            let s = &g.series[0];
            out.extend((0..s.vals.len().min(200)).map(|i| {
                let name = s.cats.get(i).filter(|c| !c.is_empty()).cloned();
                Key {
                    name: name.unwrap_or((i + 1).to_string()),
                    fill: Some((s.paint(i).to_owned(), border(s))),
                    line: None,
                    mark: None,
                }
            }));
            continue;
        }
        let from = out.len();
        out.extend(g.series.iter().map(|s| {
            let lined = g.kind.lined() && !g.filled;
            Key {
                name: s.name.clone(),
                fill: (!lined).then(|| (s.fill.clone(), border(s))),
                line: s.line.as_ref().filter(|_| lined).map(|l| l.code.clone()),
                mark: s.mark.clone().filter(|_| lined),
            }
        }));
        // Yandaki göstergede sıra, grafikte üst üste görünen sıradır.
        if side && (g.stacked && g.kind != Kind::Bar || !g.stacked && g.kind == Kind::Bar) {
            out[from..].reverse();
        }
    }
    out
}

/// Göstergeyi çizer ve çizim alanından yerini ayırır. `top`: başlığın altı.
fn legend(cx: &mut Cx, l: Node, groups: &[Group], top: f64, field: &mut Field) {
    let gone: Vec<usize> = l
        .kids("legendEntry")
        .filter(|e| on(*e, "delete"))
        .filter_map(|e| e.val("idx")?.parse().ok())
        .collect();
    let t = cx.styled(&cx.base.clone(), Some(l));
    let (row, mid) = cx.line(&t);
    let pos = l.val("legendPos").unwrap_or("r");
    let place = place(Some(l));
    let side = !matches!(pos, "t" | "b");
    let limit = if side { cx.w * 0.4 } else { cx.w * 0.9 };
    let items: Vec<Key> = keys(groups, side)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !gone.contains(i))
        .map(|(_, mut k)| {
            k.name = cx.fold(&k.name, &t, limit);
            k
        })
        .take(200)
        .collect();
    if items.is_empty() {
        return;
    }
    let long = items.iter().any(|k| k.line.is_some());
    let (sample, gap) = if long {
        (t.size * 2.4, t.size * 0.1)
    } else {
        (t.size * 0.56, t.size * 0.28)
    };
    let wide = |cx: &Cx, k: &Key| {
        let lines = k.name.split('\n').map(|l| cx.width(&t, l));
        lines.fold(0.0, f64::max)
    };
    let draw = |cx: &mut Cx, x: f64, y: f64, k: &Key| {
        if let Some((fill, border)) = &k.fill {
            let s = t.size * 0.56;
            cx.rect(x, y - s / 2.0, sample, s, fill, border);
        }
        if let Some(l) = &k.line {
            cx.segment((x, y), (x + sample, y), l);
        }
        if let Some(m) = &k.mark {
            cx.dot(x + sample / 2.0, y, m);
        }
        cx.text(x + sample + gap, y, At::Left, 0.0, &k.name, &t);
    };
    let height = |k: &Key| k.name.split('\n').count() as f64 * row;
    let box_of = |p: Place, cx: &Cx| Some((p.x? * cx.w, p.y? * cx.h, p.w? * cx.w, p.h? * cx.h));
    let own = place
        .filter(|p| !p.shift.0 && !p.shift.1)
        .and_then(|p| box_of(p, cx));
    let tall: f64 = items.iter().map(height).sum();
    let widest = items.iter().map(|k| wide(cx, k)).fold(0.0, f64::max);
    // Satır satır dizilen gösterge: altta, üstte ya da elle verilmiş geniş kutuda.
    let flow = own.map_or(!side, |b| tall > b.3 + row * 0.5 || !side);
    if flow {
        let room = own.map_or(cx.w - 2.0 * EDGE, |b| b.2);
        let step = sample + gap + t.size * 0.91;
        let mut rows: Vec<(f64, Vec<usize>)> = vec![(0.0, vec![])];
        for (i, k) in items.iter().enumerate() {
            let w = wide(cx, k) + step;
            match rows.last_mut() {
                Some(r) if r.1.is_empty() || r.0 + w - t.size * 0.91 <= room => {
                    r.0 += w;
                    r.1.push(i);
                }
                _ => rows.push((w, vec![i])),
            }
        }
        let used = rows.len() as f64 * row;
        let from = match own {
            Some(b) => b.1 + (b.3 - used) / 2.0,
            None if pos == "t" => top + 9.0,
            None => cx.h - 11.9 - used,
        };
        let middle = own.map_or(cx.w / 2.0, |b| b.0 + b.2 / 2.0);
        for (i, (w, list)) in rows.iter().enumerate() {
            let mut x = middle - (w - t.size * 0.91) / 2.0;
            for k in list {
                draw(cx, x, from + i as f64 * row + mid, &items[*k]);
                x += wide(cx, &items[*k]) + step;
            }
        }
        if !on(l, "overlay") && !side {
            let k = if pos == "t" { 1 } else { 3 };
            if pos == "t" {
                field.rect[1] += used + 17.5;
            } else {
                field.rect[3] = cx.h - 11.9 - used - 12.4;
                field.free[k] = 2.0;
                field.foot[k] = 0.0;
            }
        }
        return;
    }
    // Alt alta: satır arası, yer varsa geniştir.
    let (from, to) = own.map_or((top, cx.h), |b| (b.1, b.1 + b.3));
    let air = ((to - from - tall - 4.0) / items.len() as f64).clamp(0.0, t.size * 0.94);
    let block = tall + air * items.len() as f64;
    let mut y = match pos {
        "tr" if own.is_none() => top + 9.0,
        _ => (from + to - block) / 2.0,
    };
    let left = match (own, pos) {
        (Some(b), _) => b.0 + (b.2 - sample - gap - widest).max(0.0) / 2.0,
        (None, "l") => 15.1,
        _ => cx.w - 15.1 - widest - sample - gap,
    };
    for k in &items {
        let h = height(k) + air;
        if y + h > to + row {
            break;
        }
        draw(cx, left, y + air / 2.0 + mid + (height(k) - row) / 2.0, k);
        y += h;
    }
    if on(l, "overlay") {
        return;
    }
    let apart = if long { 17.9 } else { 20.5 };
    if pos == "l" {
        field.rect[0] = 15.1 + sample + gap + widest + apart;
        (field.free[0], field.foot[0]) = (0.0, 0.0);
    } else {
        field.rect[2] = cx.w - 15.1 - widest - sample - gap - apart;
        (field.free[2], field.foot[2]) = (0.0, 0.0);
    }
}

/// Grafiğin tamamı; `w`×`h` puntoluk alanın köşesinden. Çizilemeyen tür `None` verir.
pub(crate) fn chart(root: Node, w: f64, h: f64, kit: Kit) -> Option<String> {
    let c = root.kid("chart")?;
    let plot = c.kid("plotArea")?;
    let p = kit.palette;
    let style = root
        .kid("AlternateContent")
        .and_then(|a| a.find("style"))
        .and_then(|s| s.attr("val"))
        .or_else(|| root.val("style"))
        .and_then(|v| v.parse::<usize>().ok())
        .map_or(2, |v| if v > 100 { v - 100 } else { v })
        .clamp(1, 48);
    let mut cx = Cx {
        kit,
        out: String::new(),
        base: Type {
            size: 10.0,
            bold: false,
            italic: false,
            color: p.theme.get(1).cloned().unwrap_or("000000".into()),
            family: p.font.clone(),
        },
        look: Look(style),
        w,
        h,
    };
    cx.base = cx.styled(&cx.base.clone(), Some(root));
    let sized = root
        .kid("txPr")
        .and_then(|t| t.find("defRPr"))
        .and_then(|d| d.attr("sz"))
        .is_some();

    let last = plot
        .children()
        .flat_map(|g| g.children().filter(|n| n.local() == "ser"))
        .filter_map(|s| s.val("idx")?.parse::<usize>().ok())
        .max()
        .unwrap_or(0)
        % 1000;
    let mut order = 0;
    let mut groups = vec![];
    for n in plot.children().filter(Node::is_element) {
        match group(&cx, n, last, &mut order) {
            Some(Ok(g)) if !g.series.is_empty() => groups.push(g),
            Some(Err(())) => return None,
            _ => {}
        }
    }
    let axes: Vec<Axis> = plot
        .children()
        .filter(|n| matches!(n.local(), "valAx" | "catAx" | "dateAx" | "serAx"))
        .map(|n| cx.axis(n))
        .collect();

    // Arka plan.
    let props = root.kid("spPr");
    let back = props.map_or(Fill::Unset, |n| fill(n, p, None));
    let frame = line(
        props.and_then(|n| n.kid("ln")),
        p,
        // Sunumda çerçevesi ve zemini yazılmamış grafik saydamdır.
        (!p.art.clear_charts).then(|| (0.75, GREY.into())),
    );
    cx.rect(
        0.0,
        0.0,
        w,
        h,
        match &back {
            Fill::Unset if p.art.clear_charts => "none",
            Fill::Unset => "white",
            Fill::None => "none",
            Fill::Paint(p) => p,
        },
        frame.as_ref().map_or("none", |f| &f.code),
    );
    let mut field = Field {
        rect: [0.0, 0.0, w, h],
        free: [FREE; 4],
        foot: [EDGE, FOOT, EDGE, FOOT],
        exact: false,
    };
    // Başlık. Tek seride yazısı söylenmemişse serinin adıdır.
    let mut top = 0.0;
    let single = groups.len() == 1 && groups[0].series.len() == 1;
    let auto = (single && groups[0].series[0].named).then(|| groups[0].series[0].name.clone());
    let size = if sized { cx.base.size * 1.2 } else { 18.0 };
    let title = match (c.kid("title"), on(c, "autoTitleDeleted")) {
        (Some(t), gone) => {
            let auto = auto.unwrap_or(match kit.locale {
                Locale::Tr => "Grafik Başlığı".into(),
                Locale::En | Locale::Other(_) => "Chart Title".into(),
            });
            cx.title(t, size, (!gone).then_some(auto.as_str()))
        }
        (None, false) => auto.map(|text| Title {
            text,
            style: Type {
                size,
                bold: true,
                ..cx.base.clone()
            },
            overlay: false,
            turn: None,
            place: None,
        }),
        _ => None,
    };
    if let Some(t) = title {
        let text = cx.fold(&t.text, &t.style, w * 0.8);
        let (row, mid) = cx.line(&t.style);
        let n = text.split('\n').count() as f64;
        let (x, y) = (w / 2.0, EDGE + t.style.size * 0.25);
        let wide = text.split('\n').map(|l| cx.width(&t.style, l));
        let wide = wide.fold(0.0, f64::max);
        let (x, y) = shifted(&cx, t.place, (x, y), wide);
        cx.text(
            x,
            y + mid + (n - 1.0) * row / 2.0,
            At::Center,
            0.0,
            &text,
            &t.style,
        );
        if !t.overlay {
            top = y + n * row;
            field.rect[1] = n * row + TITLE;
        }
    }
    if groups.is_empty() {
        return Some(boxed(&cx));
    }
    if let Some(l) = c.kid("legend") {
        legend(&mut cx, l, &groups, top, &mut field);
    }

    // Elle verilen çizim alanı.
    if let Some(p) = place(Some(plot)) {
        if let (Some(x), Some(y), Some(pw), Some(ph)) = (p.x, p.y, p.w, p.h) {
            if pw > 0.02 && ph > 0.02 && !p.shift.0 && !p.shift.1 {
                field = Field {
                    rect: [
                        (x * w).clamp(0.0, w),
                        (y * h).clamp(0.0, h),
                        ((x + pw) * w).clamp(0.0, w),
                        ((y + ph) * h).clamp(0.0, h),
                    ],
                    free: [0.0; 4],
                    foot: [0.0; 4],
                    exact: p.inner,
                };
            }
        }
    }
    match groups[0].kind {
        Kind::Pie | Kind::Doughnut => round::pie(&mut cx, &groups[0], &field),
        Kind::Radar => round::radar(&mut cx, &groups[0], &axes, &field),
        _ => cartesian::draw(&mut cx, &groups, &axes, plot, &field),
    }
    Some(boxed(&cx))
}

fn boxed(cx: &Cx) -> String {
    format!(
        "#block(width: {}, height: {}, clip: true)[{}]",
        pt(cx.w),
        pt(cx.h),
        cx.out
    )
}

/// Başlığın yeri: `auto` yazının üst ortasıdır. Elle verilen yer kutunun sol üst köşesidir.
fn shifted(cx: &Cx, place: Option<Place>, auto: (f64, f64), wide: f64) -> (f64, f64) {
    const INSET: f64 = 3.0;
    let Some(p) = place else { return auto };
    let one = |v: Option<f64>, shift: bool, size: f64, auto: f64, half: f64| match v {
        Some(v) if shift => auto + v * size,
        Some(v) => v * size + half + INSET,
        None => auto,
    };
    (
        one(p.x, p.shift.0, cx.w, auto.0, wide / 2.0),
        one(p.y, p.shift.1, cx.h, auto.1, 0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::styles::Palette;
    use crate::xml::parse;

    /// Grafiğin Typst kodu; `cells` yok.
    fn code(inner: &str, w: f64, h: f64) -> String {
        code_in(Locale::En, inner, w, h)
    }

    fn code_in(locale: Locale, inner: &str, w: f64, h: f64) -> String {
        let xml = format!("<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\">{inner}</c:chartSpace>");
        let doc = parse(&xml).unwrap();
        let kit = Kit {
            palette: &Palette::default(),
            fonts: crate::xlsx::kit::fonts(),
            locale,
            cells: None,
        };
        chart(doc.root_element(), w, h, kit).unwrap()
    }

    fn series(i: usize, name: &str, cats: &[&str], vals: &[&str]) -> String {
        let pts = |v: &[&str]| -> String {
            let one = |(i, v): (usize, &&str)| format!(r#"<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>"#);
            v.iter().enumerate().map(one).collect()
        };
        let tx = match name {
            "" => String::new(),
            n => format!(
                "<c:tx><c:strRef><c:strCache>{}</c:strCache></c:strRef></c:tx>",
                pts(&[n])
            ),
        };
        format!(
            r#"<c:ser><c:idx val="{i}"/><c:order val="{i}"/>{tx}<c:cat><c:strRef><c:strCache>{}</c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache>{}</c:numCache></c:numRef></c:val></c:ser>"#,
            pts(cats),
            pts(vals)
        )
    }

    /// `x`, artı ve yıldız yalnız çizgidir; çizgisi kapatılmışsa işaret görünmez, grafik bozulmaz.
    #[test]
    fn markers_without_an_outline_are_left_out() {
        for symbol in ["x", "plus", "star", "circle", "dash"] {
            let marker = format!(
                r#"<c:marker><c:symbol val="{symbol}"/><c:size val="7"/><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr></c:marker><c:cat>"#
            );
            let ser = series(0, "a", &["1", "2"], &["3", "4"]).replacen("<c:cat>", &marker, 1);
            let xml = format!(
                r#"<c:chart><c:plotArea><c:lineChart>{ser}<c:marker val="1"/><c:axId val="1"/><c:axId val="2"/></c:lineChart><c:catAx><c:axId val="1"/></c:catAx><c:valAx><c:axId val="2"/></c:valAx></c:plotArea></c:chart>"#
            );
            let code = code(&xml, 300.0, 200.0);
            let images = crate::typeset::Images::new();
            assert!(
                crate::typeset::works(code, crate::xlsx::kit::fonts(), &images),
                "{symbol}"
            );
        }
    }

    fn title(s: &str) -> String {
        format!(
            "<c:title><c:tx><c:rich><a:p><a:r><a:t>{s}</a:t></a:r></a:p></c:rich></c:tx></c:title>"
        )
    }

    /// Yazının bağlandığı nokta: her yazı kendi 2000×200 puntoluk kutusundadır.
    fn at(code: &str, text: &str) -> (f64, f64) {
        let end = code
            .find(&format!("\"{text}\")"))
            .unwrap_or_else(|| panic!("{text} yok"));
        let from = code[..end].rfind("#place(").unwrap();
        let item = &code[from..end];
        let num = |k: &str| -> f64 {
            let v = item.split(k).nth(1).unwrap();
            v[..v.find("pt").unwrap()].parse().unwrap()
        };
        let (x, y) = (num("dx: "), num("dy: "));
        if item.contains("rotate(") {
            return (x, y);
        }
        let dx = if item.contains("align(center") {
            1000.0
        } else if item.contains("align(right") {
            2000.0
        } else {
            0.0
        };
        (x + dx, y + 100.0)
    }

    /// Üst düzey kategoriler, kapsadıkları kategorilerin ortasında alt satırdadır; çubuk grafikte solda.
    #[test]
    fn categories_of_every_level_are_shown() {
        let level = |v: &[(usize, &str)]| -> String {
            let one = |(i, v): &(usize, &str)| format!(r#"<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>"#);
            format!("<c:lvl>{}</c:lvl>", v.iter().map(one).collect::<String>())
        };
        let cats = level(&[(0, "a"), (1, "b"), (2, "c"), (3, "d")])
            + &level(&[(0, "ilk"), (2, "son")])
            + &level(&[(0, "hep")]);
        let turn = std::cell::Cell::new("");
        let draw = |side: &str| {
            let ser = series(0, "s", &["x"], &["1", "2", "3", "4"]).replacen(
                r#"<c:strRef><c:strCache><c:pt idx="0"><c:v>x</c:v></c:pt></c:strCache></c:strRef>"#,
                &format!("<c:multiLvlStrRef><c:multiLvlStrCache>{cats}</c:multiLvlStrCache></c:multiLvlStrRef>"),
                1,
            );
            let xml = format!(
                r#"<c:chart><c:plotArea><c:barChart><c:barDir val="{side}"/>{ser}<c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/>{}</c:catAx><c:valAx><c:axId val="2"/></c:valAx></c:plotArea></c:chart>"#,
                turn.get()
            );
            code(&xml, 400.0, 300.0)
        };
        let c = draw("col");
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.5, "{a} {b}");
        near(at(&c, "ilk").0, (at(&c, "a").0 + at(&c, "b").0) / 2.0);
        near(at(&c, "son").0, (at(&c, "c").0 + at(&c, "d").0) / 2.0);
        near(at(&c, "hep").0, (at(&c, "b").0 + at(&c, "c").0) / 2.0);
        assert!(at(&c, "ilk").1 > at(&c, "a").1 + 10.0);
        assert!(at(&c, "hep").1 > at(&c, "ilk").1 + 10.0 && at(&c, "hep").1 < 300.0);
        let c = draw("bar");
        assert!(at(&c, "ilk").0 < at(&c, "a").0 - 5.0 && at(&c, "hep").0 < at(&c, "ilk").0);
        // Grup çizgisi düz adlarda eksenden, eğik adlarda onların altından başlar: adları kesmez.
        let above = |c: &str| {
            let end = c.find("\"ilk\")").unwrap();
            let rule = c[end..].split("line(start: (").nth(1).unwrap();
            let y = rule.split(", ").nth(1).unwrap().split("pt").next().unwrap();
            at(c, "ilk").1 - y.parse::<f64>().unwrap()
        };
        assert!(above(&draw("col")) > 20.0);
        turn.set(r#"<c:txPr><a:bodyPr rot="-2700000"/></c:txPr>"#);
        assert!(above(&draw("col")) < 12.0, "{}", above(&draw("col")));
    }

    /// "Hücrelerdeki değer" etiketi, seçilen hücrelerin kayıtlı yazısıdır; alanın adı basılmaz.
    #[test]
    fn labels_can_come_from_cells() {
        let draw = |label: &str| {
            let range = r#"<c:extLst><c:ext><c15:datalabelsRange xmlns:c15="y"><c15:dlblRangeCache><c:pt idx="0"><c:v>%19</c:v></c:pt></c15:dlblRangeCache></c15:datalabelsRange></c:ext></c:extLst>"#;
            let ser = series(0, "s", &["a", "b"], &["1", "2"])
                .replacen("<c:cat>", &format!("<c:dLbls>{label}</c:dLbls><c:cat>"), 1)
                .replace("</c:ser>", &format!("{range}</c:ser>"));
            let xml = format!(
                r#"<c:chart><c:plotArea><c:barChart><c:barDir val="col"/>{ser}</c:barChart></c:plotArea></c:chart>"#
            );
            code(&xml, 300.0, 200.0)
        };
        let field = |i: usize| {
            format!(
                r#"<c:dLbl><c:idx val="{i}"/><c:tx><c:rich><a:p><a:fld type="CELLRANGE"><a:t>[HÜCRE ARALIĞI]</a:t></a:fld></a:p></c:rich></c:tx></c:dLbl>"#
            )
        };
        let c = draw(&(field(0) + &field(1)));
        assert!(c.contains("%19") && !c.contains("HÜCRE") && !c.contains("CELLRANGE"));
        let on = r#"<c:showVal val="1"/><c:extLst><c:ext><c15:showDataLabelsRange xmlns:c15="y" val="1"/></c:ext></c:extLst>"#;
        assert!(draw(on).contains("%19, 1"), "{}", draw(on));
    }

    /// Beklenen yerler Excel'in çizdiği aynı grafikten ölçüldü (XlsxWriter belgeleri,
    /// `chart_column1`: 422,8×216 punto).
    #[test]
    fn a_plain_chart_sits_where_excel_puts_it() {
        let cats = ["2", "3", "4", "5", "6", "7"];
        let chart = format!(
            r#"<c:chart>{}<c:plotArea><c:barChart><c:barDir val="col"/>{}{}<c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:axPos val="b"/>{}</c:catAx><c:valAx><c:axId val="2"/><c:axPos val="l"/><c:majorGridlines/>{}</c:valAx></c:plotArea><c:legend><c:legendPos val="r"/></c:legend></c:chart>"#,
            title("Results of sample analysis"),
            series(0, "Batch 1", &cats, &["10", "40", "50", "20", "10", "50"]),
            series(1, "Batch 2", &cats, &["30", "60", "70", "50", "40", "30"]),
            title("Test number"),
            title("Sample length (mm)"),
        );
        let c = code(&chart, 422.8, 216.0);
        for (text, x, y) in [
            ("Results of sample analysis", 211.4, 24.3),
            ("80", 42.9, 50.5),
            ("10", 42.9, 151.6),
            ("7", 322.7, 178.8),
            ("Test number", 199.8, 195.5),
            ("Sample length (mm)", 22.8, 107.2),
            ("Batch 1", 375.8, 116.0),
            ("Batch 2", 375.8, 137.5),
        ] {
            let p = at(&c, text);
            assert!(
                (p.0 - x).abs() < 1.6 && (p.1 - y).abs() < 1.6,
                "{text}: {p:?}, Excel'de {x} {y}"
            );
        }
        assert!(c.contains("rotate(-90.0deg, origin: top + left"));
        assert!(!c.contains("\"90\")") && c.contains(GREY));
    }

    #[test]
    fn names_the_file_leaves_out() {
        let one = |name: &str, extra: &str| {
            let s = series(0, name, &["a", "b"], &["1", "2"]);
            let chart = format!(
                r#"<c:chart>{extra}<c:plotArea><c:lineChart>{s}</c:lineChart></c:plotArea><c:legend/></c:chart>"#
            );
            code(&chart, 300.0, 200.0)
        };
        let count = |c: &str, t: &str| c.matches(&format!("\"{t}\")")).count();
        assert_eq!(count(&one("", ""), "Series1"), 1);
        // Adı olan tek seri grafiğin başlığıdır; silinmişse değildir.
        assert_eq!(count(&one("Satış", ""), "Satış"), 2);
        let gone = r#"<c:autoTitleDeleted val="1"/>"#;
        assert_eq!(count(&one("Satış", gone), "Satış"), 1);
        assert_eq!(count(&one("", "<c:title/>"), "Chart Title"), 1);
    }

    /// Tarih ekseninde tarihi olmayan nokta çizilmez, ölçeğe de katılmaz; aylar sırayla yazılır.
    #[test]
    fn a_date_axis_keeps_its_gaps() {
        let chart = r#"<c:chart><c:plotArea><c:lineChart><c:ser><c:idx val="0"/>
            <c:cat><c:numRef><c:numCache><c:formatCode>m/d/yyyy</c:formatCode><c:pt idx="0"><c:v>44199</c:v></c:pt><c:pt idx="1"><c:v>44291</c:v></c:pt></c:numCache></c:numRef></c:cat>
            <c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>4</c:v></c:pt><c:pt idx="2"><c:v>15</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>
            <c:axId val="1"/><c:axId val="2"/></c:lineChart>
            <c:dateAx><c:axId val="1"/><c:axPos val="b"/><c:baseTimeUnit val="months"/></c:dateAx><c:valAx><c:axId val="2"/></c:valAx></c:plotArea></c:chart>"#;
        let c = code(chart, 400.0, 200.0);
        for t in ["1/1/2021", "2/1/2021", "3/1/2021", "4/1/2021", "4.5"] {
            assert!(c.contains(&format!("\"{t}\")")), "{t}");
        }
        assert!(!c.contains("\"16\")") && !c.contains("\"5/1/2021\")"));
    }

    /// Biçimi yazılmamış yüzdeyi Excel kendi biçimiyle yazar; Türkçede işaret öndedir.
    #[test]
    fn percents_without_a_format_follow_the_region() {
        let shares = series(0, "", &["a", "b"], &["1", "3"]).replace(
            "</c:ser>",
            r#"<c:dLbls>YAZILI<c:showPercent val="1"/></c:dLbls></c:ser>"#,
        );
        let pie = |format: &str| {
            let s = shares.replace("YAZILI", format);
            format!("<c:chart><c:plotArea><c:pieChart>{s}</c:pieChart></c:plotArea></c:chart>")
        };
        let own = r#"<c:numFmt formatCode="0.0%" sourceLinked="0"/>"#;
        let has = |l, chart: &str, t: &str| {
            let c = code_in(l, chart, 300.0, 200.0);
            assert!(c.contains(&format!("\"{t}\")")), "{t}: {c}");
        };
        has(Locale::En, &pie(""), "25%");
        has(Locale::Tr, &pie(""), "%25");
        has(Locale::Tr, &pie(own), "25,0%");
        let whole = format!(
            r#"<c:chart><c:plotArea><c:barChart><c:grouping val="percentStacked"/>{}{}<c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/></c:catAx><c:valAx><c:axId val="2"/></c:valAx></c:plotArea></c:chart>"#,
            series(0, "A", &["a"], &["1"]),
            series(1, "B", &["a"], &["1"]),
        );
        has(Locale::En, &whole, "100%");
        has(Locale::Tr, &whole, "%100");
    }

    #[test]
    fn broken_charts_are_still_drawn() {
        let odd = [
            "<c:chart><c:plotArea/></c:chart>",
            "<c:chart><c:plotArea><c:barChart/></c:plotArea><c:legend/></c:chart>",
            r#"<c:chart><c:plotArea><c:pieChart><c:ser><c:val><c:numRef><c:numCache><c:pt idx="99999"><c:v>1e308</c:v></c:pt><c:pt idx="3"><c:v>1e308</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:pieChart></c:plotArea></c:chart>"#,
            r#"<c:chart><c:plotArea><c:scatterChart><c:ser><c:idx val="4000000000"/><c:yVal><c:numRef><c:numCache><c:pt idx="99999"><c:v>-1e308</c:v></c:pt><c:pt idx="0"><c:v>1e308</c:v></c:pt></c:numCache></c:numRef></c:yVal></c:ser></c:scatterChart></c:plotArea></c:chart>"#,
            r#"<c:chart><c:plotArea><c:radarChart><c:ser><c:val><c:numRef><c:numCache><c:pt idx="2"><c:v>NaN</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:radarChart></c:plotArea></c:chart>"#,
            r#"<c:chart><c:plotArea><c:lineChart><c:ser><c:cat><c:numRef><c:numCache><c:pt idx="0"><c:v>1</c:v></c:pt><c:pt idx="1"><c:v>2900000</c:v></c:pt></c:numCache></c:numRef></c:cat><c:val><c:numRef><c:numCache><c:pt idx="1"><c:v>5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/></c:lineChart><c:dateAx><c:axId val="1"/></c:dateAx></c:plotArea></c:chart>"#,
        ];
        for (i, x) in odd.iter().enumerate() {
            for (w, h) in [(300.0, 200.0), (0.0, 0.0), (3.0, 5000.0)] {
                let c = code(x, w, h);
                assert!(
                    c.starts_with("#block(") && c.len() < 3_000_000,
                    "{i}: {}",
                    c.len()
                );
                assert!(!c.contains("NaN") && !c.contains("infpt"), "{i}");
            }
        }
    }

    #[test]
    fn colours_repeat_from_dark_to_light() {
        // Excel 2007'nin dokuz serili grafiğindeki renkler (4F81BD → 4572A7 ve 93A9CF).
        for (made, excel) in [
            (tone("4F81BD", 0.0), "4F81BD"),
            (tone("4F81BD", 1.0 / 3.0 * 1.4 - 0.7), "4572A7"),
            (tone("4F81BD", 2.0 / 3.0 * 1.4 - 0.7), "93A9CF"),
            (lined("4F81BD"), "4A7EBB"),
        ] {
            let (a, b) = (rgb_of(&made), rgb_of(excel));
            let near = (0..3).all(|i| (a[i] - b[i]).abs() < 1.1 / 255.0);
            assert!(near, "{made} {excel}");
        }
    }

    #[test]
    fn a_manual_place_reads_both_modes() {
        let doc = parse(
            r#"<t><layout><manualLayout><xMode val="edge"/><yMode val="edge"/><wMode val="edge"/><x val="0.1"/><y val="0.2"/><w val="0.7"/><h val="0.5"/></manualLayout></layout></t>"#,
        )
        .unwrap();
        let p = place(Some(doc.root_element())).unwrap();
        assert_eq!((p.x, p.y, p.shift), (Some(0.1), Some(0.2), (false, false)));
        assert!((p.w.unwrap() - 0.6).abs() < 1e-9 && p.h == Some(0.5));
    }
}
