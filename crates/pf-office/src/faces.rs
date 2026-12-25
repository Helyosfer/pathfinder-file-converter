//! Office yazı tiplerinin kendi ölçüleri. Yazı tipleri programla gelmez, benzeriyle çizilir; satır
//! yüksekliği ve harf genişliği ise asıl yazı tipininkidir ki satırlar ve sayfalar Word'deki yerinde
//! bitsin. Dosyalarda yalnız sayılar vardır.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::typeset::LineMetrics;

/// Yazı tipinin dosyasındaki satır ölçüleri, em.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LineBox {
    pub ascent: f64,
    pub descent: f64,
    /// Satır arası boşluk.
    pub lead: f64,
    /// Doğu Asya yazı tipi.
    pub east: bool,
}

/// Ad → satır ölçüleri.
static BOXES: LazyLock<HashMap<&str, LineBox>> = LazyLock::new(|| {
    include_str!("../fonts/satir-olculeri.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut f = l.split('|');
            let name = f.next()?;
            let mut n = || Some(f.next()?.parse::<f64>().ok()? / 1e4);
            let (ascent, descent, lead) = (n()?, n()?, n()?);
            let east = f.next().is_some();
            Some((
                name,
                LineBox {
                    ascent,
                    descent,
                    lead,
                    east,
                },
            ))
        })
        .collect()
});

/// Yazı tipinin kendi satır ölçüleri; adı bilinmiyorsa `None`.
pub(crate) fn own_box(name: &str) -> Option<LineBox> {
    BOXES.get(name.to_lowercase().as_str()).copied()
}

/// Word'deki satır ölçüleri.
pub(crate) fn line_box(name: &str) -> Option<LineMetrics> {
    let lower = name.to_lowercase();
    // Windows bu adları Arial ile karşılar.
    let lower = match lower.as_str() {
        "helvetica" | "helvetica neue" => "arial",
        "times" => "times new roman",
        "courier" => "courier new",
        "宋体" => "simsun",
        "黑体" => "simhei",
        "楷体" => "kaiti",
        "仿宋" => "fangsong",
        "等线" => "dengxian",
        "微软雅黑" => "microsoft yahei",
        "新細明體" => "pmingliu",
        "ｍｓ 明朝" => "ms mincho",
        "ｍｓ ゴシック" => "ms gothic",
        "游明朝" => "yu mincho",
        "游ゴシック" => "yu gothic",
        "맑은 고딕" => "malgun gothic",
        "바탕" => "batang",
        "굴림" => "gulim",
        l => l,
    };
    let b = BOXES.get(lower)?;
    // Doğu Asya yazı tiplerinin satırı kutusunun 1,3 katıdır; fazlası iki yana paylaşılır.
    let (up, down) = if b.east {
        let more = (b.ascent + b.descent) * 0.15;
        (more, more)
    } else {
        (b.lead, 0.0)
    };
    Some(LineMetrics {
        ascent: b.ascent + up,
        descent: b.descent + down,
    })
}

/// Harf genişlikleri: yazı tipi, kalın, italik ve harf → em'in binde biri.
struct Face {
    name: &'static str,
    bold: bool,
    italic: bool,
    /// Yerine çizilen yazı tipi ve harflerin aynı boyda görünmesi için ölçeği.
    drawn: &'static str,
    scale: f64,
    widths: HashMap<char, u16>,
}

static FACES: LazyLock<Vec<Face>> = LazyLock::new(|| {
    include_str!("../fonts/harf-genislikleri.txt")
        .lines()
        .filter(|l| !l.starts_with(['#', '=']))
        .filter_map(|l| {
            let mut f = l.split('|');
            let name = f.next()?;
            let style = f.next()?;
            let drawn = f.next()?;
            let scale = f.next()?.parse().ok()?;
            // "41+ 578 573": 0x41'den başlayan ardışık harfler.
            let mut widths = HashMap::new();
            let mut at = 0;
            for w in f.next()?.split(' ') {
                if let Some(from) = w.strip_suffix('+') {
                    at = u32::from_str_radix(from, 16).ok()?;
                } else {
                    widths.insert(char::from_u32(at)?, w.parse().ok()?);
                    at += 1;
                }
            }
            Some(Face {
                name,
                bold: style.contains('b'),
                italic: style.contains('i'),
                drawn,
                scale,
                widths,
            })
        })
        .collect()
});

/// Formüllerde kullanılan yazı tipi; ölçüleri Cambria Math'inkilere çevrilir.
pub(crate) const MATH_FONT: &str = "STIX Two Math";

/// Harfin formüldeki ölçüleri, em: genişlik, italik payı, yükseklik, derinlik.
type MathLetter = [f64; 4];

