//! Sunuma gömülü yazı tipleri (`.fntdata`). Kap EOT'dir; içindeki yazı tipi düz, XOR'lu ya da
//! MicroType Express ile sıkıştırılmış olabilir. İkisi de W3C'de yayımlıdır:
//! <https://www.w3.org/submissions/EOT/>, <https://www.w3.org/submissions/MTX/>.

use crate::glyph::{
    assemble, i16_at, mark_style, names, set, table, u16_at, u32_at, Dot, Glyph, MAX_DOTS,
};

/// Açılan bir bölümün en çok boyu.
const MAX_BLOCK: usize = 32 * 1024 * 1024;

/// Kabın içindeki yazı tipi, `family` adı ve verilen stille. Bozuk ya da gömülmesine izin verilmeyen
/// yazı tipi alınmaz.
pub(super) fn open(data: &[u8], family: &str, bold: bool, slanted: bool) -> Option<Vec<u8>> {
    let le = |i: usize| Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?));
    let (size, body, flags) = (le(0)? as usize, le(4)? as usize, le(12)?);
    if data.get(34..36)? != [0x4C, 0x50] {
        return None;
    }
    // İzin alanı: 2, "gömülemez" demektir.
    if le(32)? & 0xF == 2 {
        return None;
    }
    let mut body = data.get(size.checked_sub(body)?..size)?.to_vec();
    if flags & 0x1000_0000 != 0 {
        body.iter_mut().for_each(|b| *b ^= 0x50);
    }
    let font = if flags & 4 != 0 { expand(&body)? } else { body };
    rename(&font, family, bold, slanted)
}

/// Motor yazı tipini adından ve stil bitlerinden bulur; ikisi de sunumun söylediği gibi yazılır.
fn rename(font: &[u8], family: &str, bold: bool, slanted: bool) -> Option<Vec<u8>> {
    let count = usize::from(u16_at(font, 4)?);
    let mut all = vec![];
    for i in 0..count.min(64) {
        let tag: [u8; 4] = font.get(12 + i * 16..16 + i * 16)?.try_into().ok()?;
        // İnce ayar tabloları ve eski imza alınmaz.
        if matches!(
            &tag,
            b"name" | b"cvt " | b"fpgm" | b"prep" | b"gasp" | b"hdmx" | b"VDMX" | b"LTSH" | b"DSIG"
        ) || all.iter().any(|(t, _)| *t == tag)
        {
            continue;
        }
        all.push((tag, table(font, &tag)?.to_vec()));
    }
    let mut os2 = all
        .iter()
        .position(|t| &t.0 == b"OS/2")
        .map(|i| all.remove(i));
    let head = all.iter().position(|t| &t.0 == b"head")?;
    if let Some((_, os2)) = &mut os2 {
        // Satır ölçüsünün hangisi olduğunu söyleyen bit kalır.
        let typo = u16_at(os2, 62)? & 0x80;
        mark_style(os2, &mut all[head].1, bold, slanted);
        let marked = u16_at(os2, 62)? | typo;
        set(os2, 62, marked);
    } else if bold || slanted {
        return None;
    }
    all.extend(os2);
    all.push((*b"name", names(family, bold, slanted, "")));
    Some(assemble(font.get(..4)?.try_into().ok()?, all))
}

