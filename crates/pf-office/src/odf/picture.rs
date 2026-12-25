//! Resmin türü ve asıl boyu. Açılamayacak türler (ör. StarView) baştan elenir: ODF aynı resmin
//! yedeğini de taşır.

use std::io::Cursor;

use crate::drawing::vector;

/// Motorun açabildiği türün uzantısı.
pub(crate) fn kind(b: &[u8]) -> Option<&'static str> {
    Some(match b {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xFF, 0xD8, 0xFF, ..] => "jpg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'B', b'M', ..] => "bmp",
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => "tiff",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [0xD7, 0xCD, 0xC6, 0x9A, ..] | [1 | 2, 0, 9, 0, ..] => "wmf",
        [1, 0, 0, 0, ..] if b.get(40..44) == Some(b" EMF") => "emf",
        _ if vector::is_svg(b) => "svg",
        _ => return None,
    })
}

/// Eski LibreOffice bazı PNG'lerin bitiş parçasını yazmamış; çözücü onları yarım sayar.
pub(crate) fn mended(b: &[u8]) -> Option<Vec<u8>> {
    if kind(b) != Some("png") {
        return None;
    }
    let mut at = 8;
    while let Some(h) = b.get(at..at + 8) {
        if &h[4..] == b"IEND" {
            return None;
        }
        let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
        at = at.checked_add(n)?.checked_add(12)?;
    }
    // Yalnız bütün parçaları tam olan dosya onarılır.
    (at == b.len()).then(|| [b, b"\0\0\0\0IEND\xAE\x42\x60\x82"].concat())
}

/// Asıl boy, punto: piksel ve çözünürlükten; yazılmamışsa inçte 96 piksel.
pub(crate) fn size(b: &[u8]) -> Option<(f64, f64)> {
    let (w, h) = match kind(b)? {
        "svg" => vector::clean(b)?.1,
        "emf" => {
            let v = |i: usize| {
                b.get(i..i + 4)
                    .map(|x| f64::from(i32::from_le_bytes([x[0], x[1], x[2], x[3]])))
            };
            // Çerçeve, milimetrenin yüzde biri.
            let k = 72.0 / 2540.0;
            ((v(32)? - v(24)?) * k, (v(36)? - v(28)?) * k)
        }
        "wmf" => {
            let v = |i: usize| b.get(i..i + 2).map(|x| i16::from_le_bytes([x[0], x[1]]));
            let inch = f64::from(v(14)?).max(1.0);
            let d = |a: i16, b: i16| (f64::from(b) - f64::from(a)).abs() / inch * 72.0;
            if b[0] != 0xD7 {
                return None;
            }
            (d(v(6)?, v(10)?), d(v(8)?, v(12)?))
        }
        k => {
            let (w, h) = image::ImageReader::new(Cursor::new(b))
                .with_guessed_format()
                .ok()?
                .into_dimensions()
                .ok()?;
            let (x, y) = density(k, b).unwrap_or((96.0, 96.0));
            (f64::from(w) / x * 72.0, f64::from(h) / y * 72.0)
        }
    };
    (w > 0.5 && h > 0.5 && w < 1e5 && h < 1e5).then_some((w, h))
}

/// `draw:color-mode`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mode {
    Usual,
    Grey,
    Mono,
    Watermark,
}

/// Resme verilmiş saydamlık ve renk ayarı; oranlar 1 üzerinden.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tone {
    pub opacity: f64,
    pub luminance: f64,
    pub contrast: f64,
    pub mode: Mode,
}

impl Tone {
    pub fn usual(&self) -> bool {
        let zero = |v: f64| v.abs() < 0.005;
        zero(self.opacity - 1.0)
            && zero(self.luminance)
            && zero(self.contrast)
            && self.mode == Mode::Usual
    }

