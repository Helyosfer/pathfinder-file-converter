use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use image::DynamicImage;
use pf_convert::{convert, Control, ConvertError, Options, Output};
use pf_core::{detect, targets, Format};

const RED: [u8; 3] = [220, 30, 30];
const BLUE: [u8; 3] = [30, 60, 200];

fn run(src: &Path, to: Format) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    convert(
        src,
        to,
        &Options::default(),
        &Control::new(&cancel, &|_| {}),
    )
}

/// Test dosyasını geçici bir klasöre kopyalar (çıktılar kaynağın yanına yazılır).
fn fixture(dir: &Path, name: &str) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let dst = dir.join(name);
    fs::copy(src, &dst).unwrap();
    dst
}

fn decode(p: &Path) -> DynamicImage {
    image::ImageReader::open(p)
        .unwrap()
        .with_guessed_format()
        .unwrap()
        .decode()
        .unwrap()
}

fn near(px: [u8; 3], want: [u8; 3], tol: u8) -> bool {
    px.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= tol)
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn heic_is_detected() {
    let d = tempfile::tempdir().unwrap();
    for name in [
        "basic.heic",
        "grid.heic",
        "alpha.heic",
        "p3.heic",
        "tenbit.heic",
    ] {
        assert_eq!(
            detect(&fixture(d.path(), name)).unwrap().format,
            Format::Heic,
            "{name}"
        );
    }
}

#[test]
fn heic_converts_to_every_listed_target() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "basic.heic");
    for &(to, _) in targets(Format::Heic) {
        let out = run(&src, to).unwrap_or_else(|e| panic!("heic → {to:?}: {e}"));
        assert_eq!(out.files[0], d.path().join(format!("basic.{}", to.ext())));
        assert_eq!(detect(&out.files[0]).unwrap().format, to, "{to:?}");
    }
}

#[test]
fn colours_and_size_survive() {
    let d = tempfile::tempdir().unwrap();
    let png = decode(
        &run(&fixture(d.path(), "basic.heic"), Format::Png)
            .unwrap()
            .files[0],
    )
    .to_rgb8();
    assert_eq!(png.dimensions(), (66, 50));
    assert!(
        near(png.get_pixel(10, 25).0, RED, 12),
        "{:?}",
        png.get_pixel(10, 25)
    );
    assert!(
        near(png.get_pixel(55, 25).0, BLUE, 12),
        "{:?}",
        png.get_pixel(55, 25)
    );
}

#[test]
fn grid_tiles_are_stitched() {
    let d = tempfile::tempdir().unwrap();
    let jpg = decode(
        &run(&fixture(d.path(), "grid.heic"), Format::Jpeg)
            .unwrap()
            .files[0],
    )
    .to_rgb8();
    assert_eq!(jpg.dimensions(), (200, 140));
    // Her karodan, karo sınırlarının iki yanından ve son, yarım karolardan örnekler.
    for (x, y, want) in [
        (5, 5, RED),
        (60, 70, RED),
        (70, 70, RED),
        (96, 135, RED),
        (104, 5, BLUE),
        (140, 66, BLUE),
        (196, 70, BLUE),
        (197, 136, BLUE),
    ] {
        assert!(
            near(jpg.get_pixel(x, y).0, want, 14),
            "({x},{y}) {:?}",
            jpg.get_pixel(x, y)
        );
    }
}

#[test]
fn transparency_is_kept_or_put_on_white() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "alpha.heic");
    let png = decode(&run(&src, Format::Png).unwrap().files[0]).to_rgba8();
    assert_eq!(png.get_pixel(5, 20).0[3], 255);
    assert_eq!(png.get_pixel(60, 20).0[3], 0);

    let jpg = decode(&run(&src, Format::Jpeg).unwrap().files[0]).to_rgb8();
    assert!(
        near(jpg.get_pixel(5, 20).0, RED, 14),
        "{:?}",
        jpg.get_pixel(5, 20)
    );
    assert!(
        near(jpg.get_pixel(60, 20).0, [255, 255, 255], 6),
        "{:?}",
        jpg.get_pixel(60, 20)
    );
}

#[test]
fn display_p3_is_converted_to_srgb() {
    let d = tempfile::tempdir().unwrap();
    let png = decode(
        &run(&fixture(d.path(), "p3.heic"), Format::Png)
            .unwrap()
            .files[0],
    )
    .to_rgb8();
    let [r, g, b] = png.get_pixel(16, 16).0;
    // Kodlanmış değer (200, 100, 50); P3 → sRGB'de kırmızı artar, yeşil ve mavi azalır.
    assert!(r > 210 && g < 100 && b < 45, "{r} {g} {b}");
}

#[test]
fn deep_heic_files_are_detected() {
    let d = tempfile::tempdir().unwrap();
    for name in [
        "tenbit_grid.heic",
        "tenbit_422.heic",
        "twelvebit.heic",
        "tenbit_alpha.heic",
        "tenbit_p3.heic",
        "hdr_pq.heic",
        "hdr_hlg.heic",
    ] {
        assert_eq!(
            detect(&fixture(d.path(), name)).unwrap().format,
            Format::Heic,
            "{name}"
        );
    }
}

