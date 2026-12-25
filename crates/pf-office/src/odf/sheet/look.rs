//! Hücre biçimleri: kalıtım zinciri, basımda gerekenlere indirgenir.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::odf::style::{position, Bag, Border, Scope, Script, Style, Styles};
use crate::odf::{len, percent};
use crate::xml::{real, NodeExt};
use roxmltree::Node;

/// LibreOffice'in varsayılan hücre iç boşluğu: 0,35 mm.
const PAD: f64 = 0.35 * 72.0 / 25.4;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Font {
    /// Belgedeki ad; eldeki karşılığı basarken bulunur.
    pub name: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub under: Option<Line>,
    pub strike: bool,
    /// `None`: kendiliğinden (zemine göre siyah ya da beyaz).
    pub color: Option<String>,
    /// Yukarı kayma ve boyut, yazının boyuna oranla.
    pub raise: Option<(f64, f64)>,
    pub spacing: f64,
    pub kerning: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Line {
    Single,
    Double,
    Dotted,
    Dashed,
    Wave,
}

impl Font {
    pub fn read(st: &Styles, b: &Bag, script: Script) -> Font {
        let x = script.suffix();
        let get = |k: &str| {
            b.get(&format!("{k}{x}"))
                .or_else(|| b.get(k).filter(|_| x.is_empty()))
        };
        let under = match b
            .get("text-underline-style")
            .or_else(|| b.get("text-underline-type"))
        {
            None | Some("none") => None,
            _ if b.is("text-underline-type", "none") => None,
            _ if b.is("text-underline-type", "double") => Some(Line::Double),
            Some("dotted") => Some(Line::Dotted),
            Some("dash" | "long-dash" | "dot-dash" | "dot-dot-dash") => Some(Line::Dashed),
            Some("wave") => Some(Line::Wave),
            _ => Some(Line::Single),
        };
        let strike = b
            .get("text-line-through-style")
            .or_else(|| b.get("text-line-through-type"))
            .is_some_and(|v| v != "none")
            && !b.is("text-line-through-type", "none");
        Font {
            name: st
                .font(b, x)
                .or_else(|| st.font(b, ""))
                .unwrap_or_else(|| "Liberation Sans".into()),
            size: get("font-size")
                .and_then(len)
                .unwrap_or(10.0)
                .clamp(1.0, 400.0),
            bold: get("font-weight")
                .is_some_and(|w| w == "bold" || real(w).is_some_and(|w| w >= 600.0)),
            italic: get("font-style").is_some_and(|s| s != "normal"),
            under,
            strike,
            color: if b.is("use-window-font-color", "true") {
                None
            } else {
                b.color("color")
            },
            raise: b
                .get("text-position")
                .map(position)
                .filter(|(up, _)| *up != 0.0),
            spacing: b
                .get("letter-spacing")
                .and_then(len)
                .unwrap_or(0.0)
                .clamp(-20.0, 100.0),
            kerning: b.is("letter-kerning", "true"),
        }
    }
}

/// Yatay hizalama; `Look::side` içinde `None` kendiliğindendir (yazı solda, sayı sağda).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Start,
    Center,
    End,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Up {
    Top,
    Middle,
    Bottom,
}

#[derive(Debug)]
pub(crate) struct Look<'a> {
    pub style: Rc<Style<'a>>,
    pub fill: Option<String>,
    /// Üst, sağ, alt, sol.
    pub lines: [Option<Border>; 4],
    /// Köşegenler: soldan sağa inen ve çıkan.
    pub cross: [Option<Border>; 2],
    pub pad: [f64; 4],
    pub side: Option<Side>,
    pub up: Up,
    pub indent: f64,
    pub wrap: bool,
    pub shrink: bool,
    /// Saat yönünün tersine derece.
    pub turn: f64,
    pub stacked: bool,
    /// Yazı hücreyi dolduracak kadar yinelenir.
    pub repeat: bool,
    pub printed: bool,
    /// Latin, doğu Asya, karmaşık (Arapça, İbranice …).
    pub fonts: [Rc<Font>; 3],
    pub format: Format,
}

