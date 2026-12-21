//! Küçültmenin kodlayıcıları: kalite ayarlı JPEG/WebP/AVIF, kayıpsız PNG ve 256 renkli PNG.

use std::time::Duration;

use image::codecs::avif::AvifEncoder;
use image::{DynamicImage, ImageEncoder, ImageFormat, RgbaImage};
use pf_core::Format;

use crate::{avif, ConvertError};

/// WebP biçiminin kenar sınırı.
pub(super) const WEBP_MAX_SIDE: u32 = 16383;

/// Kalite ayarlı kodlayıcının ayarları. Bir ölçekteki bütün denemeler (örnek ve tam resim)
/// aynı ayarla yapılır; yoksa örnekten yapılan boyut tahmini tutmaz.
#[derive(Clone, Copy)]
pub(super) struct Lossy<'a> {
    pub exif: Option<&'a [u8]>,
    pub format: Format,
    /// AVIF hız ayarı (rav1e: 1 yavaş/küçük … 10 hızlı/büyük).
    avif_speed: u8,
}

impl<'a> Lossy<'a> {
    /// `pixels`: o ölçekteki tam resmin piksel sayısı.
    pub(super) fn new(format: Format, pixels: u64) -> Self {
        // Ölçüm (11 MP fotoğraf, 16 çekirdek): hız 10 4,4 sn, hız 8 14 sn. Aynı SSIMULACRA2
        // puanında hız 9, hız 10'dan %15–20 küçük ama 1,5 kat yavaş. Büyük resimlerde süre
        // bütçesi için 10.
        let avif_speed = if pixels > 8_000_000 { 10 } else { 9 };
        Lossy {
            format,
            avif_speed,
            exif: None,
        }
    }

    pub(super) fn encode(&self, img: &DynamicImage, q: u8) -> Result<Vec<u8>, ConvertError> {
        match self.format {
            Format::Jpeg => jpeg(img, q),
            Format::Webp => webp(img, q),
            Format::Avif => avif_encode(img, q, self.avif_speed, self.exif),
            _ => Err(ConvertError::Unsupported),
        }
    }
}

fn jpeg(img: &DynamicImage, q: u8) -> Result<Vec<u8>, ConvertError> {
    let gray;
    let rgb;
    let (space, data) = match img {
        DynamicImage::ImageLuma8(g) => (mozjpeg::ColorSpace::JCS_GRAYSCALE, g.as_raw()),
        DynamicImage::ImageLumaA8(_) => {
            gray = img.to_luma8();
            (mozjpeg::ColorSpace::JCS_GRAYSCALE, gray.as_raw())
        }
        DynamicImage::ImageRgb8(i) => (mozjpeg::ColorSpace::JCS_RGB, i.as_raw()),
        _ => {
            rgb = img.to_rgb8();
            (mozjpeg::ColorSpace::JCS_RGB, rgb.as_raw())
        }
    };
    let (w, h) = (img.width() as usize, img.height() as usize);
    // mozjpeg hataları yığını çözerek bildirir; paketin belgesi her çağrının
    // `catch_unwind` içinde yapılmasını ister.
    let r = std::panic::catch_unwind(|| -> std::io::Result<Vec<u8>> {
        let mut c = mozjpeg::Compress::new(space);
        c.set_size(w, h);
        // Varsayılanlar mozjpeg'in en iyi sıkıştırması: aşamalı tarama, kafes (trellis)
        // nicemleme, en iyileştirilmiş Huffman tabloları, 4:2:0. Yüksek kalitede renk
        // çözünürlüğü yarıya indirilmez (libjpeg-turbo ve jpeg-encoder'daki gibi 90 ve üstü):
        // aksi hâlde kalite 100 bile renkli kenarlarda bulanık kalırdı.
        c.set_quality(f32::from(q));
        if q >= 90 && space == mozjpeg::ColorSpace::JCS_RGB {
            c.set_chroma_sampling_pixel_sizes((1, 1), (1, 1));
        }
        let mut s = c.start_compress(Vec::new())?;
        s.write_scanlines(data)?;
        s.finish()
    });
    match r {
        Ok(Ok(bytes)) => Ok(bytes),
        _ => Err(ConvertError::Encode),
    }
}

