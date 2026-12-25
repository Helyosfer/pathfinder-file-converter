//! Şeklin örtüsü: içi dolu, dışı boş bir resim. Yumuşak kenar, parıltı ve iç gölge bunun büyütülüp
//! bulandırılmasından çıkar.

use image::{GrayImage, Luma};

use super::geometry::{Dot, Geometry, Shade, Step};

/// Eğri bu kadar parçaya bölünür.
const PARTS: u32 = 16;

/// Şeklin dolan yerleri; `k` punto başına nokta, `edge` dört yanda bırakılan boş nokta.
pub(super) fn cover(g: &Geometry, (w, h): (f64, f64), k: f64, edge: u32) -> GrayImage {
    let size = |v: f64| ((v * k).round() as u32).max(1) + 2 * edge;
    let mut out = GrayImage::new(size(w), size(h));
    for p in g.paths.iter().filter(|p| p.fill != Shade::None) {
        let lines = flat(&p.steps);
        for y in 0..out.height() {
            let at = (f64::from(y) + 0.5 - f64::from(edge)) / k;
            let mut hits: Vec<f64> = lines
                .iter()
                .filter(|(a, b)| (a.1 <= at) != (b.1 <= at))
                .map(|(a, b)| a.0 + (b.0 - a.0) * (at - a.1) / (b.1 - a.1))
                .map(|x| x * k + f64::from(edge))
                .collect();
            hits.sort_by(f64::total_cmp);
            for [from, until] in hits.as_chunks::<2>().0 {
                let to = |x: f64| (x + 0.5).clamp(0.0, f64::from(out.width())) as u32;
                for x in to(*from)..to(*until) {
                    out.put_pixel(x, y, Luma([255]));
                }
            }
        }
    }
    out
}

/// Yolun düz parçaları; açık kalan halka kapatılır.
fn flat(steps: &[Step]) -> Vec<(Dot, Dot)> {
    let mut out = vec![];
    let (mut at, mut from) = ((0.0, 0.0), (0.0, 0.0));
    for s in steps {
        match *s {
            Step::Move(d) => {
                out.push((at, from));
                (at, from) = (d, d);
            }
            Step::Line(d) => {
                out.push((at, d));
                at = d;
            }
            Step::Cubic(a, b, d) => {
                let start = at;
                for i in 1..=PARTS {
                    let t = f64::from(i) / f64::from(PARTS);
                    let u = 1.0 - t;
                    let mix = |p: f64, q: f64, r: f64, s: f64| {
                        u * u * u * p + 3.0 * u * u * t * q + 3.0 * u * t * t * r + t * t * t * s
                    };
                    let next = (mix(start.0, a.0, b.0, d.0), mix(start.1, a.1, b.1, d.1));
                    out.push((at, next));
                    at = next;
                }
            }
            Step::Close => {
                out.push((at, from));
                at = from;
            }
        }
    }
    out.push((at, from));
    out
}