    /// Resmin ayarlanmış hâli (PNG); pikseli olmayan ya da çok büyük resimde `None`. Hesap
    /// LibreOffice'inkidir (`BitmapEx::Adjust`).
    pub fn apply(&self, b: &[u8]) -> Option<Vec<u8>> {
        // Soluk bir zemin için bundan fazla piksel yalnız dosyayı büyütür.
        const SIDE: u32 = 1600;
        let open = || image::ImageReader::new(Cursor::new(b)).with_guessed_format();
        let (w, h) = open().ok()?.into_dimensions().ok()?;
        if u64::from(w) * u64::from(h) > 40_000_000 {
            return None;
        }
        let mut all = open().ok()?.decode().ok()?;
        if w.max(h) > SIDE {
            all = all.thumbnail(SIDE, SIDE);
        }
        let mark = self.mode == Mode::Watermark;
        let light = (self.luminance * 100.0 + if mark { 50.0 } else { 0.0 }).clamp(-100.0, 100.0);
        let sharp = (self.contrast * 100.0 - if mark { 70.0 } else { 0.0 }).clamp(-100.0, 100.0);
        let slope = if sharp >= 0.0 {
            128.0 / (128.0 - 1.27 * sharp)
        } else {
            (128.0 + 1.27 * sharp) / 128.0
        };
        let base = light * 2.55 + 128.0 - slope * 128.0;
        let mut out = all.to_rgba8();
        for p in out.pixels_mut() {
            let mut c = [p[0], p[1], p[2]].map(f64::from);
            if matches!(self.mode, Mode::Grey | Mode::Mono) {
                let g = (c[0] * 77.0 + c[1] * 151.0 + c[2] * 28.0) / 256.0;
                let g = if self.mode == Mode::Mono {
                    f64::from(u8::from(g >= 128.0)) * 255.0
                } else {
                    g
                };
                c = [g; 3];
            }
            for (to, v) in p.0.iter_mut().zip(c) {
                *to = (v * slope + base).round().clamp(0.0, 255.0) as u8;
            }
            p[3] = (f64::from(p[3]) * self.opacity.clamp(0.0, 1.0)).round() as u8;
        }
        let mut data = Cursor::new(vec![]);
        out.write_to(&mut data, image::ImageFormat::Png).ok()?;
        Some(data.into_inner())
    }
}

/// Resmin ortalama rengi (`RRGGBB`); çok büyük ya da açılamayan resimde `None`.
pub(crate) fn tone(b: &[u8]) -> Option<String> {
    let open = || image::ImageReader::new(Cursor::new(b)).with_guessed_format();
    let (w, h) = open().ok()?.into_dimensions().ok()?;
    if u64::from(w) * u64::from(h) > 40_000_000 {
        return None;
    }
    let all = open()
        .ok()?
        .decode()
        .ok()?
        .thumbnail_exact(16, 16)
        .to_rgba8();
    let mut sum = [0u32; 3];
    for p in all.pixels() {
        let a = u32::from(p[3]);
        for (s, v) in sum.iter_mut().zip(p.0) {
            // Saydam yerde kâğıt görünür.
            *s += (u32::from(v) * a + 255 * (255 - a)) / 255;
        }
    }
    let [r, g, b] = sum.map(|s| s / 256);
    Some(format!("{r:02X}{g:02X}{b:02X}"))
}

