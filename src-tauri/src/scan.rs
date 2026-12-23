//! İlk açılıştaki bilgisayar taraması: çekirdek sayısı, bellek ve kısa bir hız ölçümü.
//! Sonuç bir performans düzeyi önerisidir; kişi onaylar. Ağa çıkılmaz, dosya yazılmaz.

use std::io::Cursor;
use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageFormat, RgbImage};
use pf_store::PerfLevel;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemScan {
    /// Mantıksal çekirdek sayısı.
    pub cores: u32,
    /// Toplam bellek (MB); bilinmiyorsa 0.
    pub memory_mb: u64,
    /// Ölçüm işinin süresi (ms).
    pub bench_ms: u64,
    /// `low`, `medium` ya da `high`.
    pub recommended: PerfLevel,
}

/// Ölçüm bu süreden kısa sürerse bilgisayar "hızlı" sayılır (yüksek düzey için gerekir).
/// Ölçüldü (2026-12): referans işlemcide ~475 ms. Tek çekirdek hızı bunun yarısı olan bir
/// bilgisayar (birkaç yıllık orta sınıf masaüstü/dizüstü) hâlâ hızlı sayılır.
pub const FAST_BENCH_MS: u64 = 1000;
/// Ölçüm bu süreden uzun sürerse bilgisayar "yavaş" sayılır (düşük düzey önerilir): tek
/// çekirdekte referans işlemciden ~4 kat yavaş (eski ya da düşük güçlü işlemciler).
pub const SLOW_BENCH_MS: u64 = 2000;

/// "6 GB'tan az" ve "en az 16 GB" sınırları. İşletim sisteminin bildirdiği toplam bellek,
/// çekirdeğin ve donanımın ayırdığı kısım düşüldüğü için etiketteki değerden biraz azdır
/// (16 GB'lık bir makine ~15,3 GiB bildirir); sınırlar bu yüzden biraz aşağıda tutulur.
pub const LOW_MEMORY_MB: u64 = 5632;
pub const HIGH_MEMORY_MB: u64 = 15 * 1024;

pub fn cores() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}

/// Öneri kuralı (tasarım belgesindeki gibi): bellek < 6 GB ya da c ≤ 2 ya da yavaş ölçüm →
/// düşük; c ≥ 8 ve bellek ≥ 16 GB ve hızlı ölçüm → yüksek; arası orta. Bellek bilinmiyorsa
/// (0) bellek kuralı düşüğe itmez ama yüksek de önerilmez.
pub fn recommend(cores: u32, memory_mb: u64, bench_ms: u64) -> PerfLevel {
    let known = memory_mb > 0;
    if (known && memory_mb < LOW_MEMORY_MB) || cores <= 2 || bench_ms > SLOW_BENCH_MS {
        PerfLevel::Low
    } else if cores >= 8 && known && memory_mb >= HIGH_MEMORY_MB && bench_ms < FAST_BENCH_MS {
        PerfLevel::High
    } else {
        PerfLevel::Medium
    }
}

