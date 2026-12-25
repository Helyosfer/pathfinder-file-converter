//! Word, Excel, PowerPoint ve OpenDocument (ODT, ODS) → PDF (e-kitap: `ebook.rs`). Belgeyi programla
//! gelen motor (`pf-office`) işçi süreçte çevirir; bilgisayardaki başka hiçbir program açılmaz ve sonuç
//! her bilgisayarda aynıdır.

use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use pf_core::Format;
use pf_office::{Fonts, Locale, OfficeError};

use crate::{finish_single, Control, ConvertError, Output};

/// Okunacak en büyük belge.
const MAX_INPUT: u64 = 512 * 1024 * 1024;

pub(crate) fn convert(
    src: &Path,
    from: Format,
    to: Format,
    ctl: &Control<'_>,
    dir: &Path,
    stem: &OsStr,
) -> Result<Output, ConvertError> {
    let data = read(src)?;
    ctl.check()?;
    (ctl.progress)(0.1);
    // Belge üst ya da alt bilgisinde kendi adını basabilir (Excel'de `&F`).
    let name = src.file_name().unwrap_or(stem).to_string_lossy();
    let made = ctl.keep_alive(0.4, Duration::from_secs(300), || own(&data, from, &name))?;
    let mut out = finish_single(dir, stem, to, &made.pdf, ctl)?;
    out.notes = made.warnings.into_iter().map(|w| w.code()).collect();
    Ok(out)
}

/// Belgeyi belleğe alır.
pub(crate) fn read(src: &Path) -> Result<Vec<u8>, ConvertError> {
    let mut data = vec![];
    fs::File::open(src)
        .and_then(|f| f.take(MAX_INPUT + 1).read_to_end(&mut data))
        .map_err(|_| ConvertError::Read)?;
    if data.len() as u64 > MAX_INPUT {
        return Err(ConvertError::TooLarge);
    }
    // Parolalı belge ZIP değil OLE kabıdır.
    if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err(ConvertError::Encrypted);
    }
    Ok(data)
}

/// `file`: üst ve alt bilgide yazan dosya adı.
fn own(data: &[u8], from: Format, file: &str) -> Result<pf_office::Rendered, ConvertError> {
    let fonts = Fonts::bundled().with_computer();
    match from {
        Format::Docx => pf_office::docx_to_pdf(data, &fonts),
        Format::Pptx => pf_office::print_pptx(data, &fonts, crate::clock::now()),
        Format::Odt => pf_office::odt_to_pdf(data, &fonts),
        Format::Ods => pf_office::ods_to_pdf(data, locale(), &fonts),
        _ => {
            let now = crate::clock::now();
            let printing = pf_office::Printing {
                file,
                now,
                ..Default::default()
            };
            pf_office::print_xlsx(data, locale(), &fonts, printing)
        }
    }
    .map_err(office_error)
}

pub(crate) fn office_error(e: OfficeError) -> ConvertError {
    match e {
        OfficeError::Encrypted => ConvertError::Encrypted,
        OfficeError::TooLarge => ConvertError::TooLarge,
        OfficeError::Encode => ConvertError::Encode,
        OfficeError::Decode => ConvertError::Decode,
        OfficeError::Empty => ConvertError::Detect(pf_core::DetectError::Empty),
    }
}

/// Excel sayıların yazılışını dosyaya değil bilgisayarın bölge ayarına bırakır.
fn locale() -> Locale {
    region().map_or(Locale::En, |r| from_region(&r))
}

/// `tr_TR.UTF-8`, `tr-TR`, `tr`.
fn from_region(name: &str) -> Locale {
    match name.split(['_', '-', '.', '@']).next() {
        Some("tr") => Locale::Tr,
        _ => Locale::En,
    }
}

#[cfg(windows)]
use crate::win::region;