/// MicroType Express → TrueType.
fn expand(data: &[u8]) -> Option<Vec<u8>> {
    let long = |i: usize| Some(u32_at(data, i)? as usize >> 8);
    let (version, second) = (*data.first()?, long(4)?);
    // Üç bölümün ilki yeter: ötekiler ince ayar komutlarıdır.
    let block = unpack(data.get(10..second)?, version)?;
    let count = usize::from(u16_at(&block, 4)?);
    let mut all = vec![];
    for i in 0..count.min(64) {
        let at = 12 + i * 16;
        let tag: [u8; 4] = block.get(at..at + 4)?.try_into().ok()?;
        match &tag {
            b"glyf" => {
                let glyphs = usize::from(u16_at(table(&block, b"maxp")?, 4)?);
                let (glyf, loca) = outlines(&block, u32_at(&block, at + 8)? as usize, glyphs)?;
                all.push((*b"glyf", glyf));
                all.push((*b"loca", loca));
            }
            // Biçimi değişmiş tablolar gerekmez, `loca` yeniden kurulur.
            b"loca" | b"cvt " | b"hdmx" | b"VDMX" => {}
            _ => all.push((tag, table(&block, &tag)?.to_vec())),
        }
    }
    let head = all.iter_mut().find(|t| &t.0 == b"head")?;
    crate::glyph::set(&mut head.1, 50, 1);
    if let Some((_, maxp)) = all.iter_mut().find(|t| &t.0 == b"maxp") {
        // Komut kullanılmadığı için yığın ve bellek sınırları sıfırdır.
        if maxp.len() >= 32 {
            for at in [16, 18, 20, 22, 24, 26] {
                crate::glyph::set(maxp, at, 0);
            }
            crate::glyph::set(maxp, 14, 1);
        }
    }
    Some(assemble(block.get(..4)?.try_into().ok()?, all))
}

/// Sıkı yazılmış harfler → `glyf` ve `loca`.
fn outlines(b: &[u8], from: usize, count: usize) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut r = Reader { b, at: from };
    let (mut glyf, mut loca) = (vec![], vec![]);
    for _ in 0..count {
        loca.extend((glyf.len() as u32).to_be_bytes());
        r.glyph(&mut glyf)?;
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
        if glyf.len() > MAX_BLOCK {
            return None;
        }
    }
    loca.extend((glyf.len() as u32).to_be_bytes());
    Some((glyf, loca))
}

struct Reader<'b> {
    b: &'b [u8],
    at: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let v = *self.b.get(self.at)?;
        self.at += 1;
        Some(v)
    }

    fn short(&mut self) -> Option<u16> {
        let v = u16_at(self.b, self.at)?;
        self.at += 2;
        Some(v)
    }

    /// `255USHORT`: küçük sayılar tek bayttır.
    fn small(&mut self) -> Option<usize> {
        Some(match self.byte()? {
            253 => usize::from(self.short()?),
            254 => 506 + usize::from(self.byte()?),
            255 => 253 + usize::from(self.byte()?),
            v => usize::from(v),
        })
    }

    fn glyph(&mut self, out: &mut Vec<u8>) -> Option<()> {
        let start = self.at;
        let mut lines = i16_at(self.b, self.at)?;
        self.at += 2;
        if lines < 0 {
            return self.composite(start, out);
        }
        if lines == 0x7FFF {
            // Kutusu ayrıca yazılmış harf; kutu noktalardan yeniden bulunur.
            lines = self.short()? as i16;
            self.at += 8;
        }
        if lines <= 0 {
            return Some(());
        }
        let mut sizes = Vec::with_capacity(lines as usize);
        for i in 0..lines {
            // İlk çizginin son noktası, ötekilerin nokta sayısı yazılıdır.
            sizes.push(self.small()? + usize::from(i == 0));
        }
        let total = sizes.iter().sum::<usize>();
        if total > MAX_DOTS {
            return None;
        }
        let flags = self.at;
        self.at += total;
        let mut at = (0.0, 0.0);
        let mut index = flags;
        let mut glyph = Glyph::default();
        for n in sizes {
            let mut line = Vec::with_capacity(n);
            for _ in 0..n {
                let flag = *self.b.get(index)?;
                index += 1;
                let (dx, dy) = self.step(flag & 0x7F)?;
                at = (at.0 + dx, at.1 + dy);
                line.push(Dot {
                    x: at.0,
                    y: at.1,
                    on: flag & 0x80 == 0,
                });
            }
            glyph.lines.push(line);
        }
        // Yığına konan sayıların ve komutların boyu; kendileri öteki bölümlerdedir.
        self.small()?;
        self.small()?;
        out.extend(glyph.write());
        Some(())
    }

    /// Bir noktanın öncekinden farkı: `kind` boyları, ekleri ve yönleri söyler (128 birleşim).
    fn step(&mut self, kind: u8) -> Option<(f64, f64)> {
        let k = i32::from(kind);
        let way = |bit: i32, v: i32| if k & bit == 0 { -v } else { v };
        let mut next = || self.byte().map(i32::from);
        let (dx, dy) = match k {
            0..10 => (0, way(1, next()? + (k / 2) * 256)),
            10..20 => (way(1, next()? + (k - 10) / 2 * 256), 0),
            20..84 => {
                let (v, g) = (next()?, (k - 20) / 4);
                let (ax, ay) = (1 + g / 4 * 16, 1 + g % 4 * 16);
                (way(1, (v >> 4) + ax), way(2, (v & 15) + ay))
            }
            84..120 => {
                let g = (k - 84) / 4;
                let (ax, ay) = (1 + g / 3 * 256, 1 + g % 3 * 256);
                (way(1, next()? + ax), way(2, next()? + ay))
            }
            120..124 => {
                let (a, b, c) = (next()?, next()?, next()?);
                (way(1, a << 4 | b >> 4), way(2, (b & 15) << 8 | c))
            }
            _ => {
                let (a, b, c, d) = (next()?, next()?, next()?, next()?);
                (way(1, a << 8 | b), way(2, c << 8 | d))
            }
        };
        Some((dx.into(), dy.into()))
    }

    /// Birleşik harf TrueType'takiyle aynı yazılır; yalnız komutları ayrıdır.
    fn composite(&mut self, start: usize, out: &mut Vec<u8>) -> Option<()> {
        self.at = start + 10;
        let first = out.len();
        out.extend(self.b.get(start..self.at)?);
        for _ in 0..256 {
            let flags = self.short()?;
            let scale = match flags & 0xC8 {
                0 => 0,
                0x08 => 2,
                0x40 => 4,
                _ => 8,
            };
            let size = 2 + if flags & 1 != 0 { 4 } else { 2 } + scale;
            out.extend((flags & !0x0100).to_be_bytes());
            out.extend(self.b.get(self.at..self.at + size)?);
            self.at += size;
            if flags & 0x20 == 0 {
                if flags & 0x0100 != 0 {
                    self.small()?;
                    self.small()?;
                }
                return Some(());
            }
        }
        out.truncate(first);
        None
    }
}

