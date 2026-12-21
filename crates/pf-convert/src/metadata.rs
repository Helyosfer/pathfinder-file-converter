//! Fotoğraf metadata'sı (EXIF: konum, cihaz, çekim tarihi …).
//!
//! Varsayılan: hiçbir çıktıya taşınmaz. Kullanıcı gelişmiş modda "konum ve cihaz bilgilerini
//! koru"yu açarsa ([`crate::Options::keep_metadata`]) kaynağın EXIF'i JPEG, PNG, WebP ve AVIF
//! çıktısına yazılır. Pikseller dik çevrildiği için EXIF'teki yön etiketi 1 yapılır; yoksa EXIF'e
//! uyan programlar resmi bir kez daha döndürürdü.

use image::metadata::Orientation;
use pf_core::Format;

/// JPEG'in APP1 bölümüne sığan en büyük EXIF (64 KB − uzunluk alanı − "Exif\0\0").
const JPEG_MAX: usize = 65_535 - 2 - 6;

/// Çözücünün verdiği EXIF'i (TIFF başlığıyla başlar) çıktıya hazırlar: yön etiketi 1 olur.
/// Tanınmayan ya da boş veri `None`.
pub(crate) fn prepare(mut exif: Vec<u8>) -> Option<Vec<u8>> {
    if !(exif.starts_with(b"II*\0") || exif.starts_with(b"MM\0*")) {
        return None;
    }
    // Yön etiketi yoksa ya da geçersizse veri olduğu gibi kalır.
    let _ = Orientation::remove_from_exif_chunk(&mut exif);
    Some(exif)
}

/// HEIF ailesinde yalnızca ana görüntüye bağlı Exif öğesini kullan.
pub(crate) fn heif(file: &[u8]) -> Option<Vec<u8>> {
    use crate::isobmff::{top_level_box, Meta};
    let meta = Meta::parse(top_level_box(file, b"meta")?)?;
    let id = meta
        .refs_to(b"cdsc", meta.primary)
        .into_iter()
        .find(|&id| meta.kind(id) == Some(*b"Exif"))?;
    let data = meta.item_data(file, id)?;
    let offset = u32::from_be_bytes(data.get(..4)?.try_into().ok()?) as usize;
    prepare(data.get(4usize.checked_add(offset)?..)?.to_vec())
}

/// Kodlanmış resme EXIF ekler (JPEG, PNG, WebP). Başka biçimler ve sığmayan EXIF değişmeden
/// döner; AVIF kodlayıcısı EXIF'i kendisi yazar.
pub(crate) fn attach(bytes: Vec<u8>, to: Format, exif: &[u8]) -> Vec<u8> {
    let out = match to {
        Format::Jpeg => jpeg(&bytes, exif),
        Format::Png => png(&bytes, exif),
        Format::Webp => webp(&bytes, exif),
        _ => None,
    };
    out.unwrap_or(bytes)
}

/// Yalnızca en sonda bulunan, sınırları doğrulanmış JPEG önizlemesini at.
/// Ana dizin ve alt dizinlerdeki ofsetler yerinde kalır.
fn without_thumbnail(data: &[u8]) -> Option<Vec<u8>> {
    let little = match data.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let short = |i: usize| -> Option<usize> {
        let b = data.get(i..i.checked_add(2)?)?.try_into().ok()?;
        Some(usize::from(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }))
    };
    let long = |i: usize| -> Option<usize> {
        let b = data.get(i..i.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        } as usize)
    };
    let first = long(4)?;
    let link = first.checked_add(2 + 12 * short(first)?)?;
    let second = long(link)?;
    if first < 8 || second < link + 4 || second > JPEG_MAX {
        return None;
    }
    let count = short(second)?;
    let end = second + 2 + 12 * count;
    if long(end)? != 0 {
        return None;
    }
    let (mut offset, mut length) = (None, None);
    for i in (second + 2..end).step_by(12) {
        let field = match short(i)? {
            513 => &mut offset,
            514 => &mut length,
            _ => continue,
        };
        if short(i + 2)? != 4 || long(i + 4)? != 1 || field.is_some() {
            return None;
        }
        *field = Some(long(i + 8)?);
    }
    let start = offset?;
    let thumb = data.get(start..)?;
    if start < end + 4
        || thumb.len() != length?
        || !thumb.starts_with(&[255, 216])
        || !thumb.ends_with(&[255, 217])
    {
        return None;
    }
    let cut = if start == end + 4 { second } else { start };
    if cut > JPEG_MAX {
        return None;
    }
    let mut out = data[..cut].to_vec();
    out[link..link + 4].fill(0);
    Some(out)
}