struct Math {
    /// MATH tablosunun değişmezleri, em'in 2048'de biri (yüzdeler hariç).
    constants: Vec<i16>,
    /// Düz yazı, üst simge ve üst simgenin üst simgesi boyunda.
    letters: [HashMap<char, MathLetter>; 3],
}

static MATH: LazyLock<Math> = LazyLock::new(|| {
    let mut math = Math {
        constants: vec![],
        letters: Default::default(),
    };
    for l in include_str!("../fonts/formul-olculeri.txt").lines() {
        let Some((key, rest)) = l.split_once('|') else {
            continue;
        };
        if key == "sabit" {
            math.constants = rest.split(' ').filter_map(|v| v.parse().ok()).collect();
            continue;
        }
        let Some(level) = key
            .parse::<usize>()
            .ok()
            .and_then(|k| math.letters.get_mut(k))
        else {
            continue;
        };
        for (c, v) in rest.split(' ').filter_map(|g| g.split_once(':')) {
            let c = u32::from_str_radix(c, 16).ok().and_then(char::from_u32);
            let v: Vec<f64> = v
                .split(',')
                .filter_map(|v| Some(v.parse::<f64>().ok()? / 2048.0))
                .collect();
            if let (Some(c), [advance, up, low, italic]) = (c, v.as_slice()) {
                level.insert(c, [*advance, *italic, *up, -*low]);
            }
        }
    }
    math
});

pub(crate) fn math_letter(text: &str, level: u8) -> Option<MathLetter> {
    let mut chars = text.chars();
    let (c, None) = (chars.next()?, chars.next()) else {
        return None;
    };
    MATH.letters.get(usize::from(level))?.get(&c).copied()
}

/// Yazı tipinin MATH tablosundaki değişmezlerin yerine Cambria Math'inkileri yazar.
pub(crate) fn fit_math(data: &mut [u8]) -> Option<()> {
    let short = |d: &[u8], at: usize| {
        let b = d.get(at..at + 2)?;
        Some(usize::from(u16::from_be_bytes([b[0], b[1]])))
    };
    let long = |d: &[u8], at: usize| Some((short(d, at)? << 16) | short(d, at + 2)?);
    let table = |d: &[u8], tag: &[u8]| {
        (0..short(d, 4)?)
            .map(|i| 12 + 16 * i)
            .find(|at| d.get(*at..at + 4) == Some(tag))
            .and_then(|at| long(d, at + 8))
    };
    let em = short(data, table(data, b"head")? + 18)? as f64;
    let math = table(data, b"MATH")?;
    let at = math + short(data, math + 4)?;
    let last = MATH.constants.len().checked_sub(1)?;
    for (i, v) in MATH.constants.iter().enumerate() {
        // İlk ikisi ve sonuncusu yüzdedir; aradakilerin her birinin ardında bir de adres durur.
        let percent = i < 2 || i == last;
        let v = if percent {
            *v
        } else {
            (f64::from(*v) * em / 2048.0).round() as i16
        };
        let at = at + if i < 4 { 2 * i } else { 8 + 4 * (i - 4) };
        data.get_mut(at..at + 2)?.copy_from_slice(&v.to_be_bytes());
    }
    Some(())
}

/// Harf → onun kadar geniş olan harf (é → e).
static BASES: LazyLock<HashMap<char, char>> = LazyLock::new(|| {
    let code = |s: &str| char::from_u32(u32::from_str_radix(s, 16).ok()?);
    include_str!("../fonts/harf-genislikleri.txt")
        .lines()
        .find_map(|l| l.strip_prefix("=|"))
        .into_iter()
        .flat_map(|l| l.split(' '))
        .filter_map(|g| g.split_once(':'))
        .flat_map(|(base, list)| list.split(',').map(move |c| Some((code(c)?, code(base)?))))
        .flatten()
        .collect()
});

/// Yazı tipinin genişlik çizelgesi; italiği yoksa düzü kullanılır.
pub(crate) fn face(name: &str, bold: bool, italic: bool) -> Option<usize> {
    let find = |i: bool| {
        FACES
            .iter()
            .position(|f| f.bold == bold && f.italic == i && f.name.eq_ignore_ascii_case(name))
    };
    find(italic).or_else(|| find(false))
}

/// Yerine çizilen yazı tipi ve ölçeği.
pub(crate) fn drawn(face: usize) -> (&'static str, f64) {
    FACES
        .get(face)
        .map_or(("Carlito", 1.0), |f| (f.drawn, f.scale))
}

/// Harfin asıl genişliği, em.
pub(crate) fn advance(face: usize, c: char) -> Option<f64> {
    let widths = &FACES.get(face)?.widths;
    let w = widths
        .get(&c)
        .or_else(|| widths.get(BASES.get(&c)?))
        .copied()?;
    Some(f64::from(w) / 1000.0)
}

