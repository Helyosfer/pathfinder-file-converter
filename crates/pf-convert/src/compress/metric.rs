//! Algısal kalite ölçüsü ve örnekleme.
//!
//! Büyük bir resmi her denemede bütünüyle kodlamak ve ölçmek bütçeye sığmaz (36 MP'lik bir
//! resmi AVIF'e kodlamak tek başına 10 sn sürer). Bu yüzden resmin her yanından eşit aralıkla
//! seçilmiş 256×256'lık karolardan bir mozaik ("örnek") kurulur:
//! - Boyut tahmini: örneğin kodlanmış boyutu × (resmin alanı / örneğin alanı). Ölçümde gerçek
//!   boyutun %0–12 üstünde çıktı (temkinli yönde); tahmin her tam kodlamadan sonra düzeltilir.
//! - Kalite: tam resmin kodlanıp çözülmüş hâlinden aynı karolar kesilir ve kaynağın aynı
//!   karolarıyla karşılaştırılır. Böylece ölçü tam resimdeki gerçek bozulmayı görür, ama
//!   yalnızca ~1,6 MP üzerinde hesaplanır.

use fast_ssim2::{compute_ssimulacra2, PixelFormat, PixelView};
use image::{DynamicImage, GenericImageView, RgbImage};

use crate::raster::flatten_on_white;

/// Karo kenarı. 16'nın katı: JPEG'in 4:2:0 blokları (16×16) karo sınırına denk gelir.
const TILE: u32 = 256;

/// Resimden seçilen karolar. Resim küçükse (örnek bütçesine sığıyorsa) resmin kendisi.
pub(super) struct Sample {
    /// Karo sol üst köşeleri, satır satır; `None` → resmin tamamı.
    tiles: Option<Vec<(u32, u32)>>,
    cols: u32,
    rows: u32,
    width: u32,
    height: u32,
}

impl Sample {
    /// `budget_px` kadar alanı kaplayacak karoları seçer.
    pub(super) fn plan(width: u32, height: u32, budget_px: u64) -> Sample {
        let area = u64::from(width) * u64::from(height);
        let whole = Sample {
            tiles: None,
            cols: 1,
            rows: 1,
            width,
            height,
        };
        if area <= budget_px * 3 / 2 || width < TILE * 2 || height < TILE * 2 {
            return whole;
        }
        let n = (budget_px / u64::from(TILE * TILE)).max(4) as f64;
        // Izgara resmin en-boy oranını izler; mozaik de aynı düzende kurulur.
        let aspect = f64::from(width) / f64::from(height);
        let cols = ((n * aspect).sqrt().round() as u32).clamp(1, width / TILE);
        let rows = ((n / f64::from(cols)).round() as u32).clamp(1, height / TILE);
        let mut tiles = Vec::with_capacity((cols * rows) as usize);
        for j in 0..rows {
            for i in 0..cols {
                let x = spread(width - TILE, i, cols);
                let y = spread(height - TILE, j, rows);
                tiles.push((x, y));
            }
        }
        Sample {
            tiles: Some(tiles),
            cols,
            rows,
            width,
            height,
        }
    }

    /// Örnek resmin tamamı mı.
    pub(super) fn is_whole(&self) -> bool {
        self.tiles.is_none()
    }

    /// Resmin alanının örneğin alanına oranı (boyut tahmininde çarpan).
    pub(super) fn ratio(&self) -> f64 {
        match &self.tiles {
            None => 1.0,
            Some(t) => {
                f64::from(self.width) * f64::from(self.height)
                    / (t.len() as f64 * f64::from(TILE * TILE))
            }
        }
    }

    /// Resimden örneği keser. `img` örneğin planlandığı boyutta olmalıdır.
    pub(super) fn take(&self, img: &DynamicImage) -> DynamicImage {
        debug_assert_eq!(img.dimensions(), (self.width, self.height));
        let Some(tiles) = &self.tiles else {
            return img.clone();
        };
        let mut out = DynamicImage::new(self.cols * TILE, self.rows * TILE, img.color());
        for (k, &(x, y)) in tiles.iter().enumerate() {
            let k = k as u32;
            let sub = img.crop_imm(x, y, TILE, TILE);
            image::imageops::replace(
                &mut out,
                &sub,
                i64::from((k % self.cols) * TILE),
                i64::from((k / self.cols) * TILE),
            );
        }
        out
    }
}

/// `0..=span` aralığında `n` eşit dilimin `i`. diliminin ortası, 16'nın katına yuvarlanmış.
fn spread(span: u32, i: u32, n: u32) -> u32 {
    let x = u64::from(span) * (2 * u64::from(i) + 1) / (2 * u64::from(n));
    (x as u32) / 16 * 16
}

/// SSIMULACRA2 puanı (100 = aynı; 90 gözle ayırt edilemez, 70 yüksek kalite, 50 orta,
/// 30 düşük). Saydam resimlerde beyaz ve siyah zemin üzerindeki görünümlerin kötüsü alınır:
/// saydamlıktaki bozulma bir zeminde gizlenip ötekinde görünebilir.
pub(super) fn score(reference: &DynamicImage, distorted: &DynamicImage) -> f64 {
    if reference.color().has_alpha() || distorted.color().has_alpha() {
        let white = rgb_score(&flatten_on_white(reference), &flatten_on_white(distorted));
        let black = rgb_score(&on_black(reference), &on_black(distorted));
        white.min(black)
    } else {
        rgb_score(&reference.to_rgb8(), &distorted.to_rgb8())
    }
}

fn rgb_score(a: &RgbImage, b: &RgbImage) -> f64 {
    let (w, h) = a.dimensions();
    if b.dimensions() != (w, h) {
        return f64::NEG_INFINITY;
    }
    let stride = w as usize * 3;
    let va = PixelView::new(a.as_raw(), w, h, stride, PixelFormat::RGB8_SRGB);
    let vb = PixelView::new(b.as_raw(), w, h, stride, PixelFormat::RGB8_SRGB);
    match (va, vb) {
        (Ok(va), Ok(vb)) => compute_ssimulacra2(&va, &vb).unwrap_or(f64::NEG_INFINITY),
        _ => f64::NEG_INFINITY,
    }
}

fn on_black(img: &DynamicImage) -> RgbImage {
    let rgba = img.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y).0;
        let a = u32::from(p[3]);
        let f = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
        image::Rgb([f(p[0]), f(p[1]), f(p[2])])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_images_are_sampled_whole() {
        let s = Sample::plan(800, 600, 1_600_000);
        assert!(s.tiles.is_none());
        assert_eq!(s.ratio(), 1.0);
    }

    #[test]
    fn tiles_stay_inside_and_cover_the_budget() {
        let s = Sample::plan(6016, 4000, 1_600_000);
        let tiles = s.tiles.as_ref().unwrap();
        assert!(tiles.len() >= 16 && tiles.len() <= 36, "{}", tiles.len());
        for &(x, y) in tiles {
            assert!(x + TILE <= 6016 && y + TILE <= 4000);
            assert_eq!(x % 16, 0);
        }
        let img = DynamicImage::new_rgb8(6016, 4000);
        let m = s.take(&img);
        assert_eq!(m.width() * m.height(), tiles.len() as u32 * TILE * TILE);
    }

    #[test]
    fn identical_images_score_100() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_fn(64, 64, |x, y| {
            image::Rgb([(x * 4) as u8, (y * 4) as u8, 128])
        }));
        assert!((score(&img, &img) - 100.0).abs() < 0.01);
        let flat =
            DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 64, image::Rgb([128, 128, 128])));
        assert!(score(&img, &flat) < 50.0);
    }
}
