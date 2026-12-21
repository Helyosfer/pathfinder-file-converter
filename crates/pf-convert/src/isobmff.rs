//! ISO taban medya dosyası (ISOBMFF) kutuları ve HEIF `meta` kutusu (ISO/IEC 14496-12, 23008-12).
//!
//! Yalnızca resim çözmek için gerekenler okunur: birincil öğe, öğe türleri, verinin yeri,
//! öğeler arası bağlar ve öğe özellikleri. Bozuk ya da tutarsız yapı `None` döner; hiçbir
//! uzunluk alanına okumadan önce güvenilmez.

/// Büyük-sonlu (big-endian) okuyucu. Tampon biterse `None`.
pub(crate) struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Reader { b }
    }

    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.b.len() {
            return None;
        }
        let (head, rest) = self.b.split_at(n);
        self.b = rest;
        Some(head)
    }

    pub fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.b)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.bytes(2)?.try_into().ok()?))
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.bytes(4)?.try_into().ok()?))
    }

    pub fn fourcc(&mut self) -> Option<[u8; 4]> {
        self.bytes(4)?.try_into().ok()
    }

    /// 0, 4 ya da 8 baytlık işaretsiz tamsayı (`iloc` alan boyları).
    pub fn sized(&mut self, size: u8) -> Option<u64> {
        match size {
            0 => Some(0),
            4 => self.u32().map(u64::from),
            8 => Some(u64::from_be_bytes(self.bytes(8)?.try_into().ok()?)),
            _ => None,
        }
    }

    /// Tam kutu (full box) başlığı: sürüm ve 24 bitlik bayraklar.
    pub fn full_box(&mut self) -> Option<(u8, u32)> {
        let v = self.u32()?;
        Some(((v >> 24) as u8, v & 0x00FF_FFFF))
    }
}

/// Kutu yazar. Boy 32 bite sığmalıdır (çağıran denetler).
pub(crate) fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

/// Tam kutu (sürüm + bayraklar) yazar.
pub(crate) fn full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut b = (u32::from(version) << 24 | flags).to_be_bytes().to_vec();
    b.extend_from_slice(body);
    bx(kind, &b)
}

pub(crate) struct Box<'a> {
    pub kind: [u8; 4],
    pub body: &'a [u8],
}

/// `data` içindeki ardışık kutular. Yapı bozuksa `None`. Boyu 0 olan kutu kabın sonuna kadar
/// uzanır (genellikle dosyanın son kutusu `mdat`).
pub(crate) fn children(data: &[u8]) -> Option<Vec<Box<'_>>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < data.len() {
        let mut r = Reader::new(data.get(i..)?);
        let size32 = r.u32()?;
        let kind = r.fourcc()?;
        let (header, size) = match size32 {
            0 => (8, data.len() - i),
            1 => (16, usize::try_from(r.sized(8)?).ok()?),
            s => (8, s as usize),
        };
        if size < header || i.checked_add(size)? > data.len() {
            return None;
        }
        out.push(Box {
            kind,
            body: &data[i + header..i + size],
        });
        i += size;
    }
    Some(out)
}

