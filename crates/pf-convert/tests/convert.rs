use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use pf_convert::{convert, Control, ConvertError, Options, Output};
use pf_core::{detect, targets, Format};

fn run(src: &Path, to: Format) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    convert(
        src,
        to,
        &Options::default(),
        &Control::new(&cancel, &|_| {}),
    )
}

/// Sol yarısı kırmızı, sağ yarısı saydam 8×4 resim.
fn sample() -> RgbaImage {
    RgbaImage::from_fn(8, 4, |x, _| {
        if x < 4 {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    })
}

fn write_image(dir: &Path, name: &str, img: &DynamicImage, f: ImageFormat) -> PathBuf {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, f).unwrap();
    let p = dir.join(name);
    fs::write(&p, buf.into_inner()).unwrap();
    p
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn decode(p: &Path) -> DynamicImage {
    image::ImageReader::open(p)
        .unwrap()
        .with_guessed_format()
        .unwrap()
        .decode()
        .unwrap()
}

#[test]
fn png_converts_to_every_listed_target() {
    let d = tempfile::tempdir().unwrap();
    let src = write_image(
        d.path(),
        "kaynak.png",
        &DynamicImage::ImageRgba8(sample()),
        ImageFormat::Png,
    );
    let original = fs::read(&src).unwrap();
    for &(to, _) in targets(Format::Png) {
        let out = run(&src, to).unwrap_or_else(|e| panic!("png → {to:?}: {e}"));
        assert_eq!(out.files.len(), 1);
        let p = &out.files[0];
        assert_eq!(p, &d.path().join(format!("kaynak.{}", to.ext())));
        assert_eq!(detect(p).unwrap().format, to, "{to:?}");
    }
    assert_eq!(fs::read(&src).unwrap(), original, "kaynak değişmemeli");
    assert!(!files_in(d.path()).iter().any(|n| n.ends_with(".tmp")));
}

#[test]
fn jpeg_output_puts_transparency_on_white() {
    let d = tempfile::tempdir().unwrap();
    let src = write_image(
        d.path(),
        "a.png",
        &DynamicImage::ImageRgba8(sample()),
        ImageFormat::Png,
    );
    let out = run(&src, Format::Jpeg).unwrap();
    let img = decode(&out.files[0]).to_rgb8();
    let left = img.get_pixel(1, 1).0;
    let right = img.get_pixel(6, 1).0;
    assert!(left[0] > 200 && left[1] < 60, "{left:?}");
    assert!(right.iter().all(|&c| c > 240), "{right:?}");
}

#[test]
fn second_conversion_gets_a_new_name() {
    let d = tempfile::tempdir().unwrap();
    let src = write_image(
        d.path(),
        "a.png",
        &DynamicImage::ImageRgba8(sample()),
        ImageFormat::Png,
    );
    run(&src, Format::Webp).unwrap();
    let out = run(&src, Format::Webp).unwrap();
    assert_eq!(out.files[0], d.path().join("a (1).webp"));
}

#[test]
fn wrong_extension_is_handled_by_content() {
    let d = tempfile::tempdir().unwrap();
    let src = write_image(
        d.path(),
        "aslinda-png.jpg",
        &DynamicImage::ImageRgba8(sample()),
        ImageFormat::Png,
    );
    let out = run(&src, Format::Jpeg).unwrap();
    assert_eq!(out.files[0], d.path().join("aslinda-png (1).jpg"));
    assert_eq!(detect(&out.files[0]).unwrap().format, Format::Jpeg);
}

#[test]
fn jpeg_exif_orientation_is_applied() {
    let d = tempfile::tempdir().unwrap();
    let img = DynamicImage::ImageRgb8(image::RgbImage::new(4, 2));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Jpeg).unwrap();
    let jpeg = buf.into_inner();
    // EXIF yön etiketi 6: "90° saat yönünde döndür".
    let exif: &[u8] = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut with_exif = jpeg[..2].to_vec();
    with_exif.extend_from_slice(&[0xFF, 0xE1]);
    with_exif.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    with_exif.extend_from_slice(exif);
    with_exif.extend_from_slice(&jpeg[2..]);
    let src = d.path().join("dik.jpg");
    fs::write(&src, with_exif).unwrap();

    let out = run(&src, Format::Png).unwrap();
    let png = decode(&out.files[0]);
    assert_eq!((png.width(), png.height()), (2, 4));
}