/// Resmin yan yana ve alt alta `k` kez yinelenmiş hâli (PNG); çok büyükse `None`.
pub(crate) fn repeated(b: &[u8], k: u32) -> Option<Vec<u8>> {
    let open = || image::ImageReader::new(Cursor::new(b)).with_guessed_format();
    let (w, h) = open().ok()?.into_dimensions().ok()?;
    if w.max(h).checked_mul(k)? > 4096 {
        return None;
    }
    let one = open().ok()?.decode().ok()?.to_rgba8();
    let all = image::RgbaImage::from_fn(w * k, h * k, |x, y| *one.get_pixel(x % w, y % h));
    let mut out = Cursor::new(vec![]);
    all.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Yatay ve düşey çözünürlük, inç başına piksel.
fn density(kind: &str, b: &[u8]) -> Option<(f64, f64)> {
    let ok = |x: f64, y: f64| (x >= 10.0 && y >= 10.0 && x < 1e5 && y < 1e5).then_some((x, y));
    match kind {
        "png" => {
            let mut i = 8;
            // `pHYs` piksellerden önce gelir.
            while let Some(h) = b.get(i..i + 8) {
                let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
                if &h[4..] == b"IDAT" {
                    return None;
                }
                if &h[4..] == b"pHYs" {
                    let d = b.get(i + 8..i + 17)?;
                    let v = |k: usize| {
                        f64::from(u32::from_be_bytes([d[k], d[k + 1], d[k + 2], d[k + 3]]))
                    };
                    return (d[8] == 1)
                        .then(|| ok(v(0) * 0.0254, v(4) * 0.0254))
                        .flatten();
                }
                i = i.checked_add(n)?.checked_add(12)?;
            }
            None
        }
        "jpg" => {
            let d = b.get(2..18).filter(|d| &d[4..9] == b"JFIF\0")?;
            let v = |k: usize| f64::from(u16::from_be_bytes([d[k], d[k + 1]]));
            match d[11] {
                1 => ok(v(12), v(14)),
                2 => ok(v(12) * 2.54, v(14) * 2.54),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_sizes_come_from_the_resolution() {
        let mut out = Cursor::new(vec![]);
        image::RgbImage::new(200, 100)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        let png = out.into_inner();
        assert_eq!(kind(&png), Some("png"));
        assert_eq!(size(&png), Some((150.0, 75.0)));
        // 200 dpi (7874 piksel/metre).
        let mut dense = png[..33].to_vec();
        dense.extend([0, 0, 0, 9]);
        dense.extend(b"pHYs");
        dense.extend(7874u32.to_be_bytes());
        dense.extend(7874u32.to_be_bytes());
        dense.extend([1, 0, 0, 0, 0]);
        dense.extend(&png[33..]);
        let (w, h) = size(&dense).unwrap();
        assert!((w - 72.0).abs() < 0.1 && (h - 36.0).abs() < 0.1, "{w} {h}");
        for n in 0..dense.len() {
            size(&dense[..n]);
        }
        // Bitiş parçası (12 bayt) eksik dosya tamamlanır, yarım kalan bırakılır.
        assert_eq!(mended(&png), None);
        assert_eq!(mended(&png[..png.len() - 12]), Some(png.clone()));
        for n in [0, 5, 20, png.len() - 13, png.len() - 1] {
            assert_eq!(mended(&png[..n]), None, "{n}");
        }
        assert_eq!(kind(b"VCLMTF"), None);
        let usual = Tone {
            opacity: 1.0,
            luminance: 0.0,
            contrast: 0.0,
            mode: Mode::Usual,
        };
        assert!(usual.usual());
        let mut red = Cursor::new(vec![]);
        image::RgbImage::from_pixel(4, 2, image::Rgb([200, 0, 0]))
            .write_to(&mut red, image::ImageFormat::Png)
            .unwrap();
        let of = |t: Tone| {
            let b = t.apply(red.get_ref()).unwrap();
            image::load_from_memory(&b).unwrap().to_rgba8()[(1, 1)].0
        };
        let half = Tone {
            opacity: 0.5,
            ..usual
        };
        assert_eq!(of(half), [200, 0, 0, 128]);
        let mode = |mode| of(Tone { mode, ..usual });
        assert_eq!(mode(Mode::Grey), [60, 60, 60, 255]);
        assert_eq!(mode(Mode::Mono), [0, 0, 0, 255]);
        // Filigran: +50 parlaklık, -70 karşıtlık.
        assert_eq!(mode(Mode::Watermark), [255, 216, 216, 255]);
        assert!(half.apply(b"<svg/>").is_none());
        assert_eq!(kind(b"<x/>"), None);
        assert_eq!((kind(b"<svg>"), size(b"<svg>")), (Some("svg"), None));
    }
}
