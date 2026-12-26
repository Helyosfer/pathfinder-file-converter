//! `styles.xml` ve tema renkleri.

use std::borrow::Cow;
use std::collections::HashMap;

use roxmltree::Node;

use super::grid::DOT;
use super::numfmt::{self, Ink};
use super::tablestyle::{Part, TableStyle};
use crate::drawing::theme::Theme;
use crate::typeset::{pt, rgb};
use crate::xml::{parse, real, NodeExt};
use crate::{Locale, OfficeError};

#[derive(Debug, Clone, Default)]
pub(crate) struct FontStyle {
    pub name: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Üs (artı) ya da alt simge (eksi).
    pub raise: i8,
    pub color: Option<String>,
}

const THIN: f64 = 0.45;
const MEDIUM: f64 = 1.0;
const THICK: f64 = 1.45;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub width: f64,
    /// Çizgi ve boşluk uzunlukları, punto.
    pub dash: Option<&'static [f64]>,
    pub double: bool,
    pub color: String,
}

impl Line {
    /// Aynı kenarı iki hücre de çiziyorsa kalını geçerlidir.
    pub fn weight(&self) -> f64 {
        self.width + if self.double { 1.0 } else { 0.0 }
            - if self.dash.is_some() { 0.05 } else { 0.0 }
    }

    /// Kâğıttaki kalınlık. Excel ince, orta ve kalın çizgiyi 8, 16 ve 24 yazıcı noktası çizer; kıl
    /// çizgi her ölçekte tek noktadır.
    fn drawn(&self, scale: f64, excel: bool) -> f64 {
        if !excel {
            return (self.width * scale).max(0.1);
        }
        let dots = match self.width {
            w if w < THIN => return DOT,
            w if w < MEDIUM => 8.0,
            w if w < THICK => 16.0,
            _ => 24.0,
        };
        (dots * scale).round().max(1.0) * DOT
    }

