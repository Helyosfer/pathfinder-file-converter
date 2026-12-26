//! Yayın kaydı (MPEG-TS) boyunca hangi akış nerede, ne kadar yer tutuyor. İndirilen filmin önünde ya da arasında başka
//! akış numaralarıyla yazılmış bölümler (reklam) olabilir; ffmpeg yalnız dosyanın başına bakar.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::detect::transport_stream;

/// Kaydın her yerine yayılmış örneklerin sayısı ve boyu (bayt).
const SAMPLES: u64 = 48;
const SAMPLE: u64 = 256 * 1024;
/// Her örnek bu kadar parçaya bölünür: iki akışın aynı anda sürüp sürmediği parçalardan anlaşılır.
const PIECES: u64 = 8;
/// En küçük parça: içinde görüntünün mutlaka bulunacağı kadar paket.
const LEAST: u64 = 32 * 188;

/// Kayıttan alınan parçalar: yeri ve içindeki akışların paket sayısı.
#[derive(Debug, Default)]
pub struct Recording(Vec<(u64, HashMap<u16, u32>)>);

impl Recording {
    /// Okunamayan ya da MPEG-TS olmayan dosyada boştur.
    pub fn survey(path: &Path) -> Recording {
        Self::look(path).unwrap_or_default()
    }

    fn look(path: &Path) -> Option<Recording> {
        let mut file = File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        let step = (len / SAMPLES).max(SAMPLE);
        let piece = (len / SAMPLES / PIECES).clamp(LEAST, SAMPLE / PIECES);
        let mut pieces: Vec<(u64, HashMap<u16, u32>)> = Vec::new();
        for at in (0..len).step_by(usize::try_from(step).ok()?) {
            for (offset, stream) in packets(&read(&mut file, at, SAMPLE)?) {
                let place = at + offset as u64 / piece * piece;
                if pieces.last().is_none_or(|p| p.0 != place) {
                    pieces.push((place, HashMap::new()));
                }
                *pieces.last_mut()?.1.entry(stream).or_insert(0) += 1;
            }
        }
        Some(Recording(pieces))
    }

    /// Akışın alınan parçalardaki paketleri.
    pub fn packets(&self, stream: u16) -> u32 {
        self.0
            .iter()
            .filter_map(|(_, seen)| seen.get(&stream))
            .sum()
    }

    /// Kaydın çoğunu tutan akış: filmin ya da yayının görüntüsü (radyoda sesi).
    pub fn busiest(&self) -> Option<u16> {
        // İlk 32 numara yayının tablolarıdır, 1FFF doldurmadır.
        let streams = self.0.iter().flat_map(|(_, seen)| seen.keys());
        let media = streams.filter(|s| (0x20..0x1FFF).contains(*s));
        media.copied().max_by_key(|s| (self.packets(*s), *s))
    }

    /// İki akış aynı anda mı sürüyor (yayının görüntüsü ve sesi), yoksa biri bitince mi öteki başlıyor (reklam ve film).
    /// Birinden hiç paket görülmediyse aynı anda sayılır.
    pub fn along(&self, a: u16, b: u16) -> bool {
        let count = |has: &dyn Fn(&HashMap<u16, u32>) -> bool| {
            self.0.iter().filter(|(_, seen)| has(seen)).count()
        };
        let both = count(&|seen| seen.contains_key(&a) && seen.contains_key(&b));
        let least = count(&|seen| seen.contains_key(&a)).min(count(&|seen| seen.contains_key(&b)));
        both * 4 >= least
    }

    /// Akışın başladığı yer: ilk paketinden önceki son içindekiler tablosu. Okuma oradan başlarsa hiçbir şey kaçmaz.
    pub fn start(&self, path: &Path, stream: u16) -> Option<u64> {
        const BLOCK: u64 = 4 << 20;
        let first = self
            .0
            .iter()
            .position(|(_, seen)| seen.contains_key(&stream))?;
        let mut at = self.0[first.saturating_sub(1)].0;
        let mut file = File::open(path).ok()?;
        let mut list = None;
        loop {
            let block = read(&mut file, at, BLOCK)?;
            for (offset, s) in packets(&block) {
                let here = at + offset as u64;
                if s == stream {
                    return Some(list.unwrap_or(here));
                }
                if s == 0 {
                    list = Some(here);
                }
            }
            if (block.len() as u64) < BLOCK {
                return None;
            }
            // Bloğun sonunda yarım kalan paketler yeniden okunur.
            at += BLOCK - 2048;
        }
    }
}