/// Bit bit okuma, büyük uçtan.
struct Bits<'b> {
    b: &'b [u8],
    at: usize,
}

impl Bits<'_> {
    fn next(&mut self) -> Option<bool> {
        let v = self.b.get(self.at / 8)? >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(v == 1)
    }

    fn number(&mut self, bits: usize) -> Option<usize> {
        (0..bits).try_fold(0, |v, _| Some(v << 1 | usize::from(self.next()?)))
    }
}

#[derive(Clone, Copy, Default)]
struct Node {
    up: usize,
    /// Sol ve sağ çocuk; yaprakta kullanılmaz.
    kids: [usize; 2],
    /// Yapraksa simgesi.
    symbol: Option<usize>,
    weight: u32,
}

/// Kullanıldıkça kendini düzenleyen Huffman ağacı. Kök 1'dir; ağırlıklar sırayla azalır.
struct Tree {
    nodes: Vec<Node>,
    /// Simgenin ağaçtaki yeri.
    leaf: Vec<usize>,
}

impl Tree {
    fn new(symbols: usize) -> Self {
        let mut nodes = vec![Node::default(); 2 * symbols];
        for (i, n) in nodes.iter_mut().enumerate() {
            n.up = i / 2;
            n.kids = [2 * i, 2 * i + 1];
            n.symbol = i.checked_sub(symbols);
            n.weight = 1;
        }
        for i in (1..symbols).rev() {
            nodes[i].weight = nodes[2 * i].weight + nodes[2 * i + 1].weight;
        }
        let mut t = Tree {
            nodes,
            leaf: (symbols..2 * symbols).collect(),
        };
        // Başlangıçta sık geçmesi beklenen simgeler öne alınır.
        if (257..512).contains(&symbols) {
            let list = [256, 257]
                .into_iter()
                .chain([symbols - 3; 12])
                .chain([symbols - 2; 6]);
            list.for_each(|s| t.grow(t.leaf[s]));
        } else {
            for s in (0..symbols).chain(0..symbols) {
                t.grow(t.leaf[s]);
            }
        }
        t
    }