impl<'a> Look<'a> {
    fn new(st: &Styles<'a>, style: Rc<Style<'a>>) -> Self {
        let c = &style.own;
        let side = |k: &str| c.len(k).map(|v| v.clamp(0.0, 500.0)).unwrap_or(PAD);
        let font = |s| Rc::new(Font::read(st, &style.text, s));
        Look {
            fill: c.color("background-color"),
            lines: c.borders(),
            cross: ["diagonal-tl-br", "diagonal-bl-tr"].map(|k| c.border(k)),
            pad: [
                side("padding-top"),
                side("padding-right"),
                side("padding-bottom"),
                side("padding-left"),
            ],
            side: match style.para.get("text-align") {
                Some("start" | "left") => Some(Side::Start),
                Some("center") => Some(Side::Center),
                Some("end" | "right") => Some(Side::End),
                Some("justify") => Some(Side::Justify),
                _ => None,
            },
            up: match c.get("vertical-align") {
                Some("top") => Up::Top,
                Some("middle") => Up::Middle,
                _ => Up::Bottom,
            },
            indent: style
                .para
                .len("margin-left")
                .unwrap_or(0.0)
                .clamp(0.0, 2000.0),
            wrap: c.is("wrap-option", "wrap"),
            shrink: c.is("shrink-to-fit", "true"),
            turn: c
                .get("rotation-angle")
                .and_then(|v| real(v.trim_end_matches("deg")))
                .unwrap_or(0.0)
                .rem_euclid(360.0),
            stacked: c.is("direction", "ttb"),
            repeat: c.is("repeat-content", "true"),
            printed: !c.is("print-content", "false"),
            fonts: [
                font(Script::Latin),
                font(Script::Asian),
                font(Script::Complex),
            ],
            format: Format::read(st, style.number),
            style,
        }
    }

    /// Hücrenin genişliğinde kaydırılır mı? Düz sayı kaydırılmaz.
    pub fn breaks(&self, value: Option<f64>) -> bool {
        (self.wrap || self.side == Some(Side::Justify)) && !(value.is_some() && self.format.plain)
    }

    /// Yazısı olmasa da görünür mü?
    pub fn drawn(&self) -> bool {
        self.fill.is_some() || self.lined()
    }

    pub fn lined(&self) -> bool {
        self.lines.iter().chain(&self.cross).any(Option::is_some)
    }

    /// Yazısına bakılmadan satırın en az yüksekliği (twip): LibreOffice yazı tipinin ölçülerine
    /// değil boyuna bakar.
    pub fn least(&self) -> f64 {
        let t = |v: f64| (v * 20.0).round();
        let h = (t(self.fonts[0].size) * 1.18).floor() + t(self.pad[0]) + t(self.pad[2]);
        (h - 23.0).max(super::ROW)
    }
}

/// Hücrenin görünüşü, parçanın biçemi ve yazı sistemi.
type Span<'a> = (*const Look<'a>, String, u8);

/// Biçemler bir kez hesaplanır.
pub(crate) struct Looks<'s, 'a> {
    pub st: &'s Styles<'a>,
    cells: RefCell<HashMap<String, Rc<Look<'a>>>>,
    spans: RefCell<HashMap<Span<'a>, Rc<Font>>>,
    mixed: RefCell<HashMap<(*const Look<'a>, String), Rc<Look<'a>>>>,
}

impl<'s, 'a> Looks<'s, 'a> {
    pub fn new(st: &'s Styles<'a>) -> Self {
        Looks {
            st,
            cells: RefCell::default(),
            spans: RefCell::default(),
            mixed: RefCell::default(),
        }
    }

    pub fn cell(&self, name: &str) -> Rc<Look<'a>> {
        let name = if self
            .st
            .node("table-cell", name, Scope::Body)
            .or_else(|| self.st.node("table-cell", "Default", Scope::Body))
            .is_some_and(|n| n.attr("name") == Some(name))
        {
            name
        } else {
            "Default"
        };
        if let Some(l) = self.cells.borrow().get(name) {
            return l.clone();
        }
        let s = self.st.resolve("table-cell", name, Scope::Body);
        let l = Rc::new(Look::new(self.st, s));
        self.cells.borrow_mut().insert(name.to_owned(), l.clone());
        l
    }