/// Dosyanın en üst düzeyindeki ilk `kind` kutusunun içeriği. Kutu öncesindeki yapı bozuksa
/// `None`; bulunan kutudan sonrası (ör. kesik bir `mdat`) aramayı etkilemez.
pub(crate) fn top_level_box<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let mut i = 0usize;
    while i + 8 <= data.len() {
        let mut r = Reader::new(&data[i..]);
        let size32 = r.u32()?;
        let k = r.fourcc()?;
        let (header, size) = match size32 {
            0 => (8, data.len() - i),
            1 => (16, usize::try_from(r.sized(8)?).ok()?),
            s => (8, s as usize),
        };
        if size < header || i.checked_add(size)? > data.len() {
            return None;
        }
        if &k == kind {
            return Some(&data[i + header..i + size]);
        }
        i += size;
    }
    None
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Prop<'a> {
    /// Resim boyutu (`ispe`).
    Size {
        w: u32,
        h: u32,
    },
    /// Saat yönünün tersine `n` × 90° döndürme (`irot`).
    Rotate(u8),
    /// Aynalama (`imir`): 0 = dikey eksen (sol ↔ sağ), 1 = yatay eksen (üst ↔ alt).
    Mirror(u8),
    /// Kırpma (`clap`): genişlik, yükseklik, yatay ve dikey kayma; her biri pay/payda.
    Crop([(i64, i64); 4]),
    /// Gömülü ICC renk profili (`colr` / `prof`, `rICC`).
    Icc(&'a [u8]),
    /// H.273 renk kodları (`colr` / `nclx`).
    Nclx {
        primaries: u16,
        transfer: u16,
        matrix: u16,
        full_range: bool,
    },
    /// HEVC yapılandırma kaydı (`hvcC`, ISO/IEC 14496-15).
    HvcC(&'a [u8]),
    /// Yardımcı resim türü (`auxC`), ör. saydamlık için
    /// `urn:mpeg:mpegB:cicp:systems:auxiliary:alpha`.
    Aux(&'a [u8]),
    Other,
}

fn parse_prop<'a>(b: &Box<'a>) -> Option<Prop<'a>> {
    let mut r = Reader::new(b.body);
    Some(match &b.kind {
        b"ispe" => {
            r.full_box()?;
            Prop::Size {
                w: r.u32()?,
                h: r.u32()?,
            }
        }
        b"irot" => Prop::Rotate(r.u8()? & 3),
        b"imir" => Prop::Mirror(r.u8()? & 1),
        b"clap" => {
            let mut v = [(0i64, 0i64); 4];
            for (i, slot) in v.iter_mut().enumerate() {
                let n = r.u32()?;
                let d = r.u32()?;
                // Genişlik ve yükseklik işaretsiz, kaymalar işaretli.
                let n = if i < 2 {
                    i64::from(n)
                } else {
                    i64::from(n as i32)
                };
                *slot = (n, i64::from(d));
            }
            Prop::Crop(v)
        }
        b"colr" => match &r.fourcc()? {
            b"prof" | b"rICC" => Prop::Icc(r.rest()),
            b"nclx" => Prop::Nclx {
                primaries: r.u16()?,
                transfer: r.u16()?,
                // Eski yazıcılar kaydı iki alanla bitirebiliyor: matris belirtilmemiş (2),
                // aralık sınırlı sayılır.
                matrix: r.u16().unwrap_or(2),
                full_range: r.u8().is_some_and(|b| b & 0x80 != 0),
            },
            _ => Prop::Other,
        },
        b"hvcC" => Prop::HvcC(b.body),
        b"auxC" => {
            r.full_box()?;
            let rest = r.rest();
            let end = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
            Prop::Aux(&rest[..end])
        }
        _ => Prop::Other,
    })
}

#[derive(Debug, Clone)]
pub(crate) struct Location {
    /// 0 = dosyada, 1 = `idat` içinde. Diğer yöntemler desteklenmez.
    pub method: u8,
    pub base: u64,
    pub extents: Vec<(u64, u64)>,
}

#[derive(Debug, Default)]
pub(crate) struct Meta<'a> {
    pub primary: u32,
    pub kinds: Vec<(u32, [u8; 4])>,
    pub locations: Vec<(u32, Location)>,
    /// (bağ türü, kimden, kime)
    pub refs: Vec<([u8; 4], u32, Vec<u32>)>,
    pub props: Vec<Prop<'a>>,
    /// Öğe → özellik sırası (`ipco` içinde 1'den başlayan dizin), dosyadaki sırayla.
    pub assoc: Vec<(u32, Vec<u16>)>,
    pub idat: &'a [u8],
}

impl<'a> Meta<'a> {
    /// `meta` kutusunun içeriğini (tam kutu başlığı dahil) okur.
    pub fn parse(meta: &'a [u8]) -> Option<Self> {
        let mut r = Reader::new(meta);
        r.full_box()?;
        let mut m = Meta::default();
        let mut has_primary = false;
        for b in children(r.rest())? {
            let mut r = Reader::new(b.body);
            match &b.kind {
                b"pitm" => {
                    let (v, _) = r.full_box()?;
                    m.primary = if v == 0 {
                        u32::from(r.u16()?)
                    } else {
                        r.u32()?
                    };
                    has_primary = true;
                }
                b"iinf" => {
                    let (v, _) = r.full_box()?;
                    let _count = if v == 0 {
                        u32::from(r.u16()?)
                    } else {
                        r.u32()?
                    };
                    for e in children(r.rest())? {
                        if &e.kind != b"infe" {
                            continue;
                        }
                        let mut r = Reader::new(e.body);
                        let (v, _) = r.full_box()?;
                        // Sürüm 0 ve 1'de öğe türü yoktur; resim öğesi olamazlar.
                        if v < 2 {
                            continue;
                        }
                        let id = if v == 2 {
                            u32::from(r.u16()?)
                        } else {
                            r.u32()?
                        };
                        r.u16()?;
                        m.kinds.push((id, r.fourcc()?));
                    }
                }
                b"iloc" => m.locations = parse_iloc(&mut r)?,
                b"iref" => {
                    let (v, _) = r.full_box()?;
                    for e in children(r.rest())? {
                        let mut r = Reader::new(e.body);
                        let id = |r: &mut Reader| {
                            if v == 0 {
                                r.u16().map(u32::from)
                            } else {
                                r.u32()
                            }
                        };
                        let from = id(&mut r)?;
                        let n = r.u16()?;
                        let to = (0..n).map(|_| id(&mut r)).collect::<Option<Vec<_>>>()?;
                        m.refs.push((e.kind, from, to));
                    }
                }
                b"iprp" => {
                    for e in children(b.body)? {
                        match &e.kind {
                            b"ipco" => {
                                m.props = children(e.body)?
                                    .iter()
                                    .map(|p| parse_prop(p).unwrap_or(Prop::Other))
                                    .collect();
                            }
                            b"ipma" => m.assoc.extend(parse_ipma(e.body)?),
                            _ => {}
                        }
                    }
                }
                b"idat" => m.idat = b.body,
                _ => {}
            }
        }
        has_primary.then_some(m)
    }

