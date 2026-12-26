//! Videoda ses var mı. Yalnız kabın başlıkları okunur; ses ve görüntü verisi atlanır.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::detect::{ebml_id, ebml_size, transport_stream};
use crate::format::Format;

/// En çok bu kadar başlık okunur: bozuk dosyada tarama bitmez, ağ sürücüsünde uzun sürerdi.
const MAX_READS: u32 = 4096;

/// `None`: anlaşılamadı (bozuk ya da alışılmadık dosya).
pub fn has_sound(path: &Path, format: Format) -> Option<bool> {
    look(&mut File::open(path).ok()?, format)
}

fn look<R: Read + Seek>(f: &mut R, format: Format) -> Option<bool> {
    let end = f.seek(SeekFrom::End(0)).ok()?;
    let mut w = Walk { f, left: MAX_READS };
    let t = match format {
        Format::Mp4 | Format::Mov => w.mp4(end),
        Format::Mkv | Format::Webm => w.matroska(end),
        Format::Avi => w.avi(end),
        Format::Ts => w.ts(),
        _ => None,
    }?;
    (t.sound || t.picture).then_some(t.sound)
}

#[derive(Default)]
struct Tracks {
    picture: bool,
    sound: bool,
}

/// Bir parçanın adı, içeriğinin başı ve sonu.
type Part<N> = (N, u64, u64);

struct Walk<'a, R> {
    f: &'a mut R,
    left: u32,
}