    /// Hücrenin biçeminin üstüne, tutan koşulun biçemi.
    pub fn with(&self, look: &Rc<Look<'a>>, name: &str) -> Rc<Look<'a>> {
        let key = (Rc::as_ptr(look), name.to_owned());
        if let Some(l) = self.mixed.borrow().get(&key) {
            return l.clone();
        }
        let s = self
            .st
            .layered("table-cell", &look.style, name, Scope::Body);
        let l = Rc::new(Look::new(self.st, Rc::new(s)));
        self.mixed.borrow_mut().insert(key, l.clone());
        l
    }

    /// Hücredeki yazı parçasının tipi: hücreninkinin üstüne parçanın biçemi.
    pub fn span(&self, look: &Rc<Look<'a>>, name: &str, script: Script, bag: &Bag<'a>) -> Rc<Font> {
        if name.is_empty() {
            return look.fonts[script as usize].clone();
        }
        let key = (Rc::as_ptr(look), name.to_owned(), script as u8);
        if let Some(f) = self.spans.borrow().get(&key) {
            return f.clone();
        }
        let f = Rc::new(Font::read(self.st, bag, script));
        self.spans.borrow_mut().insert(key, f.clone());
        f
    }
}

/// Sayı biçeminin hücrenin çizimine etkisi. Koşullu parçaları değere göre seçilir.
#[derive(Debug, Default)]
pub(crate) struct Format {
    rules: Vec<(Test, Part)>,
    own: Part,
    /// Tarih, yüzde, para … değil düz sayı: hücre satır kaydırsa da sayı bölünmez.
    pub plain: bool,
    /// Biçimi verilmemiş sayı: sığmazsa ondalıkları azalır.
    pub general: bool,
    /// "Metin" biçimi: sayı da yazı gibi sola dayanır.
    pub text: bool,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Part {
    /// Yazının rengi (`[RED]` gibi).
    pub color: Option<String>,
    /// Hücreyi doldurana kadar yinelenen harf ve ondan önceki yazı.
    pub fill: Option<(String, char)>,
}

const NUMBERS: [&str; 7] = [
    "number-style",
    "currency-style",
    "percentage-style",
    "date-style",
    "time-style",
    "boolean-style",
    "text-style",
];

impl Part {
    fn read(n: Node) -> Part {
        let mut before = String::new();
        let mut fill = None;
        for k in n.children().filter(Node::is_element) {
            match k.local() {
                "text" | "currency-symbol" => before.push_str(k.text().unwrap_or("")),
                "fill-character" => {
                    let c = k.text().and_then(|t| t.chars().next()).unwrap_or(' ');
                    fill = Some((std::mem::take(&mut before), c));
                    break;
                }
                "text-properties" => {}
                _ => break,
            }
        }
        Part {
            color: n
                .kid("text-properties")
                .and_then(|p| crate::odf::color(p.attr("color")?)),
            fill,
        }
    }
}

impl Format {
    fn read(st: &Styles, name: Option<&str>) -> Format {
        let node = |name: &str| NUMBERS.iter().find_map(|k| st.node(k, name, Scope::Body));
        let Some(n) = name.and_then(node) else {
            return Format {
                plain: true,
                general: true,
                ..Default::default()
            };
        };
        let mut parts = n.children().filter(Node::is_element);
        Format {
            own: Part::read(n),
            rules: n
                .kids("map")
                .take(16)
                .filter_map(|m| {
                    Some((
                        Test::read(m.attr("condition")?)?,
                        Part::read(node(m.attr("apply-style-name")?)?),
                    ))
                })
                .collect(),
            plain: n.local() == "number-style"
                && n.kid("fraction").is_none()
                && n.kid("scientific-number").is_none(),
            general: n.local() == "number-style"
                && parts.next().is_some_and(super::super::number::general)
                && parts.next().is_none(),
            text: n.local() == "text-style",
        }
    }