    fn swap(&mut self, a: usize, b: usize) {
        self.nodes.swap(a, b);
        let up = self.nodes[a].up;
        self.nodes[a].up = self.nodes[b].up;
        self.nodes[b].up = up;
        for i in [a, b] {
            match self.nodes[i].symbol {
                Some(s) => self.leaf[s] = i,
                None => {
                    for k in self.nodes[i].kids {
                        self.nodes[k].up = i;
                    }
                }
            }
        }
    }

    /// Yaprağın ve atalarının ağırlığını artırır; sıra bozulacaksa önce yer değiştirir.
    fn grow(&mut self, mut a: usize) {
        while a != 1 {
            let w = self.nodes[a].weight;
            let mut b = a;
            while b > 2 && self.nodes[b - 1].weight == w {
                b -= 1;
            }
            if b != a {
                self.swap(a, b);
                a = b;
            }
            self.nodes[a].weight += 1;
            a = self.nodes[a].up;
        }
        self.nodes[1].weight += 1;
    }

    fn read(&mut self, bits: &mut Bits) -> Option<usize> {
        let mut a = 1;
        loop {
            a = self.nodes[a].kids[usize::from(bits.next()?)];
            if let Some(s) = self.nodes[a].symbol {
                self.grow(a);
                return Some(s);
            }
        }
    }
}

/// Uzaklığı yazmak için gereken üçer bitlik simge sayısı.
fn ranges(size: usize) -> usize {
    (1..8).find(|n| 1usize << (3 * n) >= size).unwrap_or(8)
}

/// Bir bölümü açar: LZ kopyaları ve uyarlanan Huffman kodları.
fn unpack(data: &[u8], version: u8) -> Option<Vec<u8>> {
    let mut bits = Bits { b: data, at: 0 };
    let mut runs = (version != 1 && bits.next()?).then(Runs::default);
    let (mut far, mut long) = (Tree::new(8), Tree::new(8));
    let size = bits.number(24)?;
    let dup = 256 + 8 * ranges(size);
    let mut tree = Tree::new(dup + 3);
    // Sık geçen ikililer önceden bilinir sayılır.
    let mut seen: Vec<u8> = (0..32)
        .flat_map(|k| (0..96).flat_map(move |j| [k, j]))
        .chain((0..=255).flat_map(|j| [j; 4]))
        .collect();
    let known = seen.len();
    let mut out = vec![];
    while seen.len() < known + size {
        let from = seen.len();
        let s = tree.read(&mut bits)?;
        if s < 256 {
            seen.push(s as u8);
        } else if s >= dup {
            seen.push(seen[from - 2 * (s - dup + 1)]);
        } else {
            // Boy ikişer bitle yazılır; üçüncü bit sürdüğünü söyler.
            let mut part = s - 256;
            let digits = part / 8 + 1;
            part %= 8;
            let mut length = part & 3;
            while part & 4 != 0 {
                part = long.read(&mut bits)?;
                length = length.checked_mul(4)? | (part & 3);
                if length > size {
                    return None;
                }
            }
            let mut back = 0;
            for _ in 0..digits {
                back = back << 3 | far.read(&mut bits)?;
            }
            back += 1;
            // Uzaktan kopya en az üç bayttır.
            length += 2 + usize::from(back >= 512);
            let start = from.checked_sub(back + length - 1)?;
            for i in start..start + length {
                seen.push(seen[i]);
            }
        }
        match &mut runs {
            Some(r) => {
                for v in &seen[from..] {
                    r.add(*v, &mut out);
                }
            }
            None => out.extend_from_slice(&seen[from..]),
        }
        if out.len() > MAX_BLOCK {
            return None;
        }
    }
    (seen.len() == known + size).then_some(out)
}