    pub fn kind(&self, id: u32) -> Option<[u8; 4]> {
        self.kinds.iter().find(|(i, _)| *i == id).map(|(_, k)| *k)
    }

    /// Öğenin özellikleri, dosyadaki sırayla (dönüşümler bu sırayla uygulanır).
    pub fn props_of(&self, id: u32) -> impl Iterator<Item = &Prop<'a>> {
        self.assoc
            .iter()
            .filter(move |(i, _)| *i == id)
            .flat_map(|(_, idx)| idx.iter())
            .filter_map(|&n| self.props.get(usize::from(n).checked_sub(1)?))
    }

    /// `from` öğesinden çıkan `kind` türündeki bağların hedefleri (`dimg` için karo sırası).
    pub fn refs_from(&self, kind: &[u8; 4], from: u32) -> Vec<u32> {
        self.refs
            .iter()
            .filter(|(k, f, _)| k == kind && *f == from)
            .flat_map(|(_, _, to)| to.iter().copied())
            .collect()
    }

    /// `to` öğesine `kind` türünde bağlanan öğeler.
    pub fn refs_to(&self, kind: &[u8; 4], to: u32) -> Vec<u32> {
        self.refs
            .iter()
            .filter(|(k, _, t)| k == kind && t.contains(&to))
            .map(|(_, f, _)| *f)
            .collect()
    }

    /// Öğenin verisi, parçaları birleştirilmiş olarak. Dosya dışını gösteren yer `None`.
    pub fn item_data(&self, file: &[u8], id: u32) -> Option<Vec<u8>> {
        let loc = &self.locations.iter().find(|(i, _)| *i == id)?.1;
        let src = match loc.method {
            0 => file,
            1 => self.idat,
            _ => return None,
        };
        let mut out = Vec::new();
        for &(off, len) in &loc.extents {
            let start = usize::try_from(loc.base.checked_add(off)?).ok()?;
            // Uzunluk 0: verinin sonuna kadar.
            let end = if len == 0 {
                src.len()
            } else {
                start.checked_add(usize::try_from(len).ok()?)?
            };
            let part = src.get(start..end)?;
            if out.len().checked_add(part.len())? > src.len() {
                return None;
            }
            out.extend_from_slice(part);
        }
        Some(out)
    }
}

fn parse_iloc(r: &mut Reader) -> Option<Vec<(u32, Location)>> {
    let (v, _) = r.full_box()?;
    if v > 2 {
        return None;
    }
    let sizes = r.u8()?;
    let (off_size, len_size) = (sizes >> 4, sizes & 15);
    let sizes = r.u8()?;
    let base_size = sizes >> 4;
    let index_size = if v >= 1 { sizes & 15 } else { 0 };
    let count = if v < 2 { u32::from(r.u16()?) } else { r.u32()? };
    let mut out = Vec::new();
    for _ in 0..count {
        let id = if v < 2 { u32::from(r.u16()?) } else { r.u32()? };
        let method = if v >= 1 { (r.u16()? & 15) as u8 } else { 0 };
        r.u16()?;
        let base = r.sized(base_size)?;
        let n = r.u16()?;
        let mut extents = Vec::new();
        for _ in 0..n {
            r.sized(index_size)?;
            extents.push((r.sized(off_size)?, r.sized(len_size)?));
        }
        out.push((
            id,
            Location {
                method,
                base,
                extents,
            },
        ));
    }
    Some(out)
}

