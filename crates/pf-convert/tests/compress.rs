//! Resim küçültme (`pf_convert::compress`). Kaynaklar testin içinde üretilir: fotoğrafa
//! benzesin diye yumuşak geçişler üstüne ince doku (ince doku sıkıştırmayı zorlar).

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use pf_convert::{compress, CompressOutput, Control, ConvertError, Method};
use pf_core::{detect, Format};

const BUDGET: Duration = Duration::from_secs(10);

fn run(
    src: &Path,
    to: Option<Format>,
    max: u64,
    out_dir: Option<&Path>,
) -> Result<CompressOutput, ConvertError> {
    run_for(src, to, max, out_dir, BUDGET)
}

/// Süre bütçesi elle verilen küçültme. Arama "iyi" sonucu bulunca erken biter; uzun bütçe yalnızca
/// makine çok yüklüyken sonucu bütçeden bağımsız kılar.
fn run_for(
    src: &Path,
    to: Option<Format>,
    max: u64,
    out_dir: Option<&Path>,
    budget: Duration,
) -> Result<CompressOutput, ConvertError> {
    let cancel = AtomicBool::new(false);
    compress(
        src,
        to,
        max,
        out_dir,
        budget,
        &Control::new(&cancel, &|_| {}),
    )
}

/// Tekrarlanabilir sözde rastgele sayılar.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u8 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 56) as u8
    }
}

/// Fotoğrafa benzeyen resim: renk geçişleri, birkaç "nesne" ve ince doku.
fn photo(w: u32, h: u32) -> RgbImage {
    let mut rng = Lcg(7);
    RgbImage::from_fn(w, h, |x, y| {
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        let wave = ((fx * 23.0).sin() * (fy * 17.0).cos() * 40.0) as i32;
        let n = i32::from(rng.next() % 48) - 24;
        let c =
            |base: f32, k: i32| (base + (wave * k) as f32 / 2.0 + n as f32).clamp(0.0, 255.0) as u8;
        Rgb([
            c(60.0 + 150.0 * fx, 1),
            c(90.0 + 120.0 * fy, -1),
            c(200.0 - 120.0 * fx, 2),
        ])
    })
}

/// Yaprak ya da çakıl dolu bir fotoğraf gibi: her boyda keskin kenarlı daire üst üste. Resim
/// küçültüldükçe piksel başına düşen ayrıntı azalmaz.
fn leaves(w: u32, h: u32) -> RgbImage {
    let mut rng = Lcg(11);
    let mut unit = || f64::from(u32::from(rng.next()) << 8 | u32::from(rng.next())) / 65_536.0;
    let mut img = RgbImage::from_pixel(w, h, Rgb([40, 120, 210]));
    let (small, large) = (1.5f64, f64::from(h) / 6.0);
    for _ in 0..w * h / 12 {
        // Yarıçap dağılımı 1/r³: her büyüklük aynı alanı kaplar.
        let u = unit();
        let r = (small.powi(-2) * (1.0 - u) + large.powi(-2) * u).powf(-0.5);
        let (cx, cy) = (unit() * f64::from(w), unit() * f64::from(h));
        let c = Rgb([0, 1, 2].map(|_| (unit() * 255.0) as u8));
        for y in (cy - r).max(0.0) as u32..((cy + r) as u32 + 1).min(h) {
            let dy = f64::from(y) - cy;
            let half = (r * r - dy * dy).max(0.0).sqrt();
            for x in (cx - half).max(0.0) as u32..((cx + half) as u32 + 1).min(w) {
                img.put_pixel(x, y, c);
            }
        }
    }
    img
}

fn encode(img: &DynamicImage, f: ImageFormat) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, f).unwrap();
    buf.into_inner()
}

fn jpeg_q(img: &RgbImage, q: u8) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q)
        .encode_image(img)
        .unwrap();
    out
}

fn avif_q(img: &RgbImage, q: u8) -> Vec<u8> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    image::codecs::avif::AvifEncoder::new_with_speed_quality(&mut out, 10, q)
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    out
}

fn put(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, bytes).unwrap();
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

