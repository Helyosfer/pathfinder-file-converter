//! XLSX → CSV. Değerler tam kesinlikle yazılır (hücrede 3,14 görünen 3,14159 kısalmaz);
//! tarihler `YYYY-AA-GG` olur.

use super::{numfmt, Value, Workbook};
use crate::warning::{Warning, Warnings};
use crate::{CsvOutput, Locale, OfficeError};

/// Bütün sayfaların CSV'si birlikte bundan büyük olamaz. Uzaktaki tek bir hücre her satırı binlerce
/// ayırıcıyla uzatır; birkaç KB'lık dosya belleği doldurmasın.
const MAX_BYTES: usize = 512 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvSheet {
    pub name: String,
    pub data: Vec<u8>,
}

pub(crate) fn convert(data: &[u8], locale: Locale) -> Result<CsvOutput, OfficeError> {
    within(data, locale, MAX_BYTES)
}

fn within(data: &[u8], locale: Locale, mut room: usize) -> Result<CsvOutput, OfficeError> {
    let wb = Workbook::open(data)?;
    let mut warn = Warnings::default();
    let mut sheets = vec![];
    // Türkçe Excel ondalık virgül kullandığından alanları `;` ile ayırır; "3.14" yazılırsa onu
    // tarih sanabilir.
    let sep = match locale {
        Locale::En => ',',
        Locale::Tr => ';',
        Locale::Other(r) if r.list == r.marks.0 => ';',
        Locale::Other(r) => r.list,
    };
    for r in wb.sheets.iter().filter(|r| !r.chart) {
        if r.hidden {
            warn.add(Warning::HiddenContent);
            continue;
        }
        let sheet = wb.sheet(r, &mut warn)?;
        wb.warn_drawings(r, &mut warn)?;
        let Some(used) = sheet.used() else {
            continue;
        };
        // Excel UTF-8'i bu işaretten tanır; olmazsa Türkçe harfler bozulur.
        let mut out = String::from("\u{feff}");
        let hidden: Vec<bool> = (0..=used.right)
            .map(|c| sheet.col(c).is_some_and(|c| c.hidden))
            .collect();
        let hidden = |c: u32| hidden.get(c as usize) == Some(&true);
        let last = (0..=used.right)
            .filter(|c| !hidden(*c))
            .count()
            .saturating_sub(1);
        let mut next = 0;
        for row in sheet.rows.iter().filter(|r| r.index <= used.bottom) {
            // Satırın en az tutacağı yer baştan sayılır.
            if out.len() + 2 * (row.index - next) as usize + last > room {
                return Err(OfficeError::TooLarge);
            }
            for _ in next..row.index {
                out.push_str("\r\n");
            }
            next = row.index + 1;
            if row.hidden {
                warn.add(Warning::HiddenContent);
                continue;
            }
            let (mut at, mut seps) = (0, 0);
            for c in row.cells.iter().filter(|c| !c.value.is_blank()) {
                if hidden(c.col) {
                    warn.add(Warning::HiddenContent);
                    continue;
                }
                let gap = (at..c.col).filter(|c| !hidden(*c)).count();
                out.extend(std::iter::repeat_n(sep, gap));
                at = c.col;
                seps += gap;
                field(&mut out, &plain(&wb, c, locale), sep);
            }
            out.extend(std::iter::repeat_n(sep, last.saturating_sub(seps)));
            out.push_str("\r\n");
        }
        room = room.checked_sub(out.len()).ok_or(OfficeError::TooLarge)?;
        sheets.push(CsvSheet {
            name: r.name.clone(),
            data: out.into_bytes(),
        });
    }
    if sheets.is_empty() {
        return Err(OfficeError::Empty);
    }
    Ok(CsvOutput {
        sheets,
        warnings: warn.into_vec(),
    })
}

fn plain(wb: &Workbook, c: &super::Cell, l: Locale) -> String {
    match &c.value {
        Value::Empty => String::new(),
        Value::Text(s) => s.text.clone(),
        Value::Error(e) => e.clone(),
        Value::Bool(b) => boolean(*b, l).into(),
        Value::Number(v) => {
            let code = wb.styles.code(c.style, l);
            numfmt::is_date(&code)
                .then(|| numfmt::iso(*v, &code, wb.date1904))
                .flatten()
                .unwrap_or_else(|| numfmt::precise(*v, l))
        }
    }
}