#[cfg(not(windows))]
fn region() -> Option<String> {
    ["LC_ALL", "LC_NUMERIC", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turkish_region_is_recognised() {
        for tr in ["tr", "tr_TR.UTF-8", "tr-TR", "tr_CY@euro"] {
            assert_eq!(from_region(tr), Locale::Tr, "{tr}");
        }
        for en in ["", "C", "C.UTF-8", "en-US", "trv-TW"] {
            assert_eq!(from_region(en), Locale::En, "{en}");
        }
    }

    /// Tek paragraflık DOCX.
    fn docx() -> Vec<u8> {
        zip(&[
            (
                "_rels/.rels",
                r#"<Relationships><Relationship Id="a" Type="x/officeDocument" Target="d.xml"/></Relationships>"#,
            ),
            (
                "d.xml",
                r#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>merhaba</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>gizli</w:t></w:r></w:p></w:body></w:document>"#,
            ),
        ])
    }

    /// Biri gizli iki slaytlık PPTX.
    fn pptx() -> Vec<u8> {
        let slide = r#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld><p:spTree><p:sp><p:nvSpPr/><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="999999" cy="999999"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:t>merhaba</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#;
        zip(&[
            (
                "_rels/.rels",
                r#"<Relationships><Relationship Id="a" Type="x/officeDocument" Target="p.xml"/></Relationships>"#,
            ),
            (
                "p.xml",
                r#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst><p:sldId id="1" r:id="a"/><p:sldId id="2" r:id="b"/></p:sldIdLst></p:presentation>"#,
            ),
            (
                "_rels/p.xml.rels",
                r#"<Relationships><Relationship Id="a" Type="x/slide" Target="s.xml"/><Relationship Id="b" Type="x/slide" Target="g.xml"/></Relationships>"#,
            ),
            ("s.xml", slide),
            ("g.xml", &slide.replace("<p:sld ", "<p:sld show=\"0\" ")),
        ])
    }

    /// Sıkıştırmasız ZIP: yerel başlıklar ve merkezî dizin elle yazılır.
    fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut out = vec![];
        let mut central = vec![];
        for (name, body) in parts {
            let crc = !body.bytes().fold(!0u32, |c, b| {
                (0..8).fold(c ^ u32::from(b), |c, _| {
                    (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
                })
            });
            let at = out.len() as u32;
            let mut head = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            head.extend(crc.to_le_bytes());
            head.extend((body.len() as u32).to_le_bytes());
            head.extend((body.len() as u32).to_le_bytes());
            head.extend((name.len() as u16).to_le_bytes());
            head.extend([0, 0]);
            out.extend(b"PK\x03\x04");
            out.extend(&head);
            out.extend(name.bytes().chain(body.bytes()));
            central.extend(b"PK\x01\x02\x14\x00");
            central.extend(&head);
            central.extend([0; 10]);
            central.extend(at.to_le_bytes());
            central.extend(name.bytes());
        }
        let start = out.len() as u32;
        out.extend(&central);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend((parts.len() as u16).to_le_bytes());
        out.extend((parts.len() as u16).to_le_bytes());
        out.extend((central.len() as u32).to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    /// `src`i `stem` adıyla çevirir; kaynağın değişmediğine de bakar.
    fn run(src: &Path, from: Format, stem: &str) -> Result<(Output, Vec<u8>), ConvertError> {
        let before = fs::read(src).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let ctl = Control::new(&cancel, &|_| {});
        let out = convert(
            src,
            from,
            Format::Pdf,
            &ctl,
            src.parent().unwrap(),
            OsStr::new(stem),
        )?;
        assert_eq!(fs::read(src).unwrap(), before, "kaynak değişmemeli");
        let pdf = fs::read(&out.files[0]).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        Ok((out, pdf))
    }

    #[test]
    fn documents_and_presentations_are_converted_and_say_what_is_missing() {
        let d = tempfile::tempdir().unwrap();
        for (from, data) in [(Format::Docx, docx()), (Format::Pptx, pptx())] {
            let src = d.path().join("a").with_extension(from.ext());
            fs::write(&src, data).unwrap();
            let (out, _) = run(&src, from, from.ext()).unwrap();
            assert_eq!(out.notes, ["hiddenContent"]);
            assert_eq!(out.files, [d.path().join(from.ext()).with_extension("pdf")]);
        }
        let mut names: Vec<_> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["a.docx", "a.pptx", "docx.pdf", "pptx.pdf"]);
    }

    /// Kendi adını basan belge (Excel'de `&F`) gerçek adını basar.
    #[test]
    fn a_document_prints_its_real_name() {
        let d = tempfile::tempdir().unwrap();
        let head = "<headerFooter><oddHeader>&amp;L&amp;F</oddHeader></headerFooter>";
        let sheet = format!(
            r#"<worksheet><sheetData><row r="1"><c r="A1"><v>42</v></c></row></sheetData>{head}</worksheet>"#
        );
        let book = zip(&[
            (
                "_rels/.rels",
                r#"<Relationships><Relationship Id="a" Type="x/officeDocument" Target="b.xml"/></Relationships>"#,
            ),
            (
                "b.xml",
                r#"<workbook xmlns:r="r"><sheets><sheet name="S" sheetId="1" r:id="a"/></sheets></workbook>"#,
            ),
            (
                "_rels/b.xml.rels",
                r#"<Relationships><Relationship Id="a" Type="x/worksheet" Target="s.xml"/></Relationships>"#,
            ),
            ("s.xml", &sheet),
        ]);
        for name in ["makro.xlsm", "Bütçe %20 #1.xlsx", "veri.bin", "uzantisiz"] {
            let src = d.path().join(name);
            fs::write(&src, &book).unwrap();
            let (_, pdf) = run(&src, Format::Xlsx, "cikti").unwrap();
            let made = lopdf::Document::load_mem(&pdf).unwrap();
            let text = made.extract_text(&[1]).unwrap();
            assert!(text.contains(name), "{name}: {text}");
        }
    }

    /// Tek parça XML belgeler (`.fodt`, `.fods`); çeviride kaybolanlar e-kitapta da söylenir.
    #[test]
    fn open_documents_are_converted_too() {
        let d = tempfile::tempdir().unwrap();
        let note = "<annotation><p>not</p></annotation>";
        for (from, name, body) in [
            (Format::Odt, "fodt", format!("<text><p>merhaba{note}</p></text>")),
            (
                Format::Ods,
                "fods",
                format!("<spreadsheet><table><table-row><table-cell>{note}<p>merhaba</p></table-cell></table-row></table></spreadsheet>"),
            ),
        ] {
            let text = format!("<office:document xmlns:office=\"o\"><body>{body}</body></office:document>");
            let src = d.path().join("a").with_extension(name);
            fs::write(&src, &text).unwrap();
            assert_eq!(run(&src, from, name).unwrap().0.notes, ["comments"]);
            if from == Format::Odt {
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let ctl = Control::new(&cancel, &|_| {});
                let made = crate::ebook::convert(&src, from, None, &ctl, d.path(), OsStr::new("kitap"));
                assert_eq!(made.unwrap().notes, ["comments"]);
                assert!(fs::read(d.path().join("kitap.epub")).unwrap().starts_with(b"PK"));
            }
        }
    }

    #[test]
    fn locked_and_cancelled_documents_leave_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.docx");
        fs::write(&src, [0xD0, 0xCF, 0x11, 0xE0, 1]).unwrap();
        assert!(matches!(
            run(&src, Format::Docx, "x"),
            Err(ConvertError::Encrypted)
        ));
        fs::write(&src, docx()).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(true);
        let ctl = Control::new(&cancel, &|_| {});
        let r = convert(
            &src,
            Format::Docx,
            Format::Pdf,
            &ctl,
            d.path(),
            OsStr::new("x"),
        );
        assert!(matches!(r, Err(ConvertError::Cancelled)));
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }
}