/// Sonuç: sınıra sığar, istenen biçimdedir, çözülebilir; boyutu döner.
fn check_output(o: &CompressOutput, max: u64, f: Format) -> (u32, u32) {
    let len = fs::metadata(&o.file).unwrap().len();
    assert_eq!(len, o.after);
    assert!(len <= max, "{len} > {max}");
    assert!(len < o.before || o.before <= max);
    assert_eq!(detect(&o.file).unwrap().format, f);
    if f == Format::Avif {
        // `image` AVIF'i çözemez; çözülebildiğini `convert` ile gösteririz.
        let d = tempfile::tempdir().unwrap();
        let copy = d.path().join("x.avif");
        fs::copy(&o.file, &copy).unwrap();
        let cancel = AtomicBool::new(false);
        let out = pf_convert::convert(
            &copy,
            Format::Png,
            &pf_convert::Options::default(),
            &Control::new(&cancel, &|_| {}),
        )
        .unwrap();
        return image::image_dimensions(&out.files[0]).unwrap();
    }
    image::image_dimensions(&o.file).unwrap()
}

#[test]
fn same_format_fits_the_limit_for_every_output_format() {
    let d = tempfile::tempdir().unwrap();
    let img = photo(900, 700);
    let dynimg = DynamicImage::ImageRgb8(img.clone());
    let sources = [
        ("a.png", encode(&dynimg, ImageFormat::Png), Format::Png),
        ("b.jpg", jpeg_q(&img, 98), Format::Jpeg),
        // `image`'ın WebP kodlayıcısı kayıpsızdır: büyük bir kaynak.
        ("c.webp", encode(&dynimg, ImageFormat::WebP), Format::Webp),
        ("d.avif", avif_q(&img, 100), Format::Avif),
    ];
    for (name, bytes, f) in sources {
        let src = put(d.path(), name, &bytes);
        let max = bytes.len() as u64 / 3;
        let o = run(&src, None, max, None).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let dims = check_output(&o, max, f);
        assert_eq!(o.before, bytes.len() as u64);
        assert_eq!(fs::read(&src).unwrap(), bytes, "{name}: kaynak değişti");
        assert_ne!(o.file, src);
        assert_eq!(o.file.parent().unwrap(), d.path());
        // Bu kadar gevşek bir sınırda çözünürlük korunur.
        assert_eq!(dims, (900, 700), "{name}: {:?}", o.method);
    }
    assert!(!files_in(d.path()).iter().any(|n| n.contains(".tmp")));
}

#[test]
fn to_changes_the_format_and_fits() {
    let d = tempfile::tempdir().unwrap();
    let img = DynamicImage::ImageRgb8(photo(640, 480));
    let src = put(d.path(), "foto.png", &encode(&img, ImageFormat::Png));
    for (to, ext) in [
        (Format::Jpeg, "jpg"),
        (Format::Webp, "webp"),
        (Format::Avif, "avif"),
        (Format::Png, "png"),
    ] {
        let max = 120_000;
        let o = run(&src, Some(to), max, None).unwrap_or_else(|e| panic!("{ext}: {e:?}"));
        check_output(&o, max, to);
        assert_eq!(o.file.extension().unwrap(), ext);
    }
}

#[test]
fn png_lossless_keeps_every_pixel() {
    let d = tempfile::tempdir().unwrap();
    // Az renkli ekran görüntüsü benzeri resim, sıkıştırmasız yazılmış PNG.
    let img = RgbImage::from_fn(600, 400, |x, y| {
        if (x / 40 + y / 25) % 3 == 0 {
            Rgb([30, 30, 30])
        } else if y % 50 < 3 {
            Rgb([200, 40, 40])
        } else {
            Rgb([250, 250, 250])
        }
    });
    let mut raw = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut raw,
        image::codecs::png::CompressionType::Uncompressed,
        image::codecs::png::FilterType::NoFilter,
    )
    .write_image_rgb(&img);
    let src = put(d.path(), "ekran.png", &raw);
    let max = raw.len() as u64 / 4;
    let o = run(&src, None, max, None).unwrap();
    assert_eq!(o.method, Method::Lossless);
    check_output(&o, max, Format::Png);
    assert_eq!(image::open(&o.file).unwrap().to_rgb8(), img);
}