    pub fn of(&self, value: Option<f64>) -> &Part {
        value
            .and_then(|v| self.rules.iter().find(|(t, _)| t.fits(v)))
            .map_or(&self.own, |r| &r.1)
    }
}

/// `value()>=0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Test {
    op: Op,
    than: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Op {
    Less,
    LessEqual,
    More,
    MoreEqual,
    Equal,
    Other,
}

impl Op {
    /// İşleç ve ardından gelen yazı.
    pub fn read(t: &str) -> Option<(Op, &str)> {
        [
            ("<=", Op::LessEqual),
            (">=", Op::MoreEqual),
            ("!=", Op::Other),
            ("<>", Op::Other),
            ("<", Op::Less),
            (">", Op::More),
            ("=", Op::Equal),
        ]
        .into_iter()
        .find_map(|(k, o)| Some((o, t.strip_prefix(k)?)))
    }

    pub fn fits(self, a: f64, b: f64) -> bool {
        match self {
            Op::Less => a < b,
            Op::LessEqual => a <= b,
            Op::More => a > b,
            Op::MoreEqual => a >= b,
            Op::Equal => a == b,
            Op::Other => a != b,
        }
    }
}

impl Test {
    fn read(t: &str) -> Option<Test> {
        let (op, rest) = Op::read(t.trim().strip_prefix("value()")?.trim_start())?;
        Some(Test {
            op,
            than: real(rest)?,
        })
    }

    fn fits(&self, v: f64) -> bool {
        self.op.fits(v, self.than)
    }
}

/// Yazı ailesindeki bir biçemi hücrenin yazı özelliklerinin üstüne koyar.
pub(crate) fn over<'a>(st: &Styles<'a>, base: &Bag<'a>, name: &str, scope: Scope) -> Bag<'a> {
    let mut b = base.clone();
    b.over(&st.resolve("text", name, scope).text);
    // Yüzdeyle yazılmış boyut hücreninkine göredir.
    if let Some(p) = b.get("font-size").and_then(percent) {
        if let Some(s) = base.len("font-size") {
            b.set("font-size", format!("{}pt", s * p));
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    #[test]
    fn colours_of_numbers_depend_on_the_value() {
        let doc = parse(
            r##"<document><automatic-styles>
            <number-style name="N1P0"><text/></number-style>
            <number-style name="N1"><text-properties color="#ff0000"/><map condition="value()&gt;=0" apply-style-name="N1P0"/></number-style>
            <style name="c" family="table-cell" data-style-name="N1"><table-cell-properties rotation-angle="450" vertical-align="middle"/><paragraph-properties text-align="end"/></style>
            </automatic-styles></document>"##,
        )
        .unwrap();
        let st = Styles::load(doc.root_element(), None);
        let looks = Looks::new(&st);
        let l = looks.cell("c");
        assert_eq!(l.format.of(Some(-1.0)).color.as_deref(), Some("FF0000"));
        assert_eq!(l.format.of(Some(2.0)).color, None);
        assert!(l.format.plain && !l.format.text);
        assert_eq!((l.turn, l.up, l.side), (90.0, Up::Middle, Some(Side::End)));
        assert!(!l.drawn() && Rc::ptr_eq(&l, &looks.cell("c")));
        // 10 puntoluk hücre 0,45 cm, 20 puntoluk 24,45 punto (LibreOffice'te ölçüldü).
        assert_eq!(l.least(), 256.0);
        assert_eq!(looks.cell("yok").least(), 256.0);
    }

    #[test]
    fn accounting_formats_fill_the_cell() {
        let doc = parse(
            r#"<document><automatic-styles>
            <currency-style name="N1"><text>-</text><currency-symbol>£</currency-symbol><fill-character> </fill-character><number/><text> </text></currency-style>
            <style name="c" family="table-cell" data-style-name="N1"><table-cell-properties wrap-option="wrap"/></style>
            <style name="d" family="table-cell"><table-cell-properties wrap-option="wrap"/></style>
            </automatic-styles></document>"#,
        )
        .unwrap();
        let st = Styles::load(doc.root_element(), None);
        let looks = Looks::new(&st);
        let l = looks.cell("c");
        assert_eq!(l.format.of(Some(1.0)).fill, Some(("-£".into(), ' ')));
        // Para kaydırılabilir, düz sayı kaydırılamaz.
        assert!(l.breaks(Some(1.0)) && l.breaks(None));
        assert!(!looks.cell("d").breaks(Some(1.0)) && looks.cell("d").breaks(None));
    }
}