    /// Çizilecek çizgiler: kenardan uzaklık ve biçim. Çift çizgi iki ince çizgidir.
    pub fn code(&self, scale: f64, excel: bool) -> Vec<(f64, String)> {
        let color = rgb(&self.color).unwrap_or("black".into());
        let dash = match self.dash {
            Some(d) => {
                let list: Vec<_> = d.iter().map(|v| pt((v * scale).max(0.1))).collect();
                format!(", dash: ({},)", list.join(", "))
            }
            None => ", cap: \"square\"".into(),
        };
        let code = |w: f64| format!("(thickness: {}, paint: {color}{dash})", pt(w));
        let width = self.drawn(scale, excel);
        // Excel'de çift çizginin iki ince çizgisi, birer çizgi kalınlığı aralıkla durur.
        match (self.double, excel) {
            (true, true) => vec![(-width, code(width)), (width, code(width))],
            (true, false) => {
                let (off, thin) = (0.36 * scale, code((0.3 * scale).max(0.1)));
                vec![(-off, thin.clone()), (off, thin)]
            }
            _ => vec![(0.0, code(width))],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Borders {
    pub left: Option<Line>,
    pub right: Option<Line>,
    pub top: Option<Line>,
    pub bottom: Option<Line>,
    /// Köşegen: çizgi, sol alttan sağ üste mi, sol üstten sağ alta mı.
    pub diagonal: Option<(Line, bool, bool)>,
}

impl Borders {
    pub fn any(&self) -> bool {
        self.left.is_some()
            || self.right.is_some()
            || self.top.is_some()
            || self.bottom.is_some()
            || self.diagonal.is_some()
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Xf {
    pub num_fmt: u32,
    pub font: usize,
    pub fill: usize,
    pub border: usize,
    pub horizontal: Option<String>,
    pub vertical: Option<String>,
    pub wrap: bool,
    pub shrink: bool,
    pub indent: f64,
    pub rotation: i32,
}

impl Xf {
    /// Yazı hücrenin genişliğinde satırlara bölünür.
    pub fn wraps(&self) -> bool {
        self.wrap || matches!(self.horizontal.as_deref(), Some("justify" | "distributed"))
    }
}

/// Üstüne yazılan biçim (koşullu biçimlendirme ve tablo stilleri).
#[derive(Debug, Clone, Default)]
pub(crate) struct Dxf {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub strike: Option<bool>,
    pub underline: Option<bool>,
    pub color: Option<String>,
    pub fill: Option<String>,
    pub borders: Option<Borders>,
    /// Tablo stilinin iç çizgileri: yatay ve düşey.
    pub inner: (Option<Line>, Option<Line>),
    pub code: Option<String>,
}

impl Dxf {
    pub fn fill_gaps(&mut self, d: &Dxf) {
        self.bold = self.bold.or(d.bold);
        self.italic = self.italic.or(d.italic);
        self.strike = self.strike.or(d.strike);
        self.underline = self.underline.or(d.underline);
        self.color = self.color.take().or_else(|| d.color.clone());
        self.fill = self.fill.take().or_else(|| d.fill.clone());
        self.borders = self.borders.take().or_else(|| d.borders.clone());
        self.code = self.code.take().or_else(|| d.code.clone());
    }
}

#[derive(Debug, Default)]
pub(crate) struct Styles {
    pub dxfs: Vec<Dxf>,
    /// Belgenin kendi tablo stilleri.
    pub(super) table_styles: Vec<(String, TableStyle)>,
    pub fonts: Vec<FontStyle>,
    pub fills: Vec<Option<String>>,
    pub borders: Vec<Borders>,
    pub xfs: Vec<Xf>,
    blank: Xf,
    formats: HashMap<u32, String>,
    pub palette: Palette,
}

/// Tema (12 renk, Excel'in sırasıyla; gövde yazı tipi) ve eski numaralı renkler.
#[derive(Debug, Clone)]
pub(crate) struct Palette {
    pub theme: Vec<String>,
    pub font: String,
    indexed: Vec<String>,
    /// Zemin/yazı adlarının (`bg1`, `tx1`…) temadaki yeri; yalnız sunumda değişir.
    pub map: [usize; 12],
    /// Temanın dolgu ve çizgi biçimleri.
    pub art: Theme,
}

impl Default for Palette {
    fn default() -> Self {
        let own = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect();
        Palette {
            theme: own(&[
                "FFFFFF", "000000", "E7E6E6", "44546A", "4472C4", "ED7D31", "A5A5A5", "FFC000",
                "5B9BD5", "70AD47", "0563C1", "954F72",
            ]),
            font: "Calibri".into(),
            indexed: own(&[
                "000000", "FFFFFF", "FF0000", "00FF00", "0000FF", "FFFF00", "FF00FF", "00FFFF",
                "000000", "FFFFFF", "FF0000", "00FF00", "0000FF", "FFFF00", "FF00FF", "00FFFF",
                "800000", "008000", "000080", "808000", "800080", "008080", "C0C0C0", "808080",
                "9999FF", "993366", "FFFFCC", "CCFFFF", "660066", "FF8080", "0066CC", "CCCCFF",
                "000080", "FF00FF", "FFFF00", "00FFFF", "800080", "800000", "008080", "0000FF",
                "00CCFF", "CCFFFF", "CCFFCC", "FFFF99", "99CCFF", "FF99CC", "CC99FF", "FFCC99",
                "3366FF", "33CCCC", "99CC00", "FFCC00", "FF9900", "FF6600", "666699", "969696",
                "003366", "339966", "003300", "333300", "993300", "993366", "333399", "333333",
            ]),
            map: std::array::from_fn(|i| i),
            art: Theme::default(),
        }
    }
}

impl Palette {
    pub fn with_theme(theme_xml: Option<&str>) -> Result<Self, OfficeError> {
        let mut p = Palette::default();
        let Some(text) = theme_xml else { return Ok(p) };
        let doc = parse(text)?;
        p.art = Theme::read(doc.root_element());
        let minor = doc.root_element().find("minorFont");
        if let Some(f) = minor
            .and_then(|m| m.kid("latin"))
            .and_then(|l| l.attr("typeface"))
            .filter(|f| !f.trim().is_empty())
        {
            p.font = f.to_owned();
        }
        let Some(scheme) = doc.root_element().find("clrScheme") else {
            return Ok(p);
        };
        const ORDER: [&str; 12] = [
            "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5",
            "accent6", "hlink", "folHlink",
        ];
        for (i, name) in ORDER.iter().enumerate() {
            let color = scheme.kid(name).and_then(|n| n.first_element_child());
            // `lastClr` kaydedenin ekranındaki renktir (yeşil pencere gibi) ve yazılmayabilir.
            let hex = color.and_then(|c| match c.attr("val") {
                Some("window") => Some("FFFFFF"),
                Some("windowText") => Some("000000"),
                v => c.attr("lastClr").or(v),
            });
            if let Some(hex) = hex.filter(|h| h.len() == 6) {
                p.theme[i] = hex.to_owned();
            }
        }
        Ok(p)
    }

    /// Sayı biçiminin rengi. `[Color1]` eski renk tablosunun sekizinci rengidir.
    pub fn ink(&self, ink: Ink) -> String {
        match ink {
            Ink::Rgb(c) => c.to_owned(),
            Ink::Numbered(n) => self.indexed.get(n + 7).cloned().unwrap_or_default(),
        }
    }

    /// `<color theme|rgb|indexed tint>`; "otomatik" renk `None`. Birden çoğu yazılmışsa Excel
    /// sırayla tema, RGB ve numaralı renge bakar.
    pub fn resolve(&self, n: Node) -> Option<String> {
        let number = |k: &str| n.attr(k).and_then(|t| t.parse::<usize>().ok());
        let base = if let Some(i) = number("theme") {
            self.theme.get(i).cloned()
        } else if let Some(rgb) = n.attr("rgb") {
            (rgb.is_ascii() && rgb.len() >= 6).then(|| rgb[rgb.len() - 6..].to_owned())
        } else {
            match number("indexed")? {
                // Pencerenin yazı ve zemin rengi.
                64 => Some("000000".to_owned()),
                65 => Some("FFFFFF".to_owned()),
                i => self.indexed.get(i).cloned(),
            }
        }?;
        let tint = n
            .attr("tint")
            .and_then(real)
            .unwrap_or(0.0)
            .clamp(-1.0, 1.0);
        Some(tinted(&base, tint))
    }
}

/// Excel'in açma/koyulaştırması: HSL'de yalnız parlaklık değişir.
pub(crate) fn tinted(hex: &str, tint: f64) -> String {
    let Ok(v) = u32::from_str_radix(hex, 16) else {
        return "000000".into();
    };
    if tint == 0.0 {
        return hex.to_owned();
    }
    let c = [16, 8, 0].map(|s| f64::from((v >> s) & 0xFF) / 255.0);
    let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let l = (max + min) / 2.0;
    let d = max - min;
    let s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs())
    };
    let h = if d == 0.0 {
        0.0
    } else if max == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if max == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    let l = if tint < 0.0 {
        l * (1.0 + tint)
    } else {
        l * (1.0 - tint) + tint
    }
    .clamp(0.0, 1.0);
    let q = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = q * (1.0 - (h % 2.0 - 1.0).abs());
    let m = l - q / 2.0;
    let (r, g, b) = match h as u32 {
        0 => (q, x, 0.0),
        1 => (x, q, 0.0),
        2 => (0.0, q, x),
        3 => (0.0, x, q),
        4 => (x, 0.0, q),
        _ => (q, 0.0, x),
    };
    let to = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("{:02X}{:02X}{:02X}", to(r), to(g), to(b))
}

pub(crate) fn font(n: Node, palette: &Palette) -> FontStyle {
    FontStyle {
        name: n
            .val("name")
            .or_else(|| n.val("rFont"))
            .unwrap_or("Calibri")
            .to_owned(),
        size: n.val("sz").and_then(real).unwrap_or(11.0).clamp(1.0, 409.0),
        bold: n.flag("b").unwrap_or(false),
        italic: n.flag("i").unwrap_or(false),
        underline: n.kid("u").is_some_and(|u| u.attr("val") != Some("none")),
        strike: n.flag("strike").unwrap_or(false),
        raise: match n.val("vertAlign") {
            Some("superscript") => 1,
            Some("subscript") => -1,
            _ => 0,
        },
        color: n.kid("color").and_then(|c| palette.resolve(c)),
    }
}

/// Hücre dolgusu tek renge iner: desen, çizgilerinin kapladığı oranda karışır; geçiş ilk iki
/// renginin ortasıdır. Koşullu biçimde (`dxf`) düz dolgunun rengi `bgColor`dadır.
fn fill(f: Node, palette: &Palette, dxf: bool) -> Option<String> {
    if let Some(g) = f.kid("gradientFill") {
        let mut stops = g
            .kids("stop")
            .filter_map(|s| s.kid("color"))
            .filter_map(|c| palette.resolve(c));
        let first = stops.next()?;
        return Some(match stops.next() {
            Some(second) => mixed(&first, &second, 0.5),
            None => first,
        });
    }
    let p = f.kid("patternFill")?;
    let color = |k: &str| p.kid(k).and_then(|c| palette.resolve(c));
    let (ink, paper) = (color("fgColor"), color("bgColor"));
    let share = match p.attr("patternType") {
        Some("none") => return None,
        None if !dxf => return None,
        None | Some("solid") if dxf => return paper.or(ink),
        Some("solid") => return ink,
        Some("gray0625") => 0.0625,
        Some("gray125") => 0.125,
        Some(
            "mediumGray" | "darkDown" | "darkUp" | "darkGrid" | "darkHorizontal" | "darkVertical",
        ) => 0.5,
        Some("darkGray" | "darkTrellis") => 0.75,
        Some("lightTrellis") => 0.375,
        Some("lightGrid") => 0.4375,
        _ => 0.25,
    };
    Some(mixed(
        paper.as_deref().unwrap_or("FFFFFF"),
        ink.as_deref().unwrap_or("000000"),
        share,
    ))
}

/// Kenarlık ve (tablo stilinde) iç çizgiler: yatay, düşey.
fn border(b: &Node, palette: &Palette) -> (Borders, (Option<Line>, Option<Line>)) {
    let side = |name: &str, alt: &str| {
        let n = b.kid(name).or_else(|| b.kid(alt))?;
        let (width, dash): (f64, Option<&'static [f64]>) = match n.attr("style")? {
            "none" => return None,
            "hair" => (0.1, None),
            "thin" | "double" => (THIN, None),
            "medium" => (MEDIUM, None),
            "thick" => (THICK, None),
            "dotted" => (THIN, Some(&[0.75, 0.75])),
            "dashed" => (THIN, Some(&[2.25, 1.0])),
            "dashDot" => (THIN, Some(&[4.5, 1.5, 1.5, 1.5])),
            "dashDotDot" => (THIN, Some(&[4.5, 1.5, 1.5, 1.5, 1.5, 1.5])),
            "mediumDashDot" => (MEDIUM, Some(&[6.0, 2.0, 2.0, 2.0])),
            "mediumDashDotDot" => (MEDIUM, Some(&[6.0, 2.0, 2.0, 2.0, 2.0, 2.0])),
            "mediumDashed" => (MEDIUM, Some(&[6.0, 2.0])),
            "slantDashDot" => (MEDIUM, Some(&[6.0, 1.5, 2.5, 1.5])),
            _ => (THIN, None),
        };
        let color = n
            .kid("color")
            .and_then(|c| palette.resolve(c))
            .unwrap_or("000000".into());
        Some(Line {
            width,
            dash,
            double: n.attr("style") == Some("double"),
            color,
        })
    };
    let on = |k: &str| matches!(b.attr(k), Some("1" | "true"));
    let (up, down) = (on("diagonalUp"), on("diagonalDown"));
    let outer = Borders {
        left: side("left", "start"),
        right: side("right", "end"),
        top: side("top", "top"),
        bottom: side("bottom", "bottom"),
        diagonal: side("diagonal", "diagonal")
            .filter(|_| up || down)
            .map(|l| (l, up, down)),
    };
    let inner = |name: &str| side(name, name);
    (outer, (inner("horizontal"), inner("vertical")))
}

/// Üstüne yazılan biçim: `dxf`.
pub(super) fn dxf(d: &Node, palette: &Palette) -> Dxf {
    let f = d.kid("font");
    let (borders, inner) = d.kid("border").map(|b| border(&b, palette)).unzip();
    Dxf {
        bold: f.and_then(|f| f.flag("b")),
        italic: f.and_then(|f| f.flag("i")),
        strike: f.and_then(|f| f.flag("strike")),
        underline: f
            .and_then(|f| f.kid("u"))
            .map(|u| u.attr("val") != Some("none")),
        color: f
            .and_then(|f| f.kid("color"))
            .and_then(|c| palette.resolve(c)),
        fill: d.kid("fill").and_then(|f| fill(f, palette, true)),
        borders,
        inner: inner.unwrap_or_default(),
        code: d
            .kid("numFmt")
            .and_then(|n| n.attr("formatCode"))
            .map(str::to_owned),
    }
}

/// İki rengin karışımı; `share` ikincinin payı.
pub(crate) fn mixed(a: &str, b: &str, share: f64) -> String {
    let get = |h: &str| u32::from_str_radix(h, 16).unwrap_or(0);
    let (a, b) = (get(a), get(b));
    let c = [16, 8, 0].map(|s| {
        let (x, y) = (f64::from((a >> s) & 0xFF), f64::from((b >> s) & 0xFF));
        (x + (y - x) * share).round() as u8
    });
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

impl Styles {
    pub fn load(xml: Option<&str>, palette: Palette) -> Result<Self, OfficeError> {
        let mut st = Styles {
            palette,
            ..Default::default()
        };
        let Some(text) = xml else { return Ok(st) };
        let doc = parse(text)?;
        let root = doc.root_element();
        // Başka programların `mc:AlternateContent` içine koyduğu öğeler de sıradadır: tanınmayan
        // uzantının yerine `Fallback` alınır.
        let list = |group: &str, name: &'static str| {
            let mut out = vec![];
            for n in root.kid(group).iter().flat_map(|g| g.children()) {
                if n.local() == name {
                    out.push(n);
                } else if n.local() == "AlternateContent" {
                    let own = n.kid("Fallback").or_else(|| n.kid("Choice"));
                    out.extend(own.iter().flat_map(|c| c.kids(name)));
                }
            }
            out
        };
        // Belge eski numaralı renkleri kendisi tanımlayabilir.
        for (i, c) in root
            .kid("colors")
            .and_then(|c| c.kid("indexedColors"))
            .iter()
            .flat_map(|c| c.kids("rgbColor"))
            .take(64)
            .enumerate()
        {
            let hex = c.attr("rgb").filter(|h| h.is_ascii() && h.len() >= 6);
            if let (Some(h), Some(own)) = (hex, st.palette.indexed.get_mut(i)) {
                *own = h[h.len() - 6..].to_owned();
            }
        }
        for f in list("numFmts", "numFmt") {
            if let (Some(id), Some(code)) = (f.attr("numFmtId"), f.attr("formatCode")) {
                if let Ok(id) = id.parse() {
                    st.formats.insert(id, code.to_owned());
                }
            }
        }
        st.fonts = list("fonts", "font")
            .iter()
            .map(|n| font(*n, &st.palette))
            .collect();
        st.fills = list("fills", "fill")
            .iter()
            .map(|f| fill(*f, &st.palette, false))
            .collect();
        let borders: Vec<Borders> = list("borders", "border")
            .iter()
            .map(|b| border(b, &st.palette).0)
            .collect();
        let dxfs: Vec<Dxf> = list("dxfs", "dxf")
            .iter()
            .map(|d| dxf(d, &st.palette))
            .collect();
        st.table_styles = list("tableStyles", "tableStyle")
            .iter()
            .filter_map(|t| {
                let mut own = TableStyle::default();
                for e in t.kids("tableStyleElement") {
                    let look = e
                        .attr("dxfId")
                        .and_then(|i| dxfs.get(i.parse::<usize>().ok()?));
                    let size = e.attr("size").and_then(|s| s.parse().ok()).unwrap_or(1);
                    if let (Some(p), Some(d)) = (e.attr("type").and_then(Part::named), look) {
                        own.set(p, d.clone(), size);
                    }
                }
                Some((t.attr("name")?.to_owned(), own))
            })
            .collect();
        (st.borders, st.dxfs) = (borders, dxfs);
        st.xfs = list("cellXfs", "xf")
            .iter()
            .map(|x| {
                let num = |a: &str| x.attr(a).and_then(|v| v.parse().ok()).unwrap_or(0);
                let al = x.kid("alignment");
                let on = |v: Option<&str>| matches!(v, Some("1" | "true"));
                Xf {
                    num_fmt: num("numFmtId") as u32,
                    font: num("fontId"),
                    fill: num("fillId"),
                    border: num("borderId"),
                    horizontal: al.and_then(|a| a.attr("horizontal")).map(str::to_owned),
                    vertical: al.and_then(|a| a.attr("vertical")).map(str::to_owned),
                    wrap: al.is_some_and(|a| on(a.attr("wrapText"))),
                    shrink: al.is_some_and(|a| on(a.attr("shrinkToFit"))),
                    indent: al
                        .and_then(|a| a.attr("indent")?.parse().ok())
                        .unwrap_or(0.0),
                    rotation: al
                        .and_then(|a| a.attr("textRotation")?.parse().ok())
                        .unwrap_or(0),
                }
            })
            .collect();
        Ok(st)
    }

    /// Hücre biçimi; tanımsızsa düz.
    pub fn xf(&self, style: usize) -> &Xf {
        self.xfs.get(style).unwrap_or(&self.blank)
    }

    /// Biçim dosyası hiç yazı tipi vermiyorsa Arial 10: LibreOffice ve eski Excel'in varsayılanı.
    pub fn font(&self, i: usize) -> FontStyle {
        let found = self.fonts.get(i).or(self.fonts.first());
        found.cloned().unwrap_or_else(|| FontStyle {
            name: "Arial".into(),
            size: 10.0,
            ..Default::default()
        })
    }

    pub fn code(&self, style: usize, l: Locale) -> Cow<'_, str> {
        let id = self.xfs.get(style).map_or(0, |x| x.num_fmt);
        self.formats
            .get(&id)
            .map_or_else(|| numfmt::builtin(id, l), |f| f.as_str().into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(body: &str) -> Styles {
        let xml = format!(r#"<styleSheet xmlns:mc="mc">{body}</styleSheet>"#);
        Styles::load(Some(&xml), Palette::default()).unwrap()
    }

    /// Pencere rengi kaydedenin ekranından ya da `val`in altı harfinden alınmaz.
    #[test]
    fn system_colors_are_black_and_white() {
        for (light, dark) in [
            (r#"val="window""#, r#"val="windowText""#),
            (
                r#"val="window" lastClr="C7EDCC""#,
                r#"val="windowText" lastClr="FFFFFF""#,
            ),
        ] {
            let p = Palette::with_theme(Some(&format!(
                r#"<theme><clrScheme><dk1><sysClr {dark}/></dk1><lt1><sysClr {light}/></lt1><dk2><srgbClr val="1F497D"/></dk2><lt2><sysClr val="menu" lastClr="F0F0F0"/></lt2></clrScheme></theme>"#
            )))
            .unwrap();
            assert_eq!(p.theme[..4], ["FFFFFF", "000000", "F0F0F0", "1F497D"]);
        }
    }

    #[test]
    fn colors_and_fills() {
        let solid = |c: &str| {
            format!(r#"<fill><patternFill patternType="solid"><fgColor {c}/></patternFill></fill>"#)
        };
        let pattern = |k: &str, c: &str| {
            format!(r#"<fill><patternFill patternType="{k}">{c}</patternFill></fill>"#)
        };
        let st = load(&format!(
            r#"<fills>{}{}{}{}{}{}{}</fills><colors><indexedColors><rgbColor rgb="00000000"/><rgbColor rgb="00123456"/></indexedColors></colors>"#,
            // Birden çok renk yazılmışsa tema önce gelir.
            solid(r#"theme="1" rgb="FFFFFFFF""#),
            solid(r#"indexed="1""#),
            solid(r#"indexed="64""#),
            pattern("none", ""),
            pattern("gray125", ""),
            pattern(
                "darkGray",
                r#"<fgColor rgb="FFFF0000"/><bgColor rgb="FF0000FF"/>"#
            ),
            r#"<fill><gradientFill><stop position="0"><color rgb="FFFFFFFF"/></stop><stop position="1"><color rgb="FF000000"/></stop></gradientFill></fill>"#
        ));
        let fills: Vec<_> = st.fills.iter().map(Option::as_deref).collect();
        assert_eq!(
            fills,
            [
                Some("000000"),
                Some("123456"),
                Some("000000"),
                None,
                Some("DFDFDF"),
                Some("BF0040"),
                Some("808080")
            ]
        );
    }

    #[test]
    fn items_wrapped_by_other_programs_keep_their_place() {
        let font = |size: u32| format!(r#"<font><sz val="{size}"/></font>"#);
        let st = load(&format!(
            r#"<fonts>{}<mc:AlternateContent><mc:Choice Requires="hs">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>{}</fonts>"#,
            font(8),
            font(99),
            font(9),
            font(10)
        ));
        let sizes: Vec<_> = st.fonts.iter().map(|f| f.size).collect();
        assert_eq!(sizes, [8.0, 9.0, 10.0]);
    }

    #[test]
    fn differences_carry_number_formats_and_own_table_styles() {
        let st = load(
            r#"<dxfs><dxf><numFmt numFmtId="200" formatCode="0.00"/><fill><patternFill><bgColor rgb="FF00FF00"/></patternFill></fill></dxf>
            <dxf><border><top style="thin"/><horizontal style="double"/></border></dxf></dxfs>
            <tableStyles><tableStyle name="Benim"><tableStyleElement type="wholeTable" dxfId="1"/><tableStyleElement type="firstRowStripe" size="2" dxfId="0"/></tableStyle></tableStyles>"#,
        );
        assert_eq!(st.dxfs[0].code.as_deref(), Some("0.00"));
        assert_eq!(st.dxfs[0].fill.as_deref(), Some("00FF00"));
        assert!(st.dxfs[1].inner.0.as_ref().unwrap().double);
        assert_eq!(st.table_styles[0].0, "Benim");
    }

    /// Kalınlıklar gerçek Excel PDF'lerinden: ince, orta ve kalın 8, 16 ve 24 nokta. Kıl çizgi
    /// küçültülen kâğıtta da tek noktadır; çift çizgi iki ince çizgidir.
    #[test]
    fn borders_have_the_weight_excel_prints() {
        let st = load(
            r#"<borders><border><left style="thin"/><right style="medium"/><top style="thick"/><bottom style="hair"/></border>
            <border><left style="double"/></border></borders>"#,
        );
        let b = &st.borders[0];
        let drawn = |l: &Option<Line>, k: f64| {
            let list = l.as_ref().unwrap().code(k, true);
            let of = |(at, code): &(f64, String)| {
                let w = code.split_once("thickness: ").unwrap().1;
                (*at, w.split_once(',').unwrap().0.to_owned())
            };
            list.iter().map(of).collect::<Vec<_>>()
        };
        let one = |w: f64| vec![(0.0, pt(w))];
        for (line, full, half) in [
            (&b.left, 0.96, 0.48),
            (&b.right, 1.92, 0.96),
            (&b.top, 2.88, 1.44),
            (&b.bottom, 0.12, 0.12),
        ] {
            assert_eq!((drawn(line, 1.0), drawn(line, 0.5)), (one(full), one(half)));
        }
        let pair = drawn(&st.borders[1].left, 1.0);
        assert_eq!(pair, [(-0.96, pt(0.96)), (0.96, pt(0.96))]);
    }
}
