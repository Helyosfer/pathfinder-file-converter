//! Yeniden sıkıştırılabilecek resim nesneleri: seçme, piksellere açma ve JPEG olarak yeni akış.
//!
//! Kayıplı yeniden sıkıştırmaya yalnızca anlamı JPEG'de birebir korunabilen resimler girer:
//! - 8 ya da 16 bit, 1 (gri) ya da 3 (RGB) bileşenli renk uzayı: `DeviceGray`, `DeviceRGB`,
//!   `CalGray`, `CalRGB`, `ICCBased` (N = 1 ya da 3). Renk uzayı nesnesi aynen kalır; JPEG
//!   bileşen değerlerini taşır, renk anlamı değişmez (`Decode` dizisi de aynen kalır).
//! - Süzgeç: yok, Flate/LZW (öngörücülü de), tek başına DCT (JPEG) ya da JPX (JPEG 2000; renk
//!   uzayı sözlükte yoksa resmin kendi gri/RGB uzayı, ICC profilli JPX'e dokunulmaz).
//!   `Decode` dizili JPX'e dokunulmaz: standart JPX'te `Decode`'un yok sayılmasını ister, oysa
//!   poppler, MuPDF ve hayro onu uygular; JPEG'e çevrilince hangi görünümün korunacağı belirsiz.
//!
//! Dışarıda kalanlar (dokunulmaz ya da yalnızca kayıpsız adımdan geçer):
//! - İki renkli taramalar (1 bit, CCITT, JBIG2): zaten küçük; JPEG'e çevirmek büyütür ve
//!   harf kenarlarını bozar.
//! - Maskeler (`ImageMask`, başka resmin `SMask`/`Mask`'ı) ve maskeli resimler; renk anahtarlı maske (`Mask`
//!   dizisi: kayıplı sıkıştırmada tam renk eşleşmesi bozulur).
//! - Paletli (`Indexed`), CMYK, Lab, `Separation`/`DeviceN` renk uzayları; saydamlığı kendi
//!   içinde taşıyan JPX (`SMaskInData`).
//! - Küçük resimler (küçültme kazancı yok).

use std::collections::HashSet;

use image::DynamicImage;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use pf_core::Format;

use super::doc::MAX_STREAM;
use super::place::Placement;
use crate::compress::codec::Lossy;
use crate::ConvertError;

/// Bundan küçük resimlere dokunulmaz.
const MIN_PIXELS: u64 = 96 * 96;
const MIN_BYTES: usize = 8 * 1024;
/// Açılmış hâli bundan büyük resimlere dokunulmaz (bellek tavanı).
const MAX_DECODED: u64 = 320 * 1024 * 1024;

/// Kayıplı yeniden sıkıştırılabilecek bir resim.
pub(super) struct Img {
    pub id: ObjectId,
    pub width: u32,
    pub height: u32,
    pub gray: bool,
    /// Sayfadaki etkin çözünürlük (iki eksenden küçüğü); çizimi bulunamadıysa `None`
    /// (çözünürlüğü düşürülmez).
    pub dpi: Option<f64>,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// Tek başına DCT (JPEG).
    Dct,
    /// Süzgeçsiz ya da Flate/LZW; bileşen başına 8 ya da 16 bit.
    Raw { sixteen: bool },
    /// Tek başına JPX (JPEG 2000). `own_space`: sözlükte renk uzayı yok, resmin kendi gri/RGB
    /// uzayı geçerli; yeni akışa `DeviceGray`/`DeviceRGB` yazılır.
    Jpx { own_space: bool },
}

/// Belgedeki uygun resimleri bulur.
pub(super) fn find(
    doc: &Document,
    placed: &std::collections::HashMap<ObjectId, Placement>,
) -> Vec<Img> {
    let masks = mask_ids(doc);
    let mut out = Vec::new();
    for (&id, o) in &doc.objects {
        let Object::Stream(s) = o else { continue };
        if masks.contains(&id) {
            continue;
        }
        let Some(mut img) = eligible(doc, id, s) else {
            continue;
        };
        img.dpi = placed.get(&id).and_then(|p| dpi(&img, p));
        out.push(img);
    }
    out
}

fn dpi(img: &Img, p: &Placement) -> Option<f64> {
    if p.w_pt < 1.0 || p.h_pt < 1.0 {
        return None;
    }
    let x = f64::from(img.width) / (p.w_pt / 72.0);
    let y = f64::from(img.height) / (p.h_pt / 72.0);
    Some(x.min(y))
}

