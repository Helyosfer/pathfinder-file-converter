//! HDR (PQ / HLG) resimleri SDR sRGB'ye ton eşleme.
//!
//! Yol:
//! 1. Sinyal → ekran ışığı (cd/m²). PQ mutlak bir eğridir (ITU-R BT.2100 EOTF). HLG göreli
//!    sahne ışığıdır: ters OETF'ten sonra BT.2100 OOTF'u 1000 cd/m²'lik anma ekranı için
//!    uygulanır (γ = 1,2).
//! 2. Renkler BT.2020 doğrusal uzaya alınır.
//! 3. Aydınlık eşleme: ITU-R BT.2390 EETF'i (PQ alanında Hermite omzu), en parlak bileşen
//!    (max RGB) üzerinde; renk oranları korunur. Kaynak tepesi resmin kendisinden ölçülür
//!    (en parlak bileşenin %99,99'luk dilimi), hedef tepe SDR beyazıdır (`SDR_WHITE`, 230 cd/m²).
//!    Diz noktasının altındaki orta tonlar yalnızca ölçeklenir, omuzdaki parlak bölge sıkıştırılır.
//!    SDR beyazı ölçümle seçildi: 48 kazanç haritalı gerçek fotoğrafın (insan/kamera elinden
//!    çıkmış) SDR tabanına en yakın sonucu 230 cd/m² veriyor (203'te ΔE00 4,28, 230'da 3,79;
//!    BT.2408'in 203 cd/m²'lik HDR anma beyazı böylece SDR'de %94,7'ye düşer ve omza yer kalır).
//! 4. BT.2020 → BT.709 gam eşleme: renk dışı kalan pikseller parlaklıkları korunarak griye
//!    doğru (tonu değişmeden) doygunluk kaybeder; kanal kanal kırpma tonu kaydırırdı.
//! 5. sRGB ton eğrisi, 16 bit çıktı.

use image::{DynamicImage, ImageBuffer};
use rayon::prelude::*;

/// HDR ton eğrisi (H.273 transfer_characteristics).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transfer {
    /// SMPTE ST 2084 / BT.2100 PQ (16).
    Pq,
    /// ARIB STD-B67 / BT.2100 HLG (18).
    Hlg,
}

impl Transfer {
    pub fn from_cicp(code: u16) -> Option<Self> {
        match code {
            16 => Some(Transfer::Pq),
            18 => Some(Transfer::Hlg),
            _ => None,
        }
    }
}

/// HDR resmin renk tanımı.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Hdr {
    pub transfer: Transfer,
    /// H.273 colour_primaries; bilinmeyen ya da belirtilmemiş değer BT.2020 sayılır (HDR'de
    /// tek yaygın uzay).
    pub primaries: u16,
}

/// SDR'de %100 beyaza karşılık gelen ekran ışığı (cd/m²); ölçümle seçildi (yukarıda).
pub(crate) const SDR_WHITE: f32 = 230.0;
/// HLG'nin anma ekran tepesi (ITU-R BT.2100, cd/m²).
const HLG_PEAK: f32 = 1000.0;
/// Kaynak tepesinin ölçüldüğü dilim: tek tük sıcak pikseller omzu belirlemesin.
const PEAK_PERCENTILE: f64 = 0.9999;

// --- BT.2100 aktarım işlevleri ---

const M1: f32 = 2610.0 / 16384.0;
const M2: f32 = 2523.0 / 4096.0 * 128.0;
const C1: f32 = 3424.0 / 4096.0;
const C2: f32 = 2413.0 / 4096.0 * 32.0;
const C3: f32 = 2392.0 / 4096.0 * 32.0;

/// PQ sinyali [0, 1] → cd/m².
pub(crate) fn pq_eotf(e: f32) -> f32 {
    let p = e.clamp(0.0, 1.0).powf(1.0 / M2);
    10000.0 * ((p - C1).max(0.0) / (C2 - C3 * p)).powf(1.0 / M1)
}

/// cd/m² → PQ sinyali [0, 1].
pub(crate) fn pq_inv_eotf(l: f32) -> f32 {
    let y = (l / 10000.0).clamp(0.0, 1.0).powf(M1);
    ((C1 + C2 * y) / (1.0 + C3 * y)).powf(M2)
}

const HLG_A: f32 = 0.178_832_77;
const HLG_B: f32 = 1.0 - 4.0 * HLG_A;
// c = 0.5 − a·ln(4a)
const HLG_C: f32 = 0.559_910_7;