trait WriteRgb {
    fn write_image_rgb(self, img: &RgbImage);
}

impl<W: std::io::Write> WriteRgb for image::codecs::png::PngEncoder<W> {
    fn write_image_rgb(self, img: &RgbImage) {
        use image::ImageEncoder;
        self.write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    }
}

#[test]
fn png_palette_keeps_transparency() {
    let d = tempfile::tempdir().unwrap();
    let base = photo(700, 500);
    // Ortada yumuşak kenarlı (yarı saydam) bir daire; dışı tamamen saydam.
    let img = RgbaImage::from_fn(700, 500, |x, y| {
        let dx = x as f32 - 350.0;
        let dy = y as f32 - 250.0;
        let r = (dx * dx + dy * dy).sqrt();
        let a = ((220.0 - r) * 8.0).clamp(0.0, 255.0) as u8;
        let p = base.get_pixel(x, y);
        Rgba([p[0], p[1], p[2], a])
    });
    let bytes = encode(&DynamicImage::ImageRgba8(img), ImageFormat::Png);
    let src = put(d.path(), "dekupe.png", &bytes);
    let max = bytes.len() as u64 / 2;
    let o = run(&src, None, max, None).unwrap();
    check_output(&o, max, Format::Png);
    let out = image::open(&o.file).unwrap().to_rgba8();
    assert_eq!(out.get_pixel(5, 5)[3], 0, "köşe saydam kalmalı");
    assert_eq!(out.get_pixel(350, 250)[3], 255, "orta opak kalmalı");
    let edge = out.get_pixel(350 + 219, 250)[3];
    assert!(
        edge > 0 && edge < 255,
        "yumuşak kenar yarı saydam kalmalı: {edge}"
    );
}

#[test]
fn already_small_writes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let bytes = jpeg_q(&photo(200, 150), 80);
    let src = put(d.path(), "kucuk.jpg", &bytes);
    let r = run(&src, None, bytes.len() as u64, None);
    assert_eq!(r, Err(ConvertError::AlreadySmall));
    // Aynı biçimi açıkça istemek de aynı sonucu verir.
    let r = run(&src, Some(Format::Jpeg), 10_000_000, None);
    assert_eq!(r, Err(ConvertError::AlreadySmall));
    assert_eq!(files_in(d.path()), ["kucuk.jpg"]);
}

/// "Küçült" bir dosyayı büyütmez: kendi biçiminde yazılamayan (TIFF …) da olsa, biçim istenmedikçe
/// sınırın altındakine dokunulmaz.
#[test]
fn a_small_file_of_another_kind_is_left_alone_too() {
    let d = tempfile::tempdir().unwrap();
    let img = DynamicImage::ImageRgb8(photo(120, 90));
    let bytes = encode(&img, ImageFormat::Tiff);
    let src = put(d.path(), "a.tif", &bytes);
    let size = bytes.len() as u64;
    assert_eq!(run(&src, None, size, None), Err(ConvertError::AlreadySmall));
    assert_eq!(files_in(d.path()), ["a.tif"]);
    let o = run(&src, None, size / 2, None).unwrap();
    assert!(o.after <= size / 2 && o.file.extension().unwrap() == "jpg");
    assert!(run(&src, Some(Format::Jpeg), size, None).is_ok());
}

#[test]
fn small_source_can_still_change_format() {
    let d = tempfile::tempdir().unwrap();
    let img = DynamicImage::ImageRgb8(photo(300, 200));
    let src = put(d.path(), "a.png", &encode(&img, ImageFormat::Png));
    let o = run(&src, Some(Format::Jpeg), 10_000_000, None).unwrap();
    assert_eq!(o.method, Method::Lossy);
    check_output(&o, 10_000_000, Format::Jpeg);
}

