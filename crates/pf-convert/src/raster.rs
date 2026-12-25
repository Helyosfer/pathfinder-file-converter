//! Bitmap resimleri okuma ve yazma.

use std::io::Cursor;
use std::path::Path;

use image::codecs::{
    avif::AvifEncoder, bmp::BmpEncoder, gif::GifEncoder, ico::IcoEncoder, jpeg::JpegEncoder,
    png::PngEncoder, tiff::TiffEncoder,
};
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageReader, Limits, RgbImage, RgbaImage};
use pf_core::Format;

use crate::{avif, color, heic, jxl, metadata, motion, ConvertError, Options};

/// Çözülmüş resim için ayrılabilecek en çok bellek. Bunu aşan resimler (ör. 16000×16000 RGBA)
/// makineyi kilitlemek yerine "çok büyük" hatası verir.
pub(crate) const MAX_ALLOC: u64 = 1536 * 1024 * 1024;
/// WebP biçiminin kenar sınırı.
const WEBP_MAX_SIDE: u32 = 16383;
/// ICO biçiminin kenar sınırı.
const ICO_MAX_SIDE: u32 = 256;

pub(crate) struct Loaded {
    pub image: DynamicImage,
    /// Kaynak, yeniden kodlamadan PDF'e gömülebilecek bir JPEG ise yalnızca görüntü verisi
    /// ([`picture_only`]).
    pub jpeg: Option<JpegPassthrough>,
    /// Kaynak kayıplı bir fotoğraf biçimi (JPEG, HEIC): PDF'te yeniden kodlanması gerekirse
    /// kayıpsız değil JPEG olarak gömülür.
    pub photo: bool,
    /// Kaynağın EXIF'i, yalnızca metadata korunacaksa ([`crate::metadata::prepare`]: yön 1).
    pub exif: Option<Vec<u8>>,
    /// Kaynak hareketli; `image` onun ilk karesidir.
    pub animated: bool,
}

impl Loaded {
    /// Yalnızca pikseller: kayıpsız gömülür ve yazılır.
    pub(crate) fn plain(image: DynamicImage) -> Self {
        Loaded {
            image,
            jpeg: None,
            photo: false,
            exif: None,
            animated: false,
        }
    }
}

pub(crate) struct JpegPassthrough {
    pub bytes: Vec<u8>,
    pub gray: bool,
}

/// Resmi okur, yönünü düzeltir ve renklerini sRGB'ye getirir. `keep_metadata` yoksa EXIF
/// okunmaz ve PDF'e gömülecek JPEG'den de atılır.
pub(crate) fn load(path: &Path, from: Format, keep_metadata: bool) -> Result<Loaded, ConvertError> {
    let bytes = std::fs::read(path).map_err(|e| ConvertError::from_read(&e))?;
    let animated = motion::animated(&bytes, from);
    let heif_exif = || {
        if keep_metadata {
            metadata::heif(&bytes)
        } else {
            None
        }
    };
    if from == Format::Avif {
        return Ok(Loaded {
            exif: heif_exif(),
            animated,
            ..Loaded::plain(avif::decode(&bytes)?)
        });
    }
    if from == Format::Jxl {
        let (image, exif, animated) = jxl::decode(&bytes, keep_metadata)?;
        return Ok(Loaded {
            exif,
            animated,
            ..Loaded::plain(image)
        });
    }
    if from == Format::Heic {
        let d = heic::decode(&bytes)?;
        return Ok(Loaded {
            photo: true,
            exif: heif_exif(),
            animated,
            ..Loaded::plain(color::to_srgb(d.image, d.icc.as_deref()))
        });
    }

    let d = decode_with(&bytes, keep_metadata)?;
    // Profili sRGB olmayan JPEG yeniden kodlanır: PDF'e olduğu gibi gömülse renkleri kayardı.
    let jpeg = (from == Format::Jpeg && d.as_stored)
        .then(|| jpeg_components(&bytes))
        .flatten()
        .and_then(|n| match n {
            1 => Some(true),
            3 => Some(false),
            // CMYK (4 bileşen) PDF'te ayrıca renk dönüşümü ister; yeniden kodlanır.
            _ => None,
        })
        .and_then(|gray| {
            // Metadata korunacaksa JPEG PDF'e olduğu gibi gömülür; yoksa yalnızca görüntü verisi.
            if keep_metadata {
                return Some(JpegPassthrough { bytes, gray });
            }
            picture_only(&bytes).map(|bytes| JpegPassthrough { bytes, gray })
        });
    Ok(Loaded {
        image: d.image,
        jpeg,
        photo: from == Format::Jpeg,
        exif: d.exif,
        animated,
    })
}