impl<R: Read + Seek> Walk<'_, R> {
    fn go(&mut self, at: u64) -> Option<()> {
        self.left = self.left.checked_sub(1)?;
        self.f.seek(SeekFrom::Start(at)).ok().map(|_| ())
    }

    fn bytes<const N: usize>(&mut self, at: u64) -> Option<[u8; N]> {
        self.go(at)?;
        let mut b = [0; N];
        self.f.read_exact(&mut b).ok()?;
        Some(b)
    }

    /// MP4 ve MOV'un kutusu.
    fn cell(&mut self, at: u64, end: u64) -> Option<Part<[u8; 4]>> {
        let [a, b, c, d, name @ ..] = self.bytes::<8>(at)?;
        let (head, size) = match u32::from_be_bytes([a, b, c, d]) {
            0 => (8, end - at),
            1 => (16, u64::from_be_bytes(self.bytes(at + 8)?)),
            n => (8, u64::from(n)),
        };
        let stop = at.checked_add(size)?;
        (size >= head && stop <= end).then_some((name, at + head, stop))
    }

    fn find(&mut self, mut at: u64, end: u64, want: &[u8; 4]) -> Option<(u64, u64)> {
        while at < end {
            let (name, body, stop) = self.cell(at, end)?;
            if &name == want {
                return Some((body, stop));
            }
            at = stop;
        }
        None
    }

    fn mp4(&mut self, end: u64) -> Option<Tracks> {
        let mut t = Tracks::default();
        let (mut at, end) = self.find(0, end, b"moov")?;
        while at < end {
            let (name, body, stop) = self.cell(at, end)?;
            if &name == b"trak" {
                let (body, stop) = self.find(body, stop, b"mdia")?;
                let (body, _) = self.find(body, stop, b"hdlr")?;
                match &self.bytes(body + 8)? {
                    b"vide" => t.picture = true,
                    b"soun" => t.sound = true,
                    _ => {}
                }
            }
            at = stop;
        }
        Some(t)
    }

    /// Matroska öğesi. Boyu yazılmamışsa (canlı kayıt) `end`e dek sürer.
    fn element(&mut self, at: u64, end: u64) -> Option<Part<u32>> {
        self.go(at)?;
        let mut head = Vec::with_capacity(12);
        self.f.by_ref().take(12).read_to_end(&mut head).ok()?;
        let (id, n) = ebml_id(&head, 0)?;
        let (size, m) = ebml_size(&head, n)?;
        let body = at + (n + m) as u64;
        let unknown = size == (1 << (7 * m)) - 1;
        let stop = if unknown {
            end
        } else {
            body.checked_add(size)?
        };
        Some((id, body, stop))
    }

    /// `end`den taşmayan öğe.
    fn whole(&mut self, at: u64, end: u64) -> Option<Part<u32>> {
        self.element(at, end).filter(|e| e.2 <= end)
    }

    fn matroska(&mut self, end: u64) -> Option<Tracks> {
        const SEGMENT: u32 = 0x1853_8067;
        const TRACKS: u32 = 0x1654_AE6B;
        const TRACK: u32 = 0xAE;
        const TRACK_TYPE: u32 = 0x83;
        const CLUSTER: u32 = 0x1F43_B675;
        let (_, _, at) = self.whole(0, end)?;
        // İndirmesi yarım kalan dosyada bölüm dosyadan uzundur.
        let (id, mut at, stop) = self.element(at, end)?;
        let end = stop.min(end);
        if id != SEGMENT {
            return None;
        }
        let (mut at, end) = loop {
            let (id, body, stop) = self.whole(at, end)?;
            match id {
                TRACKS => break (body, stop),
                CLUSTER => return None,
                _ => at = stop,
            }
        };
        let mut t = Tracks::default();
        while at < end {
            let (id, mut inner, stop) = self.whole(at, end)?;
            while id == TRACK && inner < stop {
                let (id, body, next) = self.whole(inner, stop)?;
                if id == TRACK_TYPE {
                    match self.bytes(body)? {
                        [1] => t.picture = true,
                        [2] => t.sound = true,
                        _ => {}
                    }
                }
                inner = next;
            }
            at = stop;
        }
        Some(t)
    }

    /// AVI parçası; tek sayıda bayt çifte tamamlanır.
    fn chunk(&mut self, at: u64, end: u64) -> Option<Part<[u8; 4]>> {
        let [a, b, c, d, size @ ..] = self.bytes::<8>(at)?;
        let size = u64::from(u32::from_le_bytes(size));
        let stop = at + 8 + size.next_multiple_of(2);
        (stop <= end).then_some(([a, b, c, d], at + 8, stop))
    }

    /// `kind` türündeki ilk liste.
    fn list(&mut self, mut at: u64, end: u64, kind: &[u8; 4]) -> Option<(u64, u64)> {
        while at < end {
            let (name, body, stop) = self.chunk(at, end)?;
            if &name == b"LIST" && &self.bytes(body)? == kind {
                return Some((body + 4, stop));
            }
            at = stop;
        }
        None
    }

    fn avi(&mut self, end: u64) -> Option<Tracks> {
        let mut t = Tracks::default();
        let (mut at, end) = self.list(12, end, b"hdrl")?;
        while at < end {
            let (name, body, stop) = self.chunk(at, end)?;
            if &name == b"LIST" && &self.bytes(body)? == b"strl" {
                let (name, body, _) = self.chunk(body + 4, stop)?;
                match &self.bytes(body)? {
                    _ if &name != b"strh" => return None,
                    b"vids" => t.picture = true,
                    b"auds" => t.sound = true,
                    // DV kamerası ikisini tek akışa yazar.
                    b"iavs" => (t.picture, t.sound) = (true, true),
                    _ => {}
                }
            }
            at = stop;
        }
        Some(t)
    }

    /// MPEG-TS: kanalların akış listesi. Tanınmayan bir akış varsa "ses yok" denmez.
    fn ts(&mut self) -> Option<Tracks> {
        // Listeler saniyede birkaç kez yinelenir.
        const HEAD: u64 = 1 << 20;
        self.go(0)?;
        let mut head = Vec::new();
        self.f.by_ref().take(HEAD).read_to_end(&mut head).ok()?;
        let (start, size) = transport_stream(&head)?;
        let tables = |stream, id| {
            let mut all: Vec<_> = tables(head[start..].chunks(size), stream, id).collect();
            // Aynı liste yinelenip durur; arkasına başka kayıt eklenmiş dosyada değişir.
            all.dedup();
            all
        };
        let mut t = Tracks::default();
        let mut sure = true;
        for channel in tables(0, 0).iter().flat_map(|list| list.as_chunks::<4>().0) {
            let [0, 0, ..] = channel else {
                let lists = tables(pid(channel[2], channel[3]), 2);
                sure &= !lists.is_empty();
                for list in lists {
                    sure &= t.add(list).is_some();
                }
                continue;
            };
        }
        (sure || t.sound).then_some(t)
    }
}