#[test]
fn image_to_pdf_and_back() {
    let d = tempfile::tempdir().unwrap();
    let src = write_image(
        d.path(),
        "a.png",
        &DynamicImage::ImageRgba8(sample()),
        ImageFormat::Png,
    );
    let pdf = run(&src, Format::Pdf).unwrap().files.remove(0);
    assert_eq!(detect(&pdf).unwrap().format, Format::Pdf);

    let back = run(&pdf, Format::Png).unwrap();
    assert!(back.dir.is_none());
    let img = decode(&back.files[0]).to_rgb8();
    let (w, h) = img.dimensions();
    let left = img.get_pixel(w / 8, h / 2).0;
    let right = img.get_pixel(w * 7 / 8, h / 2).0;
    assert!(left[0] > 200 && left[1] < 60, "{left:?}");
    assert!(right.iter().all(|&c| c > 240), "{right:?}");
}

#[test]
fn jpeg_is_embedded_into_pdf_without_reencoding() {
    let d = tempfile::tempdir().unwrap();
    let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        16,
        16,
        image::Rgb([0, 128, 255]),
    ));
    let src = write_image(d.path(), "f.jpg", &img, ImageFormat::Jpeg);
    let jpeg = fs::read(&src).unwrap();
    let pdf = fs::read(&run(&src, Format::Pdf).unwrap().files[0]).unwrap();
    assert!(contains(&pdf, b"/DCTDecode"));
    assert!(contains(&pdf, scan(&jpeg)));
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// JPEG'in sıkıştırılmış görüntü verisi (ilk SOS'tan EOI'ye): yeniden kodlanmadan gömülen
/// resimde PDF'te aynen bulunur.
fn scan(jpeg: &[u8]) -> &[u8] {
    let sos = jpeg.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
    let eoi = sos
        + jpeg[sos..]
            .windows(2)
            .position(|w| w == [0xFF, 0xD9])
            .unwrap();
    &jpeg[sos..eoi + 2]
}

/// Fotoğrafa benzeyen (gürültülü, yavaş değişen) resim: kayıpsız sıkıştırılınca büyük kalır.
fn photo(w: u32, h: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
        let n = ((x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761) >> 26)
            as u8;
        image::Rgb([
            (x * 255 / w) as u8 ^ n,
            (y * 255 / h) as u8 ^ (n << 1),
            ((x + y) % 256) as u8 ^ (n << 2),
        ])
    }))
}

/// Telefondan gelmiş gibi JPEG: EXIF (yön ve konum yerine geçen gizli bir açıklama), yorum,
/// görüntü bittikten (EOI) sonra üretici eki ve 64 KB sıfır dolgu.
fn phone_jpeg(img: &DynamicImage, orientation: u16) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Jpeg).unwrap();
    let jpeg = buf.into_inner();
    let secret = b"GIZLI-KONUM-41.0082N\0";
    // TIFF başlığı + IFD0: ImageDescription (ASCII) ve Orientation (SHORT).
    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    tiff.extend_from_slice(&2u16.to_le_bytes());
    let data_at = 8 + 2 + 2 * 12 + 4u32;
    for (tag, kind, count, value) in [
        (0x010Eu16, 2u16, secret.len() as u32, data_at),
        (0x0112, 3, 1, u32::from(orientation)),
    ] {
        tiff.extend_from_slice(&tag.to_le_bytes());
        tiff.extend_from_slice(&kind.to_le_bytes());
        tiff.extend_from_slice(&count.to_le_bytes());
        tiff.extend_from_slice(&value.to_le_bytes());
    }
    tiff.extend_from_slice(&0u32.to_le_bytes());
    tiff.extend_from_slice(secret);
    let mut exif = b"Exif\0\0".to_vec();
    exif.extend(tiff);
    let mut out = jpeg[..2].to_vec();
    for (marker, body) in [(0xE1u8, exif.as_slice()), (0xFE, b"GIZLI-YORUM".as_slice())] {
        out.extend_from_slice(&[0xFF, marker]);
        out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(body);
    }
    out.extend_from_slice(&jpeg[2..]);
    out.extend_from_slice(b"GIZLI-SONEK");
    out.resize(out.len() + 64 * 1024, 0);
    out
}