pub(crate) fn jpeg_exif(exif: Vec<u8>) -> Option<Vec<u8>> {
    if exif.len() > JPEG_MAX {
        without_thumbnail(&exif)
    } else {
        Some(exif)
    }
}

/// SOI'den (ve varsa JFIF APP0'dan) hemen sonra `Exif\0\0` + TIFF içeren bir APP1.
fn jpeg(b: &[u8], exif: &[u8]) -> Option<Vec<u8>> {
    let reduced;
    let exif = if exif.len() > JPEG_MAX {
        reduced = without_thumbnail(exif)?;
        reduced.as_slice()
    } else {
        exif
    };
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    if b.get(2..4) == Some(&[0xFF, 0xE0]) {
        let len = usize::from(u16::from_be_bytes([*b.get(4)?, *b.get(5)?]));
        at = 4 + len;
        b.get(..at)?;
    }
    let mut out = Vec::with_capacity(b.len() + exif.len() + 10);
    out.extend_from_slice(&b[..at]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&u16::try_from(exif.len() + 8).ok()?.to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(exif);
    out.extend_from_slice(&b[at..]);
    Some(out)
}

/// İlk IDAT'tan önce bir `eXIf` bölümü (PNG 1.5 eki).
fn png(b: &[u8], exif: &[u8]) -> Option<Vec<u8>> {
    const SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !b.starts_with(SIG) {
        return None;
    }
    let mut i = SIG.len();
    let idat = loop {
        let len = u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize;
        let kind = b.get(i + 4..i + 8)?;
        if kind == b"IDAT" {
            break i;
        }
        if kind == b"eXIf" {
            return None;
        }
        i = i.checked_add(12 + len)?;
    };
    let len = u32::try_from(exif.len()).ok()?;
    let mut chunk = Vec::with_capacity(exif.len() + 12);
    chunk.extend_from_slice(&len.to_be_bytes());
    chunk.extend_from_slice(b"eXIf");
    chunk.extend_from_slice(exif);
    let crc = crc32(&chunk[4..]);
    chunk.extend_from_slice(&crc.to_be_bytes());
    let mut out = Vec::with_capacity(b.len() + chunk.len());
    out.extend_from_slice(&b[..idat]);
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&b[idat..]);
    Some(out)
}

/// RIFF'e `EXIF` bölümü; basit (VP8/VP8L) dosya, tuval boyutu ve saydamlık bayrağıyla
/// genişletilmiş (VP8X) biçime çevrilir.
fn webp(b: &[u8], exif: &[u8]) -> Option<Vec<u8>> {
    if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"WEBP" {
        return None;
    }
    let first = b.get(12..16)?;
    let mut body = Vec::with_capacity(b.len() + exif.len() + 32);
    match first {
        b"VP8X" => {
            let mut chunks = b.get(12..)?.to_vec();
            // Bayraklar: 0x08 = EXIF var.
            *chunks.get_mut(8)? |= 0x08;
            body.extend_from_slice(&chunks);
        }
        b"VP8 " | b"VP8L" => {
            let (w, h, alpha) = webp_canvas(first, b.get(20..)?)?;
            body.extend_from_slice(b"VP8X");
            body.extend_from_slice(&10u32.to_le_bytes());
            body.push(0x08 | if alpha { 0x10 } else { 0 });
            body.extend_from_slice(&[0, 0, 0]);
            body.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
            body.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
            body.extend_from_slice(b.get(12..)?);
        }
        _ => return None,
    }
    body.extend_from_slice(b"EXIF");
    body.extend_from_slice(&u32::try_from(exif.len()).ok()?.to_le_bytes());
    body.extend_from_slice(exif);
    if exif.len() % 2 == 1 {
        body.push(0);
    }
    let mut out = Vec::with_capacity(body.len() + 12);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&u32::try_from(body.len() + 4).ok()?.to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(&body);
    Some(out)
}

