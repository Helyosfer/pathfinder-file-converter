//! HDR (PQ / HLG) resimlerin SDR sRGB'ye ton eşlenmesi: HEIC, AVIF ve JPEG XL aynı sonucu
//! vermeli. Test dosyaları `fixtures/README.md`'de ("HDR"): 64×32, dört şerit, BT.2020 doğrusal
//! ışıkla
//!   1. 26 cd/m² gri (ITU-R BT.2408 gri kart),
//!   2. 203 cd/m² beyaz (BT.2408 HDR anma beyazı),
//!   3. 1000 cd/m² beyaz (resmin tepesi),
//!   4. BT.2020'nin saf yeşili, 100 cd/m² (BT.709 renk alanının dışında).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use image::RgbImage;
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

fn fixture(dir: &Path, name: &str) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let dst = dir.join(name);
    fs::copy(src, &dst).unwrap();
    dst
}

fn to_png(name: &str) -> RgbImage {
    let d = tempfile::tempdir().unwrap();
    let out = run(&fixture(d.path(), name), Format::Png).unwrap();
    image::open(&out.files[0]).unwrap().to_rgb8()
}

const BANDS: [&str; 7] = [
    "hdr_pq.heic",
    // Renk tanımı yalnızca HEVC VUI'de (kapsayıcıda `nclx` yok).
    "hdr_pq_vui.heic",
    "hdr_hlg.heic",
    "hdr_bands.avif",
    "hlg.avif",
    "hdr_bands.jxl",
    "hlg.jxl",
];

fn band(img: &RgbImage, i: u32) -> [u8; 3] {
    img.get_pixel(i * 16 + 8, 16).0
}

/// Orta tonlar yalnızca ölçeklenir: gri kart (26 cd/m²; SDR beyazı 230 cd/m²) sRGB'de ≈ 94.
/// Anma beyazı (203 cd/m²), tepesi 1000 cd/m² olan resimde BT.2390 omzuna düşer (≈ 225); tepe
/// tam beyaz.
#[test]
fn reference_levels_follow_bt2408() {
    for name in BANDS {
        let img = to_png(name);
        assert_eq!(img.dimensions(), (64, 32), "{name}");
        let grey = band(&img, 0);
        let white = band(&img, 1);
        let peak = band(&img, 2);
        for (got, want, tol) in [(grey, 94, 3), (white, 225, 3), (peak, 255, 1)] {
            assert!(
                got.iter().all(|&v| v.abs_diff(want) <= tol),
                "{name}: {got:?}, beklenen {want}"
            );
        }
    }
}

/// BT.709 dışındaki yeşil kırpılmaz: parlaklığı korunarak doygunluğu azaltılır, tonu
/// (yeşil > mavi > kırmızı) aynı kalır. Bütün biçimler aynı sonucu verir.
#[test]
fn out_of_gamut_green_keeps_its_hue() {
    for name in BANDS {
        let [r, g, b] = band(&to_png(name), 3);
        assert!(r <= 3, "{name}: {r} {g} {b}");
        assert!((160..=180).contains(&g), "{name}: {r} {g} {b}");
        assert!((85..=105).contains(&b), "{name}: {r} {g} {b}");
    }
}

#[test]
fn hdr_converts_to_every_listed_target() {
    let d = tempfile::tempdir().unwrap();
    for (name, from) in [
        ("hdr_pq.heic", Format::Heic),
        ("hdr_bands.avif", Format::Avif),
        ("hlg.jxl", Format::Jxl),
    ] {
        let src = fixture(d.path(), name);
        for &(to, _) in targets(from) {
            let out = run(&src, to).unwrap_or_else(|e| panic!("{name} → {to:?}: {e}"));
            assert_eq!(detect(&out.files[0]).unwrap().format, to, "{name} → {to:?}");
        }
    }
}

/// Kazanç haritalı dosyanın tabanı HDR ise (taban ve SDR karşılığı yer değiştirmiş) taban
/// ton eşlenir: üstteki parlak bölge (SDR'de 0,9 gri, HDR'de 4 kat parlak) beyaza yakın,
/// alttaki kırmızı/mavi yerinde.
#[test]
fn hdr_base_with_gain_map_is_tone_mapped() {
    let img = to_png("gainmap_hdrbase.avif");
    assert_eq!(img.dimensions(), (64, 48));
    let top = img.get_pixel(10, 10).0;
    assert!(top.iter().all(|&v| v > 235), "{top:?}");
    let [r, g, b] = img.get_pixel(10, 40).0;
    assert!(r > 180 && g < 60 && b < 60, "{r} {g} {b}");
    let [r, g, b] = img.get_pixel(55, 40).0;
    assert!(b > 160 && r < 60 && g < 90, "{r} {g} {b}");
}