/// Fotoğrafın konumu, cihazı, yorumu ve EOI'den sonraki veri PDF'e taşınmaz; resim yine
/// yeniden kodlanmadan gömülür. (Gerçek telefon fotoğrafında GPS PDF'te kalıyordu.)
#[test]
fn pdf_from_jpeg_keeps_the_picture_but_not_its_metadata() {
    let d = tempfile::tempdir().unwrap();
    let bytes = phone_jpeg(&photo(64, 48), 1);
    let src = d.path().join("foto.jpg");
    fs::write(&src, &bytes).unwrap();
    let pdf = fs::read(&run(&src, Format::Pdf).unwrap().files[0]).unwrap();
    assert!(contains(&pdf, b"/DCTDecode"));
    assert!(
        contains(&pdf, scan(&bytes)),
        "yeniden kodlanmadan gömülmeli"
    );
    for secret in [b"GIZLI".as_slice(), b"Exif\0\0"] {
        assert!(
            !contains(&pdf, secret),
            "{}",
            String::from_utf8_lossy(secret)
        );
    }
    assert!(
        pdf.len() < bytes.len() - 60 * 1024,
        "dolgu PDF'e taşınmamalı"
    );
}

/// Yönü döndürülmesi gereken (ya da geniş renk uzaylı) fotoğraf yeniden kodlanır: PDF'e
/// kayıpsız gömülse kaynağın 4–5 katına çıkıyordu. Fotoğraf JPEG olarak, dik ve metadata'sız
/// gömülür.
#[test]
fn rotated_photo_becomes_an_upright_jpeg_page_of_similar_size() {
    let d = tempfile::tempdir().unwrap();
    let bytes = phone_jpeg(&photo(320, 240), 6);
    let picture = bytes.len() - 64 * 1024 - b"GIZLI-SONEK".len();
    let src = d.path().join("dik.jpg");
    fs::write(&src, &bytes).unwrap();
    let pdf_path = run(&src, Format::Pdf).unwrap().files.remove(0);
    let pdf = fs::read(&pdf_path).unwrap();
    assert!(contains(&pdf, b"/DCTDecode"));
    assert!(!contains(&pdf, b"GIZLI"));
    assert!(
        pdf.len() < picture * 2,
        "PDF {} bayt, fotoğraf {picture} bayt",
        pdf.len()
    );
    let back = decode(&run(&pdf_path, Format::Png).unwrap().files[0]);
    assert!(
        back.height() > back.width(),
        "{}x{}",
        back.width(),
        back.height()
    );
}

fn run_keeping_metadata(src: &Path, to: Format) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    let opts = Options {
        keep_metadata: true,
        ..Options::default()
    };
    convert(src, to, &opts, &Control::new(&cancel, &|_| {}))
}

/// Çıktıdaki EXIF'in yön etiketi (yoksa `None`).
fn exif_orientation(path: &Path) -> Option<image::metadata::Orientation> {
    let mut d = image::ImageReader::open(path)
        .unwrap()
        .with_guessed_format()
        .unwrap()
        .into_decoder()
        .unwrap();
    image::ImageDecoder::exif_metadata(&mut d)
        .unwrap()
        .and_then(|e| image::metadata::Orientation::from_exif_chunk(&e))
}

/// Varsayılan: fotoğrafın konumu, cihazı ve tarihi hiçbir çıktıya taşınmaz.
#[test]
fn photo_metadata_is_removed_by_default_from_every_output() {
    let d = tempfile::tempdir().unwrap();
    for orientation in [1, 6] {
        let src = d.path().join(format!("foto{orientation}.jpg"));
        fs::write(&src, phone_jpeg(&photo(64, 48), orientation)).unwrap();
        for to in [
            Format::Png,
            Format::Webp,
            Format::Avif,
            Format::Pdf,
            Format::Tiff,
        ] {
            let out = fs::read(&run(&src, to).unwrap().files[0]).unwrap();
            assert!(!contains(&out, b"GIZLI"), "{to:?} yön {orientation}");
            assert!(!contains(&out, b"Exif\0\0"), "{to:?} yön {orientation}");
        }
    }
}

