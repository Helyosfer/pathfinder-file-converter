//! AVIF okuma. Test dosyaları `fixtures/README.md`'de: sol üst çeyrek kırmızı, sağ üst mavi,
//! alt yarı yeşil. Döndürme ve aynalama bu desenden ayırt edilir.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use image::RgbImage;
use pf_convert::{convert, Control, ConvertError, Options, Output};
use pf_core::{detect, targets, Format};

const RED: [u8; 3] = [220, 30, 30];
const BLUE: [u8; 3] = [30, 60, 200];
const GREEN: [u8; 3] = [40, 170, 60];

fn run(src: &Path, to: Format) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    convert(
        src,
        to,
        &Options::default(),
        &Control::new(&cancel, &|_| {}),
    )
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .unwrap()
}

/// Test dosyasını geçici bir klasöre kopyalar (çıktılar kaynağın yanına yazılır).
fn fixture(dir: &Path, name: &str) -> PathBuf {
    let dst = dir.join(name);
    fs::write(&dst, fixture_bytes(name)).unwrap();
    dst
}

fn to_png(name: &str) -> RgbImage {
    let d = tempfile::tempdir().unwrap();
    let out = run(&fixture(d.path(), name), Format::Png).unwrap();
    image::open(&out.files[0]).unwrap().to_rgb8()
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[track_caller]
fn assert_colours(img: &RgbImage, points: &[(u32, u32, [u8; 3])]) {
    for &(x, y, want) in points {
        let px = img.get_pixel(x, y).0;
        assert!(
            px.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 14),
            "({x},{y}) {px:?}, beklenen {want:?}"
        );
    }
}

#[test]
fn avif_is_detected() {
    let d = tempfile::tempdir().unwrap();
    for name in [
        "basic.avif",
        "rotated.avif",
        "grid.avif",
        "alpha.avif",
        "tenbit.avif",
        "hdr.avif",
    ] {
        assert_eq!(
            detect(&fixture(d.path(), name)).unwrap().format,
            Format::Avif,
            "{name}"
        );
    }
}

#[test]
fn avif_converts_to_every_listed_target() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "basic.avif");
    for &(to, _) in targets(Format::Avif) {
        let out = run(&src, to).unwrap_or_else(|e| panic!("avif → {to:?}: {e}"));
        assert_eq!(out.files[0], d.path().join(format!("basic.{}", to.ext())));
        assert_eq!(detect(&out.files[0]).unwrap().format, to, "{to:?}");
    }
}

#[test]
fn colours_and_size_survive() {
    let png = to_png("basic.avif");
    assert_eq!(png.dimensions(), (66, 50));
    assert_colours(&png, &[(10, 10, RED), (55, 10, BLUE), (30, 40, GREEN)]);
}

#[test]
fn ten_bit_is_read() {
    let png = to_png("tenbit.avif");
    assert_eq!(png.dimensions(), (66, 50));
    assert_colours(&png, &[(10, 10, RED), (55, 10, BLUE), (30, 40, GREEN)]);
}

#[test]
fn rotation_is_applied_anticlockwise() {
    // 64×48 resim saat yönünün tersine 90° döner: üst kenar sola gelir.
    let png = to_png("rotated.avif");
    assert_eq!(png.dimensions(), (48, 64));
    assert_colours(&png, &[(10, 10, BLUE), (10, 50, RED), (40, 30, GREEN)]);
}

#[test]
fn mirror_axis_zero_flips_top_to_bottom() {
    let png = to_png("mirrored.avif");
    assert_eq!(png.dimensions(), (64, 48));
    assert_colours(&png, &[(10, 10, GREEN), (10, 40, RED), (50, 40, BLUE)]);
}

#[test]
fn clean_aperture_crops() {
    // Sağ üst çeyrek: 32,0'dan 32×24.
    let png = to_png("cropped.avif");
    assert_eq!(png.dimensions(), (32, 24));
    assert_colours(&png, &[(0, 0, BLUE), (31, 23, BLUE), (16, 12, BLUE)]);
}

#[test]
fn grid_tiles_are_stitched() {
    // 3×2 karo, her biri 64×64.
    let png = to_png("grid.avif");
    assert_eq!(png.dimensions(), (192, 128));
    assert_colours(
        &png,
        &[
            (5, 5, RED),
            (60, 60, RED),
            (70, 60, RED),
            (90, 5, RED),
            (100, 5, BLUE),
            (130, 60, BLUE),
            (186, 58, BLUE),
            (5, 70, GREEN),
            (100, 120, GREEN),
            (190, 126, GREEN),
        ],
    );
}

