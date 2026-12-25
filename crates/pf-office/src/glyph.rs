//! TrueType harflerinin çizgileri (`glyf`): okuma, yazma ve yazı tipi dosyasının kurulması. İnce ayar
//! komutları okunmaz; PDF'te işe yaramazlar.

/// Bir harfte en çok bu kadar nokta olur.
pub(crate) const MAX_DOTS: usize = 40_000;

pub(crate) fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

pub(crate) fn i16_at(b: &[u8], i: usize) -> Option<i16> {
    u16_at(b, i).map(|v| v as i16)
}

pub(crate) fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

pub(crate) fn set(b: &mut [u8], i: usize, v: u16) {
    if let Some(s) = b.get_mut(i..i + 2) {
        s.copy_from_slice(&v.to_be_bytes());
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dot {
    pub x: f64,
    pub y: f64,
    /// Eğrinin üstünde; değilse eğriyi çeken nokta.
    pub on: bool,
}

/// Tek parça harf: kapalı çizgiler.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Glyph {
    pub lines: Vec<Vec<Dot>>,
}

impl Glyph {
    /// `glyf`teki tek parça harf; birleşik harfte `None`.
    pub fn read(o: &[u8]) -> Option<Self> {
        let count = usize::try_from(i16_at(o, 0)?).ok()?;
        let ends = (0..count)
            .map(|i| u16_at(o, 10 + i * 2).map(usize::from))
            .collect::<Option<Vec<_>>>()?;
        let total = ends.last().map_or(0, |e| e + 1);
        let code = usize::from(u16_at(o, 10 + count * 2)?);
        let mut i = 12 + count * 2 + code;
        let mut flags = Vec::with_capacity(total);
        while flags.len() < total {
            let f = *o.get(i)?;
            i += 1;
            flags.push(f);
            if f & 8 != 0 {
                flags.extend(std::iter::repeat_n(f, usize::from(*o.get(i)?)));
                i += 1;
            }
        }
        flags.truncate(total);
        // Önce bütün x'ler, sonra bütün y'ler; her biri öncekinden fark olarak.
        let mut axis = |short: u8, same: u8| -> Option<Vec<i32>> {
            let mut at = 0i32;
            flags
                .iter()
                .map(|f| {
                    at += match (f & short != 0, f & same != 0) {
                        (true, plus) => {
                            let d = i32::from(*o.get(i)?);
                            i += 1;
                            if plus {
                                d
                            } else {
                                -d
                            }
                        }
                        (false, true) => 0,
                        (false, false) => {
                            let d = i32::from(i16_at(o, i)?);
                            i += 2;
                            d
                        }
                    };
                    Some(at)
                })
                .collect()
        };
        let (xs, ys) = (axis(2, 16)?, axis(4, 32)?);
        let mut lines = vec![];
        let mut from = 0;
        for end in ends {
            let line = (from..end + 1).map(|k| {
                Some(Dot {
                    x: f64::from(*xs.get(k)?),
                    y: f64::from(*ys.get(k)?),
                    on: flags.get(k)? & 1 != 0,
                })
            });
            lines.push(line.collect::<Option<Vec<_>>>()?);
            from = end + 1;
        }
        Some(Glyph { lines })
    }

    /// Çevreleyen kutu: sol, alt, sağ, üst.
    pub fn bounds(&self) -> Option<[f64; 4]> {
        let mut all = self.lines.iter().flatten();
        let first = all.next()?;
        Some(
            all.fold([first.x, first.y, first.x, first.y], |[l, b, r, t], d| {
                [l.min(d.x), b.min(d.y), r.max(d.x), t.max(d.y)]
            }),
        )
    }

    /// Kutusu yatayda `k` katına çıkar, yüksekliği aynı kalır; harfin çizgileri `from`
    /// kalınlığından (dik, yatay) `to` kalınlığına gelir.
    pub fn reshape(&mut self, k: f64, from: (f64, f64), to: (f64, f64)) {
        let Some([l, b, r, t]) = self.bounds() else {
            return;
        };
        // Bir eksende ölçek, kayma ve çizgilerin iki yandan kalınlaşması.
        let axis = |low: f64, high: f64, k: f64, from: f64, to: f64| {
            let size = high - low;
            if size < from * 1.6 {
                // Kendisi çizgi olan harfin (l, i, nokta, tire) ortası yerinde kalır.
                let s = to / from.max(1.0);
                return (s, (low + high) / 2.0 * (k - s), 0.0);
            }
            let s = (k * size - to) / (size - from);
            let grow = ((to - s * from) / 2.0).clamp(-0.3 * from, 0.3 * from);
            let s = (k * size - 2.0 * grow) / size;
            (s, k * low + grow - s * low, grow)
        };
        let (sx, mx, gx) = axis(l, r, k, from.0, to.0);
        let (sy, my, gy) = axis(b, t, 1.0, from.1, to.1);
        for line in &mut self.lines {
            for d in line.iter_mut() {
                (d.x, d.y) = (d.x * sx + mx, d.y * sy + my);
            }
            if gx.abs() + gy.abs() < 0.5 {
                continue;
            }
            let old = line.clone();
            let n = old.len();
            // Aynı yerdeki noktalar yön vermez.
            let way = |i: usize, step: usize| {
                (1..n).find_map(|j| {
                    let o = old[(i + j * step) % n];
                    let (x, y) = (o.x - old[i].x, o.y - old[i].y);
                    let far = x.hypot(y);
                    (far > 0.01).then(|| (x / far, y / far))
                })
            };
            for (i, d) in line.iter_mut().enumerate() {
                let (Some(back), Some(next)) = (way(i, n - 1), way(i, 1)) else {
                    continue;
                };
                // Dolu yan yolun sağındadır; dışarısı soldadır.
                let (a, b) = ((back.1, -back.0), (-next.1, next.0));
                let turn = 1.0 + a.0 * b.0 + a.1 * b.1;
                // Sivri uç uzayıp gitmez.
                let turn = turn.max(0.25);
                d.x += (a.0 + b.0) / turn * gx;
                d.y += (a.1 + b.1) / turn * gy;
            }
        }
    }

    pub fn write(&self) -> Vec<u8> {
        let Some(bounds) = self.bounds() else {
            return vec![];
        };
        let whole = |v: f64| v.round().clamp(-32_768.0, 32_767.0) as i16;
        let mut out = (self.lines.len() as u16).to_be_bytes().to_vec();
        for v in bounds {
            out.extend(whole(v).to_be_bytes());
        }
        let mut end = 0;
        for l in &self.lines {
            end += l.len();
            out.extend((end.saturating_sub(1) as u16).to_be_bytes());
        }
        out.extend([0, 0]);
        let (mut xs, mut ys) = (vec![], vec![]);
        let mut at = (0i32, 0i32);
        for d in self.lines.iter().flatten() {
            let to = (i32::from(whole(d.x)), i32::from(whole(d.y)));
            let mut flag = u8::from(d.on);
            for (d, short, same, list) in
                [(to.0 - at.0, 2, 16, &mut xs), (to.1 - at.1, 4, 32, &mut ys)]
            {
                if d == 0 {
                    flag |= same;
                } else if d.abs() < 256 {
                    flag |= short | if d > 0 { same } else { 0 };
                    list.push(d.unsigned_abs() as u8);
                } else {
                    list.extend((d as i16).to_be_bytes());
                }
            }
            out.push(flag);
            at = to;
        }
        out.extend(xs);
        out.extend(ys);
        out
    }
}

/// Dosyadaki tablo.
pub(crate) fn table<'d>(data: &'d [u8], tag: &[u8; 4]) -> Option<&'d [u8]> {
    let count = u16_at(data, 4)? as usize;
    (0..count).find_map(|i| {
        let at = 12 + i * 16;
        (data.get(at..at + 4)? == tag).then_some(())?;
        let from = u32_at(data, at + 8)? as usize;
        data.get(from..from.checked_add(u32_at(data, at + 12)? as usize)?)
    })
}

