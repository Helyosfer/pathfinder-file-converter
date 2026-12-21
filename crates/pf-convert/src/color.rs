//! Renk profili: gömülü ICC profili sRGB değilse pikseller sRGB'ye çevrilir.
//!
//! Çıktılar her zaman sRGB yazılır; böylece profili okumayan görüntüleyicilerde de renkler
//! doğru görünür. Profili atıp pikselleri olduğu gibi bırakmak, iPhone fotoğraflarını
//! (Display P3) soluk, Adobe RGB fotoğrafları donuk gösterirdi.

use image::DynamicImage;
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

/// Profil sRGB'den (ya da yokluğundan) farklıysa `true`.
pub(crate) fn needs_conversion(icc: Option<&[u8]>) -> bool {
    icc.and_then(|b| ColorProfile::new_from_slice(b).ok())
        .is_some_and(|p| p.color_space == DataColorSpace::Rgb && !is_srgb(&p))
}

/// Ana renklerin (colorant) sRGB'ninkilerle aynı olması yeterli kabul edilir: kameraların
/// gömdüğü "sRGB IEC61966-2.1" kopyaları ton eğrisinde küçük farklar taşısa da aynı uzaydır.
fn is_srgb(p: &ColorProfile) -> bool {
    let s = ColorProfile::new_srgb();
    let close = |a: moxcms::Xyzd, b: moxcms::Xyzd| {
        (a.x - b.x).abs() < 0.003 && (a.y - b.y).abs() < 0.003 && (a.z - b.z).abs() < 0.003
    };
    close(p.red_colorant, s.red_colorant)
        && close(p.green_colorant, s.green_colorant)
        && close(p.blue_colorant, s.blue_colorant)
}

/// Gerekirse sRGB'ye çevirir. Okunamayan ya da desteklenmeyen profil yok sayılır (resim
/// olduğu gibi kalır); dönüşüm yüzünden dönüştürme başarısız olmaz.
pub(crate) fn to_srgb(img: DynamicImage, icc: Option<&[u8]>) -> DynamicImage {
    match icc.and_then(|b| ColorProfile::new_from_slice(b).ok()) {
        Some(src) => profile_to_srgb(img, &src),
        None => img,
    }
}

/// H.273 (CICP) renk ana değerlerinin profili; sRGB/BT.709 ve belirtilmemiş için `None`.
/// Ton eğrisi standart dinamik aralık (SDR) varsayılır; HDR dosyalar `tonemap` ile ayrıca işlenir.
pub(crate) fn cicp_profile(primaries: u16) -> Option<ColorProfile> {
    match primaries {
        9 => Some(ColorProfile::new_bt2020()),
        11 => Some(ColorProfile::new_dci_p3()),
        12 => Some(ColorProfile::new_display_p3()),
        _ => None,
    }
}

/// 8 bitten derin resimler (10/12/16 bit AVIF, HEIC, JXL) 16 bit dönüştürülür ve 16 bit kalır;
/// 8 bit resimler eskisi gibi 8 bit dönüştürülür.
pub(crate) fn profile_to_srgb(img: DynamicImage, src: &ColorProfile) -> DynamicImage {
    if src.color_space != DataColorSpace::Rgb || is_srgb(src) {
        return img;
    }
    let dst = ColorProfile::new_srgb();
    let opts = TransformOptions::default();
    let deep = matches!(
        img,
        DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
            | DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
            | DynamicImage::ImageRgb32F(_)
            | DynamicImage::ImageRgba32F(_)
    );
    let alpha = img.color().has_alpha();
    let layout = if alpha { Layout::Rgba } else { Layout::Rgb };
    if deep {
        let Ok(t) = src.create_transform_16bit(layout, &dst, layout, opts) else {
            return img;
        };
        if alpha {
            let mut px = img.to_rgba16();
            let input = px.as_raw().clone();
            if t.transform(&input, &mut px).is_err() {
                return img;
            }
            DynamicImage::ImageRgba16(px)
        } else {
            let mut px = img.to_rgb16();
            let input = px.as_raw().clone();
            if t.transform(&input, &mut px).is_err() {
                return img;
            }
            DynamicImage::ImageRgb16(px)
        }
    } else if alpha {
        let mut px = img.to_rgba8();
        let Ok(t) = src.create_transform_8bit(Layout::Rgba, &dst, Layout::Rgba, opts) else {
            return img;
        };
        let input = px.as_raw().clone();
        if t.transform(&input, &mut px).is_err() {
            return img;
        }
        DynamicImage::ImageRgba8(px)
    } else {
        let mut px = img.to_rgb8();
        let Ok(t) = src.create_transform_8bit(Layout::Rgb, &dst, Layout::Rgb, opts) else {
            return img;
        };
        let input = px.as_raw().clone();
        if t.transform(&input, &mut px).is_err() {
            return img;
        }
        DynamicImage::ImageRgb8(px)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbImage;

    fn encoded(p: ColorProfile) -> Vec<u8> {
        p.encode().unwrap()
    }

    #[test]
    fn srgb_and_missing_profiles_are_left_alone() {
        assert!(!needs_conversion(None));
        assert!(!needs_conversion(Some(&encoded(ColorProfile::new_srgb()))));
        assert!(!needs_conversion(Some(b"bozuk profil")));
        assert!(needs_conversion(Some(&encoded(
            ColorProfile::new_display_p3()
        ))));
        assert!(needs_conversion(Some(&encoded(
            ColorProfile::new_adobe_rgb()
        ))));
    }

    #[test]
    fn display_p3_is_converted() {
        let p3 = encoded(ColorProfile::new_display_p3());
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(1, 1, image::Rgb([200, 100, 50])));
        let out = to_srgb(img, Some(&p3)).to_rgb8();
        let [r, g, b] = out.get_pixel(0, 0).0;
        // P3'teki bu turuncu sRGB'de daha doygun kırmızı, daha az yeşil ve mavi olur.
        assert!(r > 210 && g < 100 && b < 45, "{r} {g} {b}");
    }

    #[test]
    fn sixteen_bit_stays_sixteen_bit_and_agrees_with_eight_bit() {
        let p3 = encoded(ColorProfile::new_display_p3());
        let img = DynamicImage::ImageRgb16(image::ImageBuffer::from_pixel(
            1,
            1,
            image::Rgb([200 * 257, 100 * 257, 50 * 257]),
        ));
        let out = to_srgb(img, Some(&p3));
        assert!(matches!(out, DynamicImage::ImageRgb16(_)));
        let [r, g, b] = out.to_rgb8().get_pixel(0, 0).0;
        let eight = to_srgb(
            DynamicImage::ImageRgb8(RgbImage::from_pixel(1, 1, image::Rgb([200, 100, 50]))),
            Some(&p3),
        )
        .to_rgb8();
        let [r8, g8, b8] = eight.get_pixel(0, 0).0;
        assert!(r.abs_diff(r8) <= 1 && g.abs_diff(g8) <= 1 && b.abs_diff(b8) <= 1);
    }

    #[test]
    fn alpha_survives_conversion() {
        let p3 = encoded(ColorProfile::new_display_p3());
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            1,
            1,
            image::Rgba([10, 20, 30, 77]),
        ));
        assert_eq!(to_srgb(img, Some(&p3)).to_rgba8().get_pixel(0, 0).0[3], 77);
    }
}
