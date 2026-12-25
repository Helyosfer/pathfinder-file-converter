//! Temanın biçim listeleri: şekillerin `style` öğesinin gösterdiği dolgu ve çizgiler, zeminler ve
//! yazı tipleri.

use std::collections::HashMap;
use std::fmt::Write;

use roxmltree::Node;

use crate::package::Rel;
use crate::xml::NodeExt;

/// Bir temadaki yazı tipi takımı (başlık ya da gövde).
#[derive(Clone, Debug, Default)]
pub(crate) struct Faces {
    pub latin: Option<String>,
    pub asian: Option<String>,
    pub complex: Option<String>,
    /// `complex` boşken İbranice için söylenen.
    pub hebrew: Option<String>,
    /// `asian` boşken Çince, Japonca ve Korece için söylenenler.
    pub east: [Option<String>; 3],
}

/// Biçimler renk yerine `phClr` taşır; rengi onları kullanan şekil verir. Bu yüzden çözülmeden,
/// kendi başına okunabilen XML parçaları olarak saklanırlar.
#[derive(Clone, Debug, Default)]
pub(crate) struct Theme {
    pub fills: Vec<String>,
    pub lines: Vec<String>,
    pub backs: Vec<String>,
    /// Gölge gibi etkiler (`effectRef`).
    pub effects: Vec<String>,
    pub major: Faces,
    pub minor: Faces,
    /// Resimli dolguların ilişkileri; sunum okurken konur.
    pub rels: HashMap<String, Rel>,
    /// Zemini yazılmamış grafik saydamdır (PowerPoint); Excel'de beyaz ve çerçevelidir.
    pub clear_charts: bool,
}

impl Theme {
    pub fn read(root: Node) -> Self {
        let list = |name: &str| {
            root.find(name)
                .into_iter()
                .flat_map(|l| l.children().filter(Node::is_element))
                .take(16)
                .map(piece)
                .collect()
        };
        let faces = |name: &str| {
            let f = root.find(name);
            let get = |k: &str| {
                let t = f?.kid(k)?.attr("typeface")?.trim();
                (!t.is_empty()).then(|| t.to_owned())
            };
            let own = |script: &str| {
                let mut all = f.into_iter().flat_map(|f| f.children());
                let t = all.find(|t| t.attr("script") == Some(script))?;
                t.attr("typeface").map(str::to_owned)
            };
            Faces {
                latin: get("latin"),
                asian: get("ea"),
                complex: get("cs"),
                hebrew: own("Hebr"),
                east: ["Hans", "Jpan", "Hang"].map(own),
            }
        };
        Theme {
            fills: list("fillStyleLst"),
            lines: list("lnStyleLst"),
            backs: list("bgFillStyleLst"),
            effects: list("effectStyleLst"),
            major: faces("majorFont"),
            minor: faces("minorFont"),
            rels: HashMap::new(),
            clear_charts: false,
        }
    }

    /// `fillRef`/`bgRef` numarasının gösterdiği dolgu.
    pub fn fill(&self, idx: usize) -> Option<&str> {
        let found = match idx {
            0 | 1000 => None,
            1..=999 => self.fills.get(idx - 1),
            _ => self.backs.get(idx - 1001),
        };
        found.map(String::as_str)
    }

    pub fn line(&self, idx: usize) -> Option<&str> {
        self.lines.get(idx.checked_sub(1)?).map(String::as_str)
    }

    /// Tema yazı tipi adı (`+mn-lt`) → gerçek ad; başka adlar olduğu gibi kalır.
    pub fn face<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        let Some(short) = name.strip_prefix('+') else {
            return Some(name).filter(|n| !n.is_empty());
        };
        let (set, kind) = short.split_once('-')?;
        let f = if set == "mj" {
            &self.major
        } else {
            &self.minor
        };
        match kind {
            "ea" => f.asian.as_deref(),
            "cs" => f.complex.as_deref(),
            _ => f.latin.as_deref(),
        }
    }
}

/// Öğenin, ad alanı bildirimleriyle birlikte tek başına okunabilen metni; kökü `x`tir.
fn piece(n: Node) -> String {
    let text = n.document().input_text();
    let mut out = String::from("<x");
    let mut seen = vec![];
    for ns in n.namespaces() {
        let name = ns.name().unwrap_or("");
        if name == "xml" || seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let colon = if name.is_empty() { "" } else { ":" };
        // Adreste özel im olursa parça okunamaz ve biçim yok sayılır.
        let _ = write!(out, " xmlns{colon}{name}=\"{}\"", ns.uri());
    }
    let _ = write!(out, ">{}</x>", &text[n.range()]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::color::{fill, Fill, Rgba};
    use crate::xlsx::styles::Palette;
    use crate::xml::parse;

    #[test]
    fn formats_are_read_with_the_shape_colour() {
        let xml = r#"<a:theme xmlns:a="http://a"><a:themeElements>
            <a:fontScheme><a:majorFont><a:latin typeface="Aptos Display"/><a:ea typeface=""/></a:majorFont>
              <a:minorFont><a:latin typeface="Aptos"/></a:minorFont></a:fontScheme>
            <a:fmtScheme><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:noFill/></a:fillStyleLst>
            <a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"><a:shade val="0"/></a:schemeClr></a:solidFill></a:bgFillStyleLst></a:fmtScheme>
            </a:themeElements></a:theme>"#;
        let doc = parse(xml).unwrap();
        let t = Theme::read(doc.root_element());
        assert_eq!(t.face("+mj-lt"), Some("Aptos Display"));
        assert_eq!(t.face("+mn-lt"), Some("Aptos"));
        assert_eq!(t.face("+mj-ea"), None);
        assert_eq!(t.face("Arial"), Some("Arial"));
        let paint = |idx: usize| {
            let doc = parse(t.fill(idx)?).unwrap();
            let c = Rgba("ABCDEF".into(), 1.0);
            Some(fill(doc.root_element(), &Palette::default(), Some(&c)))
        };
        assert_eq!(paint(1), Some(Fill::Paint("rgb(\"#ABCDEF\")".into())));
        assert_eq!(paint(2), Some(Fill::None));
        assert_eq!(paint(1001), Some(Fill::Paint("rgb(\"#000000\")".into())));
        assert_eq!((paint(0), paint(9), paint(1009)), (None, None, None));
    }
}
