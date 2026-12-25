//! Word'ün yazı tipi seçimi: harfin türüne göre dört ayrı yazı tipi, olmayan yazı tipinin karşılığı.

use std::collections::HashMap;

use super::body::Writer;
use super::style::RunProps;
use crate::typeset::map_font;
use crate::xml::{parse, NodeExt};
use crate::{faces, OfficeError};

/// `fontTable.xml`: belgeyi kaydeden bilgisayarın yazı tipleri hakkında yazdıkları.
#[derive(Debug, Default)]
pub(crate) struct FontTable(HashMap<String, Known>);

#[derive(Debug, Default)]
struct Known {
    /// Yazı tipi o bilgisayarda kuruluydu.
    had: bool,
    alt: Option<String>,
    family: Option<String>,
}

impl FontTable {
    pub fn load(xml: Option<&str>) -> Result<Self, OfficeError> {
        let Some(xml) = xml else {
            return Ok(Self::default());
        };
        let doc = parse(xml)?;
        let root = doc.root_element();
        let list = root.kids("font").filter_map(|f| {
            let k = Known {
                had: f.kid("panose1").is_some(),
                alt: f.val("altName").map(str::to_owned),
                family: f.val("family").map(str::to_owned),
            };
            Some((f.attr("name")?.to_lowercase(), k))
        });
        Ok(FontTable(list.collect()))
    }
}

/// Harfin hangi yazı tipiyle yazıldığı.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Slot {
    Ascii,
    High,
    East,
    Complex,
}

fn slot(c: char) -> Slot {
    match c as u32 {
        0..=0x7f => Slot::Ascii,
        0x590..=0x8ff | 0x900..=0x109f | 0x1780..=0x17ff | 0xfb1d..=0xfdff | 0xfe70..=0xfefe => {
            Slot::Complex
        }
        0x1100..=0x11ff
        | 0x2e80..=0xa4cf
        | 0xac00..=0xd7ff
        | 0xf900..=0xfaff
        | 0xfe30..=0xfe4f
        | 0xff00..=0xffef
        | 0x20000..=0x3ffff => Slot::East,
        _ => Slot::High,
    }
}

impl Writer<'_, '_> {
    /// Yazıyı yazı tipine göre parçalara böler; her parçanın biçimi kendi yazı tipini taşır. Son
    /// değer: yazı tipi tanınmadığı için başkası konmuş ([`Self::stand_in`]).
    pub(super) fn by_font(&self, t: &str, r: &RunProps) -> Vec<(String, RunProps, bool)> {
        let all_cs = r.cs == Some(true);
        let mut out: Vec<(Slot, String)> = vec![];
        for c in t.chars() {
            let s = if all_cs { Slot::Complex } else { slot(c) };
            match out.last_mut() {
                Some((o, part)) if *o == s => part.push(c),
                _ => out.push((s, c.into())),
            }
        }
        out.into_iter()
            .map(|(s, part)| {
                let mut q = r.clone();
                let own = match s {
                    Slot::Ascii => r.font.clone(),
                    Slot::High => r.high.clone().or_else(|| r.font.clone()),
                    Slot::East => {
                        q.wide = true;
                        r.east.clone().or_else(|| r.font.clone())
                    }
                    Slot::Complex => {
                        q.size = r.size_cs.or(r.size);
                        q.bold = r.bold_cs;
                        q.italic = r.italic_cs;
                        r.complex.clone()
                    }
                };
                let (font, other) = self.stand_in(own.as_deref().unwrap_or("Times New Roman"));
                q.font = Some(font);
                (part, q, other)
            })
            .collect()
    }

    /// Harfin genişliği, punto.
    pub(super) fn letter_width(&self, r: &RunProps, c: char) -> f64 {
        let wanted = r.font.as_deref().unwrap_or("Times New Roman");
        let bold = r.bold == Some(true);
        let own = if self.fonts.has(wanted) {
            None
        } else {
            faces::face(wanted, bold, r.italic == Some(true)).and_then(|f| faces::advance(f, c))
        };
        let family = map_font(wanted, self.fonts).0;
        own.unwrap_or_else(|| self.fonts.width(&family, bold, c.encode_utf8(&mut [0; 4])))
            * r.size.unwrap_or(10.0)
    }

    /// Altı çizili yazının çizgisi: taban çizgisinden uzaklığı ve kalınlığı, punto.
    pub(super) fn under_line(&self, r: &RunProps) -> (f64, f64) {
        let family = map_font(r.font.as_deref().unwrap_or("Times New Roman"), self.fonts).0;
        let (at, thick) = self.fonts.underline(&family, r.bold == Some(true));
        let size = r.size.unwrap_or(10.0);
        (at * size, thick * size)
    }

    /// Word'ün bu ad için kullandığı yazı tipi.
    pub(super) fn real_font(&self, name: &str) -> String {
        self.stand_in(name).0
    }

    /// Kurulu olmayanın yerine belgenin söylediği ikinci ad, o da yoksa türüne göre Calibri ya da
    /// Cambria gelir. İkinci değer: yazı tipi türünden seçildi, yani belgedekine benzemeyebilir.
    fn stand_in(&self, name: &str) -> (String, bool) {
        let common = |n: &str| map_font(n, self.fonts).1;
        if common(name) || self.open_document {
            return (name.to_owned(), false);
        }
        let table = &self.font_table.0;
        let e = table.get(&name.to_lowercase());
        let known = |n: &str| common(n) || faces::line_box(n).is_some();
        let had = self.from_word && e.is_some_and(|e| e.had);
        let mut family = e.and_then(|e| e.family.as_deref());
        if let Some(alt) = e.filter(|_| !had).and_then(|e| e.alt.as_deref()) {
            if known(alt) {
                return (alt.to_owned(), false);
            }
            let other = table.get(&alt.to_lowercase());
            family = other
                .and_then(|o| o.family.as_deref())
                .or(family)
                .or(Some("swiss"));
        }
        if known(name) {
            return (name.to_owned(), false);
        }
        let font = match (had, family) {
            // Yazarın bilgisayarındaki yazı tipi; en yakın genişlikte olanı.
            (true, Some("swiss")) => "Arial",
            (true, Some("roman")) => "Times New Roman",
            (true, _) => name,
            (_, Some("swiss")) => "Calibri",
            (_, Some("modern")) => "Courier New",
            _ => "Cambria",
        };
        (font.to_owned(), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_their_own_fonts() {
        let kinds: Vec<Slot> = "aşж日ע𠀀".chars().map(slot).collect();
        assert_eq!(
            kinds,
            [
                Slot::Ascii,
                Slot::High,
                Slot::High,
                Slot::East,
                Slot::Complex,
                Slot::East
            ]
        );
    }
}
