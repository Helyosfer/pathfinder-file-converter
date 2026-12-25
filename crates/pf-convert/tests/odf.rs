//! ODT ve ODS dosyaları: tanıma, dönüşüm ve parolalı belge. Sayfa düzeni `pf-office`te denetlenir.

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use pf_convert::{convert, Control, ConvertError, Options, Output};
use pf_core::{detect, Format};
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0""#;

fn pack(kind: &str, body: &str, manifest: &str) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    let mut add = |n: &str, b: &str, how| {
        z.start_file(n, SimpleFileOptions::default().compression_method(how))
            .unwrap();
        z.write_all(b.as_bytes()).unwrap();
    };
    let kind = format!("application/vnd.oasis.opendocument.{kind}");
    add("mimetype", &kind, CompressionMethod::Stored);
    let content = format!(
        "<office:document-content {NS}><office:body>{body}</office:body></office:document-content>"
    );
    add("content.xml", &content, CompressionMethod::Deflated);
    add(
        "META-INF/manifest.xml",
        manifest,
        CompressionMethod::Deflated,
    );
    z.finish().unwrap().into_inner()
}

fn odt(manifest: &str) -> Vec<u8> {
    pack(
        "text",
        "<office:text><text:h text:outline-level=\"1\">Baş</text:h><text:p>gövde</text:p></office:text>",
        manifest,
    )
}

fn ods(kind: &str) -> Vec<u8> {
    pack(
        kind,
        "<office:spreadsheet><table:table><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet>",
        "",
    )
}

fn write(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, data).unwrap();
    p
}

fn run(src: &Path, to: Format) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    convert(
        src,
        to,
        &Options::default(),
        &Control::new(&cancel, &|_| {}),
    )
}

#[test]
fn every_kind_of_file_is_recognised_and_converted() {
    let d = tempfile::tempdir().unwrap();
    for (name, data, f) in [
        ("a.odt", odt(""), Format::Odt),
        ("b.ott", odt(""), Format::Odt),
        ("c.ods", ods("spreadsheet"), Format::Ods),
        ("d.ots", ods("spreadsheet-template"), Format::Ods),
    ] {
        let src = write(d.path(), name, &data);
        let found = detect(&src).unwrap();
        assert_eq!((found.format, found.ext_mismatch), (f, false), "{name}");
        for _ in 0..2 {
            let out = run(&src, Format::Pdf).unwrap();
            assert!(fs::read(&out.files[0]).unwrap().starts_with(b"%PDF-"));
        }
        assert_eq!(fs::read(&src).unwrap(), data, "kaynak değişmemeli");
        // İkinci çıktı ilkinin üzerine yazılmaz.
        let stem = &name[..1];
        assert!(d.path().join(format!("{stem}.pdf")).is_file());
        assert!(d.path().join(format!("{stem} (1).pdf")).is_file());
    }
    // Uzantısı yanlış tablo da tablodur.
    let src = write(d.path(), "e.odt", &ods("spreadsheet"));
    assert!(detect(&src).unwrap().ext_mismatch);
    assert_eq!(run(&src, Format::Pdf).unwrap().files.len(), 1);
    assert_eq!(
        run(&src, Format::Epub).unwrap_err(),
        ConvertError::Unsupported
    );
}

#[test]
fn text_documents_become_e_books() {
    let d = tempfile::tempdir().unwrap();
    let src = write(d.path(), "kitap.odt", &odt(""));
    let out = run(&src, Format::Epub).unwrap();
    assert_eq!(out.files, [d.path().join("kitap.epub")]);
    assert!(fs::read(&out.files[0]).unwrap().starts_with(b"PK"));
}

#[test]
fn a_password_is_reported_and_nothing_is_left_behind() {
    let d = tempfile::tempdir().unwrap();
    let list = r#"<manifest:manifest xmlns:manifest="m"><manifest:file-entry manifest:full-path="content.xml"><manifest:encryption-data/></manifest:file-entry></manifest:manifest>"#;
    let src = write(d.path(), "gizli.odt", &odt(list));
    for to in [Format::Pdf, Format::Epub] {
        assert_eq!(run(&src, to).unwrap_err(), ConvertError::Encrypted);
    }
    let broken = write(d.path(), "bozuk.ods", &ods("spreadsheet")[..200]);
    assert_eq!(run(&broken, Format::Pdf).unwrap_err(), ConvertError::Decode);
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 2);
}