impl Tracks {
    /// Bir kanalın akış listesi: her akışın türü ve tanımlayıcıları. `None`: içinde tanınmayan var.
    fn add(&mut self, list: &[u8]) -> Option<()> {
        let length = |at: usize| Some(usize::from(pid(*list.get(at)? & 0x0F, *list.get(at + 1)?)));
        let mut known = true;
        let mut at = 4 + length(2)?;
        let disc = list.get(4..at)?.windows(4).any(|w| w == b"HDMV");
        while let Some(&kind) = list.get(at) {
            let notes = at + 5..at + 5 + length(at + 3)?;
            at = notes.end;
            match (kind, private(list.get(notes)?)) {
                // MPEG-1, MPEG-2, MPEG-4, H.264, HEVC, VVC, VC-1.
                (0x01 | 0x02 | 0x10 | 0x1B | 0x24 | 0x33 | 0xEA, _) => self.picture = true,
                // MPEG, AAC, AC-3, E-AC-3.
                (0x03 | 0x04 | 0x0F | 0x11 | 0x81 | 0x87, _) | (0x06, Some(true)) => {
                    self.sound = true;
                }
                // Tablolar, zaman bilgisi, Blu-ray altyazısı.
                (0x05 | 0x15, _) | (0x06, Some(false)) => {}
                (0x90..=0x92, _) if disc => {}
                _ => known = false,
            }
        }
        known.then_some(())
    }
}

/// Türü "özel" yazılan akışın tanımlayıcıları: ses mi, altyazı ve teletekst gibi başka bir şey mi.
fn private(mut notes: &[u8]) -> Option<bool> {
    let mut other = None;
    while let [tag, len, rest @ ..] = notes {
        let (body, next) = rest.split_at_checked(usize::from(*len))?;
        match (tag, body) {
            (0x6A | 0x7A..=0x7C, _) => return Some(true),
            (0x05, b"AC-3" | b"EAC3" | b"DTS1" | b"DTS2" | b"DTS3" | b"Opus" | b"BSSD") => {
                return Some(true);
            }
            (0x45 | 0x46 | 0x56 | 0x59, _) | (0x05, b"KLVA" | b"ID3 ") => other = Some(false),
            _ => {}
        }
        notes = next;
    }
    other
}

/// 13 bitlik akış numarası (12 bitlik boylar da böyle yazılır).
fn pid(hi: u8, lo: u8) -> u16 {
    u16::from_be_bytes([hi & 0x1F, lo])
}