/// 10 ve 12 bit HEIC (4:2:0, 4:2:2, 4:4:4, karolu): renkler yerinde, PNG'de 16 bit kalır.
#[test]
fn ten_and_twelve_bit_are_decoded() {
    let d = tempfile::tempdir().unwrap();
    for (name, size) in [
        ("tenbit.heic", (66, 50)),
        ("tenbit_422.heic", (66, 50)),
        ("twelvebit.heic", (66, 50)),
        ("tenbit_grid.heic", (200, 140)),
    ] {
        let out = run(&fixture(d.path(), name), Format::Png).unwrap();
        let img = decode(&out.files[0]);
        assert_eq!(img.color(), image::ColorType::Rgb16, "{name}");
        let png = img.to_rgb8();
        assert_eq!(png.dimensions(), size, "{name}");
        let (w, h) = size;
        for (x, y, want) in [
            (3, 3, RED),
            (w / 2 - 3, h - 3, RED),
            (w / 2 + 3, 3, BLUE),
            (w - 3, h - 3, BLUE),
        ] {
            assert!(
                near(png.get_pixel(x, y).0, want, 4),
                "{name} ({x},{y}) {:?}",
                png.get_pixel(x, y)
            );
        }
    }
}

#[test]
fn ten_bit_transparency_and_display_p3() {
    let d = tempfile::tempdir().unwrap();
    let png = decode(
        &run(&fixture(d.path(), "tenbit_alpha.heic"), Format::Png)
            .unwrap()
            .files[0],
    )
    .to_rgba8();
    assert_eq!(png.get_pixel(5, 20).0[3], 255);
    assert_eq!(png.get_pixel(60, 20).0[3], 0);
    assert!(near(
        [
            png.get_pixel(5, 20)[0],
            png.get_pixel(5, 20)[1],
            png.get_pixel(5, 20)[2]
        ],
        RED,
        4
    ));

    let img = decode(
        &run(&fixture(d.path(), "tenbit_p3.heic"), Format::Png)
            .unwrap()
            .files[0],
    );
    assert_eq!(img.color(), image::ColorType::Rgb16);
    let [r, g, b] = img.to_rgb8().get_pixel(16, 16).0;
    assert!(r > 210 && g < 100 && b < 45, "{r} {g} {b}");
}

#[test]
fn eight_bit_targets_work_for_ten_bit_sources() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "tenbit.heic");
    for &(to, _) in targets(Format::Heic) {
        let out = run(&src, to).unwrap_or_else(|e| panic!("10 bit heic → {to:?}: {e}"));
        assert_eq!(detect(&out.files[0]).unwrap().format, to, "{to:?}");
    }
}

/// Bozuk dosyalar ne programı düşürür ne de arkada dosya bırakır.
#[test]
fn damaged_files_never_crash() {
    let d = tempfile::tempdir().unwrap();
    for name in [
        "basic.heic",
        "grid.heic",
        "alpha.heic",
        "tenbit_grid.heic",
        "tenbit_alpha.heic",
        "hdr_pq.heic",
    ] {
        let good = fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name),
        )
        .unwrap();
        let mut variants: Vec<Vec<u8>> = Vec::new();
        for cut in [40, good.len() / 3, good.len() / 2, good.len() - 7] {
            variants.push(good[..cut].to_vec());
        }
        for step in 1..24 {
            let mut v = good.clone();
            let at = good.len() * step / 24;
            v[at] ^= 0x5A;
            variants.push(v);
        }
        for (i, bytes) in variants.iter().enumerate() {
            let sub = d.path().join(format!("{name}-{i}"));
            fs::create_dir(&sub).unwrap();
            let src = sub.join("x.heic");
            fs::write(&src, bytes).unwrap();
            match run(&src, Format::Jpeg) {
                Ok(out) => assert_eq!(out.files.len(), 1),
                Err(_) => assert_eq!(files_in(&sub), ["x.heic"], "{name} #{i}"),
            }
        }
    }
}

#[test]
fn jpeg_with_wide_gamut_profile_is_converted_and_not_embedded_as_is() {
    use image::codecs::jpeg::JpegEncoder;
    use image::ImageEncoder;

    let d = tempfile::tempdir().unwrap();
    let px = image::RgbImage::from_pixel(16, 16, image::Rgb([200, 100, 50]));
    let mut bytes = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut bytes, 95);
    enc.set_icc_profile(moxcms::ColorProfile::new_display_p3().encode().unwrap())
        .unwrap();
    enc.write_image(px.as_raw(), 16, 16, image::ExtendedColorType::Rgb8)
        .unwrap();
    let src = d.path().join("p3.jpg");
    fs::write(&src, &bytes).unwrap();

    let png = decode(&run(&src, Format::Png).unwrap().files[0]).to_rgb8();
    let [r, g, b] = png.get_pixel(8, 8).0;
    assert!(r > 210 && g < 100 && b < 45, "{r} {g} {b}");

    // PDF'e olduğu gibi gömülmez (renkleri kayardı): sRGB'ye çevrilip yeniden kodlanır.
    let pdf_path = run(&src, Format::Pdf).unwrap().files.remove(0);
    let pdf = fs::read(&pdf_path).unwrap();
    let sos = bytes.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
    let scan = &bytes[sos..];
    assert!(
        !pdf.windows(scan.len()).any(|w| w == scan),
        "P3 JPEG olduğu gibi gömülmemeli"
    );
    let back = decode(&run(&pdf_path, Format::Png).unwrap().files[0]).to_rgb8();
    let (w, h) = back.dimensions();
    let [r, g, b] = back.get_pixel(w / 2, h / 2).0;
    assert!(r > 210 && g < 100 && b < 45, "PDF: {r} {g} {b}");
}