/// Gelişmiş modda istenirse EXIF (konum dahil) taşınır. Resim dik yazıldığı için yön etiketi
/// 1 olur: yoksa EXIF'e uyan programlar resmi bir kez daha döndürürdü.
#[test]
fn photo_metadata_is_kept_only_when_asked() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("dik.jpg");
    fs::write(&src, phone_jpeg(&photo(64, 48), 6)).unwrap();
    for to in [Format::Png, Format::Webp, Format::Avif, Format::Pdf] {
        let path = run_keeping_metadata(&src, to).unwrap().files.remove(0);
        let out = fs::read(&path).unwrap();
        assert!(contains(&out, b"GIZLI-KONUM"), "{to:?}");
        if to != Format::Pdf && to != Format::Avif {
            assert_eq!(
                exif_orientation(&path),
                Some(image::metadata::Orientation::NoTransforms),
                "{to:?}"
            );
            let img = decode(&path);
            assert_eq!((img.width(), img.height()), (48, 64), "{to:?}");
        }
    }
    // Yönü değişmeyen JPEG PDF'e olduğu gibi (metadata'sıyla) gömülür.
    let upright = d.path().join("duz.jpg");
    let bytes = phone_jpeg(&photo(64, 48), 1);
    fs::write(&upright, &bytes).unwrap();
    let pdf = fs::read(&run_keeping_metadata(&upright, Format::Pdf).unwrap().files[0]).unwrap();
    assert!(contains(&pdf, b"GIZLI-KONUM"));
    assert!(contains(&pdf, scan(&bytes)));
}

/// Küçültme de aynı kurala uyar: varsayılanda metadata atılır, istenirse taşınır ve sonuç
/// (EXIF dahil) yine sınırın altında kalır.
#[test]
fn compress_follows_the_metadata_choice() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("buyuk.jpg");
    let bytes = phone_jpeg(&photo(640, 480), 6);
    fs::write(&src, &bytes).unwrap();
    let limit = (bytes.len() as u64 - 64 * 1024) / 2;
    let cancel = AtomicBool::new(false);
    for keep in [false, true] {
        let out_dir = d.path().join(format!("cikti-{keep}"));
        fs::create_dir(&out_dir).unwrap();
        let o = pf_convert::compress_with(
            &src,
            None,
            limit,
            Some(&out_dir),
            std::time::Duration::from_secs(20),
            keep,
            &Control::new(&cancel, &|_| {}),
        )
        .unwrap();
        let out = fs::read(&o.file).unwrap();
        assert!(out.len() as u64 <= limit, "{keep}: {} > {limit}", out.len());
        assert_eq!(contains(&out, b"GIZLI-KONUM"), keep, "{keep}");
        if keep {
            assert_eq!(
                exif_orientation(&o.file),
                Some(image::metadata::Orientation::NoTransforms)
            );
        }
        let img = decode(&o.file);
        assert!(img.height() > img.width(), "{keep}: dik kalmalı");
    }
}

/// Kayıpsız kaynak (PNG) PDF'te de kayıpsız kalır.
#[test]
fn pdf_from_png_stays_lossless() {
    let d = tempfile::tempdir().unwrap();
    let src = write_image(d.path(), "ekran.png", &photo(32, 24), ImageFormat::Png);
    let pdf = fs::read(&run(&src, Format::Pdf).unwrap().files[0]).unwrap();
    assert!(contains(&pdf, b"/FlateDecode"));
    assert!(!contains(&pdf, b"/DCTDecode"));
}

fn multi_page_pdf(pages: usize) -> Vec<u8> {
    use pdf_writer::{Content, Pdf, Rect, Ref};
    let mut pdf = Pdf::new();
    let catalog = Ref::new(1);
    let tree = Ref::new(2);
    let ids: Vec<Ref> = (0..pages).map(|i| Ref::new(10 + 2 * i as i32)).collect();
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree)
        .kids(ids.iter().copied())
        .count(pages as i32);
    for (i, id) in ids.iter().enumerate() {
        let content_id = Ref::new(id.get() + 1);
        let mut page = pdf.page(*id);
        page.media_box(Rect::new(0.0, 0.0, 100.0, 50.0));
        page.parent(tree);
        page.contents(content_id);
        drop(page);
        let mut c = Content::new();
        let shade = i as f32 / pages as f32;
        c.set_fill_rgb(shade, 0.0, 1.0 - shade);
        c.rect(0.0, 0.0, 100.0, 50.0);
        c.fill_nonzero();
        pdf.stream(content_id, &c.finish());
    }
    pdf.finish()
}

#[test]
fn multi_page_pdf_goes_into_a_folder() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("rapor.pdf");
    fs::write(&src, multi_page_pdf(3)).unwrap();
    let progress = Mutex::new(Vec::new());
    let cancel = AtomicBool::new(false);
    let out = convert(
        &src,
        Format::Jpeg,
        &Options::default(),
        &Control::new(&cancel, &|p| progress.lock().unwrap().push(p)),
    )
    .unwrap();
    let dir = out.dir.unwrap();
    assert_eq!(dir, d.path().join("rapor"));
    assert_eq!(
        files_in(&dir),
        ["rapor-01.jpg", "rapor-02.jpg", "rapor-03.jpg"]
    );
    assert_eq!(out.files.len(), 3);
    let first = decode(&out.files[0]);
    assert_eq!((first.width(), first.height()), (200, 100));

    let p = progress.into_inner().unwrap();
    assert!(p.windows(2).all(|w| w[0] <= w[1]), "{p:?}");
    assert_eq!(p.last(), Some(&1.0));
}