/// Yinelenen baytlar: kaçış, sayı, bayt.
#[derive(Default)]
struct Runs {
    escape: Option<u8>,
    state: u8,
    count: u8,
}

impl Runs {
    fn add(&mut self, v: u8, out: &mut Vec<u8>) {
        let Some(escape) = self.escape else {
            // İlk bayt kaçışın kendisidir.
            self.escape = Some(v);
            return;
        };
        match self.state {
            0 if v == escape => self.state = 1,
            0 => out.push(v),
            1 if v == 0 => {
                out.push(escape);
                self.state = 0;
            }
            1 => {
                self.count = v;
                self.state = 2;
            }
            _ => {
                out.extend(std::iter::repeat_n(v, usize::from(self.count)));
                self.state = 0;
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Kap: başlığın okunan alanları ve yazı tipi.
    pub fn wrap(font: &[u8], flags: u32, kind: u32) -> Vec<u8> {
        let mut out = vec![0; 100];
        let total = (100 + font.len()) as u32;
        for (at, v) in [(0, total), (4, font.len() as u32), (12, flags), (32, kind)] {
            out[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        out[34..36].copy_from_slice(&[0x4C, 0x50]);
        out.extend(font);
        out
    }

    #[derive(Default)]
    struct Pen(Vec<bool>);

    impl Pen {
        fn number(&mut self, v: usize, bits: usize) {
            self.0.extend((0..bits).rev().map(|i| v >> i & 1 == 1));
        }

        fn symbol(&mut self, t: &mut Tree, s: usize) {
            let mut a = t.leaf[s];
            let mut path = vec![];
            while a != 1 {
                let up = t.nodes[a].up;
                path.push(t.nodes[up].kids[1] == a);
                a = up;
            }
            self.0.extend(path.into_iter().rev());
            t.grow(t.leaf[s]);
        }

        fn bytes(&self) -> Vec<u8> {
            self.0
                .chunks(8)
                .map(|c| {
                    c.iter()
                        .enumerate()
                        .fold(0, |v, (i, b)| v | u8::from(*b) << (7 - i))
                })
                .collect()
        }
    }

    /// Sıkıştırıcının sadesi: yakındaki yinelemeler kopya, ötekiler tek bayt.
    fn pack(data: &[u8], runs: bool) -> Vec<u8> {
        let mut pen = Pen::default();
        pen.0.push(runs);
        let (mut far, mut long) = (Tree::new(8), Tree::new(8));
        pen.number(data.len(), 24);
        let dup = 256 + 8 * ranges(data.len());
        let mut tree = Tree::new(dup + 3);
        let mut p = 0;
        while p < data.len() {
            let best = (p.saturating_sub(700)..p)
                .map(|s| {
                    let most = (p - s).min(data.len() - p).min(300);
                    let n = (0..most).take_while(|i| data[s + i] == data[p + i]).count();
                    (n, s)
                })
                .max()
                .unwrap_or((0, 0));
            if let Some(k) = [2, 4, 6]
                .iter()
                .position(|k| p >= *k && data[p - k] == data[p])
            {
                if best.0 < 4 {
                    pen.symbol(&mut tree, dup + k);
                    p += 1;
                    continue;
                }
            }
            if best.0 < 4 {
                pen.symbol(&mut tree, data[p].into());
                p += 1;
                continue;
            }
            let (n, start) = best;
            let back = p - start - n + 1;
            let code = n - 2 - usize::from(back >= 512);
            let parts = (1..).find(|g| code >> (2 * g) == 0).unwrap();
            let digits = (1..).find(|g| (back - 1) >> (3 * g) == 0).unwrap();
            for i in (0..parts).rev() {
                let part = code >> (2 * i) & 3 | if i > 0 { 4 } else { 0 };
                if i + 1 == parts {
                    pen.symbol(&mut tree, 256 + (digits - 1) * 8 + part);
                } else {
                    pen.symbol(&mut long, part);
                }
            }
            for i in (0..digits).rev() {
                pen.symbol(&mut far, (back - 1) >> (3 * i) & 7);
            }
            p += n;
        }
        pen.bytes()
    }

    #[test]
    fn packed_blocks_open_again() {
        let mut data: Vec<u8> = (0..4000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        data.extend_from_within(100..900);
        data.extend([1, 2, 1, 2, 1, 2, 7, 7, 7, 7, 7, 7, 7, 7]);
        data.extend_from_within(4000..4200);
        let packed = pack(&data, false);
        assert!(packed.len() < data.len());
        assert_eq!(unpack(&packed, 3).unwrap(), data);
        assert_eq!(unpack(&[], 3), None);
        assert_eq!(unpack(&packed[..packed.len() / 2], 3), None);
        // Yinelenen baytlar: 9 kaçış imi, 9 5 7 beş tane yedi, 9 0 kaçışın kendisi.
        let packed = pack(&[9, 1, 2, 9, 5, 7, 9, 0], true);
        assert_eq!(unpack(&packed, 3).unwrap(), [1, 2, 7, 7, 7, 7, 7, 9]);
    }

    /// Bir farkın en kısa yazılışı: 128 birleşimin uygun olanı ve baytları.
    fn triplet(dx: i32, dy: i32) -> (u8, Vec<u8>) {
        let (a, b) = (dx.abs(), dy.abs());
        let sign = i32::from(dx > 0) | i32::from(dy > 0) << 1;
        let (k, bytes) = if dx == 0 && b < 1280 {
            (b / 256 * 2 + i32::from(dy > 0), vec![b % 256])
        } else if dy == 0 && a < 1280 {
            (10 + a / 256 * 2 + i32::from(dx > 0), vec![a % 256])
        } else if (1..65).contains(&a) && (1..65).contains(&b) {
            let (x, y) = (a - 1, b - 1);
            (
                20 + x / 16 * 16 + y / 16 * 4 + sign,
                vec![((x % 16) << 4) | (y % 16)],
            )
        } else if (1..769).contains(&a) && (1..769).contains(&b) {
            let (x, y) = (a - 1, b - 1);
            (
                84 + x / 256 * 12 + y / 256 * 4 + sign,
                vec![x % 256, y % 256],
            )
        } else if a < 4096 && b < 4096 {
            (120 + sign, vec![a >> 4, (a & 15) << 4 | b >> 8, b & 255])
        } else {
            (124 + sign, vec![a >> 8, a & 255, b >> 8, b & 255])
        };
        (k as u8, bytes.into_iter().map(|v| v as u8).collect())
    }

    /// Gömülü bir yazı tipinin MicroType Express hâli.
    fn express(font: &[u8]) -> Vec<u8> {
        let small = |v: usize, out: &mut Vec<u8>| {
            if v < 253 {
                out.push(v as u8);
            } else {
                out.push(253);
                out.extend((v as u16).to_be_bytes());
            }
        };
        let (loca, glyf) = (table(font, b"loca").unwrap(), table(font, b"glyf").unwrap());
        let long = u16_at(table(font, b"head").unwrap(), 50) == Some(1);
        let at = |i: usize| match long {
            true => u32_at(loca, i * 4).unwrap() as usize,
            false => usize::from(u16_at(loca, i * 2).unwrap()) * 2,
        };
        let mut packed = vec![];
        for i in 0..usize::from(u16_at(table(font, b"maxp").unwrap(), 4).unwrap()) {
            let o = &glyf[at(i)..at(i + 1)];
            if o.is_empty() {
                packed.extend([0, 0]);
            } else if let Some(g) = Glyph::read(o) {
                packed.extend((g.lines.len() as u16).to_be_bytes());
                for (i, l) in g.lines.iter().enumerate() {
                    small(l.len() - usize::from(i == 0), &mut packed);
                }
                let (mut flags, mut steps) = (vec![], vec![]);
                let mut last = (0.0, 0.0);
                for d in g.lines.iter().flatten() {
                    let (k, b) = triplet((d.x - last.0) as i32, (d.y - last.1) as i32);
                    flags.push(k | if d.on { 0 } else { 0x80 });
                    steps.extend(b);
                    last = (d.x, d.y);
                }
                packed.extend(flags);
                packed.extend(steps);
                packed.extend([0, 0]);
            } else {
                // Komutları olmayan birleşik harf olduğu gibi geçer.
                let mut end = 10;
                loop {
                    let f = u16_at(o, end).unwrap();
                    let scale = [(0x08, 2), (0x40, 4), (0x80, 8)];
                    let scale = scale.iter().find(|s| f & s.0 != 0).map_or(0, |s| s.1);
                    end += 4 + if f & 1 != 0 { 4 } else { 2 } + scale;
                    if f & 0x20 == 0 {
                        packed.extend(&o[..end]);
                        if f & 0x0100 != 0 {
                            packed.extend([0, 0]);
                        }
                        break;
                    }
                }
            }
        }
        let mut all = vec![(*b"glyf", packed), (*b"loca", vec![])];
        for tag in [
            b"head", b"hhea", b"maxp", b"hmtx", b"OS/2", b"cmap", b"post",
        ] {
            all.push((*tag, table(font, tag).unwrap().to_vec()));
        }
        let block = pack(&assemble([0, 1, 0, 0], all), false);
        let end = (10 + block.len()) as u32;
        let mut out = vec![3, 0, 0, 0];
        for v in [end, end] {
            out.extend(&v.to_be_bytes()[1..]);
        }
        out.extend(block);
        out
    }

    struct Lines(Vec<String>);
    impl ttf_parser::OutlineBuilder for Lines {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.push(format!("M{x} {y}"));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.push(format!("L{x} {y}"));
        }
        fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
            self.0.push(format!("Q{a} {b} {x} {y}"));
        }
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
            self.0.push(format!("C{x} {y}"));
        }
        fn close(&mut self) {}
    }

    fn sample() -> Vec<u8> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/fonts/Caladea-Regular.ttf"
        ))
        .unwrap()
    }