/// Excel'in o dildeki değerleri; listede olmayan dillerde İngilizcesini yazar.
pub(crate) fn boolean(b: bool, l: Locale) -> &'static str {
    let (yes, no) = match l {
        Locale::En => ("TRUE", "FALSE"),
        Locale::Tr => ("DOĞRU", "YANLIŞ"),
        Locale::Other(r) => match r.name.split('-').next().unwrap_or("") {
            "cs" | "sk" => ("PRAVDA", "NEPRAVDA"),
            "da" => ("SAND", "FALSK"),
            "de" => ("WAHR", "FALSCH"),
            "es" => ("VERDADERO", "FALSO"),
            "fi" => ("TOSI", "EPÄTOSI"),
            "fr" => ("VRAI", "FAUX"),
            "hu" => ("IGAZ", "HAMIS"),
            "it" => ("VERO", "FALSO"),
            "nb" | "nn" => ("SANN", "USANN"),
            "nl" => ("WAAR", "ONWAAR"),
            "pl" => ("PRAWDA", "FAŁSZ"),
            "pt" => ("VERDADEIRO", "FALSO"),
            "ru" => ("ИСТИНА", "ЛОЖЬ"),
            "sv" => ("SANT", "FALSKT"),
            _ => ("TRUE", "FALSE"),
        },
    };
    if b {
        yes
    } else {
        no
    }
}

fn field(out: &mut String, s: &str, sep: char) {
    if s.contains([sep, '"', '\n', '\r']) || s.starts_with(' ') || s.ends_with(' ') {
        out.push('"');
        out.push_str(&s.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::kit;

    #[test]
    fn fields_are_separated_as_the_region_expects() {
        let row = r#"<sheetData><row r="1"><c r="A1"><v>1234.5</v></c><c r="B1" t="b"><v>1</v></c></row></sheetData>"#;
        let book = kit::book(row, "", "");
        for (region, line) in [
            ("en-US", "1234.5,TRUE"),
            ("en-GB", "1234.5,TRUE"),
            ("tr-TR", "1234,5;DOĞRU"),
            ("de-DE", "1234,5;WAHR"),
            ("fr-FR", "1234,5;VRAI"),
            ("sv-SE", "1234,5;SANT"),
            // Excel'in değerleri çevirmediği dil.
            ("el-GR", "1234,5;TRUE"),
            ("ja-JP", "1234.5,TRUE"),
            // Windows burada ikisine de virgül der; alanlar yine de karışmaz.
            ("en-ZA", "1234,5;TRUE"),
        ] {
            let out = convert(&book, Locale::named(region)).unwrap();
            let text = String::from_utf8(out.sheets[0].data.clone()).unwrap();
            assert_eq!(
                text.trim_matches(['\u{feff}', '\r', '\n']),
                line,
                "{region}"
            );
        }
    }

    /// Uzaktaki tek hücre her satırı 16.383 ayırıcıyla uzatır.
    #[test]
    fn a_far_cell_does_not_fill_the_memory() {
        let rows: String = (1..=300)
            .map(|r| format!(r#"<row r="{r}"><c r="A{r}"><v>1</v></c></row>"#))
            .collect();
        let far = rows.replacen("</row>", r#"<c r="XFD1"><v>2</v></c></row>"#, 1);
        let run = |rows: &str, room| {
            let book = kit::book(&format!("<sheetData>{rows}</sheetData>"), "", "");
            within(&book, Locale::En, room)
        };
        assert_eq!(run(&rows, 2000).unwrap().sheets[0].data.len(), 3 + 300 * 3);
        assert!(matches!(run(&rows, 800), Err(OfficeError::TooLarge)));
        assert!(matches!(run(&far, 1 << 20), Err(OfficeError::TooLarge)));
        let whole = run(&far, 8 << 20).unwrap();
        assert_eq!(whole.sheets[0].data.len(), 3 + 300 * (1 + 16_383 + 2) + 1);
    }
}