/// `stream` akışındaki `id` numaralı tabloların içeriği. Tek pakete sığmayan tablo okunmaz.
fn tables<'a>(
    packets: impl Iterator<Item = &'a [u8]>,
    stream: u16,
    id: u8,
) -> impl Iterator<Item = &'a [u8]> {
    packets.filter_map(move |p| {
        let [0x47, hi, lo, flags, rest @ ..] = p else {
            return None;
        };
        // Tablo bu pakette başlıyor ve paketin içeriği var.
        if pid(*hi, *lo) != stream || hi & 0x40 == 0 || flags & 0x10 == 0 {
            return None;
        }
        let extra = match flags & 0x20 {
            0 => 0,
            _ => 1 + usize::from(*rest.first()?),
        };
        let body = rest.get(extra..)?;
        let body = body.get(1 + usize::from(*body.first()?)..)?;
        let [kind, hi, lo, ..] = body else {
            return None;
        };
        // Sondaki dört bayt sağlamadır.
        let end = (3 + usize::from(pid(hi & 0x0F, *lo))).checked_sub(4)?;
        body.get(8..end).filter(|_| *kind == id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use Format::*;

    fn seen(bytes: &[u8], format: Format) -> Option<bool> {
        look(&mut Cursor::new(bytes), format)
    }

    fn bx(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u32 + 8).to_be_bytes();
        [&size[..], name, body].concat()
    }

    fn trak(handler: &[u8; 4]) -> Vec<u8> {
        let hdlr = bx(b"hdlr", &[&[0; 8][..], handler, &[0; 12]].concat());
        // Veri işleyicisi (`minf` içindeki ikinci `hdlr`) izin türü değildir.
        let data = bx(b"hdlr", &[&[0; 4][..], b"dhlrsoun", &[0; 12]].concat());
        let mdia = [bx(b"mdhd", &[0; 24]), hdlr, bx(b"minf", &data)].concat();
        bx(
            b"trak",
            &[bx(b"tkhd", &[0; 84]), bx(b"mdia", &mdia)].concat(),
        )
    }

    fn mp4(traks: &[&[u8; 4]]) -> Vec<u8> {
        let traks: Vec<u8> = traks.iter().flat_map(|h| trak(h)).collect();
        bx(b"moov", &[bx(b"mvhd", &[0; 100]), traks].concat())
    }

    #[test]
    fn mp4_and_mov_tracks() {
        let ftyp = bx(b"ftyp", b"isom\0\0\0\0");
        let film = bx(b"mdat", &[7; 5000]);
        for format in [Mp4, Mov] {
            for (tracks, sound) in [
                (&[b"vide", b"soun"][..], Some(true)),
                (&[b"vide"], Some(false)),
                (&[b"vide", b"tmcd"], Some(false)),
                // Görüntü de yoksa bu bir video değildir; bir şey söylenmez.
                (&[], None),
            ] {
                let moov = mp4(tracks);
                assert_eq!(seen(&[&ftyp[..], &moov, &film].concat(), format), sound);
                // Telefonlar izleri dosyanın sonuna yazar.
                assert_eq!(seen(&[&ftyp[..], &film, &moov].concat(), format), sound);
            }
        }
        // 4 GB'ı aşan kayıtta kutunun boyu 64 bittir.
        let mut long = [&1u32.to_be_bytes()[..], b"mdat", &5016u64.to_be_bytes()].concat();
        long.extend([7; 5000]);
        let file = [&ftyp[..], &long, &mp4(&[b"vide"])].concat();
        assert_eq!(seen(&file, Mp4), Some(false));
    }

    fn el(id: &[u8], body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u64 | 1 << 56).to_be_bytes();
        [id, &size, body].concat()
    }

    fn mkv(types: &[u8]) -> Vec<u8> {
        let entry = |t: &u8| el(&[0xAE], &[el(&[0xD7], &[1]), el(&[0x83], &[*t])].concat());
        el(
            &[0x16, 0x54, 0xAE, 0x6B],
            &types.iter().flat_map(entry).collect::<Vec<_>>(),
        )
    }

    #[test]
    fn matroska_and_webm_tracks() {
        let head = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"matroska"));
        let info = el(&[0x15, 0x49, 0xA9, 0x66], &[0; 40]);
        let cluster = el(&[0x1F, 0x43, 0xB6, 0x75], &[0; 3000]);
        for (types, sound) in [
            (&[1, 2][..], Some(true)),
            (&[1], Some(false)),
            (&[1, 17], Some(false)),
            (&[], None),
        ] {
            let body = [&info[..], &mkv(types), &cluster].concat();
            let known = [&head[..], &el(&[0x18, 0x53, 0x80, 0x67], &body)].concat();
            assert_eq!(seen(&known, Mkv), sound);
            // Canlı kaydedilen dosyada boy yazılı değildir.
            let live = [&head[..], &[0x18, 0x53, 0x80, 0x67, 0xFF], &body].concat();
            assert_eq!(seen(&live, Webm), sound);
        }
        // İzlerden önce kayıt başlıyorsa dosya baştan sona taranmaz.
        let late = [
            &head[..],
            &[0x18, 0x53, 0x80, 0x67, 0xFF],
            &cluster,
            &mkv(&[1]),
        ]
        .concat();
        assert_eq!(seen(&late, Mkv), None);
    }

    fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut c = [name, &(body.len() as u32).to_le_bytes()[..], body].concat();
        // Tek sayıda bayt çifte tamamlanır.
        c.resize(c.len().next_multiple_of(2), 0);
        c
    }

    #[test]
    fn avi_streams() {
        let stream = |kind: &&[u8; 4]| {
            let strh = chunk(b"strh", &[&kind[..], &[0; 52]].concat());
            let strf = chunk(b"strf", &[0; 41]);
            chunk(b"LIST", &[&b"strl"[..], &strh, &strf].concat())
        };
        for (kinds, sound) in [
            (&[b"vids", b"auds"][..], Some(true)),
            (&[b"vids"], Some(false)),
            // DV kamera: ses ve görüntü tek akışta.
            (&[b"iavs"], Some(true)),
            (&[], None),
        ] {
            let streams: Vec<u8> = kinds.iter().flat_map(stream).collect();
            let hdrl = [&b"hdrl"[..], &chunk(b"avih", &[0; 56]), &streams].concat();
            let body = [
                &b"AVI "[..],
                &chunk(b"LIST", &hdrl),
                &chunk(b"JUNK", &[0; 1001]),
                &chunk(b"LIST", b"movi1234"),
            ];
            assert_eq!(seen(&chunk(b"RIFF", &body.concat()), Avi), sound);
        }
    }

    /// MPEG-TS paketi (188 bayt): bölüm (`section`) pakete sığar, kalanı 0xFF.
    fn packet(pid: u16, section: &[u8]) -> Vec<u8> {
        let [hi, lo] = (0x4000 | pid).to_be_bytes();
        let mut p = [&[0x47, hi, lo, 0x10, 0][..], section].concat();
        p.resize(188, 0xFF);
        p
    }

    /// `table` numaralı bölüm: sabit başlık, içerik, sağlama (denetlenmez).
    fn section(table: u8, body: &[u8]) -> Vec<u8> {
        let [hi, lo] = (0xB000 | (body.len() as u16 + 9)).to_be_bytes();
        [&[table, hi, lo, 0, 1, 0xC1, 0, 0][..], body, &[0; 4]].concat()
    }

    /// Tek kanallı kayıt. Akış: tür ve tanımlayıcı (etiket, içerik).
    fn broadcast(streams: &[(u8, &[u8])]) -> Vec<u8> {
        let list = section(0, &[0, 1, 0xE1, 0]);
        let mut body = vec![0xE1, 1, 0xF0, 0];
        for (kind, note) in streams {
            body.extend([*kind, 0xE1, 1, 0xF0, note.len() as u8]);
            body.extend(*note);
        }
        let film = [&[0x47, 0x01, 0x01, 0x10][..], &[7; 184]].concat();
        let channel = packet(0x100, &section(2, &body));
        [film.repeat(3), packet(0, &list), channel, film.repeat(8)].concat()
    }

    #[test]
    fn transport_stream_tracks() {
        const H264: (u8, &[u8]) = (0x1B, &[]);
        for (streams, sound) in [
            (&[H264, (0x0F, &[])][..], Some(true)),
            (&[(0x02, &[]), (0x04, &[])], Some(true)),
            // Türü "özel" yazılan akışı tanımlayıcısı ele verir: AC-3 ses, altyazı, teletekst.
            (&[H264, (0x06, &[0x6A, 1, 0])], Some(true)),
            (
                &[H264, (0x06, &[0x05, 4, b'O', b'p', b'u', b's'])],
                Some(true),
            ),
            (
                &[H264, (0x06, &[0x59, 1, 0]), (0x06, &[0x56, 1, 0])],
                Some(false),
            ),
            (&[H264, (0x06, &[])], None),
            // Sesi ayrı dosyada olan internet yayını; yanında yalnız zaman bilgisi.
            (&[H264, (0x15, &[])], Some(false)),
            (&[(0x24, &[])], Some(false)),
            (&[H264, (0xF0, &[])], None),
            (&[(0x0F, &[])], Some(true)),
        ] {
            let film = broadcast(streams);
            assert_eq!(seen(&film, Ts), sound, "{streams:x?}");
            // Kamera kaydında her paketin önünde dört bayt daha vardır.
            let mts: Vec<u8> = film
                .chunks(188)
                .flat_map(|p| [&[0; 4][..], p].concat())
                .collect();
            assert_eq!(seen(&mts, Ts), sound, "{streams:x?}");
            // Kayıt paketin ortasından başlayabilir.
            assert_eq!(seen(&film[60..], Ts), sound, "{streams:x?}");
        }
        // Altyazı numaraları Blu-ray'e özgüdür; başka kayıtta aynı numara ses olabilir.
        let numbered = |mark: &[u8]| {
            let list = [&[0xE1, 1, 0xF0, mark.len() as u8][..], mark].concat();
            let list = [&list[..], &[0x1B, 0xE1, 1, 0xF0, 0, 0x90, 0xE1, 2, 0xF0, 0]].concat();
            let film = broadcast(&[H264]);
            let tables = [
                packet(0, &section(0, &[0, 1, 0xE1, 0])),
                packet(0x100, &section(2, &list)),
            ];
            seen(&[&tables.concat()[..], &film[188 * 5..]].concat(), Ts)
        };
        assert_eq!(numbered(&[0x05, 4, b'H', b'D', b'M', b'V']), Some(false));
        assert_eq!(numbered(&[]), None);
        // Sessiz bir açılışın arkasına eklenmiş film: sonraki listede ses var.
        let joined = [broadcast(&[H264]), broadcast(&[H264, (0x0F, &[])])].concat();
        assert_eq!(seen(&joined, Ts), Some(true));
        // Birden çok kanal varsa hepsine bakılmadan "ses yok" denmez.
        let two = section(0, &[0, 1, 0xE1, 0, 0, 2, 0xE2, 0]);
        let one = packet(
            0x100,
            &section(2, &[0xE1, 1, 0xF0, 0, 0x1B, 0xE1, 1, 0xF0, 0]),
        );
        let film = [packet(0, &two), one.repeat(5)].concat();
        assert_eq!(seen(&film, Ts), None);
    }

    #[test]
    fn damaged_files_say_nothing() {
        let good = [bx(b"ftyp", b"isom\0\0\0\0"), mp4(&[b"vide"])].concat();
        // Yarıda kesilmiş dosyada ses "yok" denmez.
        for n in 0..good.len() {
            assert_eq!(seen(&good[..n], Mp4), None, "{n}");
        }
        let endless = [bx(b"free", &[]), bx(b"free", &[]).repeat(100_000)].concat();
        assert_eq!(seen(&endless, Mp4), None);
        let film = broadcast(&[(0x1B, &[])]);
        for n in 0..film.len() {
            assert!(matches!(seen(&film[..n], Ts), None | Some(false)), "{n}");
            let mut hurt = film.clone();
            hurt[n] ^= 0xFF;
            seen(&hurt, Ts);
        }
        for bytes in [
            &[0; 64][..],
            &[0xFF; 64],
            b"RIFF\xff\xff\xff\xffAVI LIST\xff\xff\xff\xffhdrl",
        ] {
            for format in [Mp4, Mov, Mkv, Webm, Avi, Ts, Mp3] {
                assert_eq!(seen(bytes, format), None);
            }
        }
        assert_eq!(has_sound(Path::new("/yok/boyle/dosya.mp4"), Mp4), None);
    }
}
