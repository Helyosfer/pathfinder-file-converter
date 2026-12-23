//! Seçilen kayıt yeri (`Options::out_dir`): çıktı oraya yazılır, kaynağın klasörüne hiçbir şey
//! yazılmaz; ad seçme, üzerine yazmama ve yarım iş bırakmama kuralları aynen geçerlidir.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use pf_convert::{convert, Control, ConvertError, Options, Output};
use pf_core::Format;

fn opts(out: &Path) -> Options {
    Options {
        out_dir: Some(out.to_path_buf()),
        ..Options::default()
    }
}

fn run(src: &Path, to: Format, out: &Path) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    convert(src, to, &opts(out), &Control::new(&cancel, &|_| {}))
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Kaynak ve çıktı için iki ayrı klasör.
fn dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("kaynak");
    let out = d.path().join("cikti");
    fs::create_dir(&src).unwrap();
    fs::create_dir(&out).unwrap();
    (d, src, out)
}

fn png(dir: &Path, name: &str) -> PathBuf {
    let img = RgbaImage::from_fn(8, 4, |x, _| Rgba([x as u8 * 30, 0, 0, 255]));
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut buf, ImageFormat::Png)
        .unwrap();
    let p = dir.join(name);
    fs::write(&p, buf.into_inner()).unwrap();
    p
}

fn multi_page_pdf(pages: usize) -> Vec<u8> {
    use pdf_writer::{Content, Pdf, Rect, Ref};
    let mut pdf = Pdf::new();
    let (catalog, tree) = (Ref::new(1), Ref::new(2));
    let ids: Vec<Ref> = (0..pages).map(|i| Ref::new(10 + 2 * i as i32)).collect();
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree)
        .kids(ids.iter().copied())
        .count(pages as i32);
    for id in &ids {
        let content = Ref::new(id.get() + 1);
        let mut page = pdf.page(*id);
        page.media_box(Rect::new(0.0, 0.0, 100.0, 50.0));
        page.parent(tree);
        page.contents(content);
        drop(page);
        let mut c = Content::new();
        c.rect(0.0, 0.0, 50.0, 50.0);
        c.fill_nonzero();
        pdf.stream(content, &c.finish());
    }
    pdf.finish()
}

#[test]
fn image_lands_in_out_dir_and_source_dir_is_untouched() {
    let (_d, src_dir, out) = dirs();
    let src = png(&src_dir, "foto.png");
    let before = fs::read(&src).unwrap();
    let o = run(&src, Format::Jpeg, &out).unwrap();
    assert_eq!(o.files, [out.join("foto.jpg")]);
    assert_eq!(o.dir, None);
    assert_eq!(files_in(&src_dir), ["foto.png"]);
    assert_eq!(files_in(&out), ["foto.jpg"]);
    assert_eq!(fs::read(&src).unwrap(), before);
}

#[test]
fn existing_files_in_out_dir_are_never_overwritten() {
    let (_d, src_dir, out) = dirs();
    let src = png(&src_dir, "foto.png");
    fs::write(out.join("foto.jpg"), b"eski").unwrap();
    let o = run(&src, Format::Jpeg, &out).unwrap();
    assert_eq!(o.files, [out.join("foto (1).jpg")]);
    assert_eq!(fs::read(out.join("foto.jpg")).unwrap(), b"eski");
    // Kaynağın yanında aynı adda dosya olması seçilen klasörde ad seçimini etkilemez.
    fs::write(src_dir.join("ikinci.jpg"), b"x").unwrap();
    let src2 = png(&src_dir, "ikinci.png");
    assert_eq!(
        run(&src2, Format::Jpeg, &out).unwrap().files,
        [out.join("ikinci.jpg")]
    );
}

#[test]
fn multi_page_pdf_folder_is_created_in_out_dir() {
    let (_d, src_dir, out) = dirs();
    let src = src_dir.join("rapor.pdf");
    fs::write(&src, multi_page_pdf(2)).unwrap();
    fs::create_dir(out.join("rapor")).unwrap();
    let o = run(&src, Format::Png, &out).unwrap();
    let dir = o.dir.unwrap();
    assert_eq!(dir, out.join("rapor (1)"));
    assert_eq!(files_in(&dir), ["rapor-01.png", "rapor-02.png"]);
    assert_eq!(files_in(&src_dir), ["rapor.pdf"]);
    assert!(files_in(&out.join("rapor")).is_empty());
}

#[test]
fn audio_streams_into_out_dir() {
    let (_d, src_dir, out) = dirs();
    let src = src_dir.join("tone.mp3");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.mp3"),
        &src,
    )
    .unwrap();
    let o = run(&src, Format::Wav, &out).unwrap();
    assert_eq!(o.files, [out.join("tone.wav")]);
    assert_eq!(files_in(&src_dir), ["tone.mp3"]);
    assert_eq!(files_in(&out), ["tone.wav"]);
}

#[test]
fn missing_out_dir_is_a_write_error_and_nothing_is_created() {
    let (_d, src_dir, out) = dirs();
    let src = png(&src_dir, "a.png");
    let gone = out.join("yok");
    assert_eq!(run(&src, Format::Jpeg, &gone), Err(ConvertError::Write));
    assert!(!gone.exists());
    assert_eq!(files_in(&src_dir), ["a.png"]);
}

#[cfg(unix)]
#[test]
fn read_only_out_dir_reports_and_leaves_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let (_d, src_dir, out) = dirs();
    let src = png(&src_dir, "a.png");
    fs::set_permissions(&out, fs::Permissions::from_mode(0o555)).unwrap();
    let r = run(&src, Format::Jpeg, &out);
    fs::set_permissions(&out, fs::Permissions::from_mode(0o755)).unwrap();
    // root olarak izin denetimi yoktur.
    if r.is_err() {
        assert_eq!(r, Err(ConvertError::ReadOnly));
        assert!(files_in(&out).is_empty());
    }
    assert_eq!(files_in(&src_dir), ["a.png"]);
}

#[test]
fn cancelling_mid_pdf_leaves_out_dir_empty() {
    let (_d, src_dir, out) = dirs();
    let src = src_dir.join("r.pdf");
    fs::write(&src, multi_page_pdf(4)).unwrap();
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| {
        if p > 0.3 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let r = convert(
        &src,
        Format::Png,
        &opts(&out),
        &Control::new(&cancel, &progress),
    );
    assert_eq!(r, Err(ConvertError::Cancelled));
    assert!(files_in(&out).is_empty());
    assert_eq!(files_in(&src_dir), ["r.pdf"]);
}