fn webp(img: &DynamicImage, q: u8) -> Result<Vec<u8>, ConvertError> {
    let (w, h) = (img.width(), img.height());
    if w > WEBP_MAX_SIDE || h > WEBP_MAX_SIDE {
        return Err(ConvertError::TooLarge);
    }
    let mem = if img.color().has_alpha() {
        let rgba = img.to_rgba8();
        webp::Encoder::from_rgba(rgba.as_raw(), w, h).encode(f32::from(q))
    } else {
        let rgb = img.to_rgb8();
        webp::Encoder::from_rgb(rgb.as_raw(), w, h).encode(f32::from(q))
    };
    if mem.is_empty() {
        return Err(ConvertError::Encode);
    }
    Ok(mem.to_vec())
}

fn avif_encode(
    img: &DynamicImage,
    q: u8,
    speed: u8,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>, ConvertError> {
    let (bytes, ty) = if img.color().has_alpha() {
        (img.to_rgba8().into_raw(), image::ExtendedColorType::Rgba8)
    } else {
        (img.to_rgb8().into_raw(), image::ExtendedColorType::Rgb8)
    };
    let mut out = Vec::new();
    let mut enc = AvifEncoder::new_with_speed_quality(&mut out, speed, q);
    if let Some(e) = exif {
        enc.set_exif_metadata(e.to_vec())
            .map_err(|_| ConvertError::Encode)?;
    }
    enc.write_image(&bytes, img.width(), img.height(), ty)
        .map_err(|_| ConvertError::Encode)?;
    Ok(out)
}

/// Kendi kodladığımız bir sonucu ölçmek için geri çözer.
pub(super) fn decode(bytes: &[u8], format: Format) -> Result<DynamicImage, ConvertError> {
    let f = match format {
        Format::Avif => return avif::decode(bytes),
        Format::Jpeg => ImageFormat::Jpeg,
        Format::Webp => ImageFormat::WebP,
        Format::Png => ImageFormat::Png,
        _ => return Err(ConvertError::Unsupported),
    };
    image::load_from_memory_with_format(bytes, f).map_err(|_| ConvertError::Decode)
}

/// PNG sıkıştırma çabası.
#[derive(Clone, Copy)]
pub(super) struct Png {
    preset: u8,
}

impl Png {
    /// Ölçüm (16 çekirdek): oxipng'nin varsayılanı (ön ayar 2) 8 MP'de 1,5 sn, 36 MP'de
    /// 18 sn. Büyük resimlerde daha az süzgeç deneyen ön ayar 1 kullanılır.
    pub(super) fn new(pixels: u64) -> Png {
        Png {
            preset: if pixels > 4_000_000 { 1 } else { 2 },
        }
    }

    /// Kayıpsız PNG. oxipng renk türünü, bit derinliğini ve paleti kendisi küçültür
    /// (ör. az renkli bir ekran görüntüsü kayıpsız olarak paletli olur).
    pub(super) fn lossless(
        &self,
        img: &DynamicImage,
        timeout: Duration,
    ) -> Result<Vec<u8>, ConvertError> {
        use oxipng::{BitDepth, ColorType};
        use DynamicImage::*;
        let rgb = ColorType::RGB {
            transparent_color: None,
        };
        let gray = ColorType::Grayscale {
            transparent_shade: None,
        };
        let (ct, depth, data) = match img {
            ImageLuma8(i) => (gray, BitDepth::Eight, i.as_raw().clone()),
            ImageLumaA8(i) => (
                ColorType::GrayscaleAlpha,
                BitDepth::Eight,
                i.as_raw().clone(),
            ),
            ImageRgb8(i) => (rgb, BitDepth::Eight, i.as_raw().clone()),
            ImageRgba8(i) => (ColorType::RGBA, BitDepth::Eight, i.as_raw().clone()),
            // PNG'de 16 bitlik örnekler büyük sonlu (big-endian) yazılır.
            ImageLuma16(i) => (gray, BitDepth::Sixteen, be(i.as_raw())),
            ImageLumaA16(i) => (ColorType::GrayscaleAlpha, BitDepth::Sixteen, be(i.as_raw())),
            ImageRgb16(i) => (rgb, BitDepth::Sixteen, be(i.as_raw())),
            ImageRgba16(i) => (ColorType::RGBA, BitDepth::Sixteen, be(i.as_raw())),
            _ => (ColorType::RGBA, BitDepth::Eight, img.to_rgba8().into_raw()),
        };
        let raw = oxipng::RawImage::new(img.width(), img.height(), ct, depth, data)
            .map_err(|_| ConvertError::Encode)?;
        raw.create_optimized_png(&self.options(timeout))
            .map_err(|_| ConvertError::Encode)
    }

    /// Paletli PNG (`palette` ile üretilmiş).
    pub(super) fn indexed(
        &self,
        q: &Quantized,
        timeout: Duration,
    ) -> Result<Vec<u8>, ConvertError> {
        let palette = q
            .palette
            .iter()
            .map(|c| oxipng::RGBA8::new(c[0], c[1], c[2], c[3]))
            .collect();
        let raw = oxipng::RawImage::new(
            q.width,
            q.height,
            oxipng::ColorType::Indexed { palette },
            oxipng::BitDepth::Eight,
            q.indices.clone(),
        )
        .map_err(|_| ConvertError::Encode)?;
        raw.create_optimized_png(&self.options(timeout))
            .map_err(|_| ConvertError::Encode)
    }

    fn options(&self, timeout: Duration) -> oxipng::Options {
        let mut o = oxipng::Options::from_preset(self.preset);
        o.strip = oxipng::StripChunks::All;
        // Tamamen saydam piksellerin (görünmeyen) rengi sıkıştırmaya uygun seçilir.
        o.optimize_alpha = true;
        // Süre dolunca oxipng o ana kadarki en iyi sonucu verir.
        o.timeout = Some(timeout.max(Duration::from_millis(500)));
        o
    }
}

fn be(samples: &[u16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_be_bytes()).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Alpha {
    /// Saydamlık kanalı yok ya da her piksel tam opak.
    Opaque,
    /// Yalnızca tam saydam ve tam opak pikseller (ör. dekupe simge).
    Binary,
    /// Yarı saydam pikseller var (yumuşak kenar, gölge).
    Partial,
}

pub(super) fn alpha_kind(img: &DynamicImage) -> Alpha {
    use DynamicImage::*;
    match img {
        ImageLumaA8(i) => classify(i.pixels().map(|p| p[1]), 255),
        ImageRgba8(i) => classify(i.pixels().map(|p| p[3]), 255),
        ImageLumaA16(i) => classify(i.pixels().map(|p| p[1]), u16::MAX),
        ImageRgba16(i) => classify(i.pixels().map(|p| p[3]), u16::MAX),
        _ if img.color().has_alpha() => classify(img.to_rgba8().pixels().map(|p| p[3]), 255),
        _ => Alpha::Opaque,
    }
}

fn classify<T: PartialEq + Default>(alphas: impl Iterator<Item = T>, opaque: T) -> Alpha {
    let mut kind = Alpha::Opaque;
    for a in alphas {
        if a == opaque {
            continue;
        }
        if a != T::default() {
            return Alpha::Partial;
        }
        kind = Alpha::Binary;
    }
    kind
}

/// Bütün piksellerin R=G=B olup olmadığı (`ch` = 3 ya da 4 kanal).
pub(super) fn all_gray(raw: &[u8], ch: usize) -> bool {
    raw.chunks_exact(ch).all(|p| p[0] == p[1] && p[1] == p[2])
}

/// En çok 256 renge indirilmiş resim.
pub(super) struct Quantized {
    width: u32,
    height: u32,
    palette: Vec<[u8; 4]>,
    indices: Vec<u8>,
}

impl Quantized {
    /// Ölçmek için resmin paletli hâli.
    pub(super) fn preview(&self) -> DynamicImage {
        let mut out = RgbaImage::new(self.width, self.height);
        for (px, &i) in out.pixels_mut().zip(&self.indices) {
            px.0 = self.palette[usize::from(i)];
        }
        if self.palette.iter().all(|c| c[3] == 255) {
            DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(out).to_rgb8())
        } else {
            DynamicImage::ImageRgba8(out)
        }
    }
}

/// Resmi 256 renge indirir (Floyd–Steinberg titreşimiyle).
///
/// Ölçüm (4 gerçek resim, SSIMULACRA2 / boyut): quantette'in k-ortalamalar yöntemi her
/// resimde en yüksek puanı verdi (71–89); exoquant 61–81, NeuQuant (color_quant) 53–75.
/// Renk sayısını 128 ya da 64'e indirmek puanı 6–15 düşürüp boyutu yalnızca %10–30
/// küçülttü; bu yüzden 256'nın altına inilmez, gerekirse çözünürlük küçültülür.
///
/// quantette saydamlık bilmez:
/// - Yalnızca tam saydam/tam opak pikselli resimde RGB 255 renge indirilir, saydam
///   piksellere ayrı bir saydam palet girişi verilir.
/// - Yarı saydam resimde RGBA'yı bilen exoquant kullanılır (daha yavaş, biraz daha kötü).
pub(super) fn palette(img: &DynamicImage) -> Result<Quantized, ConvertError> {
    let (width, height) = (img.width(), img.height());
    let (palette, indices) = match alpha_kind(img) {
        Alpha::Opaque => quantette_rgb(img, 256, None)?,
        Alpha::Binary => {
            let rgba = img.to_rgba8();
            let clear: Vec<bool> = rgba.pixels().map(|p| p[3] == 0).collect();
            quantette_rgb(img, 255, Some(&clear))?
        }
        Alpha::Partial => exoquant_rgba(img),
    };
    Ok(Quantized {
        width,
        height,
        palette,
        indices,
    })
}

type Indexed = (Vec<[u8; 4]>, Vec<u8>);

fn quantette_rgb(
    img: &DynamicImage,
    colors: u16,
    clear: Option<&[bool]>,
) -> Result<Indexed, ConvertError> {
    use quantette::{ImageRef, PaletteSize, Pipeline, QuantizeMethod};
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let pixels: &[quantette::deps::palette::Srgb<u8>] =
        quantette::deps::palette::cast::from_component_slice(rgb.as_raw());
    let image = ImageRef::new(w, h, pixels).map_err(|_| ConvertError::Encode)?;
    let size = PaletteSize::try_from(colors).map_err(|_| ConvertError::Encode)?;
    let indexed = Pipeline::new()
        .palette_size(size)
        .quantize_method(QuantizeMethod::kmeans())
        .parallel(true)
        .input_image(image)
        .output_srgb8_indexed_image();
    let (pal, idx) = indexed.into_parts();
    if idx.len() != (w as usize) * (h as usize) || pal.is_empty() {
        return Err(ConvertError::Encode);
    }
    let mut palette: Vec<[u8; 4]> = pal.iter().map(|c| [c.red, c.green, c.blue, 255]).collect();
    let mut indices: Vec<u8> = idx;
    if let Some(clear) = clear {
        let t = palette.len() as u8;
        palette.push([0, 0, 0, 0]);
        for (i, &c) in indices.iter_mut().zip(clear) {
            if c {
                *i = t;
            }
        }
    }
    Ok((palette, indices))
}

fn exoquant_rgba(img: &DynamicImage) -> Indexed {
    use exoquant::{convert_to_indexed, ditherer, optimizer, Color};
    let rgba = img.to_rgba8();
    let px: Vec<Color> = rgba
        .pixels()
        .map(|p| Color::new(p[0], p[1], p[2], p[3]))
        .collect();
    let (pal, idx) = convert_to_indexed(
        &px,
        rgba.width() as usize,
        256,
        &optimizer::None,
        &ditherer::FloydSteinberg::new(),
    );
    (pal.iter().map(|c| [c.r, c.g, c.b, c.a]).collect(), idx)
}

/// Kayıplı biçimin denenen kalite aralığı.
pub(super) const Q_MIN: u8 = 10;
pub(super) const Q_MAX: u8 = 100;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_kinds() {
        let mut img = RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]));
        assert_eq!(
            alpha_kind(&DynamicImage::ImageRgba8(img.clone())),
            Alpha::Opaque
        );
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        assert_eq!(
            alpha_kind(&DynamicImage::ImageRgba8(img.clone())),
            Alpha::Binary
        );
        img.put_pixel(1, 0, image::Rgba([0, 0, 0, 128]));
        img.put_pixel(2, 0, image::Rgba([0, 0, 0, 0]));
        assert_eq!(alpha_kind(&DynamicImage::ImageRgba8(img)), Alpha::Partial);
    }

    #[test]
    fn palette_keeps_transparency() {
        let img = RgbaImage::from_fn(32, 32, |x, y| {
            if x < 16 {
                image::Rgba([(x * 8) as u8, (y * 8) as u8, 100, 255])
            } else {
                image::Rgba([0, 0, 0, 0])
            }
        });
        let q = palette(&DynamicImage::ImageRgba8(img)).unwrap();
        assert!(q.palette.len() <= 256);
        let p = q.preview().to_rgba8();
        assert_eq!(p.get_pixel(20, 5)[3], 0);
        assert_eq!(p.get_pixel(3, 5)[3], 255);
    }

    #[test]
    fn mozjpeg_grayscale_and_rgb() {
        let g = DynamicImage::ImageLuma8(image::GrayImage::from_fn(40, 30, |x, _| {
            image::Luma([(x * 6) as u8])
        }));
        let j = jpeg(&g, 80).unwrap();
        assert_eq!(decode(&j, Format::Jpeg).unwrap().width(), 40);
        let c = DynamicImage::ImageRgb8(g.to_rgb8());
        assert!(jpeg(&c, 80).is_ok());
    }
}