fn parse_ipma(body: &[u8]) -> Option<Vec<(u32, Vec<u16>)>> {
    let mut r = Reader::new(body);
    let (v, flags) = r.full_box()?;
    let count = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let id = if v < 1 { u32::from(r.u16()?) } else { r.u32()? };
        let n = r.u8()?;
        let mut idx = Vec::new();
        for _ in 0..n {
            // En üst bit "zorunlu" işaretidir; geri kalanı dizin.
            let i = if flags & 1 == 1 {
                r.u16()? & 0x7FFF
            } else {
                u16::from(r.u8()? & 0x7F)
            };
            idx.push(i);
        }
        out.push((id, idx));
    }
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn repeated_extents_cannot_expand_beyond_the_file() {
        let mut meta = Meta::default();
        meta.locations.push((
            1,
            Location {
                method: 0,
                base: 0,
                extents: vec![(0, 4), (0, 4)],
            },
        ));
        assert!(meta.item_data(b"abcd", 1).is_none());
    }
    use super::*;

    #[test]
    fn reads_items_locations_refs_and_props_in_order() {
        let infe = |id: u16, kind: &[u8; 4]| {
            let mut b = id.to_be_bytes().to_vec();
            b.extend_from_slice(&[0, 0]);
            b.extend_from_slice(kind);
            b.push(0);
            full(b"infe", 2, 0, &b)
        };
        let iinf = full(
            b"iinf",
            0,
            0,
            &[
                &2u16.to_be_bytes()[..],
                &infe(1, b"grid"),
                &infe(2, b"av01"),
            ]
            .concat(),
        );
        // Sürüm 1: öğe 1 idat'ta (yöntem 1), öğe 2 dosyada iki parça hâlinde.
        let mut iloc = vec![0x44, 0x00, 0, 2];
        iloc.extend_from_slice(&[0, 1, 0, 1, 0, 0, 0, 1]);
        iloc.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 3]);
        iloc.extend_from_slice(&[0, 2, 0, 0, 0, 0, 0, 2]);
        iloc.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 5, 0, 0, 0, 1]);
        let iloc = full(b"iloc", 1, 0, &iloc);
        let iref = full(b"iref", 0, 0, &bx(b"dimg", &[0, 1, 0, 2, 0, 2, 0, 2]));
        let ipco = bx(
            b"ipco",
            &[
                full(b"ispe", 0, 0, &[0, 0, 0, 64, 0, 0, 0, 32]),
                bx(b"irot", &[1]),
                bx(b"imir", &[1]),
                bx(b"colr", b"nclx\0\x0c\0\x0d\0\x06\x80"),
                bx(b"zzzz", b""),
            ]
            .concat(),
        );
        // Öğe 1: 3. sonra 2. özellik (sıra korunur), 4. özellik zorunlu işaretli.
        let ipma = full(b"ipma", 0, 0, &[0, 0, 0, 1, 0, 1, 4, 3, 2, 0x84, 1]);
        let pitm = full(b"pitm", 0, 0, &[0, 1]);
        let idat = bx(b"idat", b"xabc");
        let meta = full(
            b"meta",
            0,
            0,
            &[
                pitm,
                iinf,
                iloc,
                iref,
                bx(b"iprp", &[ipco, ipma].concat()),
                idat,
            ]
            .concat(),
        );
        let body = top_level_box(&meta, b"meta").unwrap();
        let m = Meta::parse(body).unwrap();
        assert_eq!(m.primary, 1);
        assert_eq!(m.kind(1), Some(*b"grid"));
        assert_eq!(m.kind(2), Some(*b"av01"));
        assert_eq!(m.refs_from(b"dimg", 1), [2, 2]);
        assert_eq!(m.refs_to(b"dimg", 2), [1]);
        let props: Vec<_> = m.props_of(1).cloned().collect();
        assert_eq!(
            props,
            [
                Prop::Mirror(1),
                Prop::Rotate(1),
                Prop::Nclx {
                    primaries: 12,
                    transfer: 13,
                    matrix: 6,
                    full_range: true
                },
                Prop::Size { w: 64, h: 32 }
            ]
        );
        assert_eq!(m.item_data(b"", 1).unwrap(), b"abc");
        assert_eq!(m.item_data(b"0123456789", 2).unwrap(), b"125");
        assert_eq!(m.item_data(b"0123", 2), None);
    }

    #[test]
    fn zero_sized_box_runs_to_the_end() {
        let mut f = bx(b"ftyp", b"avif");
        f.extend_from_slice(&[0, 0, 0, 0]);
        f.extend_from_slice(b"mdatDATA");
        let c = children(&f).unwrap();
        assert_eq!(c[1].kind, *b"mdat");
        assert_eq!(c[1].body, b"DATA");
    }

    #[test]
    fn malformed_input_is_rejected_without_panic() {
        assert!(children(&[0, 0, 0, 4, b'a', b'b', b'c', b'd']).is_none());
        assert!(children(&[0, 0, 0, 99, b'a', b'b', b'c', b'd']).is_none());
        assert!(
            children(&[0, 0, 0, 1, b'a', b'b', b'c', b'd', 0xff, 0, 0, 0, 0, 0, 0, 0]).is_none()
        );
        assert!(Meta::parse(&[0, 0, 0, 0]).is_none());
        for n in 0..64u8 {
            let junk: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37)).collect();
            let _ = Meta::parse(&junk);
            let _ = children(&junk);
            let _ = top_level_box(&junk, b"meta");
        }
    }
}