/// HLG sinyali [0, 1] → doğrusal sahne ışığı [0, 1] (ters OETF).
pub(crate) fn hlg_inv_oetf(e: f32) -> f32 {
    let e = e.clamp(0.0, 1.0);
    if e <= 0.5 {
        e * e / 3.0
    } else {
        (((e - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

/// sRGB ton eğrisi (IEC 61966-2-1), doğrusal [0, 1] → sinyal.
fn srgb_oetf(l: f32) -> f32 {
    let l = l.clamp(0.0, 1.0);
    if l <= 0.003_130_8 {
        12.92 * l
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

// --- Ana renkler ---

type Mat = [[f32; 3]; 3];

/// H.273 ana renkleri (x, y): kırmızı, yeşil, mavi, beyaz.
fn primaries_xy(code: u16) -> [(f64, f64); 4] {
    const D65: (f64, f64) = (0.3127, 0.3290);
    match code {
        1 => [(0.64, 0.33), (0.30, 0.60), (0.15, 0.06), D65],
        // DCI-P3 (DCI beyazı) ve Display P3 (D65).
        11 => [
            (0.680, 0.320),
            (0.265, 0.690),
            (0.150, 0.060),
            (0.314, 0.351),
        ],
        12 => [(0.680, 0.320), (0.265, 0.690), (0.150, 0.060), D65],
        _ => [(0.708, 0.292), (0.170, 0.797), (0.131, 0.046), D65],
    }
}

/// Doğrusal RGB → XYZ (Y = 1 beyaz).
fn rgb_to_xyz(code: u16) -> [[f64; 3]; 3] {
    let p = primaries_xy(code);
    let col = |(x, y): (f64, f64)| [x / y, 1.0, (1.0 - x - y) / y];
    let (r, g, b, w) = (col(p[0]), col(p[1]), col(p[2]), col(p[3]));
    let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let s = mul_vec(&inverse(&m), w);
    let mut out = m;
    for row in &mut out {
        for (c, k) in row.iter_mut().zip(s) {
            *c *= k;
        }
    }
    out
}

fn inverse(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let c = |a: usize, b: usize, c: usize, d: usize| m[a][b] * m[c][d];
    [
        [
            (c(1, 1, 2, 2) - c(1, 2, 2, 1)) / det,
            (c(0, 2, 2, 1) - c(0, 1, 2, 2)) / det,
            (c(0, 1, 1, 2) - c(0, 2, 1, 1)) / det,
        ],
        [
            (c(1, 2, 2, 0) - c(1, 0, 2, 2)) / det,
            (c(0, 0, 2, 2) - c(0, 2, 2, 0)) / det,
            (c(0, 2, 1, 0) - c(0, 0, 1, 2)) / det,
        ],
        [
            (c(1, 0, 2, 1) - c(1, 1, 2, 0)) / det,
            (c(0, 1, 2, 0) - c(0, 0, 2, 1)) / det,
            (c(0, 0, 1, 1) - c(0, 1, 1, 0)) / det,
        ],
    ]
}

fn mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut o = [[0.0; 3]; 3];
    for (i, row) in o.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}

fn mul_vec(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

/// `from` uzayından `to` uzayına doğrusal RGB dönüşümü (aynı beyaz noktası varsayılır; DCI
/// beyazı için uyarlama yapılmaz, HDR'de kullanılmaz).
fn conversion(from: u16, to: u16) -> Mat {
    let m = mul(&inverse(&rgb_to_xyz(to)), &rgb_to_xyz(from));
    m.map(|r| r.map(|v| v as f32))
}

fn apply(m: &Mat, p: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2])
}

/// Uzayın parlaklık katsayıları (XYZ'nin Y satırı).
fn luma(code: u16) -> [f32; 3] {
    rgb_to_xyz(code)[1].map(|v| v as f32)
}

// --- Aydınlık eşleme ---

/// ITU-R BT.2390 EETF: kaynak [0, `src_peak`] cd/m² aralığını [0, `dst_peak`]'e sıkıştırır.
/// Hesap PQ alanında, kaynak tepesine göre olağanlaştırılmış değerlerle yapılır; diz noktasının
/// (KS = 1,5·hedef − 0,5) altı olduğu gibi kalır. Siyah seviyesi 0 (SDR hedefi).
struct Eetf {
    src_pq: f32,
    ks: f32,
    max_lum: f32,
    identity: bool,
}

impl Eetf {
    fn new(src_peak: f32, dst_peak: f32) -> Self {
        let src_pq = pq_inv_eotf(src_peak);
        let max_lum = pq_inv_eotf(dst_peak) / src_pq;
        Eetf {
            src_pq,
            ks: 1.5 * max_lum - 0.5,
            max_lum,
            identity: src_peak <= dst_peak,
        }
    }

    fn map(&self, nits: f32) -> f32 {
        if self.identity {
            return nits;
        }
        let e1 = pq_inv_eotf(nits) / self.src_pq;
        if e1 < self.ks {
            return nits;
        }
        let t = ((e1 - self.ks) / (1.0 - self.ks)).min(1.0);
        let (t2, t3) = (t * t, t * t * t);
        let e2 = (2.0 * t3 - 3.0 * t2 + 1.0) * self.ks
            + (t3 - 2.0 * t2 + t) * (1.0 - self.ks)
            + (-2.0 * t3 + 3.0 * t2) * self.max_lum;
        pq_eotf(e2 * self.src_pq)
    }
}

/// Sinyalden BT.2020 doğrusal cd/m²'ye çeviren hazırlık: kod değeri tablosu + matris.
struct Linearize {
    lut: Vec<f32>,
    transfer: Transfer,
    to2020: Mat,
    luma: [f32; 3],
}

impl Linearize {
    fn new(hdr: &Hdr) -> Self {
        let f: fn(f32) -> f32 = match hdr.transfer {
            Transfer::Pq => pq_eotf,
            Transfer::Hlg => hlg_inv_oetf,
        };
        let primaries = match hdr.primaries {
            1 | 11 | 12 => hdr.primaries,
            _ => 9,
        };
        Linearize {
            lut: (0..=u16::MAX).map(|v| f(f32::from(v) / 65535.0)).collect(),
            transfer: hdr.transfer,
            to2020: conversion(primaries, 9),
            luma: luma(primaries),
        }
    }

    #[inline]
    fn nits(&self, p: [u16; 3]) -> [f32; 3] {
        let mut l = p.map(|v| self.lut[usize::from(v)]);
        if self.transfer == Transfer::Hlg {
            // BT.2100 OOTF: Fd = Lw · Ys^(γ−1) · E, γ = 1,2 (Lw = 1000 cd/m²).
            let ys = (self.luma[0] * l[0] + self.luma[1] * l[1] + self.luma[2] * l[2]).max(0.0);
            let g = HLG_PEAK * ys.powf(0.2);
            l = l.map(|v| v * g);
        }
        apply(&self.to2020, l).map(|v| v.max(0.0))
    }
}

/// HDR resmi SDR sRGB'ye çevirir. 16 bit (ya da 8 bit) sinyal alır, 16 bit sRGB (BT.709) verir;
/// saydamlık olduğu gibi taşınır, gri resim gri kalır.
pub(crate) fn to_sdr(img: DynamicImage, hdr: &Hdr) -> DynamicImage {
    let gray = !img.color().has_color();
    let (w, h) = (img.width(), img.height());
    let lin = Linearize::new(hdr);
    let to709 = conversion(9, 1);
    let y709 = luma(1);

    let out = if img.color().has_alpha() {
        let mut px = img.into_rgba16();
        let peak = measure_peak(px.as_raw(), 4, &lin);
        let eetf = Eetf::new(peak, SDR_WHITE);
        map_rows(&mut px, 4, w, &lin, &eetf, &to709, y709);
        DynamicImage::ImageRgba16(px)
    } else {
        let mut px = img.into_rgb16();
        let peak = measure_peak(px.as_raw(), 3, &lin);
        let eetf = Eetf::new(peak, SDR_WHITE);
        map_rows(&mut px, 3, w, &lin, &eetf, &to709, y709);
        DynamicImage::ImageRgb16(px)
    };
    debug_assert_eq!((out.width(), out.height()), (w, h));
    if gray {
        match out {
            DynamicImage::ImageRgba16(_) => DynamicImage::ImageLumaA16(out.to_luma_alpha16()),
            _ => DynamicImage::ImageLuma16(out.to_luma16()),
        }
    } else {
        out
    }
}

/// En parlak bileşenin (BT.2020, cd/m²) üst dilimi. Histogram PQ alanında 4096 kutudur
/// (komşu kutular arası fark %1'in altında).
fn measure_peak(raw: &[u16], ch: usize, lin: &Linearize) -> f32 {
    const BINS: usize = 4096;
    let hist = raw
        .par_chunks(ch * 4096)
        .fold(
            || vec![0u64; BINS],
            |mut hist, chunk| {
                for p in chunk.chunks_exact(ch) {
                    let n = lin.nits([p[0], p[1], p[2]]);
                    let m = n[0].max(n[1]).max(n[2]);
                    let bin = (pq_inv_eotf(m) * (BINS - 1) as f32).round() as usize;
                    hist[bin.min(BINS - 1)] += 1;
                }
                hist
            },
        )
        .reduce(
            || vec![0u64; BINS],
            |mut a, b| {
                for (x, y) in a.iter_mut().zip(b) {
                    *x += y;
                }
                a
            },
        );
    let total: u64 = hist.iter().sum();
    let want = (total as f64 * PEAK_PERCENTILE).ceil() as u64;
    let mut seen = 0;
    for (i, n) in hist.iter().enumerate() {
        seen += n;
        if seen >= want {
            return pq_eotf(i as f32 / (BINS - 1) as f32);
        }
    }
    SDR_WHITE
}

fn map_rows<P: image::Pixel<Subpixel = u16>>(
    px: &mut ImageBuffer<P, Vec<u16>>,
    ch: usize,
    w: u32,
    lin: &Linearize,
    eetf: &Eetf,
    to709: &Mat,
    y709: [f32; 3],
) {
    let row = w as usize * ch;
    let buf: &mut [u16] = px;
    buf.par_chunks_mut(row.max(1)).for_each(|line| {
        for p in line.chunks_exact_mut(ch) {
            let n = lin.nits([p[0], p[1], p[2]]);
            let m = n[0].max(n[1]).max(n[2]);
            let k = if m > 0.0 { eetf.map(m) / m } else { 0.0 } / SDR_WHITE;
            let rgb = gamut_map(apply(to709, n.map(|v| v * k)), y709);
            for (c, v) in p.iter_mut().zip(rgb) {
                *c = (srgb_oetf(v) * 65535.0 + 0.5) as u16;
            }
        }
    });
}

/// BT.709'un dışında kalan rengi parlaklığını koruyarak griye doğru çeker: önce eksi bileşen
/// sıfırlanır, sonra 1'i aşan bileşen 1'e iner. Ton (bileşen oranları) değişmez.
fn gamut_map(p: [f32; 3], y: [f32; 3]) -> [f32; 3] {
    let l = (y[0] * p[0] + y[1] * p[1] + y[2] * p[2]).max(0.0);
    if l >= 1.0 {
        return [1.0; 3];
    }
    let mut t: f32 = 1.0;
    let lo = p[0].min(p[1]).min(p[2]);
    if lo < 0.0 {
        t = t.min(l / (l - lo));
    }
    let hi = p[0].max(p[1]).max(p[2]);
    if hi > 1.0 {
        t = t.min((1.0 - l) / (hi - l));
    }
    if t >= 1.0 {
        return p;
    }
    p.map(|v| (l + t * (v - l)).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Luma, Rgb, Rgba};

    #[test]
    fn pq_round_trips_and_matches_bt2408_levels() {
        // BT.2408 Tablo 1: 203 cd/m² = %58 PQ; 1000 cd/m² = %75 PQ.
        assert!((pq_inv_eotf(203.0) - 0.5807).abs() < 1e-3);
        assert!((pq_inv_eotf(1000.0) - 0.7518).abs() < 1e-3);
        for l in [0.01f32, 1.0, 100.0, 203.0, 4000.0, 10000.0] {
            let r = pq_eotf(pq_inv_eotf(l));
            assert!((r - l).abs() / l < 1e-3, "{l} {r}");
        }
    }

    #[test]
    fn hlg_reference_white_is_203_nits() {
        // BT.2408: %75 HLG, 1000 cd/m²'lik ekranda 203 cd/m² verir (gri için OOTF).
        let s = hlg_inv_oetf(0.75);
        let nits = HLG_PEAK * s.powf(1.2);
        assert!((nits - 203.0).abs() < 2.0, "{nits}");
        assert!((hlg_inv_oetf(1.0) - 1.0).abs() < 1e-5);
        assert!((hlg_inv_oetf(0.5) - 1.0 / 12.0).abs() < 1e-6);
    }

    #[test]
    fn bt2020_to_bt709_matrix_matches_bt2087() {
        let m = conversion(9, 1);
        let want = [
            [1.6605, -0.5876, -0.0728],
            [-0.1246, 1.1329, -0.0083],
            [-0.0182, -0.1006, 1.1187],
        ];
        for i in 0..3 {
            for j in 0..3 {
                assert!((m[i][j] - want[i][j]).abs() < 1e-3, "{m:?}");
            }
        }
    }

    #[test]
    fn eetf_keeps_midtones_and_lands_on_target_peak() {
        let e = Eetf::new(1000.0, SDR_WHITE);
        // Diz noktasının altı değişmez.
        for l in [0.1f32, 5.0, 26.0, 60.0] {
            assert!((e.map(l) - l).abs() / l < 1e-3, "{l}");
        }
        assert!((e.map(1000.0) - SDR_WHITE).abs() < 1.0);
        // Tekdüze artan.
        let mut last = 0.0;
        for i in 1..1000 {
            let v = e.map(i as f32);
            assert!(v >= last);
            last = v;
        }
        // Tepe zaten hedefin altındaysa dokunulmaz.
        assert_eq!(Eetf::new(150.0, SDR_WHITE).map(120.0), 120.0);
    }

    fn pq_px(nits: [f32; 3]) -> [u16; 3] {
        nits.map(|n| (pq_inv_eotf(n) * 65535.0).round() as u16)
    }

    #[test]
    fn reference_white_lands_near_sdr_white_and_grey_stays_grey() {
        let hdr = Hdr {
            transfer: Transfer::Pq,
            primaries: 9,
        };
        // Sol: 203 cd/m² beyaz, orta: 26 cd/m² (BT.2408 gri kart), sağ: 1000 cd/m² parlak.
        let mut img = image::ImageBuffer::<Rgb<u16>, _>::new(3, 1);
        img.put_pixel(0, 0, Rgb(pq_px([203.0; 3])));
        img.put_pixel(1, 0, Rgb(pq_px([26.0; 3])));
        img.put_pixel(2, 0, Rgb(pq_px([1000.0; 3])));
        let out = to_sdr(DynamicImage::ImageRgb16(img), &hdr).into_rgb16();
        let [w, g, b] = [0, 1, 2].map(|x| out.get_pixel(x, 0).0);
        // Gri kart diz noktasının altında: doğrusal 26/230 = 0,113 → sRGB ≈ 0,370.
        assert!(
            g.iter()
                .all(|&v| (f32::from(v) / 65535.0 - 0.370).abs() < 0.01),
            "{g:?}"
        );
        assert!(g[0] == g[1] && g[1] == g[2]);
        // 203 cd/m², 1000'lik tepeli resimde omuzda: beyazın biraz altında (≈ 0,88); tepe tam beyaz.
        assert!(w[0] > 55000 && w[0] < 60000, "{w:?}");
        assert!(b.iter().all(|&v| v > 65000), "{b:?}");
    }

    #[test]
    fn hlg_grey_maps_like_pq_grey() {
        let hdr = Hdr {
            transfer: Transfer::Hlg,
            primaries: 9,
        };
        // %38 HLG = BT.2408 gri kartı (≈26 cd/m²).
        let v = (0.38f32 * 65535.0).round() as u16;
        let img = image::ImageBuffer::<Rgb<u16>, _>::from_pixel(2, 2, Rgb([v; 3]));
        let out = to_sdr(DynamicImage::ImageRgb16(img), &hdr).into_rgb16();
        let s = f32::from(out.get_pixel(0, 0)[0]) / 65535.0;
        assert!((s - 0.37).abs() < 0.03, "{s}");
    }

    #[test]
    fn out_of_gamut_keeps_hue_and_luminance() {
        let y = luma(1);
        let p = gamut_map([1.4, -0.2, 0.1], y);
        assert!(p.iter().all(|v| (0.0..=1.0).contains(v)));
        let l0 = (y[0] * 1.4 + y[1] * -0.2 + y[2] * 0.1).max(0.0);
        let l1 = y[0] * p[0] + y[1] * p[1] + y[2] * p[2];
        assert!((l0 - l1).abs() < 1e-4);
        assert!(p[0] > p[2] && p[2] > p[1]);
        assert_eq!(gamut_map([0.2, 0.3, 0.4], y), [0.2, 0.3, 0.4]);
    }

    #[test]
    fn alpha_and_grey_survive() {
        let hdr = Hdr {
            transfer: Transfer::Pq,
            primaries: 9,
        };
        let v = (pq_inv_eotf(100.0) * 65535.0) as u16;
        let img = image::ImageBuffer::<Rgba<u16>, _>::from_pixel(2, 1, Rgba([v, v, v, 1234]));
        let out = to_sdr(DynamicImage::ImageRgba16(img), &hdr);
        assert_eq!(out.to_rgba16().get_pixel(1, 0)[3], 1234);
        let g = image::ImageBuffer::<Luma<u16>, _>::from_pixel(2, 1, Luma([v]));
        assert!(matches!(
            to_sdr(DynamicImage::ImageLuma16(g), &hdr),
            DynamicImage::ImageLuma16(_)
        ));
    }
}
