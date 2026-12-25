//! JPEG XL okuma.
//!
//! Çözme `jxl-oxide` (Wonwoo Choi; saf Rust, MIT/Apache) ile yapılır. Hem düz kod akışı
//! (`FF 0A`) hem ISO BMFF kapsayıcısı okunur. Renkler istenen sRGB'ye çözücünün içinde çevrilir:
//! XYB ve sayılarla tanımlı renk uzayları (Display P3, BT.2020 …) kendi dönüşümüyle, gömülü ICC
//! profili `image`'in de kullandığı moxcms ile. Yön (orientation) çözücü tarafından uygulanır.
//! Animasyonlu dosyada ilk kare alınır. HDR (PQ/HLG) dosyalar BT.2100 uzayında (ton eşlemesiz)
//! 16 bit çözülür ve AVIF/HEIC'teki gibi `tonemap` ile SDR sRGB'ye çevrilir.

use std::io::Cursor;

use image::{DynamicImage, ImageBuffer, Luma, LumaA, Rgb, Rgba};
use jxl_oxide::color::ColourSpace;
use jxl_oxide::{AllocTracker, EnumColourEncoding, HdrType, JxlImage, Moxcms, RenderingIntent};

use crate::raster::MAX_ALLOC;
use crate::tonemap::{self, Hdr, Transfer};
use crate::ConvertError;

/// Resim, istenirse EXIF'i, dosyada başka kareler de var mı.
pub(crate) fn decode(
    data: &[u8],
    keep: bool,
) -> Result<(DynamicImage, Option<Vec<u8>>, bool), ConvertError> {
    let mut jxl = JxlImage::builder()
        // Çözücünün iç tamponları için üst sınır: bozuk ya da kötü niyetli bir başlık makineyi
        // belleksiz bırakamasın.
        .alloc_tracker(AllocTracker::with_limit(MAX_ALLOC as usize))
        .read(Cursor::new(data))
        .map_err(|_| ConvertError::Decode)?;

    let exif = if keep {
        match jxl.aux_boxes().first_exif() {
            Ok(jxl_oxide::AuxBoxData::Data(raw)) => raw
                .payload()
                .get(raw.tiff_header_offset() as usize..)
                .and_then(|b| crate::metadata::prepare(b.to_vec())),
            _ => None,
        }
    } else {
        None
    };
    let hdr = jxl.hdr_type().map(|t| Hdr {
        transfer: match t {
            HdrType::Pq => Transfer::Pq,
            HdrType::Hlg => Transfer::Hlg,
        },
        // Aşağıda BT.2100 (BT.2020 ana renkleri) istenir.
        primaries: 9,
    });
    let meta = &jxl.image_header().metadata;
    // Çözücü her kanalı 32 bit kayan noktalı tutar (kanal başına 4 bayt); ara tamponlarla
    // birlikte en çok bunun yaklaşık iki katı kullanılır (48 MP RGB: ölçülen 1,26 GB).
    let channels = 3 + meta.ec_info.len() as u64;
    let px = u64::from(jxl.width()) * u64::from(jxl.height());
    if px == 0 {
        return Err(ConvertError::Decode);
    }
    // HDR'de 16 bitlik sinyal tamponu da çözücünün tamponlarıyla aynı anda bellektedir
    // (kanal başına 2 bayt daha; 48 MP PQ: ölçülen 1,40 GB).
    let per_px = channels * 8 + if hdr.is_some() { channels * 2 } else { 0 };
    if px.saturating_mul(per_px) > MAX_ALLOC {
        return Err(ConvertError::TooLarge);
    }
    // HDR'de ton eşleme bizde yapılır; çözücüden sinyal 16 bit istenir.
    let wide = meta.bit_depth.bits_per_sample() > 8 || hdr.is_some();
    let gray = meta.grayscale();

    jxl.set_cms(Moxcms);
    let intent = RenderingIntent::Relative;
    jxl.request_color_encoding(match hdr {
        // Hedef HDR olduğunda çözücü ton eşlemez; yalnızca BT.2020'ye çevirir.
        Some(h) => {
            let mut e = match h.transfer {
                Transfer::Pq => EnumColourEncoding::bt2100_pq(intent),
                Transfer::Hlg => EnumColourEncoding::bt2100_hlg(intent),
            };
            if gray {
                e.colour_space = ColourSpace::Grey;
            }
            e
        }
        None if gray => EnumColourEncoding::gray_srgb(intent),
        None => EnumColourEncoding::srgb(intent),
    });

    if jxl.num_loaded_keyframes() == 0 {
        // Kesik dosya: ilk kare bile tamam değil.
        return Err(ConvertError::Decode);
    }
    // Kesik dosyada yüklenen tek kare olabilir; başlık yine hareketli der.
    let animated = jxl.num_loaded_keyframes() > 1
        || !jxl.is_loading_done() && jxl.image_header().metadata.animation.is_some();
    let render = jxl.render_frame(0).map_err(|_| ConvertError::Decode)?;
    // Renk + saydamlık kanalları; siyah (CMYK) kanalı sRGB'ye çevrilirken renge katılmış olur.
    let mut stream = render.stream();
    let (w, h, ch) = (stream.width(), stream.height(), stream.channels());
    let len = (w as usize) * (h as usize) * (ch as usize);

    macro_rules! collect {
        ($t:ty, $px:ident, $variant:ident) => {{
            let mut buf = vec![<$t>::default(); len];
            if stream.write_to_buffer(&mut buf) != len {
                return Err(ConvertError::Decode);
            }
            ImageBuffer::<$px<$t>, Vec<$t>>::from_raw(w, h, buf)
                .map(DynamicImage::$variant)
                .ok_or(ConvertError::Decode)
        }};
    }
    let img = match (ch, wide) {
        (1, false) => collect!(u8, Luma, ImageLuma8),
        (2, false) => collect!(u8, LumaA, ImageLumaA8),
        (3, false) => collect!(u8, Rgb, ImageRgb8),
        (4, false) => collect!(u8, Rgba, ImageRgba8),
        (1, true) => collect!(u16, Luma, ImageLuma16),
        (2, true) => collect!(u16, LumaA, ImageLumaA16),
        (3, true) => collect!(u16, Rgb, ImageRgb16),
        (4, true) => collect!(u16, Rgba, ImageRgba16),
        _ => Err(ConvertError::Decode),
    }?;
    // Ton eşlemeden önce çözücünün tamponları bırakılır.
    drop(stream);
    drop(render);
    Ok((
        match hdr {
            Some(h) => tonemap::to_sdr(img, &h),
            None => img,
        },
        exif,
        animated,
    ))
}
