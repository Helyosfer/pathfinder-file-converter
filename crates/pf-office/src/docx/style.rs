//! Stiller, numaralama ve biçim özellikleri.

use std::collections::HashMap;

use roxmltree::Node;

use crate::drawing::MAX_SIDE;
use crate::xml::{parse, real, NodeExt};
use crate::OfficeError;

/// Twip (1/20 punto) → punto.
pub(crate) fn twips(v: Option<&str>) -> Option<f64> {
    let v = v?;
    // "strict" dosyalar birimli yazar: `12pt`, `2.54cm`.
    for (unit, k) in [
        ("pt", 1.0),
        ("in", 72.0),
        ("cm", 28.3465),
        ("mm", 2.83465),
        ("pc", 12.0),
    ] {
        if let Some(n) = v.strip_suffix(unit) {
            return real(n).map(|n| (n * k).clamp(-MAX_SIDE, MAX_SIDE));
        }
    }
    real(v).map(|n| (n / 20.0).clamp(-MAX_SIDE, MAX_SIDE))
}

/// `other`da yazılı olan alanlar üstüne yazılır.
macro_rules! merge {
    ($a:expr, $b:expr; $($f:ident),+) => { $( if $b.$f.is_some() { $a.$f = $b.$f.clone(); } )+ };
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RunProps {
    /// ASCII harflerinin yazı tipi; ötekilerinki ayrı yazılabilir.
    pub font: Option<String>,
    /// ASCII dışındaki Latin, Yunan ve Kiril harfleri.
    pub high: Option<String>,
    pub east: Option<String>,
    /// Arapça, İbranice gibi yazılar. `cs` bütün parçayı bu yazı tipine ve aşağıdaki boya geçirir.
    pub complex: Option<String>,
    pub cs: Option<bool>,
    pub size_cs: Option<f64>,
    pub bold_cs: Option<bool>,
    pub italic_cs: Option<bool>,
    /// Simge yazı tiplerinde harfi çizen; satırın ölçüsü yine `font`undur.
    pub drawn: Option<&'static str>,
    /// Çince, Japonca, Korece: her harf bir em genişliktedir.
    pub wide: bool,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// `None` = belirtilmemiş, `Some("auto")` = kendiliğinden (siyah).
    pub color: Option<String>,
    pub highlight: Option<String>,
    pub shade: Option<String>,
    pub vert: Option<String>,
    pub caps: Option<bool>,
    pub small_caps: Option<bool>,
    pub vanish: Option<bool>,
    pub spacing: Option<f64>,
    /// Bu boydan (punto) başlayarak harf çiftleri sıkıştırılır; 0 = hiç.
    pub kern: Option<f64>,
    pub lang: Option<String>,
    /// Taban çizgisinden yükseklik (`w:position`); eksi değer aşağı.
    pub raise: Option<f64>,
    /// Açılıp kapanan özelliklerden hangilerini bir stil düzeyi yazdı.
    pub(super) levels: u8,
}

impl RunProps {
    pub fn read(n: Option<Node>, theme: &ThemeFonts) -> Self {
        let Some(n) = n else { return Self::default() };
        let fonts = n.kid("rFonts");
        // Tema yazı tipi, yanında yazılı olandan önce gelir.
        let slot = |themed: &str, own: &str| {
            let f = fonts?;
            match f.attr(themed) {
                Some(t) => theme.face(t),
                None => f.attr(own).map(str::to_owned),
            }
        };
        let size = |k: &str| n.val(k).and_then(real).map(|s| (s / 2.0).clamp(1.0, 800.0));
        RunProps {
            font: slot("asciiTheme", "ascii"),
            high: slot("hAnsiTheme", "hAnsi"),
            // Temanın Doğu Asya yazı tipi dile göre değişir; bilinmeyeni boş kalır.
            east: fonts.and_then(|f| {
                let own = f.attr("eastAsiaTheme").is_none();
                own.then(|| f.attr("eastAsia"))?.map(str::to_owned)
            }),
            complex: slot("cstheme", "cs"),
            cs: n.flag("cs").or_else(|| n.flag("rtl")),
            size_cs: size("szCs"),
            bold_cs: n.flag("bCs"),
            italic_cs: n.flag("iCs"),
            drawn: None,
            wide: false,
            size: size("sz"),
            bold: n.flag("b"),
            italic: n.flag("i"),
            underline: n
                .kid("u")
                .map(|u| !matches!(u.attr("val"), None | Some("none"))),
            strike: n.flag("strike").or_else(|| n.flag("dstrike")),
            color: n.val("color").map(str::to_owned),
            highlight: n.val("highlight").map(str::to_owned),
            shade: n.kid("shd").and_then(shade),
            vert: n.val("vertAlign").map(str::to_owned),
            caps: n.flag("caps"),
            small_caps: n.flag("smallCaps"),
            vanish: n.flag("vanish"),
            spacing: twips(n.val("spacing")),
            kern: n.val("kern").and_then(real).map(|v| v / 2.0),
            lang: n.val("lang").map(str::to_owned),
            raise: n.val("position").and_then(real).map(|v| v / 2.0),
            levels: 0,
        }
    }

    pub fn over(&mut self, o: &Self) {
        merge!(self, o; font, high, east, complex, cs, size_cs, bold_cs, italic_cs, size, bold, italic, underline, strike, color, highlight, shade, vert,
            caps, small_caps, vanish, spacing, kern, lang, raise);
    }

    /// Bir üst stil düzeyi (tablo → paragraf → karakter). Kalın, italik gibi açılıp kapanan
    /// özellikler düzeyler arasında birbirini çevirir: kalın paragrafta kalın karakter stili ince
    /// yazar. Belgenin varsayılanı bir düzey sayılmaz.
    pub fn level(&mut self, o: &Self) {
        let mut own = o.clone();
        let mut seen = self.levels;
        let switches = [
            (&self.bold, &mut own.bold),
            (&self.italic, &mut own.italic),
            (&self.strike, &mut own.strike),
            (&self.caps, &mut own.caps),
            (&self.small_caps, &mut own.small_caps),
            (&self.vanish, &mut own.vanish),
            (&self.bold_cs, &mut own.bold_cs),
            (&self.italic_cs, &mut own.italic_cs),
        ];
        for (i, (below, mine)) in switches.into_iter().enumerate() {
            let Some(v) = *mine else { continue };
            if seen & (1 << i) != 0 {
                *mine = Some(v ^ below.unwrap_or(false));
            }
            seen |= 1 << i;
        }
        self.over(&own);
        self.levels = seen;
    }
}

/// Zemin rengi; "auto" ve desenler `None`/en yakın düz renk.
pub(crate) fn shade(n: Node) -> Option<String> {
    match n.attr("fill") {
        None | Some("auto") => Some("none".into()),
        Some(f) => Some(f.to_owned()),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Edge {
    pub width: f64,
    pub color: String,
    pub dash: Option<&'static str>,
    pub space: f64,
}

/// Kenarlık: yazılmamış (`None`), kapatılmış (`Some(None)`) ya da çizgi.
pub(crate) type Side = Option<Option<Edge>>;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Edges {
    pub top: Side,
    pub bottom: Side,
    pub left: Side,
    pub right: Side,
    pub inside_h: Side,
    pub inside_v: Side,
}

impl Edges {
    pub fn read(n: Option<Node>) -> Self {
        let Some(n) = n else { return Self::default() };
        let side = |names: &[&str]| -> Side {
            let e = names.iter().find_map(|k| n.kid(k))?;
            let style = e.attr("val").unwrap_or("nil");
            if matches!(style, "nil" | "none") {
                return Some(None);
            }
            let sz = e.attr("sz").and_then(real).unwrap_or(4.0);
            Some(Some(Edge {
                width: match style {
                    // ODT'de çizgisiz kenarın da iç boşluğu olur.
                    "pfSpace" => 0.0,
                    "double" => (sz / 8.0).clamp(0.25, 12.0) * 2.0,
                    _ => (sz / 8.0).clamp(0.25, 12.0),
                },
                color: e
                    .attr("color")
                    .filter(|c| *c != "auto")
                    .unwrap_or("000000")
                    .to_owned(),
                dash: match style {
                    "dotted" => Some("dotted"),
                    s if s.contains("dash") || s.contains("Dash") => Some("dashed"),
                    _ => None,
                },
                space: e
                    .attr("space")
                    .and_then(real)
                    .unwrap_or(0.0)
                    .clamp(0.0, 31.0),
            }))
        };
        Edges {
            top: side(&["top"]),
            bottom: side(&["bottom"]),
            left: side(&["left", "start"]),
            right: side(&["right", "end"]),
            inside_h: side(&["insideH"]),
            inside_v: side(&["insideV"]),
        }
    }

    pub fn over(&mut self, o: &Self) {
        merge!(self, o; top, bottom, left, right, inside_h, inside_v);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LineRule {
    /// Yazı tipinin satır yüksekliğinin katı.
    Times(f64),
    Exact(f64),
    AtLeast(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tab {
    pub at: f64,
    pub kind: String,
    /// Dolgunun motordaki numarası ve harfi.
    pub leader: Option<(u8, char)>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ParaProps {
    pub align: Option<String>,
    pub left: Option<f64>,
    pub right: Option<f64>,
    /// İlk satır girintisi; asılı girintide eksi.
    pub first: Option<f64>,
    pub before: Option<f64>,
    pub after: Option<f64>,
    /// HTML'den gelen "otomatik" aralık; yazılı değerin yerine geçer.
    pub before_auto: Option<bool>,
    pub after_auto: Option<bool>,
    pub line: Option<LineRule>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub break_before: Option<bool>,
    pub contextual: Option<bool>,
    pub snap: Option<bool>,
    /// Paragrafın tek satırı sayfada yalnız kalmaz.
    pub widow: Option<bool>,
    pub no_hyphens: Option<bool>,
    pub num_id: Option<String>,
    pub level: Option<usize>,
    pub shade: Option<String>,
    pub outline: Option<usize>,
    pub bidi: Option<bool>,
    pub borders: Edges,
    pub tabs: Vec<Tab>,
}

impl ParaProps {
    pub fn read(n: Option<Node>) -> Self {
        let Some(n) = n else { return Self::default() };
        let ind = n.kid("ind");
        let sp = n.kid("spacing");
        let auto = |k: &str| {
            sp.and_then(|s| s.attr(k))
                .map(|v| matches!(v, "1" | "true" | "on"))
        };
        let gap = |k: &str| twips(sp.and_then(|s| s.attr(k))).map(|v| v.max(0.0));
        let line = sp.and_then(|s| {
            let v = s.attr("line")?;
            Some(match s.attr("lineRule") {
                Some("exact") => LineRule::Exact(twips(Some(v))?.abs().max(1.0)),
                Some("atLeast") => LineRule::AtLeast(twips(Some(v))?.abs()),
                // "Strict" dosyalar burada da birim yazar: `12pt` = tek satır.
                _ => LineRule::Times((twips(Some(v))? / 12.0).clamp(0.1, 132.0)),
            })
        });
        let num = n.kid("numPr");
        ParaProps {
            align: n.val("jc").map(str::to_owned),
            left: twips(ind.and_then(|i| i.attr("left").or_else(|| i.attr("start")))),
            right: twips(ind.and_then(|i| i.attr("right").or_else(|| i.attr("end")))),
            first: twips(ind.and_then(|i| i.attr("hanging")))
                .map(|v| -v)
                .or_else(|| twips(ind.and_then(|i| i.attr("firstLine")))),
            before: gap("before"),
            after: gap("after"),
            before_auto: auto("beforeAutospacing"),
            after_auto: auto("afterAutospacing"),
            line,
            keep_next: n.flag("keepNext"),
            keep_lines: n.flag("keepLines"),
            break_before: n.flag("pageBreakBefore"),
            contextual: n.flag("contextualSpacing"),
            snap: n.flag("snapToGrid"),
            widow: n.flag("widowControl"),
            no_hyphens: n.flag("suppressAutoHyphens"),
            num_id: num.and_then(|x| x.val("numId")).map(str::to_owned),
            level: num.and_then(|x| x.val("ilvl")?.parse().ok()),
            shade: n.kid("shd").and_then(shade),
            outline: n.val("outlineLvl").and_then(|v| v.parse().ok()),
            bidi: n.flag("bidi"),
            borders: Edges::read(n.kid("pBdr")),
            tabs: n
                .kid("tabs")
                .iter()
                .flat_map(|t| t.kids("tab"))
                .filter_map(|t| {
                    Some(Tab {
                        at: twips(t.attr("pos"))?,
                        kind: t.attr("val").unwrap_or("left").to_owned(),
                        leader: match t.attr("leader") {
                            Some("dot") => Some((1, '.')),
                            Some("middleDot") => Some((2, '·')),
                            Some("hyphen") => Some((3, '-')),
                            Some("underscore" | "heavy") => Some((4, '_')),
                            _ => None,
                        },
                    })
                })
                .collect(),
        }
    }

    pub fn justified(&self) -> bool {
        matches!(
            self.align.as_deref(),
            Some("both" | "distribute" | "justify")
        )
    }

    pub fn over(&mut self, o: &Self) {
        merge!(self, o; align, left, right, first, before, after, before_auto, after_auto, line, keep_next, keep_lines,
            break_before, contextual, snap, widow, no_hyphens, num_id, level, shade, outline, bidi);
        self.borders.over(&o.borders);
        for t in &o.tabs {
            self.tabs.retain(|x| (x.at - t.at).abs() > 0.5);
            if t.kind != "clear" {
                self.tabs.push(t.clone());
            }
        }
    }
}

/// Tablo stilinin bir bölümü (bütün tablo, ilk satır, şerit …).
#[derive(Debug, Clone, Default)]
pub(crate) struct TablePart {
    pub para: ParaProps,
    pub run: RunProps,
    pub borders: Edges,
    pub fill: Option<String>,
    pub valign: Option<String>,
    /// Satırı her sayfada yinelenir.
    pub header: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TableStyle {
    pub whole: TablePart,
    pub margins: [Option<f64>; 4],
    pub parts: HashMap<String, TablePart>,
    /// Zincirinde Word'ün yerleşik "Normal Table"ı var; hücre boşluğunun varsayılanı ondan gelir.
    pub standard: bool,
    /// Bir şeridin satır ve sütun sayısı.
    pub bands: [Option<usize>; 2],
}

struct Style<'a> {
    base: Option<String>,
    node: Node<'a, 'a>,
}

#[derive(Debug, Default)]
pub(crate) struct ThemeFonts {
    pub major: Option<String>,
    pub minor: Option<String>,
    /// Sağdan sola yazıların yazı tipleri. Latin harfleri de bunlara bağlanabilir (`majorBidi`).
    pub major_bidi: Option<String>,
    pub minor_bidi: Option<String>,
}

/// Tema yazı tipi boş bırakılmışsa dilin yazısına göre seçilir.
fn script(lang: &str) -> &'static str {
    match lang.split(['-', '_']).next().unwrap_or("") {
        "he" | "iw" | "yi" => "Hebr",
        "th" => "Thai",
        "hi" | "mr" | "ne" | "sa" => "Deva",
        "bn" => "Beng",
        "pa" => "Guru",
        "gu" => "Gujr",
        "ta" => "Taml",
        "te" => "Telu",
        "kn" => "Knda",
        "ml" => "Mlym",
        _ => "Arab",
    }
}

impl ThemeFonts {
    pub fn load(xml: Option<&str>) -> Result<Self, OfficeError> {
        Self::with_bidi(xml, None)
    }

    /// `bidi`: ayarlarda yazılı sağdan sola yazı dili.
    pub fn with_bidi(xml: Option<&str>, bidi: Option<&str>) -> Result<Self, OfficeError> {
        let times = || Some("Times New Roman".to_owned());
        let Some(xml) = xml else {
            // Teması olmayan belgede Word kendi güncel temasını kullanır.
            return Ok(ThemeFonts {
                major: Some("Aptos Display".into()),
                minor: Some("Aptos".into()),
                major_bidi: times(),
                minor_bidi: times(),
            });
        };
        let doc = parse(xml)?;
        let set = |k: &str| doc.root_element().find(k);
        let name = |n: Node| {
            let f = n.attr("typeface")?;
            (!f.is_empty()).then(|| f.to_owned())
        };
        let latin = |k: &str| name(set(k)?.kid("latin")?);
        let bidi = |k: &str| {
            let n = set(k)?;
            let by_script = || {
                let wanted = script(bidi?);
                name(n.kids("font").find(|f| f.attr("script") == Some(wanted))?)
            };
            n.kid("cs").and_then(name).or_else(by_script)
        };
        Ok(ThemeFonts {
            major: latin("majorFont"),
            minor: latin("minorFont"),
            major_bidi: bidi("majorFont").or_else(times),
            minor_bidi: bidi("minorFont").or_else(times),
        })
    }

    fn face(&self, slot: &str) -> Option<String> {
        match slot {
            "majorBidi" => &self.major_bidi,
            "minorBidi" => &self.minor_bidi,
            s if s.starts_with("major") => &self.major,
            _ => &self.minor,
        }
        .clone()
    }
}

pub(crate) struct Styles<'a> {
    map: HashMap<String, Style<'a>>,
    /// Kendi `w:numPr`si olan paragraf stilleri, dosyadaki sırayla: stil, numara, düzey.
    numbered: Vec<(String, String, usize)>,
    pub theme: ThemeFonts,
    pub para: ParaProps,
    pub run: RunProps,
    pub default_para: Option<String>,
    pub default_table: Option<String>,
    /// Adı "Normal" olan stil: tablo satırının sonundaki işaret bu stildedir.
    pub normal: Option<String>,
}

impl<'a> Styles<'a> {
    pub fn load(root: Option<Node<'a, 'a>>, theme: ThemeFonts) -> Self {
        let mut st = Styles {
            map: HashMap::new(),
            numbered: vec![],
            // Varsayılan yazılmamışsa Word'ün kendi değerleri.
            run: RunProps {
                font: Some("Times New Roman".into()),
                high: Some("Times New Roman".into()),
                size: Some(10.0),
                ..Default::default()
            },
            para: ParaProps::default(),
            theme,
            default_para: None,
            default_table: None,
            normal: None,
        };
        let Some(root) = root else { return st };
        if let Some(d) = root.kid("docDefaults") {
            let r = RunProps::read(d.find("rPr"), &st.theme);
            st.run.over(&r);
            st.para = ParaProps::read(d.find("pPr"));
        }
        for s in root.kids("style") {
            let Some(id) = s.attr("styleId") else {
                continue;
            };
            if matches!(s.attr("default"), Some("1" | "true")) {
                match s.attr("type") {
                    Some("paragraph") => st.default_para = Some(id.to_owned()),
                    Some("table") => st.default_table = Some(id.to_owned()),
                    _ => {}
                }
            }
            if s.attr("type") == Some("paragraph") {
                if s.val("name")
                    .is_some_and(|n| n.eq_ignore_ascii_case("normal"))
                {
                    st.normal = Some(id.to_owned());
                }
                let own = ParaProps::read(s.kid("pPr"));
                if let Some(n) = own.num_id {
                    st.numbered.push((id.to_owned(), n, own.level.unwrap_or(0)));
                }
            }
            st.map.insert(
                id.to_owned(),
                Style {
                    base: s.val("basedOn").map(str::to_owned),
                    node: s,
                },
            );
        }
        st
    }

    /// Kökten başlayarak stil zinciri; döngü ve aşırı derinlik kesilir.
    fn chain(&self, id: &str) -> Vec<Node<'a, 'a>> {
        let mut out = vec![];
        let mut at = Some(id.to_owned());
        while let Some(s) = at.and_then(|i| self.map.get(&i)) {
            if out.len() >= 32 {
                break;
            }
            out.push(s.node);
            at = s.base.clone();
        }
        out.reverse();
        out
    }

    /// `id` stili `other` ya da ondan türemiş mi?
    pub fn derives(&self, id: &str, other: &str) -> bool {
        self.chain(id)
            .iter()
            .any(|n| n.attr("styleId") == Some(other))
    }

    pub fn has(&self, id: &str) -> bool {
        self.map.contains_key(id)
    }

    pub fn paragraph(&self, id: &str) -> (ParaProps, RunProps) {
        let mut p = ParaProps::default();
        let mut r = RunProps::default();
        for n in self.chain(id) {
            p.over(&ParaProps::read(n.kid("pPr")));
            r.over(&RunProps::read(n.kid("rPr"), &self.theme));
        }
        (p, r)
    }

    pub fn character(&self, id: &str) -> RunProps {
        let mut r = RunProps::default();
        for n in self.chain(id) {
            r.over(&RunProps::read(n.kid("rPr"), &self.theme));
        }
        r
    }

    pub fn table(&self, id: &str) -> TableStyle {
        let mut t = TableStyle::default();
        for n in self.chain(id) {
            self.part(&mut t.whole, n);
            // Word yerleşik "Normal Table"ın yazı ve paragraf biçimine bakmaz.
            if n.val("name")
                .is_some_and(|v| v.eq_ignore_ascii_case("normal table"))
            {
                t.whole.para = ParaProps::default();
                t.whole.run = RunProps::default();
                t.standard = true;
            }
            let pr = n.kid("tblPr");
            if let Some(m) = pr.and_then(|p| p.kid("tblCellMar")) {
                for (a, b) in t.margins.iter_mut().zip(margins(m)) {
                    *a = b.or(*a);
                }
            }
            for (b, k) in t
                .bands
                .iter_mut()
                .zip(["tblStyleRowBandSize", "tblStyleColBandSize"])
            {
                *b = pr.and_then(|p| p.val(k)?.parse().ok()).or(*b);
            }
            for c in n.kids("tblStylePr") {
                if let Some(k) = c.attr("type") {
                    let part = t.parts.entry(k.to_owned()).or_default();
                    self.part(part, c);
                }
            }
        }
        t
    }

    fn part(&self, p: &mut TablePart, n: Node) {
        p.para.over(&ParaProps::read(n.kid("pPr")));
        p.run.over(&RunProps::read(n.kid("rPr"), &self.theme));
        p.borders.over(&Edges::read(
            n.kid("tblPr").and_then(|t| t.kid("tblBorders")),
        ));
        if let Some(h) = n.kid("trPr").and_then(|r| r.flag("tblHeader")) {
            p.header = h;
        }
        if let Some(c) = n.kid("tcPr") {
            p.borders.over(&Edges::read(c.kid("tcBorders")));
            p.fill = c.kid("shd").and_then(shade).or(p.fill.take());
            p.valign = c.val("vAlign").map(str::to_owned).or(p.valign.take());
        }
    }
}

/// Üst, sağ, alt, sol hücre boşluğu.
pub(crate) fn margins(m: Node) -> [Option<f64>; 4] {
    let g = |a: &str, b: &str| twips(m.kid(a).or_else(|| m.kid(b)).and_then(|n| n.attr("w")));
    [
        g("top", "top"),
        g("right", "end"),
        g("bottom", "bottom"),
        g("left", "start"),
    ]
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Level {
    /// Düzeyin bağlı olduğu paragraf stili.
    style: Option<String>,
    /// Hangi düzeyden sonra baştan başlar (1'den); 0 = hiç.
    restart: Option<usize>,
    /// Üst düzeylerin numaraları da rakamla yazılır.
    legal: bool,
    pub start: i64,
    pub format: String,
    pub text: String,
    pub suffix: String,
    /// Etiketin, genişliğinin bu oranı kadar sola kayması (ODT: sağa dayalı 1, ortalı 0,5).
    pub shift: f64,
    pub para: ParaProps,
    pub run: RunProps,
}

#[derive(Debug, Default)]
pub(crate) struct Counters {
    /// Aynı soyut listeyi kullanan numaralar sayacı paylaşır.
    values: HashMap<String, Vec<Option<i64>>>,
    started: std::collections::HashSet<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Numbering {
    levels: HashMap<String, (String, Vec<Level>)>,
    /// Sayılmakta olan metnin durumu; üst bilgi, dipnot ve metin kutusu ayrı sayılır.
    pub state: Counters,
    overrides: HashMap<(String, usize), i64>,
    /// Soyut listenin düzeyi → ait olduğu paragraf stili.
    owners: HashMap<(String, usize), String>,
}

impl Numbering {
    pub fn load(xml: Option<&str>, styles: &Styles) -> Result<Self, OfficeError> {
        let mut out = Self::default();
        let Some(xml) = xml else { return Ok(out) };
        let doc = parse(xml)?;
        let root = doc.root_element();
        let read = |l: Node| Level {
            style: l.val("pStyle").map(str::to_owned),
            restart: l.val("lvlRestart").and_then(|s| s.parse().ok()),
            legal: l.flag("isLgl").unwrap_or(false),
            start: l.val("start").and_then(|s| s.parse().ok()).unwrap_or(1),
            format: l.val("numFmt").unwrap_or("decimal").to_owned(),
            text: l.val("lvlText").unwrap_or("").to_owned(),
            suffix: l.val("suff").unwrap_or("tab").to_owned(),
            shift: l.attr("pfShift").and_then(real).unwrap_or(0.0),
            para: ParaProps::read(l.kid("pPr")),
            run: RunProps::read(l.kid("rPr"), &styles.theme),
        };
        let index = |l: Node| {
            l.attr("ilvl")
                .and_then(|i| i.parse::<usize>().ok())
                .filter(|i| *i < 9)
        };
        let mut abstracts: HashMap<&str, Vec<Level>> = HashMap::new();
        for a in root.kids("abstractNum") {
            let mut v = vec![Level::default(); 9];
            for l in a.kids("lvl") {
                if let Some(i) = index(l) {
                    v[i] = read(l);
                }
            }
            if let Some(id) = a.attr("abstractNumId") {
                abstracts.insert(id, v);
            }
        }
        // Stile bağlı liste düzeylerini o stili tanımlayan listeden alır.
        let named: Vec<(&str, &str)> = root
            .kids("abstractNum")
            .filter_map(|a| Some((a.val("styleLink")?, a.attr("abstractNumId")?)))
            .collect();
        for a in root.kids("abstractNum") {
            let (Some(link), Some(id)) = (a.val("numStyleLink"), a.attr("abstractNumId")) else {
                continue;
            };
            let from = named.iter().find(|(n, _)| *n == link).map(|(_, i)| *i);
            if let Some(v) = from.and_then(|i| abstracts.get(i)).cloned() {
                abstracts.insert(id, v);
            }
        }
        let list_of: HashMap<&str, &str> = root
            .kids("num")
            .filter_map(|n| Some((n.attr("numId")?, n.val("abstractNumId")?)))
            .collect();
        for (abs, levels) in &abstracts {
            for (i, l) in levels.iter().enumerate() {
                let first = || {
                    let mut all = styles.numbered.iter();
                    all.find(|(_, n, at)| *at == i && list_of.get(n.as_str()) == Some(abs))
                        .map(|s| s.0.clone())
                };
                if let Some(s) = l.style.clone().or_else(first) {
                    out.owners.insert(((*abs).to_owned(), i), s);
                }
            }
        }
        for n in root.kids("num") {
            let (Some(id), Some(abs)) = (n.attr("numId"), n.val("abstractNumId")) else {
                continue;
            };
            let Some(mut levels) = abstracts.get(abs).cloned() else {
                continue;
            };
            for o in n.kids("lvlOverride") {
                let Some(i) = index(o) else { continue };
                if let Some(l) = o.kid("lvl") {
                    levels[i] = read(l);
                }
                if let Some(s) = o.val("startOverride").and_then(|s| s.parse().ok()) {
                    out.overrides.insert((id.to_owned(), i), s);
                }
            }
            out.levels.insert(id.to_owned(), (abs.to_owned(), levels));
        }
        Ok(out)
    }

    pub fn level(&self, id: &str, level: usize) -> Option<&Level> {
        self.levels.get(id)?.1.get(level)
    }

    /// Numaranın sayıldığı soyut liste.
    pub fn family(&self, id: &str) -> Option<String> {
        Some(self.levels.get(id)?.0.clone())
    }

    /// Bir düzey tek bir paragraf stilinindir: adını yazdığı ya da onu ilk kullanan stilin. Numarayı
    /// başka bir stilden alan paragraf numara göstermez ve sayılmaz.
    pub fn owner(&self, id: &str, level: usize) -> Option<&str> {
        let abs = self.levels.get(id)?.0.clone();
        self.owners.get(&(abs, level)).map(String::as_str)
    }

    /// Sayacı ilerletir ve satırın etiketini verir ("2.1.", "•").
    pub fn next(&mut self, id: &str, level: usize) -> Option<String> {
        let (abs, levels) = self.levels.get(id)?;
        let lv = levels.get(level)?;
        let c = self
            .state
            .values
            .entry(abs.clone())
            .or_insert_with(|| vec![None; 9]);
        if self.state.started.insert(id.to_owned()) {
            // Bu numara ilk kez kullanılıyor: istenen başlangıçlar uygulanır.
            for (i, x) in c.iter_mut().enumerate() {
                if let Some(s) = self.overrides.get(&(id.to_owned(), i)) {
                    *x = Some(s - 1);
                }
            }
        }
        c[level] = Some(c[level].map_or(lv.start, |v| v.saturating_add(1)));
        for (i, x) in c.iter_mut().enumerate().skip(level + 1) {
            if levels[i].restart.is_none_or(|r| level < r) {
                *x = None;
            }
        }
        if lv.format == "bullet" {
            return Some(lv.text.clone());
        }
        if lv.format == "none" {
            return Some(String::new());
        }
        let mut out = String::new();
        let mut it = lv.text.chars().peekable();
        while let Some(ch) = it.next() {
            let k = it
                .peek()
                .and_then(|d| d.to_digit(10))
                .filter(|d| (1..=9).contains(d));
            if let (true, Some(k)) = (ch == '%', k) {
                it.next();
                let i = k as usize - 1;
                let v = c[i].unwrap_or(levels[i].start);
                let plain = lv.legal && i != level;
                out += &ordinal(v, if plain { "decimal" } else { &levels[i].format });
            } else {
                out.push(ch);
            }
        }
        Some(out)
    }
}

pub(crate) fn ordinal(v: i64, format: &str) -> String {
    let letters = |base: u8| -> String {
        if v < 1 {
            return v.to_string();
        }
        // Word: z'den sonra aa, bb, cc.
        let k = ((v - 1) / 26 + 1).min(50) as usize;
        String::from((base + ((v - 1) % 26) as u8) as char).repeat(k)
    };
    match format {
        "lowerLetter" => letters(b'a'),
        "upperLetter" => letters(b'A'),
        "lowerRoman" => roman(v).to_lowercase(),
        "upperRoman" => roman(v),
        "decimalZero" if (0..10).contains(&v) => format!("0{v}"),
        _ => v.to_string(),
    }
}

fn roman(mut v: i64) -> String {
    if !(1..=4999).contains(&v) {
        return v.to_string();
    }
    let mut out = String::new();
    for (n, s) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while v >= n {
            out += s;
            v -= n;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_labels() {
        let xml = r#"<numbering>
          <abstractNum abstractNumId="7">
            <lvl ilvl="0"><start val="1"/><numFmt val="decimal"/><lvlText val="%1."/></lvl>
            <lvl ilvl="1"><start val="1"/><numFmt val="lowerLetter"/><lvlText val="%1.%2)"/></lvl>
          </abstractNum>
          <num numId="1"><abstractNumId val="7"/></num>
          <num numId="2"><abstractNumId val="7"/><lvlOverride ilvl="0"><startOverride val="5"/></lvlOverride></num>
        </numbering>"#;
        let st = Styles::load(None, ThemeFonts::default());
        let mut n = Numbering::load(Some(xml), &st).unwrap();
        let got: Vec<_> = [
            ("1", 0),
            ("1", 1),
            ("1", 1),
            ("1", 0),
            ("1", 1),
            ("2", 0),
            ("2", 0),
        ]
        .iter()
        .map(|(id, l)| n.next(id, *l).unwrap())
        .collect();
        assert_eq!(got, ["1.", "1.a)", "1.b)", "2.", "2.a)", "5.", "6."]);
        assert_eq!(n.next("99", 0), None);
    }

    /// `lvlRestart` 0 hiç, 1 yalnız en üst düzeyden sonra baştan başlatır; `isLgl` harfli üst düzeyi
    /// de rakamla yazar.
    #[test]
    fn restarts_and_legal_numbers() {
        let xml = r#"<numbering><abstractNum abstractNumId="7">
            <lvl ilvl="0"><start val="1"/><numFmt val="upperRoman"/><lvlText val="%1"/></lvl>
            <lvl ilvl="1"><start val="1"/><numFmt val="decimal"/><isLgl/><lvlText val="%1.%2"/></lvl>
            <lvl ilvl="2"><start val="1"/><numFmt val="decimal"/><lvlRestart val="1"/><lvlText val="%3"/></lvl>
            <lvl ilvl="3"><start val="1"/><numFmt val="decimal"/><lvlRestart val="0"/><lvlText val="%4"/></lvl>
          </abstractNum><num numId="1"><abstractNumId val="7"/></num></numbering>"#;
        let st = Styles::load(None, ThemeFonts::default());
        let mut n = Numbering::load(Some(xml), &st).unwrap();
        let got: Vec<_> = [0, 1, 2, 3, 1, 2, 3, 0, 2, 3]
            .iter()
            .map(|l| n.next("1", *l).unwrap())
            .collect();
        assert_eq!(got, ["I", "1.1", "1", "1", "1.2", "2", "2", "II", "1", "3"]);
    }

    /// Türü yazılmamış alt çizgi çizilmez.
    #[test]
    fn an_underline_needs_a_kind() {
        let u = |xml: &str| {
            let doc = parse(xml).unwrap();
            RunProps::read(Some(doc.root_element()), &ThemeFonts::default()).underline
        };
        assert_eq!(u(r#"<rPr><u val="single"/></rPr>"#), Some(true));
        assert_eq!(u(r#"<rPr><u color="000000"/></rPr>"#), Some(false));
        assert_eq!(u("<rPr/>"), None);
    }

    #[test]
    fn ordinals() {
        assert_eq!(ordinal(28, "lowerLetter"), "bb");
        assert_eq!(ordinal(1994, "upperRoman"), "MCMXCIV");
        assert_eq!(ordinal(-3, "lowerRoman"), "-3");
        assert_eq!(ordinal(i64::MAX, "upperLetter").len(), 50);
    }

    #[test]
    fn style_loops_end() {
        let xml = r#"<styles><style type="paragraph" styleId="a"><basedOn val="b"/></style>
            <style type="paragraph" styleId="b"><basedOn val="a"/><pPr><jc val="center"/></pPr></style></styles>"#;
        let doc = parse(xml).unwrap();
        let st = Styles::load(Some(doc.root_element()), ThemeFonts::default());
        assert_eq!(st.paragraph("a").0.align.as_deref(), Some("center"));
    }
}