/// Toplam bellek (MB). Linux ve Windows dışında bilinmiyor: 0.
pub fn memory_mb() -> u64 {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| parse_meminfo(&s))
            .unwrap_or(0)
    }
    #[cfg(windows)]
    {
        pf_convert::win::memory_mb()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        0
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_meminfo(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let mut parts = line.split_whitespace().skip(1);
    let kb: u64 = parts.next()?.parse().ok()?;
    match parts.next() {
        Some("kB") | None => Some(kb / 1024),
        _ => None,
    }
}

/// Ölçüm resminin boyutu (2 MP, telefon fotoğrafının dörtte biri) ve tur sayısı: hızlı bir
/// masaüstünde ~0,5 sn, orta sınıf bir dizüstünde ~1 sn.
const BENCH_W: u32 = 1600;
const BENCH_H: u32 = 1200;
const BENCH_ROUNDS: u32 = 2;

/// Sabit bir iş: üretilmiş bir fotoğraf benzeri resmi JPEG'e ve PNG'ye kodlayıp geri çözer.
/// Tek iş parçacığında çalışır (bir dönüşüm işinin hızını ölçer; çekirdek sayısı ayrıca
/// sayılır). Bellekte kalır, dosya yazmaz. İşçi süreçte çalıştırılır (`worker.rs`).
pub fn bench() -> Duration {
    let img = bench_image();
    let t = Instant::now();
    for _ in 0..BENCH_ROUNDS {
        let mut jpg = Vec::new();
        JpegEncoder::new_with_quality(Cursor::new(&mut jpg), 88)
            .write_image(img.as_raw(), BENCH_W, BENCH_H, ExtendedColorType::Rgb8)
            .expect("bellekte JPEG kodlama");
        let back = image::load_from_memory_with_format(&jpg, ImageFormat::Jpeg)
            .expect("bellekte JPEG çözme");
        let mut png = Vec::new();
        PngEncoder::new(Cursor::new(&mut png))
            .write_image(back.as_bytes(), BENCH_W, BENCH_H, ExtendedColorType::Rgb8)
            .expect("bellekte PNG kodlama");
        let back = image::load_from_memory_with_format(&png, ImageFormat::Png)
            .expect("bellekte PNG çözme");
        std::hint::black_box(back);
    }
    t.elapsed()
}

/// Renk geçişleri + hafif gürültü: düz renk kadar kolay, saf gürültü kadar zor sıkışmaz.
fn bench_image() -> RgbImage {
    let mut seed: u32 = 0x9E37_79B9;
    RgbImage::from_fn(BENCH_W, BENCH_H, |x, y| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let n = seed & 0x1F;
        let r = (x * 255 / BENCH_W + n) as u8;
        let g = (y * 255 / BENCH_H + n / 2) as u8;
        let b = (((x ^ y) & 0xFF) / 2 + n) as u8;
        image::Rgb([r, g, b])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use PerfLevel::*;

    const GB: u64 = 1024;

    #[test]
    fn recommendation_rule() {
        // Zayıf: az bellek, az çekirdek ya da yavaş ölçüm.
        assert_eq!(recommend(8, 4 * GB, 300), Low);
        assert_eq!(recommend(2, 32 * GB, 300), Low);
        assert_eq!(recommend(16, 32 * GB, SLOW_BENCH_MS + 1), Low);
        // Güçlü: hepsi birden.
        assert_eq!(recommend(8, 16 * GB, 300), High);
        // "16 GB" etiketli makinenin bildirdiği bellek.
        assert_eq!(recommend(8, 15_600, 300), High);
        // "8 GB" etiketli makine düşük sayılmaz.
        assert_eq!(recommend(4, 7_600, 300), Medium);
        // Arası.
        assert_eq!(recommend(6, 32 * GB, 300), Medium);
        assert_eq!(recommend(16, 8 * GB, 300), Medium);
        assert_eq!(recommend(16, 32 * GB, FAST_BENCH_MS), Medium);
        assert_eq!(recommend(3, 6 * GB, SLOW_BENCH_MS), Medium);
    }

    #[test]
    fn unknown_memory_caps_at_medium() {
        assert_eq!(recommend(16, 0, 100), Medium);
        assert_eq!(recommend(4, 0, 100), Medium);
        assert_eq!(recommend(2, 0, 100), Low);
    }

    #[test]
    fn meminfo_parsing() {
        let text = "MemTotal:       31694044 kB\nMemFree:  100 kB\n";
        assert_eq!(parse_meminfo(text), Some(30951));
        assert_eq!(parse_meminfo("MemFree: 1 kB"), None);
        assert_eq!(parse_meminfo("MemTotal: abc kB"), None);
        #[cfg(target_os = "linux")]
        assert!(memory_mb() > 0);
    }

    #[test]
    fn scan_json_shape() {
        let s = SystemScan {
            cores: 8,
            memory_mb: 16000,
            bench_ms: 900,
            recommended: Medium,
        };
        assert_eq!(
            serde_json::to_value(s).unwrap(),
            serde_json::json!({"cores": 8, "memoryMb": 16000, "benchMs": 900, "recommended": "medium"})
        );
    }
}