/// Çizelgenin motora verilen adı: hiçbir yazı tipinde bulunmayan bir OpenType özelliği.
pub(crate) fn tag(face: usize) -> String {
    let digit = |n: usize| char::from_digit((n % 36) as u32, 36).unwrap_or('0');
    [
        "pf".into(),
        digit(face / 36).to_string(),
        digit(face).to_string(),
    ]
    .concat()
}

/// Motorun genişlik sorusu (`typst_layout::ADVANCES`).
pub(crate) fn by_tag(tag: [u8; 4], c: char) -> Option<f64> {
    if tag == *b"pfea" {
        return (c as u32 >= 0x1100).then_some(1.0);
    }
    let n = std::str::from_utf8(tag.strip_prefix(b"pf")?).ok()?;
    let face = usize::from_str_radix(n, 36).ok()?;
    Some(advance(face, c)? / drawn(face).1)
}

/// İki harf → araları, em.
type Pairs = HashMap<(char, char), f64>;

/// Çizelgeli yazı tiplerinin çift aralıkları; anahtar yazı tipinin sırası.
static PAIRS: LazyLock<HashMap<usize, Pairs>> = LazyLock::new(|| {
    include_str!("../fonts/harf-araliklari.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut f = l.splitn(3, '|');
            let (name, style, list) = (f.next()?, f.next()?, f.next()?);
            let face = FACES.iter().position(|f| {
                f.name == name && f.bold == style.contains('b') && f.italic == style.contains('i')
            })?;
            let pairs = list.split(' ').filter_map(|p| {
                let mut c = p.chars();
                let pair = (c.next()?, c.next()?);
                Some((pair, c.as_str().parse::<f64>().ok()? / 1000.0))
            });
            Some((face, pairs.collect()))
        })
        .collect()
});

/// Motorun çift aralığı sorusu (`typst_layout::KERNING`).
pub(crate) fn kerning(tag: [u8; 4], a: char, b: char) -> Option<f64> {
    let n = std::str::from_utf8(tag.strip_prefix(b"pf")?).ok()?;
    let face = usize::from_str_radix(n, 36).ok()?;
    let base = |c: char| BASES.get(&c).copied().unwrap_or(c);
    let pairs = PAIRS.get(&face)?;
    let k = pairs
        .get(&(a, b))
        .or_else(|| pairs.get(&(base(a), base(b))))?;
    // Punto, yerine çizilen yazı tipinin ölçeğiyle küçültülmüştür.
    Some(k / drawn(face).1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_whole() {
        assert_eq!(BOXES.len(), 512);
        // "pfea" ayrı bir anlam taşır.
        assert!((200..500).contains(&FACES.len()), "{}", FACES.len());
        let m = line_box("Cambria").unwrap();
        assert!((m.ascent + m.descent - 1.1724).abs() < 1e-3);
        for f in FACES.iter() {
            // Seyrek harfler eksik olabilir (yerine çizilenin ölçekli genişliği kullanılır), boşluk olamaz.
            let small = ('a'..='z').filter(|c| !f.widths.contains_key(c)).count();
            assert!(small <= 3 && f.widths.contains_key(&' '), "{}", f.name);
        }
        // Doğu Asya payı Word'ündür; yazı tipinin kendi ölçüsünde yoktur.
        let (own, word) = (own_box("Arial").unwrap(), line_box("Arial").unwrap());
        assert!((own.ascent + own.lead - word.ascent).abs() < 1e-9 && own.descent == word.descent);
        let (own, word) = (own_box("SimSun").unwrap(), line_box("SimSun").unwrap());
        assert!(own.east && word.ascent > own.ascent && word.descent > own.descent);
        let aptos = face("Aptos", false, true).unwrap();
        let last = FACES.len() - 1;
        let name: [u8; 4] = tag(last).as_bytes().try_into().unwrap();
        assert_eq!(
            by_tag(name, 'a'),
            Some(advance(last, 'a').unwrap() / drawn(last).1)
        );
        assert_eq!(advance(aptos, 'ş'), advance(aptos, 's'));
        assert_eq!(by_tag(*b"liga", 'a'), None);
        let plain = face("Aptos", false, false).unwrap();
        let name: [u8; 4] = tag(plain).as_bytes().try_into().unwrap();
        let k = kerning(name, 'r', 'a').unwrap() * drawn(plain).1;
        assert!((k + 0.034).abs() < 0.003, "{k}");
        assert_eq!(kerning(name, 'r', 'â'), kerning(name, 'r', 'a'));
        assert_eq!(kerning(name, 'h', 'e'), None);
    }
}