/// Örtünün kenarını `r` nokta dışa, eksiyse içe taşır. Resmin dışı boş sayılır.
pub(super) fn spread(mask: &GrayImage, r: f64) -> GrayImage {
    if r.abs() < 0.25 {
        return mask.clone();
    }
    // İçe taşırken boş yerler büyür; kenarda bir nokta boşluk eklenir.
    let (w, h) = (mask.width() as usize + 2, mask.height() as usize + 2);
    let grow = r > 0.0;
    let full = |x: usize, y: usize| {
        x > 0
            && y > 0
            && x + 1 < w
            && y + 1 < h
            && mask.get_pixel(x as u32 - 1, y as u32 - 1).0[0] >= 128
    };
    // En yakın dolu (ya da boş) noktaya uzaklığın karesi: önce sütunlarda, sonra satırlarda.
    let mut far = vec![f64::INFINITY; w * h];
    let mut line = vec![];
    for x in 0..w {
        line.clear();
        line.extend((0..h).map(|y| {
            if full(x, y) == grow {
                0.0
            } else {
                f64::INFINITY
            }
        }));
        for (y, d) in nearest(&line).into_iter().enumerate() {
            far[y * w + x] = d;
        }
    }
    for y in 0..h {
        let row = nearest(&far[y * w..(y + 1) * w]);
        far[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    GrayImage::from_fn(mask.width(), mask.height(), |x, y| {
        let d = far[(y as usize + 1) * w + x as usize + 1].sqrt();
        // Kenar, iki noktanın ortasındadır.
        let v = (r.abs() - d + 1.0).clamp(0.0, 1.0) * 255.0;
        Luma([if grow { v } else { 255.0 - v }.round() as u8])
    })
}

/// Her nokta için `min((i - j)² + f[j])` (Felzenszwalb ve Huttenlocher'ın doğrusal yolu).
fn nearest(f: &[f64]) -> Vec<f64> {
    let mut hull: Vec<(usize, f64)> = vec![];
    for (i, v) in f.iter().enumerate().filter(|(_, v)| v.is_finite()) {
        let sq = |i: usize| (i * i) as f64;
        while let Some(&(j, from)) = hull.last() {
            let cross = ((v + sq(i)) - (f[j] + sq(j))) / (2.0 * (i - j) as f64);
            if cross > from {
                hull.push((i, cross));
                break;
            }
            hull.pop();
        }
        if hull.is_empty() {
            hull.push((i, f64::NEG_INFINITY));
        }
    }
    let mut at = 0;
    (0..f.len())
        .map(|i| {
            while hull.get(at + 1).is_some_and(|n| n.1 <= i as f64) {
                at += 1;
            }
            hull.get(at).map_or(f64::INFINITY, |(j, _)| {
                (i.abs_diff(*j) as f64).powi(2) + f[*j]
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::geometry::preset;
    use super::*;

    fn count(m: &GrayImage) -> f64 {
        m.pixels().map(|p| f64::from(p.0[0])).sum::<f64>() / 255.0
    }

    #[test]
    fn shapes_cover_their_area() {
        let ellipse = preset("ellipse", &[], 100.0, 60.0).unwrap();
        let m = cover(&ellipse, (100.0, 60.0), 2.0, 5);
        assert_eq!(m.dimensions(), (210, 130));
        let want = std::f64::consts::PI * 100.0 * 60.0;
        assert!((count(&m) / want - 1.0).abs() < 0.01, "{}", count(&m));
        // Halkanın ortası boştur.
        let donut = preset("donut", &[], 80.0, 80.0).unwrap();
        let m = cover(&donut, (80.0, 80.0), 1.0, 0);
        assert_eq!(
            (m.get_pixel(40, 40).0[0], m.get_pixel(4, 40).0[0]),
            (0, 255)
        );
    }

    #[test]
    fn edges_move_by_the_asked_distance() {
        let rect = preset("rect", &[], 40.0, 20.0).unwrap();
        let m = cover(&rect, (40.0, 20.0), 1.0, 10);
        assert_eq!(count(&m), 800.0);
        assert_eq!(count(&spread(&m, -5.0)), 30.0 * 10.0);
        // Dışa taşınan köşe yuvarlaktır.
        let round = 40.0 * 20.0 + 2.0 * 5.0 * 60.0 + std::f64::consts::PI * 25.0;
        assert!((count(&spread(&m, 5.0)) / round - 1.0).abs() < 0.05);
        assert_eq!(count(&spread(&m, -15.0)), 0.0);
        // Resmin dışı boştur: kenara değen örtü oradan da aşınır.
        let whole = cover(&rect, (40.0, 20.0), 1.0, 0);
        let less = spread(&whole, -3.0);
        assert_eq!(
            (less.get_pixel(1, 10).0[0], less.get_pixel(5, 10).0[0]),
            (0, 255)
        );
    }

    #[test]
    fn distances_are_the_nearest_ones() {
        let inf = f64::INFINITY;
        assert_eq!(
            nearest(&[inf, 0.0, inf, inf, 0.0]),
            [1.0, 0.0, 1.0, 1.0, 0.0]
        );
        assert_eq!(nearest(&[9.0, inf, 0.0]), [4.0, 1.0, 0.0]);
        assert_eq!(nearest(&[inf, inf]), [inf, inf]);
        assert!(nearest(&[]).is_empty());
    }
}