#[test]
fn transparency_is_kept() {
    let d = tempfile::tempdir().unwrap();
    let out = run(&fixture(d.path(), "alpha.avif"), Format::Png).unwrap();
    let png = image::open(&out.files[0]).unwrap().to_rgba8();
    assert_eq!(png.get_pixel(5, 20).0[3], 255);
    assert_eq!(png.get_pixel(60, 20).0[3], 0);
    let [r, g, b, _] = png.get_pixel(5, 20).0;
    assert_colours(
        &RgbImage::from_pixel(1, 1, image::Rgb([r, g, b])),
        &[(0, 0, RED)],
    );
}

#[test]
fn wide_gamut_is_converted_to_srgb() {
    // Kodlanmış değer (200, 100, 50); P3 → sRGB'de kırmızı artar, yeşil ve mavi azalır.
    for name in ["p3.avif", "icc.avif"] {
        let [r, g, b] = to_png(name).get_pixel(16, 16).0;
        assert!(r > 210 && g < 100 && b < 45, "{name}: {r} {g} {b}");
    }
}

#[test]
fn hdr_is_tone_mapped() {
    // BT.2020 + PQ desen; ton eşlemeden sonra renkler ve yerleri tanınır kalır (sayısal
    // ölçümler tests/hdr.rs'te).
    let png = to_png("hdr.avif");
    assert_eq!(png.dimensions(), (66, 50));
    let [r, g, b] = png.get_pixel(10, 10).0;
    assert!(r > g && r > b, "{r} {g} {b}");
    let [r, g, b] = png.get_pixel(55, 10).0;
    assert!(b > r && b > g, "{r} {g} {b}");
    let [r, g, b] = png.get_pixel(30, 40).0;
    assert!(g > r && g > b, "{r} {g} {b}");
}

/// BT.709 / BT.2020 matrisli, AV1 dizi başlığında renk tanımı olmayan (avifenc) dosyalarda
/// matris kapsayıcıdaki `nclx`'ten alınır. BT.2020'nin saf yeşili BT.601 matrisiyle çözülse
/// kırmızı ve mavi bileşen 0'dan belirgin büyük çıkardı.
#[test]
fn matrix_comes_from_the_container() {
    let png = to_png("hdr_bands.avif");
    let [r, g, b] = png.get_pixel(56, 16).0;
    assert!(
        r <= 2 && (170..=190).contains(&g) && (90..=110).contains(&b),
        "{r} {g} {b}"
    );
}

/// Kazanç haritalı dosyada birincil öğe SDR tabandır: olduğu gibi çözülür, kazanç haritası
/// uygulanmaz (SDR çıktı için doğru olan budur).
#[test]
fn gain_map_base_is_kept() {
    let png = to_png("gainmap.avif");
    assert_eq!(png.dimensions(), (64, 48));
    assert_colours(
        &png,
        &[(10, 10, [230, 230, 230]), (10, 40, RED), (55, 40, BLUE)],
    );
}

/// Bozuk kapsayıcı (kesik dosya, başlıkta bozuk baytlar) ne programı düşürür ne de arkada
/// dosya bırakır. AV1 verisinin kendisi burada bozulmaz: rav1d 1.1.0 bozuk AV1 verisinde
/// süreci durduruyor; o durumu uygulamadaki işçi süreç karşılıyor (src-tauri/tests/worker.rs).
#[test]
fn damaged_containers_never_crash() {
    let d = tempfile::tempdir().unwrap();
    for name in ["basic.avif", "grid.avif", "alpha.avif", "rotated.avif"] {
        let good = fixture_bytes(name);
        let mdat = good.windows(4).position(|w| w == b"mdat").unwrap();
        let mut variants: Vec<Vec<u8>> = Vec::new();
        for cut in [12, 40, mdat / 2, mdat + 2, good.len() - 7] {
            variants.push(good[..cut].to_vec());
        }
        for at in (0..mdat).step_by(3) {
            for x in [0x5A, 0xFF] {
                let mut v = good.clone();
                v[at] ^= x;
                variants.push(v);
            }
        }
        for (i, bytes) in variants.iter().enumerate() {
            let sub = d.path().join(format!("{name}-{i}"));
            fs::create_dir(&sub).unwrap();
            let src = sub.join("x.avif");
            fs::write(&src, bytes).unwrap();
            match run(&src, Format::Png) {
                Ok(out) => assert_eq!(out.files.len(), 1),
                Err(_) => assert_eq!(files_in(&sub), ["x.avif"], "{name} #{i}"),
            }
        }
    }
}