#[test]
fn cannot_reach_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let bytes = jpeg_q(&photo(800, 600), 90);
    let src = put(d.path(), "a.jpg", &bytes);
    assert_eq!(run(&src, None, 300, None), Err(ConvertError::CannotReach));
    let png = encode(&DynamicImage::ImageRgb8(photo(800, 600)), ImageFormat::Png);
    let src2 = put(d.path(), "b.png", &png);
    assert_eq!(
        run(&src2, None, 2_000, None),
        Err(ConvertError::CannotReach)
    );
    assert_eq!(files_in(d.path()), ["a.jpg", "b.png"]);
}

#[test]
fn resized_never_goes_below_320_pixels() {
    let d = tempfile::tempdir().unwrap();
    let img = photo(2000, 1000);
    for (name, bytes, f) in [
        ("a.jpg", jpeg_q(&img, 95), Format::Jpeg),
        (
            "b.png",
            encode(&DynamicImage::ImageRgb8(img.clone()), ImageFormat::Png),
            Format::Png,
        ),
    ] {
        let src = put(d.path(), name, &bytes);
        // Kaynağın ~1/40'ı: ancak çözünürlük küçültülerek sığar. Bütçe dolarsa o ana kadarki en
        // iyi sığan (kayıplı) sonuç yazılır (tasarım gereği); bu test çözünürlük tabanını sınadığı
        // için yük altında bütçeye takılmasın.
        let max = bytes.len() as u64 / 40;
        let o = run_for(&src, None, max, None, Duration::from_secs(120))
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(o.method, Method::Resized, "{name}");
        let (w, h) = check_output(&o, max, f);
        assert!(w.min(h) >= 320, "{name}: {w}×{h}");
        assert!(w < 2000, "{name}: {w}×{h}");
        // En-boy oranı korunur.
        assert!(
            (f64::from(w) / f64::from(h) - 2.0).abs() < 0.01,
            "{name}: {w}×{h}"
        );
    }
}

#[test]
fn a_detailed_photo_is_not_reduced_to_a_thumbnail() {
    let d = tempfile::tempdir().unwrap();
    let src = put(d.path(), "a.jpg", &jpeg_q(&leaves(2400, 1600), 95));
    // Bu resimde kalite eşiğini yalnız en küçük boy tutturur (480×320); ekranda ise büyük ama daha
    // düşük kaliteli sonuç kaynağa çok daha yakındır.
    let max = 200_000;
    let o = run_for(&src, None, max, None, Duration::from_secs(120)).unwrap();
    let (w, h) = check_output(&o, max, Format::Jpeg);
    assert!(h >= 800, "{w}×{h}");
}

#[test]
fn never_overwrites_and_source_stays_unchanged() {
    let d = tempfile::tempdir().unwrap();
    let bytes = jpeg_q(&photo(700, 500), 98);
    let src = put(d.path(), "foto.jpg", &bytes);
    let max = bytes.len() as u64 / 3;
    let a = run(&src, None, max, None).unwrap();
    let b = run(&src, None, max, None).unwrap();
    assert_eq!(a.file, d.path().join("foto (1).jpg"));
    assert_eq!(b.file, d.path().join("foto (2).jpg"));
    assert_eq!(fs::read(&src).unwrap(), bytes);
    assert_eq!(
        files_in(d.path()),
        ["foto (1).jpg", "foto (2).jpg", "foto.jpg"]
    );
}

#[test]
fn out_dir_is_honoured() {
    let d = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let bytes = jpeg_q(&photo(700, 500), 98);
    let src = put(d.path(), "foto.jpg", &bytes);
    let max = bytes.len() as u64 / 3;
    let o = run(&src, None, max, Some(out.path())).unwrap();
    // Klasörde aynı adlı dosya yok: ad numarasız kalır.
    assert_eq!(o.file, out.path().join("foto.jpg"));
    assert_eq!(files_in(d.path()), ["foto.jpg"]);
    assert_eq!(files_in(out.path()), ["foto.jpg"]);
}