/// Aile ve stil adı. `prefix`: PDF'te görünen adın başı.
pub(crate) fn names(family: &str, bold: bool, slanted: bool, prefix: &str) -> Vec<u8> {
    let style = match (bold, slanted) {
        (false, false) => "Regular",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (true, true) => "Bold Italic",
    };
    let full = format!("{family} {style}");
    let short: String = format!("{prefix}{full}")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let list = [(1u16, family), (2, style), (4, &full), (6, &short)];
    let mut text: Vec<u8> = vec![];
    let mut out = vec![0, 0, 0, list.len() as u8, 0, 6 + list.len() as u8 * 12];
    for (id, s) in list {
        let bytes: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
        for v in [3, 1, 0x409, id, bytes.len() as u16, text.len() as u16] {
            out.extend(v.to_be_bytes());
        }
        text.extend(bytes);
    }
    out.extend(text);
    out
}

/// Stil bitleri: motor kalını ve eğiği bunlardan tanır.
pub(crate) fn mark_style(os2: &mut [u8], head: &mut [u8], bold: bool, slanted: bool) {
    set(os2, 4, if bold { 700 } else { 400 });
    set(
        os2,
        62,
        match (bold, slanted) {
            (false, false) => 0x40,
            (b, s) => u16::from(s) | u16::from(b) << 5,
        },
    );
    set(head, 44, u16::from(bold) | u16::from(slanted) << 1);
}