#[test]
fn page_folder_is_announced_before_pages_are_written() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("r.pdf");
    fs::write(&src, multi_page_pdf(2)).unwrap();
    let cancel = AtomicBool::new(false);
    let announced = Mutex::new(Vec::new());
    let dir_created = |p: &Path| {
        // Bildirim anında klasör var ama içi henüz boş.
        assert_eq!(fs::read_dir(p).unwrap().count(), 0);
        announced.lock().unwrap().push(p.to_path_buf());
    };
    let out = convert(
        &src,
        Format::Png,
        &Options::default(),
        &Control {
            cancel: &cancel,
            progress: &|_| {},
            gpu_started: &|| {},
            dir_created: &dir_created,
        },
    )
    .unwrap();
    assert_eq!(announced.into_inner().unwrap(), vec![out.dir.unwrap()]);
}

#[test]
fn svg_renders_and_converts_to_vector_pdf() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("logo.svg");
    fs::write(
        &src,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="10" height="10" fill="#f00"/></svg>"##,
    )
    .unwrap();

    let png = decode(&run(&src, Format::Png).unwrap().files[0]).to_rgba8();
    assert_eq!(
        png.dimensions(),
        (1024, 512),
        "küçük SVG büyütülerek çizilir"
    );
    assert_eq!(png.get_pixel(100, 100).0, [255, 0, 0, 255]);
    assert_eq!(png.get_pixel(900, 100).0[3], 0, "boş alan saydam kalır");

    let pdf = run(&src, Format::Pdf).unwrap().files.remove(0);
    let back = decode(&run(&pdf, Format::Png).unwrap().files[0]).to_rgb8();
    let px = back.get_pixel(back.width() / 4, back.height() / 2).0;
    assert!(px[0] > 200 && px[1] < 60, "{px:?}");
}

#[test]
fn svg_does_not_read_other_files() {
    let d = tempfile::tempdir().unwrap();
    let secret = write_image(
        d.path(),
        "gizli.png",
        &DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([0, 255, 0, 255]))),
        ImageFormat::Png,
    );
    let src = d.path().join("x.svg");
    fs::write(
        &src,
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="4"><image width="4" height="4" xlink:href="{}"/></svg>"#,
            secret.display()
        ),
    )
    .unwrap();
    let png = decode(&run(&src, Format::Png).unwrap().files[0]).to_rgba8();
    assert!(png.pixels().all(|p| p.0[3] == 0), "dış dosya çizilmemeli");
}

#[test]
fn cancelled_before_start_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let src = write_image(
        d.path(),
        "a.png",
        &DynamicImage::ImageRgba8(sample()),
        ImageFormat::Png,
    );
    let cancel = AtomicBool::new(true);
    let r = convert(
        &src,
        Format::Jpeg,
        &Options::default(),
        &Control::new(&cancel, &|_| {}),
    );
    assert_eq!(r, Err(ConvertError::Cancelled));
    assert_eq!(files_in(d.path()), ["a.png"]);
}

#[test]
fn cancelling_mid_pdf_removes_the_folder() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("r.pdf");
    fs::write(&src, multi_page_pdf(4)).unwrap();
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| {
        if p > 0.3 {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    };
    let r = convert(
        &src,
        Format::Png,
        &Options::default(),
        &Control::new(&cancel, &progress),
    );
    assert_eq!(r, Err(ConvertError::Cancelled));
    assert_eq!(files_in(d.path()), ["r.pdf"]);
}