    #[test]
    fn a_compressed_font_keeps_its_letters() {
        let font = sample();
        let open = super::open(&wrap(&express(&font), 4, 0), "Deneme pfe", true, false).unwrap();
        let (a, b) = (
            ttf_parser::Face::parse(&font, 0).unwrap(),
            ttf_parser::Face::parse(&open, 0).unwrap(),
        );
        assert!(b.is_bold() && !b.is_italic());
        let mut seen = 0;
        for c in (0x21..0x250).filter_map(char::from_u32) {
            let Some(g) = a.glyph_index(c) else { continue };
            let draw = |f: &ttf_parser::Face| {
                let mut l = Lines(vec![]);
                f.outline_glyph(g, &mut l);
                (l.0, f.glyph_hor_advance(g))
            };
            assert_eq!(b.glyph_index(c), Some(g));
            assert_eq!(draw(&a), draw(&b), "{c}");
            seen += 1;
        }
        assert!(seen > 300, "{seen}");
    }

    #[test]
    fn plain_and_masked_fonts_open_and_forbidden_ones_do_not() {
        let font = sample();
        assert!(super::open(&wrap(&font, 0, 0), "a", false, false).is_some());
        let masked: Vec<u8> = font.iter().map(|b| b ^ 0x50).collect();
        assert!(super::open(&wrap(&masked, 0x1000_0000, 8), "a", false, false).is_some());
        assert!(super::open(&wrap(&font, 0, 2), "a", false, false).is_none());
    }

    /// Bozuk yazı tipi sessizce atlanır; açan kod ne durur ne de sınırı aşar.
    #[test]
    fn damaged_fonts_end_quietly() {
        let good = wrap(&express(&sample()), 4, 0);
        let mut seed = 5u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % n
        };
        for round in 0..60 {
            let mut bad = good.clone();
            for _ in 0..1 + round % 5 {
                let at = if round % 3 == 0 {
                    next(140)
                } else {
                    next(bad.len())
                };
                bad[at] ^= 1 << next(8);
            }
            super::open(&bad, "a", false, false);
            bad.truncate(next(good.len()));
            super::open(&bad, "a", false, false);
        }
    }
}