/// Tabloları tek dosyada toplar; `head`: dosyanın ilk dört baytı.
pub(crate) fn assemble(head: [u8; 4], mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    let n = tables.len() as u16;
    let log = 15 - n.leading_zeros() as u16;
    let range = 16 << log;
    let mut out = head.to_vec();
    for v in [n, range, log, n * 16 - range] {
        out.extend(v.to_be_bytes());
    }
    let mut at = 12 + tables.len() * 16;
    for (tag, t) in &tables {
        let sum = t.chunks(4).fold(0u32, |s, c| {
            let mut w = [0; 4];
            w[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(w))
        });
        out.extend(tag);
        for v in [sum, at as u32, t.len() as u32] {
            out.extend(v.to_be_bytes());
        }
        at += t.len().div_ceil(4) * 4;
    }
    for (_, t) in tables {
        out.extend(&t);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gömülü bütün yazı tiplerinin tek parça harfleri okunup yazılınca aynı kalır.
    #[test]
    fn a_glyph_survives_a_round_trip() {
        for name in [
            "Carlito-Regular",
            "DejaVuSans-Bold",
            "LiberationSerif-Italic",
        ] {
            let path = format!("{}/fonts/{name}.ttf", env!("CARGO_MANIFEST_DIR"));
            let data = std::fs::read(path).unwrap();
            let (loca, glyf) = (
                table(&data, b"loca").unwrap(),
                table(&data, b"glyf").unwrap(),
            );
            let long = u16_at(table(&data, b"head").unwrap(), 50) == Some(1);
            let at = |i: usize| {
                if long {
                    u32_at(loca, i * 4).unwrap() as usize
                } else {
                    usize::from(u16_at(loca, i * 2).unwrap()) * 2
                }
            };
            let mut seen = 0;
            for i in 0..loca.len() / if long { 4 } else { 2 } - 1 {
                let o = &glyf[at(i)..at(i + 1)];
                let Some(g) = Glyph::read(o) else { continue };
                assert_eq!(Glyph::read(&g.write()).as_ref(), Some(&g), "{name} {i}");
                seen += 1;
            }
            assert!(seen > 1000, "{name}: {seen}");
        }
    }

    /// Halka: dışı saat yönünde, içi ters yönde.
    fn ring() -> Glyph {
        let line = |dots: [(i32, i32); 4]| {
            let dot = |(x, y): (i32, i32)| Dot {
                x: x.into(),
                y: y.into(),
                on: true,
            };
            dots.map(dot).to_vec()
        };
        Glyph {
            lines: vec![
                line([(50, 0), (50, 700), (550, 700), (550, 0)]),
                line([(130, 60), (470, 60), (470, 640), (130, 640)]),
            ],
        }
    }

    #[test]
    fn strokes_keep_their_weight_while_the_box_stretches() {
        for (k, to) in [
            (1.0, (80.0, 60.0)),
            (1.2, (70.0, 50.0)),
            (0.8, (100.0, 70.0)),
        ] {
            let mut g = ring();
            g.reshape(k, (80.0, 60.0), to);
            let b = g.bounds().unwrap();
            for (got, want) in b.iter().zip([50.0 * k, 0.0, 550.0 * k, 700.0]) {
                assert!((got - want).abs() < 0.01, "{k}: {b:?}");
            }
            // İç kutunun kenarı, dıştakinden çizgi kalınlığı kadar içeridedir.
            let inner = Glyph {
                lines: vec![g.lines[1].clone()],
            };
            let i = inner.bounds().unwrap();
            assert!((i[0] - b[0] - to.0).abs() < 0.01 && (i[1] - b[1] - to.1).abs() < 0.01);
        }
        // Tek çizgiden ibaret harf ortasından inceliyor.
        let mut l = Glyph {
            lines: vec![ring().lines[0].clone()],
        };
        l.lines[0].iter_mut().for_each(|d| d.x = d.x.min(130.0));
        l.reshape(1.5, (80.0, 60.0), (40.0, 30.0));
        assert_eq!(l.bounds(), Some([115.0, 0.0, 155.0, 700.0]));
    }

    #[test]
    fn broken_glyphs_are_refused() {
        let square = Glyph {
            lines: vec![[(0, 0), (0, 500), (700, 500), (700, 0)]
                .map(|(x, y)| Dot {
                    x: x.into(),
                    y: y.into(),
                    on: true,
                })
                .to_vec()],
        };
        let bytes = square.write();
        assert_eq!(square.bounds(), Some([0.0, 0.0, 700.0, 500.0]));
        for n in 0..bytes.len() {
            assert_eq!(Glyph::read(&bytes[..n]), None);
        }
        assert_eq!(Glyph::read(&[0xFF, 0xFF, 0, 0]), None);
        assert_eq!(Glyph::default().write(), Vec::<u8>::new());
    }
}
