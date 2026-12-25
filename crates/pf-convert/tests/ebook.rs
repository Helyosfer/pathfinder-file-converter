//! E-kitap ayarları: kapağın her resim biçiminden kırpılmadan girmesi, dosya kuralları ve ayar
//! penceresinin ilk hâli. Kitabın içi `pf-office/tests/ebook.rs`te denetlenir.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use pf_convert::{
    convert, ebook_cover, ebook_preview, ChapterLayout, Control, ConvertError, EbookOptions,
    Options, Output,
};
use pf_core::Format;
use zip::write::SimpleFileOptions;

/// Başlıksız, iki bölümlü hikâye; `picture` verilirse onunla başlar.
fn story(picture: Option<&[u8]>) -> Vec<u8> {
    let first = picture.map_or(
        "",
        |_| r#"<w:p><w:r><w:drawing><a:blip r:embed="k"/></w:drawing></w:r></w:p>"#,
    );
    let body: String = ["Bölüm 1", "Şehir uyuyordu.", "Bölüm 2", "Son."]
        .iter()
        .map(|t| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>"))
        .collect();
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    let mut add = |n: &str, b: &[u8]| {
        z.start_file(n, SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    };
    add("_rels/.rels", br#"<Relationships><Relationship Id="a" Type="x/officeDocument" Target="word/document.xml"/></Relationships>"#);
    add(
        "word/_rels/document.xml.rels",
        br#"<Relationships><Relationship Id="k" Type="x/image" Target="media/k"/></Relationships>"#,
    );
    add("word/document.xml", format!(r#"<w:document xmlns:w="w" xmlns:a="a" xmlns:r="r"><w:body>{first}{body}</w:body></w:document>"#).as_bytes());
    add("word/media/k", picture.unwrap_or_default());
    z.finish().unwrap().into_inner()
}

fn write(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, data).unwrap();
    p
}

fn encode(img: &DynamicImage, f: ImageFormat) -> Vec<u8> {
    let mut b = Cursor::new(vec![]);
    img.write_to(&mut b, f).unwrap();
    b.into_inner()
}

fn plain(w: u32, h: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| {
        Rgb([(x * 200 / w) as u8, (y * 200 / h) as u8, 90])
    }))
}

fn make(src: &Path, ebook: EbookOptions) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    let opts = Options {
        ebook: Some(ebook),
        ..Options::default()
    };
    convert(src, Format::Epub, &opts, &Control::new(&cancel, &|_| {}))
}

fn with_cover(cover: &Path) -> EbookOptions {
    EbookOptions {
        cover: Some(cover.to_path_buf()),
        ..EbookOptions::default()
    }
}

fn part(epub: &Path, name: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(Cursor::new(fs::read(epub).unwrap())).unwrap();
    let mut b = vec![];
    z.by_name(name).unwrap().read_to_end(&mut b).unwrap();
    b
}

/// Kitaptaki kapak: her zaman JPEG.
fn jacket(epub: &Path) -> (Vec<u8>, DynamicImage) {
    let b = part(epub, "OEBPS/img/kapak.jpg");
    let img = image::load_from_memory_with_format(&b, ImageFormat::Jpeg).unwrap();
    (b, img)
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    v.sort();
    v
}

#[test]
fn settings_make_a_book_next_to_the_document() {
    let d = tempfile::tempdir().unwrap();
    let doc = story(None);
    let src = write(d.path(), "hikâye.docx", &doc);
    let opts = EbookOptions {
        title: Some("Kayıp Şehir".into()),
        author: Some("Ayşe Öz".into()),
        language: Some("tr".into()),
        chapters: ChapterLayout::Single,
        ..EbookOptions::default()
    };
    let out = make(&src, opts.clone()).unwrap();
    assert_eq!(out.files, [d.path().join("hikâye.epub")]);
    let opf = String::from_utf8(part(&out.files[0], "OEBPS/content.opf")).unwrap();
    for want in [
        "<dc:title>Kayıp Şehir</dc:title>",
        "<dc:creator>Ayşe Öz</dc:creator>",
        "<dc:language>tr</dc:language>",
    ] {
        assert!(opf.contains(want), "{want}");
    }
    // Bölünmesin denmişti: iki bölüm tek dosyadadır.
    assert!(!opf.contains("bolum-002"));
    // İkinci kitap ilkinin üzerine yazmaz; kaynak aynı kalır, geçici dosya kalmaz.
    let again = make(&src, opts).unwrap();
    assert_eq!(again.files, [d.path().join("hikâye (1).epub")]);
    assert_eq!(fs::read(&src).unwrap(), doc);
    assert_eq!(
        names(d.path()),
        ["hikâye (1).epub", "hikâye.docx", "hikâye.epub"]
    );
}

/// Tek tık (ayar yok): dosyaya, motorun ayarsız kitabı bayt bayt yazılır. Kitapta yazılma saniyesi
/// vardır; iki kitap ayrı saniyelere düşerse yinelenir.
#[test]
fn one_click_writes_the_plain_book() {
    let d = tempfile::tempdir().unwrap();
    let doc = story(Some(&encode(&plain(30, 40), ImageFormat::Png)));
    let src = write(d.path(), "hikâye.docx", &doc);
    let same = (0..20).any(|_| {
        let cancel = AtomicBool::new(false);
        let ctl = Control::new(&cancel, &|_| {});
        let out = convert(&src, Format::Epub, &Options::default(), &ctl).unwrap();
        let made = fs::read(&out.files[0]).unwrap();
        let book = pf_office::docx_to_epub(&doc, "hikâye", &Default::default()).unwrap();
        made == book.epub
    });
    assert!(same);
}

#[test]
fn any_picture_can_be_the_cover() {
    let d = tempfile::tempdir().unwrap();
    let src = write(d.path(), "a.docx", &story(None));
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut pictures: Vec<PathBuf> = [
        "basic.heic",
        "tenbit_p3.heic",
        "basic.avif",
        "hdr_bands.jxl",
    ]
    .iter()
    .map(|n| fixtures.join(n))
    .collect();
    // ICO içindeki PNG saydamlık kanalı ister.
    let small = DynamicImage::ImageRgba8(plain(60, 90).to_rgba8());
    for (name, f) in [
        ("k.png", ImageFormat::Png),
        ("k.webp", ImageFormat::WebP),
        ("k.gif", ImageFormat::Gif),
        ("k.bmp", ImageFormat::Bmp),
        ("k.tiff", ImageFormat::Tiff),
        ("k.ico", ImageFormat::Ico),
    ] {
        pictures.push(write(d.path(), name, &encode(&small, f)));
    }
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="32"><rect width="20" height="32" fill="red"/></svg>"#;
    pictures.push(write(d.path(), "k.svg", svg));
    for p in pictures {
        let shown = ebook_cover(&p).unwrap_or_else(|e| panic!("{p:?}: {e}"));
        let out = make(&src, with_cover(&p)).unwrap_or_else(|e| panic!("{p:?}: {e}"));
        let (_, img) = jacket(&out.files[0]);
        let ratio = |w: u32, h: u32| f64::from(w) / f64::from(h);
        let (want, got) = (
            ratio(shown.width, shown.height),
            ratio(img.width(), img.height()),
        );
        assert!((want / got - 1.0).abs() < 0.01, "{p:?}: {want} {got}");
        assert!(shown.image.starts_with(&[0xFF, 0xD8]));
    }
}

/// Vektör resim, kapağın en büyük boyuyla çizilir: küçük yazılmış ölçüsü onu bulanık yapmaz.
#[test]
fn a_drawn_cover_is_sharp_at_any_size() {
    let d = tempfile::tempdir().unwrap();
    let src = write(d.path(), "a.docx", &story(None));
    for (size, want) in [
        (r#"width="20" height="32""#, (1600, 2560)),
        (r#"width="9000" height="3000""#, (1600, 533)),
        (r#"viewBox="0 0 5 10""#, (1280, 2560)),
    ] {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" {size}><rect width="100%" height="100%" fill="red"/></svg>"#
        );
        let p = write(d.path(), "k.svg", svg.as_bytes());
        let (_, img) = jacket(&make(&src, with_cover(&p)).unwrap().files[0]);
        assert_eq!((img.width(), img.height()), want, "{size}");
        // Pencere de aynı boyu görür, "resim küçük" demez.
        let shown = ebook_cover(&p).unwrap();
        assert_eq!((shown.width, shown.height), want, "{size}");
    }
}

#[test]
fn a_big_cover_shrinks_and_is_never_cropped() {
    let d = tempfile::tempdir().unwrap();
    let src = write(d.path(), "a.docx", &story(None));
    for ((w, h), want, f) in [
        ((3000, 5000), (1536, 2560), ImageFormat::Png),
        // Sığan JPEG olduğu gibi girer, büyük olan küçülür.
        ((3000, 5000), (1536, 2560), ImageFormat::Jpeg),
        ((4000, 1000), (1600, 400), ImageFormat::Png),
        ((1600, 2560), (1600, 2560), ImageFormat::Jpeg),
        ((300, 400), (300, 400), ImageFormat::Png),
    ] {
        // Dört köşenin rengi ayrıdır; kırpılsa köşe kaybolur.
        let mut img = RgbImage::from_pixel(w, h, Rgb([128, 128, 128]));
        let edge = w.min(h) / 5;
        let corners = [[250, 0, 0], [0, 250, 0], [0, 0, 250], [250, 250, 0]];
        for (x, y, p) in img.enumerate_pixels_mut() {
            let (left, right) = (x < edge, x >= w - edge);
            let (top, bottom) = (y < edge, y >= h - edge);
            for (hit, c) in [left && top, right && top, left && bottom, right && bottom]
                .into_iter()
                .zip(corners)
            {
                if hit {
                    *p = Rgb(c);
                }
            }
        }
        let p = write(d.path(), "kapak", &encode(&DynamicImage::ImageRgb8(img), f));
        let out = make(&src, with_cover(&p)).unwrap();
        let (_, got) = jacket(&out.files[0]);
        assert_eq!((got.width(), got.height()), want);
        let got = got.to_rgb8();
        let (r, b) = (want.0 - 8, want.1 - 8);
        for ((x, y), c) in [(8, 8), (r, 8), (8, b), (r, b)].into_iter().zip(corners) {
            let p = got.get_pixel(x, y).0;
            assert!(
                p.iter().zip(c).all(|(a, b)| a.abs_diff(b) < 40),
                "{w}×{h} ({x},{y}): {p:?} {c:?}"
            );
        }
    }
}

#[test]
fn a_photo_cover_keeps_its_quality_and_loses_its_location() {
    let d = tempfile::tempdir().unwrap();
    let src = write(d.path(), "a.docx", &story(None));
    let jpeg = encode(&plain(40, 64), ImageFormat::Jpeg);
    let tagged = |exif: &[u8]| {
        let mut b = jpeg[..2].to_vec();
        b.extend([0xFF, 0xE1]);
        b.extend((exif.len() as u16 + 2).to_be_bytes());
        b.extend(exif);
        b.extend(&jpeg[2..]);
        b
    };
    let p = write(d.path(), "k.jpg", &tagged(b"Exif\0\0GPS-GIZLI1"));
    let (bytes, img) = jacket(&make(&src, with_cover(&p)).unwrap().files[0]);
    assert!(!bytes.windows(6).any(|w| w == b"GIZLI1"));
    // Sığan JPEG yeniden kodlanmaz: pikseller birebir.
    let original = image::load_from_memory(&jpeg).unwrap();
    assert_eq!(img.to_rgb8(), original.to_rgb8());

    // Telefonun yan yazdığı fotoğraf dik girer (EXIF yönü 6).
    let turned: &[u8] = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let p = write(d.path(), "yan.jpg", &tagged(turned));
    let (_, img) = jacket(&make(&src, with_cover(&p)).unwrap().files[0]);
    assert_eq!((img.width(), img.height()), (64, 40));

    // Saydam yerler beyaz olur, siyah değil.
    let clear = DynamicImage::ImageRgba8(RgbaImage::from_pixel(20, 20, Rgba([0, 0, 0, 0])));
    let p = write(d.path(), "k.png", &encode(&clear, ImageFormat::Png));
    let (_, img) = jacket(&make(&src, with_cover(&p)).unwrap().files[0]);
    assert!(img.to_rgb8().pixels().all(|p| p.0 == [255, 255, 255]));
}

#[test]
fn a_bad_cover_stops_the_book_with_its_own_message() {
    let d = tempfile::tempdir().unwrap();
    let src = write(d.path(), "a.docx", &story(None));
    let bad = [
        d.path().join("yok.png"),
        write(d.path(), "yazi.png", "resim değil".as_bytes()),
        write(d.path(), "bozuk.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDRbozuk"),
        write(d.path(), "belge.jpg", b"%PDF-1.7\n%%EOF"),
        src.clone(),
    ];
    let before = names(d.path());
    for p in &bad {
        assert_eq!(ebook_cover(p), Err(ConvertError::Cover), "{p:?}");
        assert_eq!(
            make(&src, with_cover(p)).unwrap_err(),
            ConvertError::Cover,
            "{p:?}"
        );
    }
    assert_eq!(ConvertError::Cover.code(), "cover");
    assert_eq!(names(d.path()), before, "yarım dosya kaldı");
}

#[test]
fn the_window_opens_with_suggestions() {
    let d = tempfile::tempdir().unwrap();
    let picture = encode(&plain(900, 1200), ImageFormat::Png);
    let src = write(d.path(), "Gece Treni.docx", &story(Some(&picture)));
    let p = ebook_preview(&src).unwrap();
    assert_eq!(p.title, "Gece Treni");
    assert_eq!(p.chapters[&ChapterLayout::Auto].count, 2);
    assert_eq!(p.chapters[&ChapterLayout::Single].count, 0);
    // Belgenin başındaki resim: küçük JPEG.
    assert!(p.own_cover);
    let small = image::load_from_memory(&p.cover.unwrap()).unwrap();
    assert_eq!((small.width(), small.height()), (320, 427));
    assert_eq!(names(d.path()), ["Gece Treni.docx"]);

    assert!(
        !ebook_preview(&write(d.path(), "b.docx", &story(None)))
            .unwrap()
            .own_cover
    );
    // E-kitaba çevrilemeyen dosya ve bozuk belge.
    let png = write(d.path(), "r.png", &picture);
    assert_eq!(ebook_preview(&png), Err(ConvertError::Unsupported));
    assert!(ebook_preview(&d.path().join("yok.docx")).is_err());
}
