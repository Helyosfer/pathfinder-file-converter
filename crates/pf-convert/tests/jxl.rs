//! JPEG XL okuma. Test dosyaları `fixtures/README.md`'de: AVIF'tekiyle aynı desen (sol üst
//! çeyrek kırmızı, sağ üst mavi, alt yarı yeşil). Döndürme bu desenden ayırt edilir.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use image::{DynamicImage, RgbImage};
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

fn to_png_image(name: &str) -> DynamicImage {
    let d = tempfile::tempdir().unwrap();
    let out = run(&fixture(d.path(), name), Format::Png).unwrap();
    image::open(&out.files[0]).unwrap()
}

fn to_png(name: &str) -> RgbImage {
    to_png_image(name).to_rgb8()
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

const ALL: [&str; 10] = [
    "basic.jxl",
    "alpha.jxl",
    "gray.jxl",
    "sixteen.jxl",
    "p3.jxl",
    "icc.jxl",
    "rotated.jxl",
    "anim.jxl",
    "hdr.jxl",
    "from_jpeg.jxl",
];

#[test]
fn jxl_is_detected() {
    // Düz kod akışı da ISO kapsayıcısı (from_jpeg, rotated, sixteen) da tanınır.
    let d = tempfile::tempdir().unwrap();
    for name in ALL {
        assert_eq!(
            detect(&fixture(d.path(), name)).unwrap().format,
            Format::Jxl,
            "{name}"
        );
    }
}

#[test]
fn jxl_converts_to_every_listed_target() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "basic.jxl");
    for &(to, _) in targets(Format::Jxl) {
        let out = run(&src, to).unwrap_or_else(|e| panic!("jxl → {to:?}: {e}"));
        assert_eq!(out.files[0], d.path().join(format!("basic.{}", to.ext())));
        assert_eq!(detect(&out.files[0]).unwrap().format, to, "{to:?}");
    }
}

#[test]
fn colours_and_size_survive() {
    let png = to_png("basic.jxl");
    assert_eq!(png.dimensions(), (66, 50));
    assert_colours(&png, &[(10, 10, RED), (55, 10, BLUE), (30, 40, GREEN)]);
}

#[test]
fn jpeg_transcoded_to_jxl_is_rendered() {
    // `cjxl --lossless_jpeg=1`: JPEG verisi olduğu gibi saklanmış, kapsayıcıda `jbrd` kutusu.
    let png = to_png("from_jpeg.jxl");
    assert_eq!(png.dimensions(), (64, 48));
    assert_colours(&png, &[(10, 10, RED), (55, 10, BLUE), (30, 40, GREEN)]);
}

#[test]
fn orientation_is_applied_clockwise() {
    // Yön 6: 64×48 resim saat yönünde 90° döner; üst kenar sağa, alt yarı sola gelir.
    let png = to_png("rotated.jxl");
    assert_eq!(png.dimensions(), (48, 64));
    assert_colours(&png, &[(40, 10, RED), (40, 50, BLUE), (10, 30, GREEN)]);
}

#[test]
fn animation_gives_its_first_frame() {
    // İkinci kare düz sarı; çıktı ilk kare olmalı.
    let png = to_png("anim.jxl");
    assert_eq!(png.dimensions(), (64, 48));
    assert_colours(&png, &[(10, 10, RED), (55, 10, BLUE), (30, 40, GREEN)]);
}

#[test]
fn transparency_is_kept() {
    let img = to_png_image("alpha.jxl");
    assert!(img.color().has_alpha());
    let png = img.to_rgba8();
    assert_eq!(png.get_pixel(5, 20).0[3], 255);
    assert_eq!(png.get_pixel(60, 20).0[3], 0);
    let [r, g, b, _] = png.get_pixel(5, 20).0;
    assert_colours(
        &RgbImage::from_pixel(1, 1, image::Rgb([r, g, b])),
        &[(0, 0, RED)],
    );
}

