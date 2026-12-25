//! Hareketli resimler. GIF, WebP'ye çevrilirken ve küçültülürken hareketli kalır; başka dönüşümler yalnız ilk
//! kareyi alır (sonuç bunu söyler), başka hareketli resimler küçültülmez. Kareler burada çözülmez,
//! kapsayıcının yapısından sayılır; bozuk yapıda o ana dek görülen geçerlidir.

use pf_core::Format;

use crate::isobmff::{children, top_level_box};

/// Dosyada birden çok kare var mı. JPEG XL'i kendi çözücüsü söyler ([`crate::jxl::decode`]).
pub(crate) fn animated(data: &[u8], format: Format) -> bool {
    match format {
        Format::Gif => gif(data).is_some_and(|g| g.frames > 1),
        Format::Webp => webp(data),
        Format::Png => png(data),
        Format::Avif | Format::Heic => sequence(data),
        _ => false,
    }
}

/// GIF'in çözülmeden okunan özellikleri.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gif {
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    /// NETSCAPE uzantısındaki yineleme sayısı (0 sonsuz); uzantı yoksa bir kez oynar.
    pub repeat: Option<u16>,
    /// Bütün karelerin süresi (saniye) ve en sık görülen (ortanca) kare süresi.
    pub seconds: f64,
    pub step: f64,
}

pub(crate) fn gif(data: &[u8]) -> Option<Gif> {
    let colors = |flags: u8| match flags & 0x80 {
        0 => 0,
        _ => 3 << ((flags & 7) + 1),
    };
    let word = |at: usize| Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?));
    let (width, height) = (word(6)?.into(), word(8)?.into());
    let mut i = 13 + colors(*data.get(10)?);
    let mut delays: Vec<u16> = Vec::new();
    let (mut delay, mut repeat) = (0, None);
    loop {
        match data.get(i) {
            Some(0x21) => {
                match data.get(i + 1) {
                    Some(0xF9) => delay = word(i + 4).unwrap_or(0),
                    Some(0xFF) if data.get(i + 3..i + 14) == Some(b"NETSCAPE2.0") => {
                        repeat = word(i + 16);
                    }
                    _ => {}
                }
                i += 2;
            }
            Some(0x2C) => {
                // Tarayıcılar ve ffmpeg gibi: 20 ms'den kısa süre 100 ms sayılır.
                delays.push(if delay < 2 { 10 } else { delay });
                delay = 0;
                // Karenin renk tablosu ve LZW kod uzunluğu.
                i += 11 + data.get(i + 9).map_or(0, |&f| colors(f));
            }
            // Bazı yazılımların bölümler arasına koyduğu boş bayt.
            Some(0) => {
                i += 1;
                continue;
            }
            _ => break,
        }
        // Uzantının ya da karenin verisi: 0 boylu parçaya dek.
        while let Some(&len) = data.get(i) {
            i += 1 + usize::from(len);
            if len == 0 {
                break;
            }
        }
    }
    let frames = delays.len();
    let seconds = delays.iter().map(|&d| f64::from(d)).sum::<f64>() / 100.0;
    delays.sort_unstable();
    let step = delays
        .get(frames / 2)
        .map_or(0.1, |&d| f64::from(d) / 100.0);
    Some(Gif {
        width,
        height,
        frames,
        repeat,
        seconds,
        step,
    })
}

fn webp(data: &[u8]) -> bool {
    let mut i = 12usize;
    let mut frames = 0;
    while let Some([a, b, c, d, len @ ..]) = data.get(i..).and_then(|r| r.first_chunk::<8>()) {
        frames += usize::from([*a, *b, *c, *d] == *b"ANMF");
        if frames > 1 {
            return true;
        }
        let len = u32::from_le_bytes(*len) as usize;
        i = i
            .saturating_add(8)
            .saturating_add(len)
            .saturating_add(len & 1);
    }
    false
}

/// APNG: ilk resim verisinden önceki `acTL` kare sayısını söyler.
fn png(data: &[u8]) -> bool {
    let mut i = 8usize;
    while let Some([len @ .., a, b, c, d]) = data.get(i..).and_then(|r| r.first_chunk::<8>()) {
        match &[*a, *b, *c, *d] {
            b"acTL" => {
                let n = data.get(i + 8..).and_then(|r| r.first_chunk());
                return n.is_some_and(|n| u32::from_be_bytes(*n) > 1);
            }
            b"IDAT" | b"IEND" => return false,
            _ => {}
        }
        i = i
            .saturating_add(12)
            .saturating_add(u32::from_be_bytes(*len) as usize);
    }
    false
}