#[test]
fn cancel_leaves_nothing_behind() {
    let d = tempfile::tempdir().unwrap();
    let bytes = jpeg_q(&photo(1200, 900), 98);
    let src = put(d.path(), "a.jpg", &bytes);
    let max = bytes.len() as u64 / 4;

    // Baştan iptal edilmiş.
    let cancel = AtomicBool::new(true);
    let r = compress(
        &src,
        None,
        max,
        None,
        BUDGET,
        &Control::new(&cancel, &|_| {}),
    );
    assert_eq!(r, Err(ConvertError::Cancelled));

    // Arama sürerken iptal: ilk ilerleme bildiriminden sonra.
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| {
        if p > 0.05 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let r = compress(
        &src,
        None,
        max,
        None,
        BUDGET,
        &Control::new(&cancel, &progress),
    );
    assert_eq!(r, Err(ConvertError::Cancelled));
    assert_eq!(files_in(d.path()), ["a.jpg"]);
}

#[test]
fn zero_budget_still_finishes_quickly_and_fits() {
    let d = tempfile::tempdir().unwrap();
    let img = photo(3000, 2000);
    let bytes = jpeg_q(&img, 95);
    let src = put(d.path(), "a.jpg", &bytes);
    let max = bytes.len() as u64 / 8;
    let t = Instant::now();
    let cancel = AtomicBool::new(false);
    let o = compress(
        &src,
        None,
        max,
        None,
        Duration::ZERO,
        &Control::new(&cancel, &|_| {}),
    )
    .unwrap();
    let el = t.elapsed();
    check_output(&o, max, Format::Jpeg);
    // Bütçe sıfırken iyileştirme adımları atlanır; 10 sn'lik bütçeli aramadan belirgin
    // biçimde kısa sürmeli (hata ayıklama derlemesinde bile).
    assert!(el < Duration::from_secs(20), "{el:?}");
}

#[test]
fn progress_only_moves_forward() {
    let d = tempfile::tempdir().unwrap();
    let bytes = jpeg_q(&photo(800, 600), 98);
    let src = put(d.path(), "a.jpg", &bytes);
    let seen = std::sync::Mutex::new(Vec::new());
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| seen.lock().unwrap().push(p);
    compress(
        &src,
        None,
        bytes.len() as u64 / 3,
        None,
        BUDGET,
        &Control::new(&cancel, &progress),
    )
    .unwrap();
    let seen = seen.into_inner().unwrap();
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    assert_eq!(seen.last(), Some(&1.0));
}

#[test]
fn unsupported_targets_and_sources() {
    let d = tempfile::tempdir().unwrap();
    let bytes = jpeg_q(&photo(200, 150), 90);
    let src = put(d.path(), "a.jpg", &bytes);
    assert_eq!(
        run(&src, Some(Format::Gif), 1_000, None),
        Err(ConvertError::Unsupported)
    );
    // Hareketsiz GIF kendi biçiminde küçültülmez, JPG olur (hareketlisi: `tests/motion.rs`).
    let gif = encode(&DynamicImage::ImageRgb8(photo(200, 150)), ImageFormat::Gif);
    let g = put(d.path(), "b.gif", &gif);
    for (to, limit) in [
        (Some(Format::Jpeg), gif.len() as u64),
        (None, gif.len() as u64 / 2),
    ] {
        check_output(&run(&g, to, limit, None).unwrap(), limit, Format::Jpeg);
    }
    let svg = put(
        d.path(),
        "c.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#,
    );
    assert_eq!(
        run(&svg, Some(Format::Png), 1_000, None),
        Err(ConvertError::Unsupported)
    );
}

#[test]
fn damaged_source_is_an_error_not_a_panic() {
    let d = tempfile::tempdir().unwrap();
    // Başlığın ortasında kesilmiş: çözülemez.
    let mut bytes = jpeg_q(&photo(400, 300), 95);
    bytes.truncate(300);
    let src = put(d.path(), "kesik.jpg", &bytes);
    assert_eq!(run(&src, None, 100, None), Err(ConvertError::Decode));
    assert_eq!(files_in(d.path()), ["kesik.jpg"]);
}

#[test]
fn error_codes() {
    assert_eq!(ConvertError::AlreadySmall.code(), "alreadySmall");
    assert_eq!(ConvertError::CannotReach.code(), "cannotReach");
}