#[test]
fn unsupported_and_damaged_inputs() {
    let d = tempfile::tempdir().unwrap();
    let src = write_image(
        d.path(),
        "a.png",
        &DynamicImage::ImageRgba8(sample()),
        ImageFormat::Png,
    );
    assert_eq!(run(&src, Format::Mp3), Err(ConvertError::Unsupported));
    assert_eq!(run(&src, Format::Png), Err(ConvertError::Unsupported));

    let broken = d.path().join("bozuk.png");
    fs::write(&broken, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDRbozukbozukbozuk").unwrap();
    assert_eq!(run(&broken, Format::Jpeg), Err(ConvertError::Decode));

    let pdf = d.path().join("bozuk.pdf");
    fs::write(&pdf, b"%PDF-1.7\nbozuk").unwrap();
    assert_eq!(run(&pdf, Format::Png), Err(ConvertError::Decode));

    assert_eq!(files_in(d.path()), ["a.png", "bozuk.pdf", "bozuk.png"]);
}

#[test]
fn large_images_are_resized_for_ico() {
    let d = tempfile::tempdir().unwrap();
    let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(600, 300, Rgba([1, 2, 3, 255])));
    let src = write_image(d.path(), "b.png", &img, ImageFormat::Png);
    let ico = decode(&run(&src, Format::Ico).unwrap().files[0]);
    assert_eq!((ico.width(), ico.height()), (256, 128));
}

#[test]
fn metadata_avif_input() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("a.jpg");
    fs::write(&src, phone_jpeg(&photo(64, 48), 1)).unwrap();
    let avif = run_keeping_metadata(&src, Format::Avif)
        .unwrap()
        .files
        .remove(0);
    check_metadata_input(&avif);
}

fn check_metadata_input(src: &Path) {
    for keep in [false, true] {
        let out = if keep {
            run_keeping_metadata(src, Format::Png)
        } else {
            run(src, Format::Png)
        }
        .unwrap();
        assert_eq!(
            contains(&fs::read(&out.files[0]).unwrap(), b"GIZLI-KONUM"),
            keep
        );
    }
}

#[test]
fn metadata_jxl_input() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("a.jxl");
    let jpeg = phone_jpeg(&photo(64, 48), 1);
    let end = 4 + usize::from(u16::from_be_bytes([jpeg[4], jpeg[5]]));
    let mut data = Vec::new();
    let mut add = |kind: &[u8], body: &[u8]| {
        data.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
        data.extend_from_slice(kind);
        data.extend_from_slice(body);
    };
    add(b"JXL ", b"\r\n\x87\n");
    add(b"ftyp", b"jxl \0\0\0\0jxl ");
    add(b"Exif", &[&[0u8; 4][..], &jpeg[12..end]].concat());
    add(b"jxlc", include_bytes!("fixtures/basic.jxl"));
    fs::write(&src, data).unwrap();
    check_metadata_input(&src);
}

#[test]
fn metadata_avif_compression() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("a.jpg");
    fs::write(&src, phone_jpeg(&photo(128, 96), 1)).unwrap();
    for keep in [false, true] {
        let o = pf_convert::compress_with(
            &src,
            Some(Format::Avif),
            8000,
            Some(d.path()),
            std::time::Duration::from_secs(20),
            keep,
            &Control::new(&AtomicBool::new(false), &|_| {}),
        )
        .unwrap();
        let b = fs::read(o.file).unwrap();
        assert!(b.len() <= 8000);
        assert_eq!(contains(&b, b"GIZLI-KONUM"), keep);
    }
}

#[test]
fn metadata_heic_input() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("a.heic");
    fs::write(&src, include_bytes!("fixtures/exif.heic")).unwrap();
    check_metadata_input(&src);
}

#[test]
fn metadata_jpeg_compression_reserves_only_the_retained_exif() {
    use image::ImageEncoder;
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("a.png");
    let mut exif =
        b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x01\0\0\0\x1a\0\0\0\x02\0".to_vec();
    for (tag, value) in [(513u16, 56u32), (514, 65536)] {
        exif.extend_from_slice(&tag.to_le_bytes());
        exif.extend_from_slice(&[4, 0, 1, 0, 0, 0]);
        exif.extend_from_slice(&value.to_le_bytes());
    }
    exif.extend_from_slice(&[0, 0, 0, 0, 255, 216]);
    exif.resize(56 + 65534, 1);
    exif.extend_from_slice(&[255, 217]);
    let mut enc = image::codecs::png::PngEncoder::new(fs::File::create(&src).unwrap());
    enc.set_exif_metadata(exif).unwrap();
    enc.write_image(&[128; 64 * 64 * 3], 64, 64, image::ExtendedColorType::Rgb8)
        .unwrap();
    for keep in [false, true] {
        let o = pf_convert::compress_with(
            &src,
            Some(Format::Jpeg),
            8000,
            Some(d.path()),
            std::time::Duration::from_secs(20),
            keep,
            &Control::new(&AtomicBool::new(false), &|_| {}),
        )
        .unwrap();
        assert!(o.after <= 8000);
        assert_eq!(exif_orientation(&o.file).is_some(), keep);
    }
}
