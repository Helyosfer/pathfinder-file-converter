//! MP4/M4A düzenleme listesi (`elst`). AAC kodlayıcıları sesin başına "ısınma" örnekleri
//! (ffmpeg 1024, Apple 2112) ekler, sona da kareyi tamamlayan dolgu koyar; hangi kısmın
//! çalınacağını düzenleme listesi söyler. symphonia listeyi okuyor ama uygulamıyor; o yüzden
//! burada okunur ve `decode` kırpar. Böylece M4A'dan dönüşen ses 23–48 ms geç başlamaz.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::isobmff::{children, Reader};

/// `moov` bundan büyükse düzenleme listesine bakılmaz (normalde birkaç yüz KB).
const MAX_MOOV: u64 = 64 << 20;

/// Bir parçanın çalınacak bölümü, saniye cinsinden kesir olarak (pay, payda).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Edit {
    /// Baştan atılacak süre: `media_time / media_timescale`.
    pub skip: (u64, u32),
    /// Çalınacak süre: `duration / movie_timescale`; 0 ise bilinmiyor.
    pub play: (u64, u32),
}

impl Edit {
    /// Saniye kesirlerini `rate` örnekleme hızında kare sayısına çevirir.
    pub fn frames(self, rate: u32) -> (u64, Option<u64>) {
        let conv = |(n, d): (u64, u32)| {
            (u128::from(n) * u128::from(rate) + u128::from(d) / 2) / u128::from(d.max(1))
        };
        let skip = u64::try_from(conv(self.skip)).unwrap_or(u64::MAX);
        let play = (self.play.0 > 0).then(|| u64::try_from(conv(self.play)).unwrap_or(u64::MAX));
        (skip, play)
    }
}

/// `track_id` parçasının tek parçalı düzenlemesi. Boş düzenlemeler (sessiz başlangıç) ya da
/// birden çok parça gibi alışılmadık listelerde `None`: ses olduğu gibi kullanılır.
pub(crate) fn read(path: &Path, track_id: u32) -> Option<Edit> {
    let moov = read_moov(path)?;
    parse(&moov, track_id)
}

fn read_moov(path: &Path) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut pos = 0u64;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = u64::from(u32::from_be_bytes(h[0..4].try_into().ok()?));
        let mut header = 8;
        if size == 1 {
            f.read_exact(&mut h[8..16]).ok()?;
            size = u64::from_be_bytes(h[8..16].try_into().ok()?);
            header = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if size < header {
            return None;
        }
        if &h[4..8] == b"moov" {
            let body = size - header;
            if body > MAX_MOOV {
                return None;
            }
            let mut buf = vec![0u8; usize::try_from(body).ok()?];
            f.read_exact(&mut buf).ok()?;
            return Some(buf);
        }
        pos = pos.checked_add(size)?;
    }
    None
}

fn parse(moov: &[u8], track_id: u32) -> Option<Edit> {
    let boxes = children(moov)?;
    let movie_ts = timescale(boxes.iter().find(|b| &b.kind == b"mvhd")?.body)?;
    for trak in boxes.iter().filter(|b| &b.kind == b"trak") {
        let tb = children(trak.body)?;
        let tkhd = tb.iter().find(|b| &b.kind == b"tkhd")?;
        if tkhd_id(tkhd.body)? != track_id {
            continue;
        }
        let mdia = children(tb.iter().find(|b| &b.kind == b"mdia")?.body)?;
        let media_ts = timescale(mdia.iter().find(|b| &b.kind == b"mdhd")?.body)?;
        let edts = children(tb.iter().find(|b| &b.kind == b"edts")?.body)?;
        let elst = edts.iter().find(|b| &b.kind == b"elst")?;
        let entries = elst_entries(elst.body)?;
        let [(duration, media_time)] = entries[..] else {
            return None;
        };
        let media_time = u64::try_from(media_time).ok()?;
        return Some(Edit {
            skip: (media_time, media_ts),
            play: (duration, movie_ts),
        });
    }
    None
}

/// `mvhd` / `mdhd` zaman ölçeği.
fn timescale(body: &[u8]) -> Option<u32> {
    let mut r = Reader::new(body);
    let (version, _) = r.full_box()?;
    r.bytes(if version == 1 { 16 } else { 8 })?;
    r.u32().filter(|&t| t > 0)
}

fn tkhd_id(body: &[u8]) -> Option<u32> {
    let mut r = Reader::new(body);
    let (version, _) = r.full_box()?;
    r.bytes(if version == 1 { 16 } else { 8 })?;
    r.u32()
}

/// (süre, ortam zamanı) çiftleri; ortam zamanı -1 boş düzenlemedir.
fn elst_entries(body: &[u8]) -> Option<Vec<(u64, i64)>> {
    let mut r = Reader::new(body);
    let (version, _) = r.full_box()?;
    let count = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..count.min(1024) {
        let (dur, time) = if version == 1 {
            (r.sized(8)?, r.sized(8)? as i64)
        } else {
            (u64::from(r.u32()?), i64::from(r.u32()? as i32))
        };
        r.bytes(4)?; // oynatma hızı
        out.push((dur, time));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isobmff::{bx, full};

    fn moov(elst: &[(u32, i32)]) -> Vec<u8> {
        let mut mvhd = vec![0u8; 8];
        mvhd.extend_from_slice(&1000u32.to_be_bytes());
        mvhd.extend_from_slice(&0u32.to_be_bytes());
        let mut tkhd = vec![0u8; 8];
        tkhd.extend_from_slice(&1u32.to_be_bytes());
        let mut mdhd = vec![0u8; 8];
        mdhd.extend_from_slice(&44100u32.to_be_bytes());
        mdhd.extend_from_slice(&0u32.to_be_bytes());
        let mut e = (elst.len() as u32).to_be_bytes().to_vec();
        for (d, t) in elst {
            e.extend_from_slice(&d.to_be_bytes());
            e.extend_from_slice(&t.to_be_bytes());
            e.extend_from_slice(&[0, 1, 0, 0]);
        }
        let trak = [
            full(b"tkhd", 0, 0, &tkhd),
            bx(b"edts", &full(b"elst", 0, 0, &e)),
            bx(b"mdia", &full(b"mdhd", 0, 0, &mdhd)),
        ]
        .concat();
        [full(b"mvhd", 0, 0, &mvhd), bx(b"trak", &trak)].concat()
    }

    #[test]
    fn single_edit_gives_skip_and_length() {
        let e = parse(&moov(&[(8000, 1024)]), 1).unwrap();
        assert_eq!(e.frames(44100), (1024, Some(352_800)));
        // HE-AAC: çözücü iki kat hızda çıkarır; süreler saniye olarak korunur.
        assert_eq!(e.frames(88200), (2048, Some(705_600)));
    }

    #[test]
    fn unusual_lists_are_ignored() {
        assert_eq!(parse(&moov(&[(8000, 1024)]), 2), None);
        assert_eq!(parse(&moov(&[(100, -1), (8000, 0)]), 1), None);
        assert_eq!(parse(&moov(&[]), 1), None);
    }
}