fn read(file: &mut File, at: u64, len: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut buf = Vec::new();
    file.take(len).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// Paketlerin yeri ve akış numarası. Araya giren yabancı baytlar atlanır.
fn packets(buf: &[u8]) -> impl Iterator<Item = (usize, u16)> + '_ {
    let (mut at, mut size) = (0, 0);
    std::iter::from_fn(move || {
        if size == 0 || buf.get(at) != Some(&0x47) {
            let (skip, found) = transport_stream(buf.get(at..)?)?;
            (at, size) = (at + skip, found);
        }
        let head = buf.get(at..at + 4)?;
        let here = at;
        at += size;
        Some((here, u16::from_be_bytes([head[1] & 0x1F, head[2]])))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verilen akışlardan sırayla paketler; her 20 pakette bir içindekiler tablosu.
    fn part(streams: &[u16], packets: usize) -> Vec<u8> {
        let head = |n: usize| match n % 20 {
            0 => 0,
            _ => streams[n % streams.len()],
        };
        (0..packets)
            .flat_map(|n| {
                let [hi, lo] = head(n).to_be_bytes();
                let mut p = vec![n as u8; 188];
                p[..4].copy_from_slice(&[0x47, hi, lo, 0x10 | (n % 16) as u8]);
                p
            })
            .collect()
    }

    fn file(parts: &[Vec<u8>]) -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("a.ts");
        std::fs::write(&path, parts.concat()).unwrap();
        (d, path)
    }

    #[test]
    fn an_advert_and_the_film_behind_it() {
        // Reklam (0x1E1, 0x1E2), film (0x100, sesi 0x101); küçük ve 30 MB'lık kayıt.
        for (advert, film) in [(400, 4000), (9000, 150_000)] {
            let advert = part(&[0x1E1, 0x1E1, 0x1E1, 0x1E2], advert);
            let film = part(&[0x100, 0x100, 0x100, 0x100, 0x101], film);
            let (_d, path) = file(&[advert.clone(), film]);
            let r = Recording::survey(&path);
            assert_eq!(r.busiest(), Some(0x100));
            assert!(r.packets(0x100) > 5 * r.packets(0x1E1));
            for (a, b, along) in [
                (0x100, 0x101, true),
                (0x1E1, 0x1E2, true),
                (0x100, 0x1E1, false),
                (0x101, 0x1E2, false),
                (0x100, 0x500, true),
            ] {
                assert_eq!(r.along(a, b), along, "{a:x} {b:x}");
            }
            assert_eq!(r.start(&path, 0x100), Some(advert.len() as u64));
            assert_eq!(r.start(&path, 0x500), None);
        }
    }

    #[test]
    fn an_advert_in_the_middle_is_not_a_second_picture() {
        let film = || part(&[0x100, 0x100, 0x101], 3000);
        let (_d, path) = file(&[film(), part(&[0x1E1, 0x1E2], 500), film()]);
        let r = Recording::survey(&path);
        assert!(!r.along(0x100, 0x1E1) && r.along(0x100, 0x101));
        assert_eq!(r.busiest(), Some(0x100));
    }

    #[test]
    fn other_files_give_nothing() {
        let (_d, path) = file(&[b"metin ".repeat(5000)]);
        let r = Recording::survey(&path);
        assert_eq!((r.busiest(), r.start(&path, 0x100)), (None, None));
        assert!(r.along(1, 2));
        assert_eq!(
            Recording::survey(Path::new("/yok/boyle.ts")).busiest(),
            None
        );
    }
}