#[test]
fn grayscale_stays_grayscale() {
    let img = to_png_image("gray.jxl");
    assert_eq!(img.color(), image::ColorType::L8);
    let g = img.to_luma8();
    assert!(g.get_pixel(10, 10).0[0].abs_diff(60) <= 2);
    assert!(g.get_pixel(50, 10).0[0].abs_diff(200) <= 2);
}

#[test]
fn sixteen_bit_is_kept_in_png() {
    // 256 adımlı yatay geçiş, kayıpsız 16 bit. PNG'de 16 bit kalır; kırmızı 0'dan 65535'e çıkar.
    let img = to_png_image("sixteen.jxl");
    assert_eq!(img.color(), image::ColorType::Rgb16);
    let px = img.to_rgb16();
    assert_eq!(px.dimensions(), (256, 32));
    assert!(px.get_pixel(0, 5).0[0] < 300);
    assert!(px.get_pixel(255, 5).0[0] > 65_200);
    // Mavi kanal kırmızının yarısı: 1. sütunda 128. 8 bite inilseydi 0 ya da 257 olurdu.
    assert!(px.get_pixel(1, 5).0[2].abs_diff(128) <= 2);
}

#[test]
fn wide_gamut_is_converted_to_srgb() {
    // Kodlanmış değer (200, 100, 50) Display P3'te; sRGB'de kırmızı artar, yeşil ve mavi
    // azalır. `p3.jxl` renk uzayını sayılarla, `icc.jxl` gömülü ICC profiliyle bildirir
    // (kayıpsız; ICC dönüşümünü moxcms yapar).
    for name in ["p3.jxl", "icc.jxl"] {
        let [r, g, b] = to_png(name).get_pixel(16, 16).0;
        assert!(r > 210 && g < 100 && b < 45, "{name}: {r} {g} {b}");
    }
}

#[test]
fn hdr_is_tone_mapped() {
    // 16 bit PQ geçiş (kırmızı artar, yeşil azalır; ikisi de 10 000 cd/m²'ye kadar): ton
    // eşlenip 16 bit PNG olarak yazılır, sol uç yeşil, sağ uç kırmızı kalır.
    let img = to_png_image("hdr.jxl");
    assert_eq!(img.color(), image::ColorType::Rgb16);
    let px = img.to_rgb16();
    assert_eq!(px.dimensions(), (256, 32));
    let [r, g, _] = px.get_pixel(2, 5).0;
    assert!(g > r, "{r} {g}");
    let [r, g, _] = px.get_pixel(253, 5).0;
    assert!(r > g, "{r} {g}");
}

/// Kesik ya da bozulmuş dosya ne programı düşürür ne de arkada dosya bırakır;
/// bu test rastgele bozulma taramasının belirlenmiş, küçük bir alt kümesidir.
#[test]
fn damaged_files_never_crash() {
    let d = tempfile::tempdir().unwrap();
    for name in ["basic.jxl", "alpha.jxl", "rotated.jxl", "from_jpeg.jxl"] {
        let good = fixture_bytes(name);
        let mut variants: Vec<Vec<u8>> = Vec::new();
        for cut in [2, 12, good.len() / 3, good.len() / 2, good.len() - 5] {
            variants.push(good[..cut].to_vec());
        }
        for at in (2..good.len()).step_by(5) {
            for x in [0x5A, 0xFF, 0x01] {
                let mut v = good.clone();
                v[at] ^= x;
                variants.push(v);
            }
        }
        for (i, bytes) in variants.iter().enumerate() {
            let sub = d.path().join(format!("{name}-{i}"));
            fs::create_dir(&sub).unwrap();
            let src = sub.join("x.jxl");
            fs::write(&src, bytes).unwrap();
            match run(&src, Format::Png) {
                Ok(out) => assert_eq!(out.files.len(), 1),
                Err(_) => assert_eq!(files_in(&sub), ["x.jxl"], "{name} #{i}"),
            }
        }
    }
}