/// AVIF/HEIF dizisi (`avis`, `msf1`): video izlerinden birinde birden çok kare.
fn sequence(data: &[u8]) -> bool {
    let frames = |track: &[u8]| {
        let mut at = track;
        for kind in [b"mdia", b"minf", b"stbl", b"stsz"] {
            at = top_level_box(at, kind)?;
        }
        // Sürüm ve bayraklar, ortak boy, kare sayısı.
        at.get(8..)?.first_chunk().map(|n| u32::from_be_bytes(*n))
    };
    top_level_box(data, b"moov")
        .and_then(children)
        .is_some_and(|m| {
            m.iter()
                .any(|b| &b.kind == b"trak" && frames(b.body).is_some_and(|n| n > 1))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isobmff::{bx, full};

    fn gif_of(frames: usize) -> Vec<u8> {
        let mut g = b"GIF89a\x02\0\x02\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
        g.extend(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\0");
        for _ in 0..frames {
            g.extend(b"\x21\xf9\x04\0\x0a\0\0\0");
            g.extend(b"\x2c\0\0\0\0\x02\0\x02\0\0\x02\x02\x84\x51\0");
        }
        g.push(0x3b);
        g
    }

    fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32).to_be_bytes(), &kind[..], body, &[0; 4]].concat()
    }

    fn riff(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut c = [&kind[..], &(body.len() as u32).to_le_bytes(), body].concat();
        c.resize(c.len().next_multiple_of(2), 0);
        c
    }

    #[test]
    fn frames_are_counted_without_decoding() {
        assert!(!animated(&gif_of(1), Format::Gif));
        assert!(animated(&gif_of(2), Format::Gif));
        let g = gif(&gif_of(5)).unwrap();
        assert_eq!((g.width, g.height, g.frames, g.repeat), (2, 2, 5, Some(0)));
        assert_eq!((g.seconds, g.step), (0.5, 0.1));
        // Kareler arasındaki boş baytlar sayımı bitirmez.
        let mut padded = gif_of(2);
        padded.splice(61..61, [0; 3]);
        assert!(animated(&padded, Format::Gif));
        // İkinci karenin başlığından sonra kesilmiş dosya da hareketlidir.
        assert!(animated(&gif_of(2)[..72], Format::Gif));

        let webp = |frames| {
            let mut w = b"RIFF\0\0\0\0WEBP".to_vec();
            w.extend(riff(b"VP8X", &[2, 0, 0, 0, 1, 0, 0, 1, 0, 0]));
            w.extend(riff(b"ANIM", &[0; 6]));
            for _ in 0..frames {
                w.extend(riff(b"ANMF", &[0; 17]));
            }
            w
        };
        assert!(!animated(&webp(1), Format::Webp));
        assert!(animated(&webp(2), Format::Webp));

        let png = |head: Vec<u8>| {
            let ihdr = chunk(b"IHDR", &[0; 13]);
            [
                b"\x89PNG\r\n\x1a\n".to_vec(),
                ihdr,
                head,
                chunk(b"IDAT", &[0]),
            ]
            .concat()
        };
        let count = |n: u32| chunk(b"acTL", &[n.to_be_bytes(), [0; 4]].concat());
        assert!(!animated(&png(vec![]), Format::Png));
        assert!(!animated(&png(count(1)), Format::Png));
        assert!(animated(&png(count(5)), Format::Png));

        let avif = |samples: u32| {
            let sizes = [[0; 4], samples.to_be_bytes()].concat();
            let stbl = bx(b"stbl", &full(b"stsz", 0, 0, &sizes));
            let trak = bx(b"trak", &bx(b"mdia", &bx(b"minf", &stbl)));
            [bx(b"ftyp", b"avis\0\0\0\0avif"), bx(b"moov", &trak)].concat()
        };
        assert!(!animated(&avif(1), Format::Avif));
        assert!(animated(&avif(9), Format::Avif));
        assert!(!animated(&bx(b"ftyp", b"avif\0\0\0\0"), Format::Avif));
    }

    #[test]
    fn broken_structure_neither_panics_nor_hangs() {
        for (good, format) in [
            (gif_of(3), Format::Gif),
            (
                b"RIFF\xff\xff\xff\xffWEBPANMF\xff\xff\xff\xff".to_vec(),
                Format::Webp,
            ),
            (chunk(b"acTL", &[0xFF; 9]), Format::Png),
            (bx(b"moov", &bx(b"trak", &[0xFF; 30])), Format::Avif),
        ] {
            for end in 0..=good.len() {
                animated(&good[..end], format);
                let mut bad = good.clone();
                if let Some(b) = bad.get_mut(end) {
                    *b = 0xFF;
                }
                animated(&bad, format);
            }
        }
    }
}