/// `image`'in çözdüğü resim, yönü ve renkleri düzeltilmiş.
struct Decoded {
    image: DynamicImage,
    exif: Option<Vec<u8>>,
    /// Ne döndürüldü ne rengi çevrildi.
    as_stored: bool,
}

/// [`load`]'un `image` ile çözülen biçimlerdeki pikselleri.
pub(crate) fn decode_bytes(bytes: &[u8]) -> Result<DynamicImage, ConvertError> {
    decode_with(bytes, false).map(|d| d.image)
}

fn decode_with(bytes: &[u8], keep_metadata: bool) -> Result<Decoded, ConvertError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ConvertError::Read)?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(map_decode)?;
    // Yukarıdaki sınır yalnız çözücünün kendi arabelleklerini bağlar; çözülen resmin boyuna burada bakılır.
    if decoder.total_bytes() > MAX_ALLOC {
        return Err(ConvertError::TooLarge);
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten();
    let exif = if keep_metadata {
        decoder
            .exif_metadata()
            .ok()
            .flatten()
            .and_then(metadata::prepare)
    } else {
        None
    };
    let mut image = DynamicImage::from_decoder(decoder).map_err(map_decode)?;
    image.apply_orientation(orientation);
    let wide_gamut = color::needs_conversion(icc.as_deref());
    Ok(Decoded {
        image: color::to_srgb(image, icc.as_deref()),
        exif,
        as_stored: orientation == Orientation::NoTransforms && !wide_gamut,
    })
}

/// JPEG'den yalnızca resmi çözmek için gerekenler: tablolar, çerçeve ve tarama başlıkları,
/// sıkıştırılmış veri ve Adobe (APP14) renk dönüşümü işareti. EXIF (konum, cihaz, tarih,
/// küçük resim), XMP, ICC, üretici bölümleri, yorumlar ve görüntü bittikten (EOI) sonraki her
/// şey (Samsung eki, MPF ile eklenen HDR kazanç haritası, sıfır dolgu) atılır; sıkıştırılmış
/// veri bayt bayt korunur. Yapısı tanınmayan dosyada `None` (resim yeniden kodlanır).
pub(crate) fn picture_only(b: &[u8]) -> Option<Vec<u8>> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut out = vec![0xFF, 0xD8];
    let mut i = 2;
    loop {
        // İşaretten önceki doldurma baytları (FF FF …).
        while b.get(i) == Some(&0xFF) && b.get(i + 1) == Some(&0xFF) {
            i += 1;
        }
        if *b.get(i)? != 0xFF {
            return None;
        }
        let marker = *b.get(i + 1)?;
        match marker {
            0xD9 => {
                out.extend_from_slice(&[0xFF, 0xD9]);
                return Some(out);
            }
            // Uzunluksuz işaretler tarama verisi dışında görülmez.
            0x01 | 0xD0..=0xD8 => return None,
            _ => {}
        }
        let len = usize::from(u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]));
        if len < 2 {
            return None;
        }
        let end = i + 2 + len;
        let segment = b.get(i..end)?;
        let keep = match marker {
            0xEE => segment.get(4..9) == Some(b"Adobe".as_slice()),
            0xE0..=0xEF | 0xFE => false,
            _ => true,
        };
        if keep {
            out.extend_from_slice(segment);
        }
        i = end;
        if marker == 0xDA {
            // Sıkıştırılmış veri, RST ya da FF 00 olmayan ilk işarete dek sürer.
            let start = i;
            loop {
                let ff = i + b.get(i..)?.iter().position(|&x| x == 0xFF)?;
                match *b.get(ff + 1)? {
                    0x00 | 0xD0..=0xD7 => i = ff + 2,
                    0xFF => i = ff + 1,
                    _ => {
                        i = ff;
                        break;
                    }
                }
            }
            out.extend_from_slice(&b[start..i]);
        }
    }
}

