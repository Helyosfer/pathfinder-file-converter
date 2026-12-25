//! Alanlar: sayfa numarası, sayfa sayısı ve sayfa başvuruları yeniden hesaplanır; ötekilerin
//! belgede kayıtlı son sonucu gösterilir.

use std::collections::HashSet;

use roxmltree::{Node, NodeId};

use crate::xml::NodeExt;

#[derive(Debug, Clone, Default)]
pub(crate) struct Field {
    pub code: String,
    /// `separate` görüldü: bundan sonrası kayıtlı sonuç.
    pub result: bool,
    /// Sonuç yerine kendi hesabımız yazıldı.
    pub replaced: bool,
    /// Form onay kutusu ve işaretli olup olmadığı.
    pub checked: Option<bool>,
}

/// Sonu (`end`) olmayan alanların başları. Bozuk belgede böyle bir alan, ardındaki bütün yazıyı
/// alanın kodu sayıp gizlerdi. Silinmiş yazı ve metin kutuları yazılırken de ayrı tutulur.
pub(crate) fn unclosed(nodes: &[Node]) -> HashSet<NodeId> {
    let mut open = vec![];
    for root in nodes {
        let marks = root.descendants().filter(|n| n.is_element());
        for c in marks.filter(|n| n.local() == "fldChar") {
            let apart = |n: &Node| match n.local() {
                "del" | "moveFrom" | "txbxContent" => true,
                "Fallback" => n.parent().is_some_and(|p| p.kid("Choice").is_some()),
                _ => false,
            };
            if c.ancestors().take_while(|n| n != root).any(|n| apart(&n)) {
                continue;
            }
            match c.attr("fldCharType") {
                Some("begin") => open.push(c.id()),
                Some("end") => {
                    open.pop();
                }
                _ => {}
            }
        }
    }
    open.into_iter().collect()
}

#[derive(Debug, PartialEq)]
pub(crate) enum Computed {
    Page,
    /// Bölümün sayfa sayısı ve kaçıncı bölüm olduğu.
    SectionPages,
    Section,
    /// ODT: bu kadar sayfa sonraki (eksi: önceki) sayfanın numarası.
    PageBy(i32),
    Pages,
    PageOf(String),
    /// ODT: sayfada geçerli olan bölümün adı ya da numarası.
    Chapter(Chapter),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Chapter {
    /// En derin başlık düzeyi, 1'den.
    pub level: usize,
    /// Sayfanın sonunda geçerli olan (alt bilgi); değilse başında geçerli olan.
    pub last: bool,
    pub name: bool,
    pub number: bool,
}

pub(crate) fn computed(code: &str) -> Option<Computed> {
    let mut words = code.split_whitespace();
    match words.next()?.to_uppercase().as_str() {
        "PAGE" => Some(Computed::Page),
        "NUMPAGES" => Some(Computed::Pages),
        "SECTIONPAGES" => Some(Computed::SectionPages),
        "SECTION" => Some(Computed::Section),
        "PAGEREF" => Some(Computed::PageOf(words.next()?.to_owned())),
        "PFPAGE" => Some(Computed::PageBy(words.next()?.parse().ok()?)),
        // `odf::text` yazar: düzey, yer, gösterilen.
        "PFCHAPTER" => {
            let level = words.next()?.parse().ok()?;
            let last = words.next()? == "last";
            let show = words.next()?;
            Some(Computed::Chapter(Chapter {
                level,
                last,
                name: show.ends_with("name"),
                number: show != "name",
            }))
        }
        _ => None,
    }
}

/// Alanın sayıyı nasıl yazdırdığı: `\\* ROMAN`, `\\# "000"`.
#[derive(Debug, PartialEq)]
pub(crate) enum Form {
    /// Biçim yazılmamış: sayfa numarası bölümünkiyle yazılır.
    Usual,
    /// `w:numFmt` adıyla.
    Named(&'static str),
    /// En az bu kadar basamak.
    Digits(usize),
    /// Bilinmeyen biçim.
    Unknown,
}

pub(crate) fn form(code: &str) -> Form {
    let mut out = Form::Usual;
    let mut words = code.split_whitespace();
    while let Some(w) = words.next() {
        // Anahtarla değeri bitişik de yazılabilir.
        let (key, value) = match w.get(..2) {
            Some(k @ ("\\*" | "\\#")) if w.len() > 2 => (k, w.get(2..).unwrap_or("")),
            Some(k @ ("\\*" | "\\#")) => (k, words.next().unwrap_or("")),
            _ => continue,
        };
        let value = value.trim_matches('"');
        out = match (key, value) {
            ("\\#", v) if !v.is_empty() && v.bytes().all(|b| b == b'0' || b == b'#') => {
                Form::Digits(v.bytes().filter(|b| *b == b'0').count())
            }
            ("\\#", _) => Form::Unknown,
            // Harflerin büyüklüğü adın yazılışındadır.
            (_, "ROMAN" | "Roman") => Form::Named("upperRoman"),
            (_, "roman") => Form::Named("lowerRoman"),
            (_, "ALPHABETIC" | "Alphabetic") => Form::Named("upperLetter"),
            (_, "alphabetic") => Form::Named("lowerLetter"),
            (_, v) => match v.to_lowercase().as_str() {
                "arabic" => Form::Named("decimal"),
                "arabicdash" => Form::Named("numberInDash"),
                "ordinal" => Form::Named("ordinal"),
                "circlenum" => Form::Named("decimalEnclosedCircle"),
                // Sayının kendisini değiştirmeyenler.
                "mergeformat" | "charformat" | "upper" | "lower" | "caps" | "firstcap" | "" => out,
                _ => Form::Unknown,
            },
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes() {
        assert_eq!(computed(" PAGE \\* MERGEFORMAT "), Some(Computed::Page));
        assert_eq!(
            computed("PAGEREF _Toc1 \\h"),
            Some(Computed::PageOf("_Toc1".into()))
        );
        assert_eq!(
            computed("pfChapter 2 last number-and-name"),
            Some(Computed::Chapter(Chapter {
                level: 2,
                last: true,
                name: true,
                number: true
            }))
        );
        assert_eq!(computed("pfChapter x last name"), None);
        assert_eq!(computed("pfPage -1"), Some(Computed::PageBy(-1)));
        assert_eq!(computed("pfPage x"), None);
        assert_eq!(computed("TOC \\o \"1-3\""), None);
        assert_eq!(computed(""), None);
    }

    #[test]
    fn number_forms() {
        for (code, wanted) in [
            ("PAGE \\* MERGEFORMAT", Form::Usual),
            ("PAGE \\* ROMAN \\* MERGEFORMAT", Form::Named("upperRoman")),
            ("PAGE \\*roman", Form::Named("lowerRoman")),
            ("PAGE \\* ArabicDash", Form::Named("numberInDash")),
            ("NUMPAGES \\# \"000\"", Form::Digits(3)),
            ("PAGE \\# 0.00", Form::Unknown),
            ("PAGE \\* CardText", Form::Unknown),
            ("PAGE \\*", Form::Usual),
            ("PAGE \\h é\\", Form::Usual),
        ] {
            assert_eq!(form(code), wanted, "{code}");
        }
    }
}