/// Başka resimlerin maskesi olarak kullanılan resimler.
fn mask_ids(doc: &Document) -> HashSet<ObjectId> {
    let mut out = HashSet::new();
    for o in doc.objects.values() {
        let Object::Stream(s) = o else { continue };
        for key in [&b"SMask"[..], b"Mask"] {
            if let Ok(id) = s.dict.get(key).and_then(Object::as_reference) {
                out.insert(id);
            }
        }
    }
    out
}

fn eligible(doc: &Document, id: ObjectId, s: &Stream) -> Option<Img> {
    let d = &s.dict;
    if d.get(b"Subtype").and_then(Object::as_name).ok()? != b"Image" {
        return None;
    }
    // Maskeli resim (`SMask` ya da `Mask` akışı) yeniden kodlanmaz: maskenin dışında kalan,
    // görünmeyen pikseller ("önemsiz" renkler; archive.org'un katmanlı taramalarında ön plan
    // katmanı böyledir) hem küçültmede hem JPEG bloklarında görünen kenar piksellerine karışır,
    // algısal ölçü ise görünmeyen pikselleri de sayar. Ölçüm: archive.org belgesinde ön plan
    // katmanı küçültülünce dağ dokusu belirgin biçimde koyulaştı. Ayrıca `Matte` aynı boyut ister.
    if d.has(b"SMask") || d.get(b"Mask").is_ok_and(|m| m.as_reference().is_ok()) {
        return None;
    }
    if d.get(b"ImageMask")
        .and_then(Object::as_bool)
        .unwrap_or(false)
        || d.get(b"Mask").is_ok_and(|m| m.as_array().is_ok())
        || d.has(b"F")
        || s.content.len() < MIN_BYTES
    {
        return None;
    }
    let width = u32::try_from(d.get(b"Width").and_then(Object::as_i64).ok()?).ok()?;
    let height = u32::try_from(d.get(b"Height").and_then(Object::as_i64).ok()?).ok()?;
    let pixels = u64::from(width) * u64::from(height);
    if pixels < MIN_PIXELS {
        return None;
    }
    let filters = filter_names(d)?;
    let jpx = matches!(filters.as_slice(), [f] if f == b"JPXDecode");
    let comps = match d.get(b"ColorSpace") {
        Ok(cs) => components(doc, cs)?,
        // JPX'in renk uzayı sözlükte olmayabilir: resmin kendi başlığından okunur.
        Err(_) if jpx => jpx_own_components(&s.content)?,
        Err(_) => return None,
    };
    if pixels * u64::from(comps) > MAX_DECODED {
        return None;
    }
    let bpc = d.get(b"BitsPerComponent").and_then(Object::as_i64).ok();
    let source = match filters.as_slice() {
        [f] if f == b"DCTDecode" || f == b"DCT" => {
            if bpc != Some(8) || !dct_ok(d, comps) {
                return None;
            }
            Source::Dct
        }
        _ if jpx => {
            if d.get(b"SMaskInData").and_then(Object::as_i64).unwrap_or(0) != 0 || d.has(b"Decode")
            {
                return None;
            }
            Source::Jpx {
                own_space: !d.has(b"ColorSpace"),
            }
        }
        _ if filters
            .iter()
            .all(|f| matches!(f.as_slice(), b"FlateDecode" | b"Fl" | b"LZWDecode" | b"LZW")) =>
        {
            match bpc {
                Some(8) => Source::Raw { sixteen: false },
                Some(16) => Source::Raw { sixteen: true },
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Img {
        id,
        width,
        height,
        gray: comps == 1,
        dpi: None,
        source,
    })
}

/// Süzgeç adları (yoksa boş).
/// Renk uzayı sözlükte olmayan JPX'in kendi uzayının bileşen sayısı: yalnızca gri ya da RGB,
/// saydamlıksız (ICC profilli ya da bilinmeyen uzaylara dokunulmaz).
fn jpx_own_components(data: &[u8]) -> Option<u8> {
    let img = hayro_jpeg2000::Image::new(data, &jpx_settings()).ok()?;
    if img.has_alpha() {
        return None;
    }
    match img.color_space() {
        hayro_jpeg2000::ColorSpace::Gray => Some(1),
        hayro_jpeg2000::ColorSpace::RGB => Some(3),
        _ => None,
    }
}

fn jpx_settings() -> hayro_jpeg2000::DecodeSettings {
    hayro_jpeg2000::DecodeSettings {
        resolve_palette_indices: false,
        strict: false,
        target_resolution: None,
        cancel: None,
    }
}

fn filter_names(d: &Dictionary) -> Option<Vec<Vec<u8>>> {
    match d.get(b"Filter") {
        Err(_) => Some(Vec::new()),
        Ok(Object::Name(n)) => Some(vec![n.clone()]),
        Ok(Object::Array(a)) => a
            .iter()
            .map(|o| o.as_name().ok().map(<[u8]>::to_vec))
            .collect(),
        Ok(_) => None,
    }
}

/// DCT süzgecinin parametreleri JPEG çözücünün varsayımlarıyla uyumlu mu: `ColorTransform`
/// yalnızca varsayılan değeriyle (3 bileşende 1) kabul edilir.
fn dct_ok(d: &Dictionary, comps: u8) -> bool {
    let params = match d.get(b"DecodeParms") {
        Err(_) | Ok(Object::Null) => return true,
        Ok(Object::Dictionary(p)) => p,
        Ok(Object::Array(a)) => match a.first() {
            None | Some(Object::Null) => return true,
            Some(Object::Dictionary(p)) => p,
            _ => return false,
        },
        _ => return false,
    };
    match params.get(b"ColorTransform").and_then(Object::as_i64) {
        Err(_) => true,
        Ok(t) => comps == 1 || t == 1,
    }
}

/// Renk uzayının bileşen sayısı; JPEG'de anlamı korunamayan uzaylarda `None`.
fn components(doc: &Document, cs: &Object) -> Option<u8> {
    let cs = match cs {
        Object::Reference(id) => doc.get_object(*id).ok()?,
        o => o,
    };
    match cs {
        Object::Name(n) => match n.as_slice() {
            b"DeviceGray" | b"G" | b"CalGray" => Some(1),
            b"DeviceRGB" | b"RGB" | b"CalRGB" => Some(3),
            _ => None,
        },
        Object::Array(a) => {
            let kind = a.first()?.as_name().ok()?;
            match kind {
                b"CalGray" => Some(1),
                b"CalRGB" => Some(3),
                b"ICCBased" => {
                    let id = a.get(1)?.as_reference().ok()?;
                    let icc = doc.get_object(id).ok()?.as_stream().ok()?;
                    match icc.dict.get(b"N").and_then(Object::as_i64).ok()? {
                        1 => Some(1),
                        3 => Some(3),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Resmi piksellere açar (8 bit gri ya da RGB). Bileşen değerleri olduğu gibi alınır (renk
/// uzayı dönüşümü yapılmaz; yeni akış aynı renk uzayını taşır).
pub(super) fn decode(img: &Img, s: &Stream) -> Result<DynamicImage, ConvertError> {
    let comps: usize = if img.gray { 1 } else { 3 };
    let (w, h) = (img.width, img.height);
    match img.source {
        Source::Dct => {
            // Bileşen sayısı başlıktan okunur: çözücü CMYK'yı kendiliğinden RGB'ye çevirir,
            // bu da PDF'teki anlamı değiştirirdi.
            if jpeg_components(&s.content) != Some(comps as u8) {
                return Err(ConvertError::Decode);
            }
            let dec = image::load_from_memory_with_format(&s.content, image::ImageFormat::Jpeg)
                .map_err(|_| ConvertError::Decode)?;
            if (dec.width(), dec.height()) != (w, h) {
                return Err(ConvertError::Decode);
            }
            Ok(match (dec, img.gray) {
                (d @ DynamicImage::ImageLuma8(_), true) => d,
                (d @ DynamicImage::ImageRgb8(_), false) => d,
                _ => return Err(ConvertError::Decode),
            })
        }
        Source::Jpx { .. } => {
            // Renk uzayı sözlükte varsa bileşen sayısı odur (hayro-syntax'taki gibi).
            let settings = jpx_settings();
            let image = hayro_jpeg2000::Image::from_codestream(&s.content, comps as u8, &settings)
                .or_else(|_| hayro_jpeg2000::Image::new(&s.content, &settings))
                .map_err(|_| ConvertError::Decode)?;
            if image.has_alpha()
                || usize::from(image.color_space().num_channels()) != comps
                || (image.width(), image.height()) != (w, h)
            {
                return Err(ConvertError::Decode);
            }
            let mut ctx = hayro_jpeg2000::DecoderContext::default();
            let px = image
                .decode(&mut ctx)
                .ok()
                .and_then(|d| d.data_u8().ok())
                .ok_or(ConvertError::Decode)?;
            let out = if img.gray {
                image::GrayImage::from_raw(w, h, px).map(DynamicImage::ImageLuma8)
            } else {
                image::RgbImage::from_raw(w, h, px).map(DynamicImage::ImageRgb8)
            };
            out.ok_or(ConvertError::Decode)
        }
        Source::Raw { sixteen } => {
            let per = if sixteen { 2 } else { 1 };
            let need = (w as usize)
                .checked_mul(h as usize)
                .and_then(|n| n.checked_mul(comps * per))
                .ok_or(ConvertError::TooLarge)?;
            let data = s
                .decompressed_content_with_limit(MAX_STREAM.max(need))
                .map_err(|_| ConvertError::Decode)?;
            if data.len() < need {
                return Err(ConvertError::Decode);
            }
            let px: Vec<u8> = if sixteen {
                // 16 bitlik örnekler büyük sonlu: üst bayt 8 bitlik değerdir.
                data[..need]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| c[0])
                    .collect()
            } else {
                let mut d = data;
                d.truncate(need);
                d
            };
            let out = if img.gray {
                image::GrayImage::from_raw(w, h, px).map(DynamicImage::ImageLuma8)
            } else {
                image::RgbImage::from_raw(w, h, px).map(DynamicImage::ImageRgb8)
            };
            out.ok_or(ConvertError::Decode)
        }
    }
}

/// JPEG'in kare başlığındaki (SOFn) bileşen sayısı.
fn jpeg_components(data: &[u8]) -> Option<u8> {
    if data.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut i = 2;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            return None;
        }
        let marker = data[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([data[i + 2], data[i + 3]]));
        let sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if sof {
            return data.get(i + 9).copied();
        }
        if marker == 0xDA || len < 2 {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// `img` resmini `q` kalitesinde JPEG'e kodlar (mozjpeg; küçültmenin JPEG kodlayıcısı).
pub(super) fn encode(img: &DynamicImage, q: u8) -> Result<Vec<u8>, ConvertError> {
    let pixels = u64::from(img.width()) * u64::from(img.height());
    Lossy::new(Format::Jpeg, pixels).encode(img, q)
}

/// Eski akışın sözlüğüyle yeni JPEG akışı: süzgeç DCT, boyut ve bit derinliği yeni; renk uzayı,
/// `Decode`, maskeler, `Intent`, `Interpolate`, meta veri ve diğer bütün girdiler aynen kalır.
/// JPX kaynakta `SMaskInData` atılır; renk uzayı sözlükte yoksa resmin kendi uzayı yazılır.
pub(super) fn replaced(img: &Img, old: &Stream, jpeg: Vec<u8>, width: u32, height: u32) -> Stream {
    let mut d = old.dict.clone();
    if let Source::Jpx { own_space } = img.source {
        d.remove(b"SMaskInData");
        if own_space {
            let cs: &[u8] = if img.gray {
                b"DeviceGray"
            } else {
                b"DeviceRGB"
            };
            d.set("ColorSpace", Object::Name(cs.to_vec()));
        }
    }
    d.set("Filter", Object::Name(b"DCTDecode".to_vec()));
    d.remove(b"DecodeParms");
    d.remove(b"DP");
    d.set("Width", i64::from(width));
    d.set("Height", i64::from(height));
    d.set("BitsPerComponent", 8);
    Stream::new(d, jpeg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_component_count_from_header() {
        let g = DynamicImage::ImageLuma8(image::GrayImage::new(16, 16));
        let mut buf = Vec::new();
        // `encode_image` griyi üç bileşenli yazar; gri JPEG için L8 açıkça verilir.
        image::codecs::jpeg::JpegEncoder::new(&mut buf)
            .encode(g.as_bytes(), 16, 16, image::ExtendedColorType::L8)
            .unwrap();
        assert_eq!(jpeg_components(&buf), Some(1));
        let c = encode(&DynamicImage::ImageRgb8(image::RgbImage::new(16, 16)), 80).unwrap();
        assert_eq!(jpeg_components(&c), Some(3));
        assert_eq!(jpeg_components(b"\xFF\xD8\xFF"), None);
        assert_eq!(jpeg_components(b"not a jpeg"), None);
    }
}