/// Basit WebP'nin genişliği, yüksekliği ve saydamlığı (`data`: bölüm verisi).
fn webp_canvas(kind: &[u8], data: &[u8]) -> Option<(u32, u32, bool)> {
    if kind == b"VP8 " {
        // Anahtar kare başlığı: 3 bayt çerçeve etiketi, 9D 01 2A, 14 bit genişlik/yükseklik.
        if data.get(3..6)? != [0x9D, 0x01, 0x2A] {
            return None;
        }
        let w = u32::from(u16::from_le_bytes([data[6], data[7]]) & 0x3FFF);
        let h = u32::from(u16::from_le_bytes([*data.get(8)?, *data.get(9)?]) & 0x3FFF);
        Some((w, h, false))
    } else {
        // 0x2F imzası, sonra 14 bit (genişlik − 1), 14 bit (yükseklik − 1), 1 bit saydamlık.
        if *data.first()? != 0x2F {
            return None;
        }
        let v = u32::from_le_bytes(data.get(1..5)?.try_into().ok()?);
        Some((
            (v & 0x3FFF) + 1,
            ((v >> 14) & 0x3FFF) + 1,
            v & (1 << 28) != 0,
        ))
    }
}

/// PNG'nin CRC-32'si (ISO 3309, ters polinom 0xEDB88320).
fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &byte in data {
        c ^= u32::from(byte);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_png_reference() {
        // IEND bölümünün CRC'si her PNG'de aynıdır.
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }

    #[test]
    fn foreign_or_empty_exif_is_not_written() {
        assert_eq!(prepare(Vec::new()), None);
        assert_eq!(prepare(b"Exif\0\0II*\0".to_vec()), None);
        assert!(prepare(b"II*\0\x08\0\0\0\0\0\0\0\0\0".to_vec()).is_some());
    }

    #[test]
    fn unknown_containers_are_left_alone() {
        let junk = b"not an image".to_vec();
        for f in [Format::Jpeg, Format::Png, Format::Webp, Format::Gif] {
            assert_eq!(attach(junk.clone(), f, b"II*\0"), junk);
        }
    }
}

#[test]
fn large_exif_drops_only_a_trailing_thumbnail() {
    let mut exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x01\0\0\0\x1a\0\0\0".to_vec();
    exif.extend_from_slice(b"\x02\0");
    for (tag, value) in [(513u16, 56u32), (514, 65536)] {
        exif.extend_from_slice(&tag.to_le_bytes());
        exif.extend_from_slice(&[4, 0, 1, 0, 0, 0]);
        exif.extend_from_slice(&value.to_le_bytes());
    }
    exif.extend_from_slice(&[0, 0, 0, 0, 255, 216]);
    exif.resize(56 + 65534, 1);
    exif.extend_from_slice(&[255, 217]);
    let src = [255, 216, 255, 217];
    let out = jpeg(&src, &exif).unwrap();
    assert_eq!(&out[12..34], &exif[..22]);
    assert_eq!(&out[34..], &[0, 0, 0, 0, 255, 217]);
    exif.push(42);
    assert!(jpeg(&src, &exif).is_none());
}