fn map_decode(e: image::ImageError) -> ConvertError {
    match e {
        image::ImageError::Limits(_) => ConvertError::TooLarge,
        // Dosya belleğe okunmuş olduğundan çözücünün G/Ç hatası kesik ya da bozuk veri demektir.
        _ => ConvertError::Decode,
    }
}

/// JPEG'in çerçeve başlığındaki (SOF) bileşen sayısı.
fn jpeg_components(b: &[u8]) -> Option<u8> {
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let marker = b[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        let is_sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_sof {
            return b.get(i + 9).copied();
        }
        if marker == 0xDA {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// `exif`: çıktıya yazılacak EXIF (yalnızca kullanıcı metadata'yı korumak isterse); JPEG,
/// PNG, WebP ve AVIF'e yazılır, diğer biçimlerde atlanır.
pub(crate) fn encode(
    img: &DynamicImage,
    to: Format,
    opts: &Options,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>, ConvertError> {
    let mut out = Vec::new();
    let w = img.width();
    let h = img.height();
    let enc_err = |_| ConvertError::Encode;
    match to {
        Format::Png => {
            // Kopya yalnızca kayan noktalı resimde: 48 MP 16 bitlik resimde 288 MB'lık gereksiz
            // bir kopya tepe belleği büyütüyordu.
            let converted;
            let img = match img {
                DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
                    converted = DynamicImage::ImageRgba8(img.to_rgba8());
                    &converted
                }
                _ => img,
            };
            PngEncoder::new(&mut out)
                .write_image(img.as_bytes(), w, h, img.color().into())
                .map_err(enc_err)?;
        }
        Format::Jpeg => {
            let rgb = flatten_on_white(img);
            JpegEncoder::new_with_quality(&mut out, opts.jpeg_quality)
                .write_image(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8)
                .map_err(enc_err)?;
        }
        Format::Webp => {
            if w > WEBP_MAX_SIDE || h > WEBP_MAX_SIDE {
                return Err(ConvertError::TooLarge);
            }
            let mem = if img.color().has_alpha() {
                let rgba = img.to_rgba8();
                webp::Encoder::from_rgba(rgba.as_raw(), w, h).encode(opts.webp_quality)
            } else {
                let rgb = img.to_rgb8();
                webp::Encoder::from_rgb(rgb.as_raw(), w, h).encode(opts.webp_quality)
            };
            if mem.is_empty() {
                return Err(ConvertError::Encode);
            }
            out.extend_from_slice(&mem);
        }
        Format::Gif => {
            let rgba = img.to_rgba8();
            GifEncoder::new(&mut out)
                .encode(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
                .map_err(enc_err)?;
        }
        Format::Bmp => {
            let (bytes, ty) = rgb_or_rgba(img);
            BmpEncoder::new(&mut out)
                .write_image(&bytes, w, h, ty)
                .map_err(enc_err)?;
        }
        Format::Tiff => {
            let (bytes, ty) = rgb_or_rgba(img);
            TiffEncoder::new(Cursor::new(&mut out))
                .write_image(&bytes, w, h, ty)
                .map_err(enc_err)?;
        }
        Format::Ico => {
            let icon = if w > ICO_MAX_SIDE || h > ICO_MAX_SIDE {
                img.resize(ICO_MAX_SIDE, ICO_MAX_SIDE, FilterType::Lanczos3)
            } else {
                img.clone()
            };
            let rgba = icon.to_rgba8();
            IcoEncoder::new(&mut out)
                .write_image(
                    rgba.as_raw(),
                    rgba.width(),
                    rgba.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .map_err(enc_err)?;
        }
        Format::Avif => {
            let (bytes, ty) = rgb_or_rgba(img);
            let mut enc = AvifEncoder::new_with_speed_quality(&mut out, 6, opts.avif_quality);
            if let Some(e) = exif {
                enc.set_exif_metadata(e.to_vec())
                    .map_err(|_| ConvertError::Encode)?;
            }
            enc.write_image(&bytes, w, h, ty).map_err(enc_err)?;
            return Ok(out);
        }
        _ => return Err(ConvertError::Unsupported),
    }
    Ok(match exif {
        Some(e) => metadata::attach(out, to, e),
        None => out,
    })
}

fn rgb_or_rgba(img: &DynamicImage) -> (Vec<u8>, image::ExtendedColorType) {
    if img.color().has_alpha() {
        (img.to_rgba8().into_raw(), image::ExtendedColorType::Rgba8)
    } else {
        (img.to_rgb8().into_raw(), image::ExtendedColorType::Rgb8)
    }
}

/// Saydamlığı olmayan biçimler (JPEG) için saydam alanlar beyaz zemine oturtulur; aksi halde
/// saydam pikseller siyah çıkardı.
pub(crate) fn flatten_on_white(img: &DynamicImage) -> RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba: RgbaImage = img.to_rgba8();
    let mut rgb = RgbImage::new(rgba.width(), rgba.height());
    for (dst, src) in rgb.pixels_mut().zip(rgba.pixels()) {
        let a = u32::from(src[3]);
        for c in 0..3 {
            dst[c] = ((u32::from(src[c]) * a + 255 * (255 - a) + 127) / 255) as u8;
        }
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(marker: u8, body: &[u8]) -> Vec<u8> {
        let mut v = vec![0xFF, marker];
        v.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn picture_only_keeps_scans_and_drops_everything_else() {
        let adobe = seg(0xEE, b"Adobe\0\x64\0\0\0\0\x01");
        let tables = [
            seg(0xDB, &[0; 65]),
            seg(0xC2, &[8, 0, 1, 0, 1, 1, 1, 0x11, 0]),
        ];
        let sos = seg(0xDA, &[1, 1, 0, 0, 63, 0]);
        // Sıkıştırılmış veri: FF 00 (doldurma) ve RST işaretleri veri sayılır.
        let data1: &[u8] = &[0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56];
        let dht = seg(0xC4, &[0x10; 20]);
        let data2: &[u8] = &[0x78, 0xFF, 0xD7, 0x9A];

        let mut want = vec![0xFF, 0xD8];
        want.extend(&adobe);
        for t in &tables {
            want.extend(t);
        }
        want.extend(&sos);
        want.extend(data1);
        want.extend(&dht);
        want.extend(&sos);
        want.extend(data2);
        want.extend([0xFF, 0xFF, 0xD9]);

        let mut file = vec![0xFF, 0xD8];
        file.extend(seg(0xE0, b"JFIF\0\x01\x02\0\0\x01\0\x01\0\0"));
        file.extend(seg(0xE1, b"Exif\0\0GIZLI-KONUM"));
        file.extend(seg(0xE2, b"ICC_PROFILE\0\x01\x01GIZLI"));
        file.extend(seg(0xE1, b"http://ns.adobe.com/xap/1.0/\0GIZLI"));
        file.extend(&adobe);
        file.extend(seg(0xFE, b"GIZLI-YORUM"));
        for t in &tables {
            file.extend(t);
        }
        file.extend(seg(0xEB, b"GIZLI-URETICI"));
        file.extend(&sos);
        file.extend(data1);
        file.extend(&dht);
        file.extend(&sos);
        file.extend(data2);
        file.extend([0xFF, 0xFF, 0xD9]);
        // EOI'den sonra: ikinci resim (MPF kazanç haritası), üretici eki, sıfır dolgu.
        file.extend([0xFF, 0xD8, 0xFF, 0xD9]);
        file.extend(b"GIZLI-SEFT");
        file.extend([0; 1000]);

        assert_eq!(picture_only(&file).unwrap(), want);
    }

    #[test]
    fn picture_only_refuses_what_it_cannot_follow() {
        assert_eq!(picture_only(b"\x89PNG"), None);
        // Kesik: EOI yok.
        let mut cut = vec![0xFF, 0xD8];
        cut.extend(seg(0xDA, &[1, 1, 0, 0, 63, 0]));
        cut.extend([0x12, 0x34]);
        assert_eq!(picture_only(&cut), None);
        // Bölüm uzunluğu dosyadan taşıyor.
        assert_eq!(
            picture_only(&[0xFF, 0xD8, 0xFF, 0xE1, 0x40, 0x00, 1, 2]),
            None
        );
        // İşaret yerine veri.
        assert_eq!(picture_only(&[0xFF, 0xD8, 0x00, 0x00]), None);
    }

    /// Birkaç yüz bayttan 3,6 GB piksele açılan resim (60000×60000, 1 bit) belleğe açılmadan reddedilir.
    #[test]
    fn a_picture_bigger_than_the_memory_limit_is_refused() {
        fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let named = [kind, body].concat();
            let crc = named.iter().fold(!0u32, |mut c, b| {
                c ^= u32::from(*b);
                for _ in 0..8 {
                    c = c >> 1 ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
                }
                c
            });
            [
                &(body.len() as u32).to_be_bytes()[..],
                &named,
                &(!crc).to_be_bytes(),
            ]
            .concat()
        }
        let png = |side: u32| {
            let side = side.to_be_bytes();
            let head = [&side[..], &side, &[1, 0, 0, 0, 0]].concat();
            [
                b"\x89PNG\r\n\x1a\n".to_vec(),
                chunk(b"IHDR", &head),
                chunk(b"IDAT", &[0x78, 0x9C]),
                chunk(b"IEND", &[]),
            ]
            .concat()
        };
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("dev.png");
        let open = |side| {
            std::fs::write(&p, png(side)).unwrap();
            load(&p, Format::Png, false).err()
        };
        assert_eq!(open(60_000), Some(ConvertError::TooLarge));
        // Sınırın altındaki resim okunmaya çalışılır (bu dosyanın verisi eksiktir).
        assert_eq!(open(300), Some(ConvertError::Decode));
    }

    #[test]
    fn flatten_blends_with_white() {
        let mut img = RgbaImage::new(2, 1);
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        img.put_pixel(1, 0, image::Rgba([0, 0, 0, 255]));
        let rgb = flatten_on_white(&DynamicImage::ImageRgba8(img));
        assert_eq!(rgb.get_pixel(0, 0).0, [255, 255, 255]);
        assert_eq!(rgb.get_pixel(1, 0).0, [0, 0, 0]);
    }

    #[test]
    fn jpeg_component_count() {
        let mut out = Vec::new();
        let img = RgbImage::new(4, 4);
        JpegEncoder::new(&mut out)
            .write_image(img.as_raw(), 4, 4, image::ExtendedColorType::Rgb8)
            .unwrap();
        assert_eq!(jpeg_components(&out), Some(3));
        assert_eq!(jpeg_components(b"\xff\xd8\xff"), None);
        assert_eq!(jpeg_components(b"\xff\xd8garbage!"), None);
    }
}
