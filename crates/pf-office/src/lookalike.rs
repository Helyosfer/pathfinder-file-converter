//! Elimizde olmayan yazı tiplerinin benzerleri. Satırların asıl belgedeki yerden kırılması için
//! harflerin genişliği tutmalıdır: gömülü yazı tiplerinden en yakını seçilir, her harfi asıl
//! genişliğe gelene dek yatayda gerilir ya da daraltılır, çizgileri asıl kalınlığa getirilir. Böylece
//! yalnız harflerin biçimi farklıdır.
//!
//! `lookalikes.txt`teki ölçüler, herkese açık PDF'lerin içindeki genişlik listelerinden toplandı;
//! açık lisanslı olanlarda dosyanın kendisinden ölçüldü; yazı tiplerinin çizimleri alınmadı.
//! Satır ölçülerinin bir bölümü docx4j'nin `word-line-metrics.properties` listesindendir
//! (Apache-2.0, https://github.com/plutext/docx4j).
//! Satır: ad|benzeri|çıkış,iniş|stil:genişlikler|… Benzerin sonundaki `*` kalınını, `+` harf
//! çiftlerinin de aynı olduğunu gösterir.
//! Genişlikler boşluktan `~`ye sırayla, em'in binde biri; `-` bilinmiyor. Sonra tek tek yazılanlar;
//! aralarında `¦` dik, `¬` yatay çizgilerin kalınlığıdır. `;`den sonra harf çiftlerinin sıkışması:
//! `T-78:aeo`, "T"den sonra gelen a, e, o 78 birim yaklaşır (`_` boşluktur).

use std::collections::HashMap;
use std::sync::LazyLock;

use typst::foundations::Bytes;
use typst::text::{Font, FontStretch, FontStyle, FontWeight};

use crate::glyph::{
    assemble, i16_at, mark_style, names, set, table as find_table, u16_at, u32_at, Glyph,
};

const MAX_FAMILIES: usize = 24;

struct Kin {
    name: &'static str,
    base: &'static str,
    /// Düz biçimi de benzerinin kalınından türer (yarı kalın, siyah…).
    heavy: bool,
    /// Harf çiftlerinin sıkışması benzerininkiyle aynıdır.
    pairs: bool,
    /// Satır ölçüleri, em; bilinmiyorsa benzerininkiler kalır.
    vertical: Option<(f64, f64)>,
    /// Satırların arasına ayrıca konan boşluk, em.
    lead: f64,
    /// Düz, kalın, eğik, kalın eğik.
    faces: [Option<&'static str>; 4],
}

static KNOWN: LazyLock<HashMap<String, Kin>> = LazyLock::new(|| {
    include_str!("lookalikes.txt")
        .lines()
        .filter_map(|l| {
            let mut it = l.split('|');
            let (name, base, tall) = (it.next()?, it.next()?, it.next()?);
            let mut tall = tall.split(',').map(|v| v.parse::<f64>().ok());
            let mut next = || tall.next().flatten();
            let vertical = next().zip(next());
            let lead = next().unwrap_or(0.0);
            let mut faces = [None; 4];
            for f in it {
                let (k, widths) = f.split_once(':')?;
                let i = "rbiz".find(k)?;
                faces[i] = Some(widths);
            }
            Some((
                name.to_lowercase(),
                Kin {
                    name,
                    base: base.trim_end_matches(['*', '+']),
                    heavy: base.ends_with('*'),
                    pairs: base.ends_with('+'),
                    vertical,
                    lead,
                    faces,
                },
            ))
        })
        .collect()
});

/// Bir stilin harf genişlikleri.
struct Widths {
    ascii: Vec<Option<f64>>,
    more: HashMap<char, f64>,
    /// Sıkışan harf çiftleri.
    pairs: Vec<(char, char, f64)>,
}

impl Widths {
    fn read(line: &str) -> Self {
        let mut ascii = vec![];
        let mut more = HashMap::new();
        let mut pairs = vec![];
        let (line, close) = line.split_once(" ; ").unwrap_or((line, ""));
        let space = |c: char| if c == '_' { ' ' } else { c };
        for p in close.split(' ') {
            let Some(first) = p.chars().next() else {
                continue;
            };
            let Some((v, rest)) = p[first.len_utf8()..].split_once(':') else {
                continue;
            };
            if let Ok(v) = v.parse() {
                pairs.extend(rest.chars().map(|c| (space(first), space(c), v)));
            }
        }
        for w in line.split(' ') {
            if ascii.len() < 95 {
                ascii.push(w.parse().ok());
            } else if let Some(c) = w.chars().next() {
                if let Ok(v) = w[c.len_utf8()..].parse() {
                    more.insert(c, v);
                }
            }
        }
        Widths { ascii, more, pairs }
    }

    /// Dik ve yatay çizgilerin kalınlığı, em.
    fn strokes(&self) -> Option<(f64, f64)> {
        let get = |c: char| self.more.get(&c).map(|v| v / 1000.0);
        Some((get('¦')?, get('¬')?))
    }

    fn get(&self, c: char) -> Option<f64> {
        self.more.get(&c).copied().or_else(|| {
            let i = (plain(c)? as usize).checked_sub(0x20)?;
            *self.ascii.get(i)?
        })
    }
}

/// Aksanlı harfin sade biçimi; aksan genişliği değiştirmez.
fn plain(c: char) -> Option<char> {
    const LATIN: &str = "AAAAAA_CEEEEIIIIDNOOOOO_OUUUUY__aaaaaa_ceeeeiiii_nooooo_ouuuuy_y\
AaAaAaCcCcCcCcDdDdEeEeEeEeEeGgGgGgGgHhHhIiIiIiIiIi__JjKkkLlLlLlLlLlNnNnNnnNnOoOoOo__RrRrRrSsSsSsSsTtTtTtUuUuUuUuUuUuWwYyYZzZzZz_";
    let code = c as u32;
    let found = match code {
        0x20..=0x7E => return Some(c),
        0xA0 => return Some(' '),
        0xC0..=0x17F => LATIN
            .as_bytes()
            .get(code as usize - 0xC0)
            .map(|b| *b as char),
        0x218 | 0x219 => Some(if code == 0x218 { 'S' } else { 's' }),
        0x21A | 0x21B => Some(if code == 0x21A { 'T' } else { 't' }),
        // Vietnamca: her harfin büyüğü ve küçüğü yan yanadır.
        0x1EA0..=0x1EF9 => {
            let base = match code {
                0x1EA0..=0x1EB7 => 'A',
                0x1EB8..=0x1EC7 => 'E',
                0x1EC8..=0x1ECB => 'I',
                0x1ECC..=0x1EE3 => 'O',
                0x1EE4..=0x1EF1 => 'U',
                _ => 'Y',
            };
            Some(if code.is_multiple_of(2) {
                base
            } else {
                base.to_ascii_lowercase()
            })
        }
        0x2010 | 0x2011 | 0xAD => Some('-'),
        0x2018..=0x201A => Some('\''),
        _ => None,
    };
    found.filter(|c| *c != '_')
}

/// Listedeki karşılığı; ikincisi, adında listede olmayan kalın bir ağırlık var mı. Ağırlığı listede
/// olmayan ad ("Montserrat Black") ailesine düşer.
fn find(name: &str) -> Option<(&'static Kin, bool)> {
    let mut name = name.trim().to_lowercase();
    // Windows'ta "Univers LT Std 57 Cn" gibi adların yerine Arial konur.
    if name.starts_with("univers ") {
        name = "univers".into();
    }
    let mut bold = false;
    for _ in 0..3 {
        if let Some(k) = KNOWN.get(&name) {
            return Some((k, bold));
        }
        let (rest, last) = name.rsplit_once([' ', '-'])?;
        bold |= match last {
            "thin" | "hairline" | "extralight" | "ultralight" | "light" | "book" | "regular"
            | "normal" | "medium" | "pro" | "std" | "mt" => false,
            "semibold" | "demibold" | "bold" | "extrabold" | "ultrabold" | "black" | "heavy" => {
                true
            }
            _ => return None,
        };
        name = rest.trim_end().to_owned();
    }
    None
}

/// Taban çizgisinin üstü ve altı, em.
pub(crate) fn vertical(name: &str) -> Option<(f64, f64)> {
    find(name)?.0.vertical
}

/// Aynısı, satır arası boşlukla; boşluk üsttedir.
pub(crate) fn spaced(name: &str) -> Option<(f64, f64)> {
    let k = find(name)?.0;
    k.vertical.map(|(up, down)| (up + k.lead, down))
}

/// Karşılığı bilinen aile adı mı.
fn known(n: &str) -> bool {
    find(n).is_some()
        || matches!(
            n,
            "Arial" | "Calibri" | "Cambria" | "Times New Roman" | "Courier New" | "Helvetica"
        )
}

/// Yazı tipinin dosya (PostScript) adı → aile adı, kalın mı, eğik mi: `TimesNewRomanPS-BoldMT`,
/// `OpenSans-Regular`. Yalnız sonucu tanınan ad çevrilir.
pub(crate) fn spelled(name: &str) -> Option<(String, bool, bool)> {
    if !name.is_ascii() || find(name).is_some() {
        return None;
    }
    if name.contains(' ') {
        // "Arial MT", "Times New Roman PS".
        let short = [" MT", " PS", " PSMT"]
            .iter()
            .find_map(|t| name.strip_suffix(t));
        return short
            .filter(|n| known(n))
            .map(|n| (n.to_owned(), false, false));
    }
    let (head, style) = name.split_once('-').unwrap_or((name, ""));
    let mut style = style.trim_end_matches("MT").to_owned();
    let mut take = |words: &[&str]| {
        let hit = words.iter().find(|w| style.contains(**w));
        let made = hit.map(|w| style.replacen(w, "", 1));
        style = made.unwrap_or(std::mem::take(&mut style));
        hit.is_some()
    };
    let slanted = take(&["Italic", "Oblique"]);
    let weight = [
        "SemiBold",
        "Semibold",
        "DemiBold",
        "ExtraBold",
        "Black",
        "Light",
        "Medium",
    ]
    .into_iter()
    .find(|w| take(&[w]));
    let bold = take(&["Bold"]);
    // "SegoeUI" → "Segoe UI", "PTSans" → "PT Sans".
    let words = |s: &str| {
        let c: Vec<char> = s.chars().collect();
        let mut out = String::new();
        for (i, x) in c.iter().enumerate() {
            let low = |k: usize| c.get(k).is_some_and(char::is_ascii_lowercase);
            if i > 0 && x.is_ascii_uppercase() && (low(i - 1) || low(i + 1)) {
                out.push(' ');
            }
            out.push(*x);
        }
        out
    };
    let short = head.trim_end_matches("MT").trim_end_matches("PS");
    [head, short]
        .into_iter()
        .map(|h| match weight {
            Some(w) => format!("{} {w}", words(h)),
            None => words(h),
        })
        .find(|n| known(n))
        .filter(|n| n != name)
        .map(|n| (n, bold, slanted))
}

/// Taban çizgisinin satır yüksekliğindeki yeri.
pub(crate) fn share(name: &str) -> Option<f64> {
    vertical(name).map(|(up, down)| up / (up + down))
}

/// Kalını olmayan aile ("Calibri Light", "Arial Black", "Impact"). Office böyle bir yazıyı, harflerin
/// çevresine çizgi çekerek kalınlaştırır; harf genişlikleri değişmez.
pub(crate) fn lone(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    let last = name.rsplit([' ', '-']).next().unwrap_or("");
    matches!(
        last,
        "thin"
            | "hairline"
            | "extralight"
            | "ultralight"
            | "light"
            | "semilight"
            | "book"
            | "medium"
            | "demi"
            | "semibold"
            | "demibold"
            | "extrabold"
            | "ultrabold"
            | "black"
            | "heavy"
    ) || matches!(
        name.as_str(),
        "impact"
            | "haettenschweiler"
            | "anton"
            | "bebas neue"
            | "lucida console"
            | "lucida sans unicode"
            | "microsoft sans serif"
            | "ms sans serif"
            | "sylfaen"
            | "baskerville old face"
            | "century"
            | "gabriola"
            | "ink free"
            | "segoe ui symbol"
            | "ms gothic"
            | "simsun"
            | "nsimsun"
            | "simhei"
            | "kaiti"
            | "fangsong"
    )
}

/// Motorun göreceği aile adı. Sondaki sözcük, "Light" gibi eklerin addan atılmasını önler.
fn title(kin: &Kin, bold: bool) -> String {
    format!("{} pf{}", kin.name, if bold { "b" } else { "" })
}

pub(crate) fn family(name: &str) -> Option<String> {
    find(name).map(|(k, bold)| title(k, bold))
}

/// Yazı tipi, `base` adlı gövde mi. Motor sondaki "Narrow" ekini aile adından atar, darlığı ayrıca
/// tutar; kendi daralttığımız dar gövdenin adı ise "Pathfinder Narrow Sans"tır.
fn is_body(font: &Font, base: &str) -> bool {
    let info = font.info();
    let is = |family: &str| info.family.eq_ignore_ascii_case(family);
    let narrow = info.variant.stretch < FontStretch::NORMAL;
    match base.strip_suffix(" Narrow") {
        Some(wide) => is("Pathfinder Narrow Sans") || (narrow && is(wide)),
        None => !narrow && is(base),
    }
}

/// `names` içindeki bilinen yazı tiplerinin benzerleri. `fonts`: gömülü yazı tipleri.
pub(crate) fn make<'n>(names: impl Iterator<Item = &'n str>, fonts: &[Font]) -> Vec<Font> {
    let mut seen: Vec<String> = vec![];
    let mut out = vec![];
    for name in names {
        let Some((k, thick)) = find(name) else {
            continue;
        };
        let title = title(k, thick);
        if seen.contains(&title) || seen.len() >= MAX_FAMILIES {
            continue;
        }
        for (i, (bold, slanted)) in [(false, false), (true, false), (false, true), (true, true)]
            .into_iter()
            .enumerate()
        {
            // Kalını olmayan ailede kalın yazı düzden çizilir (`text.rs`).
            if bold && lone(k.name) {
                continue;
            }
            let i = i | usize::from(thick);
            // Ölçülmemiş stil, ölçülmüş en yakın stilden aynı oranla türer.
            let Some(of) = [i, i & 1, 0, 1, 2, 3]
                .into_iter()
                .find(|j| k.faces[*j].is_some())
            else {
                continue;
            };
            let Some(widths) = k.faces[of].map(Widths::read) else {
                continue;
            };
            let base = |b: bool, s: bool| {
                fonts.iter().find(|f| {
                    let v = f.info().variant;
                    is_body(f, k.base)
                        && (v.weight >= FontWeight::SEMIBOLD) == (b || k.heavy)
                        && (v.style != FontStyle::Normal) == s
                })
            };
            let (Some(shape), Some(from)) =
                (base(i & 1 == 1, slanted), base(of & 1 == 1, of & 2 == 2))
            else {
                continue;
            };
            // Çizgi kalınlığı da genişlik gibi, ölçüldüğü stildeki oranla gelir.
            let weight = strokes(shape).map(|own| {
                let same = strokes(from).zip(widths.strokes());
                let k = same.map_or((1.0, 1.0), |(a, b)| (b.0 / a.0, b.1 / a.1));
                (own, (own.0 * k.0, own.1 * k.1))
            });
            let from = advances(from);
            let fit = Fit {
                scale: &|c: char| Some(widths.get(c)? / 1000.0 / from(c)?),
                weight,
                pairs: &widths.pairs,
            };
            let made = refit(shape, &title, (bold, slanted), &fit, k);
            out.extend(made.and_then(|d| Font::new(Bytes::new(d), 0)));
        }
        seen.push(title);
    }
    out
}

/// Yazı tipinin harf genişlikleri, em.
fn advances(font: &Font) -> impl Fn(char) -> Option<f64> {
    let plain = font.clone().instantiate(
        font.info().variant,
        typst::layout::Abs::pt(11.0),
        &Default::default(),
    );
    move |c| {
        let ttf = plain.ttf();
        let w = f64::from(ttf.glyph_hor_advance(ttf.glyph_index(c)?)?);
        (w > 0.0).then(|| w / f64::from(ttf.units_per_em()))
    }
}

/// Harfin çizgilerinden geçen kesitler: düz parçalar, yazı tipinin birimiyle.
#[derive(Default)]
struct Cut {
    at: (f64, f64),
    from: (f64, f64),
    lines: Vec<[(f64, f64); 2]>,
}

impl Cut {
    fn to(&mut self, d: (f64, f64)) {
        self.lines.push([self.at, d]);
        self.at = d;
    }

    /// Eksenin `v` noktasındaki ilk dolu aralığın kalınlığı. `tall`: dikey kesit.
    fn first(&self, tall: bool, v: f64) -> Option<f64> {
        let turn = |d: (f64, f64)| if tall { (d.1, d.0) } else { d };
        let mut hits: Vec<(f64, i32)> = self
            .lines
            .iter()
            .map(|l| l.map(turn))
            .filter(|[a, b]| (a.1 <= v) != (b.1 <= v))
            .map(|[a, b]| {
                let t = (v - a.1) / (b.1 - a.1);
                (a.0 + (b.0 - a.0) * t, if b.1 > a.1 { 1 } else { -1 })
            })
            .collect();
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut depth = 0;
        let start = hits.first()?.0;
        hits.iter().find_map(|(x, d)| {
            depth += d;
            (depth == 0).then_some(x - start)
        })
    }
}

impl ttf_parser::OutlineBuilder for Cut {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = (x.into(), y.into());
        self.from = self.at;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.to((x.into(), y.into()));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, c, d) = (
            self.at,
            (f64::from(x1), f64::from(y1)),
            (x.into(), y.into()),
        );
        let mix = |p: f64, q: f64, r: f64, t: f64| {
            (1.0 - t) * (1.0 - t) * p + 2.0 * t * (1.0 - t) * q + t * t * r
        };
        for i in 1..8 {
            let t = f64::from(i) / 8.0;
            self.to((
                mix(a.0, c.0, f64::from(x), t),
                mix(a.1, c.1, f64::from(y), t),
            ));
        }
        self.to(d);
    }
    fn curve_to(&mut self, _: f32, _: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.quad_to(x2, y2, x, y);
    }
    fn close(&mut self) {
        self.to(self.from);
    }
}

/// Dik ve yatay çizgilerin kalınlığı, em: dik gövdeli harflerin alt yarısındaki yatay kesitle,
/// yuvarlak harflerin ortasındaki dikey kesidin ortancası.
fn strokes(font: &Font) -> Option<(f64, f64)> {
    let plain = font.clone().instantiate(
        font.info().variant,
        typst::layout::Abs::pt(11.0),
        &Default::default(),
    );
    let ttf = plain.ttf();
    let upem = f64::from(ttf.units_per_em());
    let cut = |c: char| {
        let mut p = Cut::default();
        let b = ttf.outline_glyph(ttf.glyph_index(c)?, &mut p)?;
        Some((p, (f64::from(b.x_min) + f64::from(b.x_max)) / 2.0))
    };
    let middle = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).map(|v| v / upem).filter(|v| *v > 0.005)
    };
    let upright = "lihnmrbkHIKDLPRT"
        .chars()
        .filter_map(|c| cut(c)?.0.first(false, 0.25 * upem + 0.37));
    let level = "oecOCHL".chars().filter_map(|c| {
        let (p, mid) = cut(c)?;
        p.first(true, mid + 0.37)
    });
    Some((middle(upright.collect())?, middle(level.collect())?))
}

/// Yeni yazı tipine alınan harfler; ötekiler yedek yazı tiplerinden gelir.
fn wanted(code: u32) -> bool {
    matches!(code, 0x20..=0x24F | 0x370..=0x52F | 0x1E00..=0x1EFF | 0x2010..=0x2044 | 0x20A0..=0x20BF
        | 0x2122 | 0x2212)
}

/// Yeni yazı tipinin ölçüleri.
struct Fit<'f> {
    /// Harfin genişlik oranı.
    scale: &'f dyn Fn(char) -> Option<f64>,
    /// Çizgilerin şimdiki ve istenen kalınlığı, em.
    weight: Option<((f64, f64), (f64, f64))>,
    pairs: &'f [(char, char, f64)],
}

/// Yazı tipini yeni ad ve ölçülerle yeniden kurar.
fn refit(
    font: &Font,
    name: &str,
    (bold, slanted): (bool, bool),
    fit: &Fit,
    kin: &Kin,
) -> Option<Vec<u8>> {
    let data = font.data().as_slice();
    let table = |tag: &[u8; 4]| find_table(data, tag);
    let (mut head, mut hhea) = (table(b"head")?.to_vec(), table(b"hhea")?.to_vec());
    let (maxp, hmtx, loca, glyf) = (
        table(b"maxp")?,
        table(b"hmtx")?,
        table(b"loca")?,
        table(b"glyf")?,
    );
    let upem = f64::from(u16_at(&head, 18)?);
    let glyphs = u16_at(maxp, 4)? as usize;
    let long = u16_at(&hhea, 34)? as usize;
    let metric = |g: usize| -> Option<(u16, i16)> {
        let last = long.checked_sub(1)?;
        let w = u16_at(hmtx, g.min(last) * 4)?;
        let side = if g < long {
            g * 4 + 2
        } else {
            long * 4 + (g - long) * 2
        };
        Some((w, i16_at(hmtx, side).unwrap_or(0)))
    };
    let outline = |g: usize| -> Option<&[u8]> {
        let at = |i: usize| match u16_at(&head, 50) {
            Some(0) => u16_at(loca, i * 2).map(|v| v as usize * 2),
            _ => u32_at(loca, i * 4).map(|v| v as usize),
        };
        glyf.get(at(g)?..at(g + 1)?)
    };

    // Harfler ve oranları; bilinmeyenler ortalama oranı alır.
    let plain = font.clone().instantiate(
        font.info().variant,
        typst::layout::Abs::pt(11.0),
        &Default::default(),
    );
    let ttf = plain.ttf();
    let mut map: Vec<(u32, usize)> = vec![];
    let mut ratio: HashMap<usize, f64> = HashMap::new();
    let mut known: Vec<(char, f64)> = vec![];
    for code in (0x20..0x2220).filter(|c| wanted(*c)) {
        let Some(c) = char::from_u32(code) else {
            continue;
        };
        let Some(g) = ttf.glyph_index(c).map(|g| g.0 as usize) else {
            continue;
        };
        map.push((code, g));
        if let Some(k) = (fit.scale)(c).filter(|k| (0.2..5.0).contains(k)) {
            ratio.insert(g, k);
            known.push((c, k));
        }
    }
    // Ölçülmemiş harf ortalama oranı alır: küçük harflerinkini, onlar da ölçülmemişse hepsininkini.
    let average = |small: bool| {
        let of = known.iter().filter(|k| !small || k.0.is_ascii_lowercase());
        let v: Vec<f64> = of.map(|k| k.1).collect();
        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
    };
    let mean = average(true).or_else(|| average(false)).unwrap_or(1.0);
    let factor = |g: usize| ratio.get(&g).copied().unwrap_or(mean);

    let mut keep = vec![false; glyphs];
    *keep.first_mut()? = true;
    map.iter().for_each(|(_, g)| {
        if let Some(k) = keep.get_mut(*g) {
            *k = true;
        }
    });
    // Birleşik harflerin parçaları da gerekir.
    for _ in 0..4 {
        for g in 0..glyphs {
            if keep[g] {
                for part in outline(g).map(parts).unwrap_or_default() {
                    if let Some(k) = keep.get_mut(part) {
                        *k = true;
                    }
                }
            }
        }
    }
    let (mut new_glyf, mut new_loca, mut new_hmtx) = (vec![], vec![], vec![]);
    let mut widest = 0;
    for (g, keep) in keep.iter().enumerate() {
        new_loca.extend((new_glyf.len() as u32).to_be_bytes());
        let (w, side) = metric(g)?;
        let k = factor(g);
        let mut side = (f64::from(side) * k).round() as i16;
        if *keep {
            if let Some(o) = outline(g).filter(|o| !o.is_empty()) {
                let new = match Glyph::read(o) {
                    Some(mut g) => {
                        let units = |v: (f64, f64)| (v.0 * upem, v.1 * upem);
                        match fit.weight {
                            Some((from, to)) => g.reshape(k, units(from), units(to)),
                            None => g.lines.iter_mut().flatten().for_each(|d| d.x *= k),
                        }
                        side = g.bounds().map_or(side, |b| b[0].round() as i16);
                        g.write()
                    }
                    None => stretch(o, k)?,
                };
                new_glyf.extend(new);
                while new_glyf.len() % 4 != 0 {
                    new_glyf.push(0);
                }
            }
        }
        let w = (f64::from(w) * k).round().clamp(0.0, 65_535.0) as u16;
        widest = widest.max(w);
        new_hmtx.extend(w.to_be_bytes());
        new_hmtx.extend(side.to_be_bytes());
    }
    new_loca.extend((new_glyf.len() as u32).to_be_bytes());

    set(&mut head, 50, 1);
    head.get_mut(8..12)?.fill(0);
    set(&mut hhea, 34, glyphs as u16);
    set(&mut hhea, 10, widest);
    let mut os2 = table(b"OS/2")?.to_vec();
    mark_style(&mut os2, &mut head, bold, slanted);
    if let Some((asc, desc)) = kin.vertical {
        let (a, d) = ((asc * upem).round() as u16, (desc * upem).round() as u16);
        let below = (d as i16).wrapping_neg() as u16;
        for (at, v) in [(68, a), (70, below), (72, 0), (74, a), (76, d)] {
            set(&mut os2, at, v);
        }
        for (at, v) in [(4, a), (6, below), (8, 0)] {
            set(&mut hhea, at, v);
        }
    }
    let mut post = table(b"post")?.get(..32)?.to_vec();
    post[..4].copy_from_slice(&[0, 3, 0, 0]);
    let mut maxp = maxp.to_vec();
    // Harflerin içindeki ince ayar komutları atıldı.
    if maxp.len() >= 32 {
        for at in [16, 18, 20, 22, 24, 26] {
            set(&mut maxp, at, 0);
        }
        set(&mut maxp, 14, 1);
    }

    let mut all = vec![
        (*b"OS/2", os2),
        (*b"cmap", cmap(&map)),
        (*b"glyf", new_glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", new_hmtx),
        (*b"loca", new_loca),
        (*b"maxp", maxp),
        // PDF'te görünen ad: asıl yazı tipi sanılmasın.
        (*b"name", names(name, bold, slanted, "PathfinderStandInFor")),
        (*b"post", post),
    ];
    if kin.pairs {
        // Harflerin numaraları değişmediği için tablolar olduğu gibi geçer.
        for tag in [*b"GDEF", *b"GPOS"] {
            all.extend(table(&tag).map(|t| (tag, t.to_vec())));
        }
    } else if !fit.pairs.is_empty() {
        all.push((*b"kern", kern(fit.pairs, &map, upem)));
    }
    Some(assemble([0, 1, 0, 0], all))
}

/// Harf çiftleri tablosu (biçim 0). Aksanlı harf sade biçimi gibi sıkışır.
fn kern(pairs: &[(char, char, f64)], map: &[(u32, usize)], upem: f64) -> Vec<u8> {
    const MOST: usize = 10_000;
    let mut like: HashMap<char, Vec<u16>> = HashMap::new();
    for (code, g) in map {
        let Some(c) = char::from_u32(*code).filter(|c| *c < '\u{180}' || *c > '\u{2000}') else {
            continue;
        };
        let base = if c.is_alphabetic() { plain(c) } else { None };
        like.entry(base.unwrap_or(c)).or_default().push(*g as u16);
    }
    let mut list: Vec<(u16, u16, i16)> = vec![];
    for (a, b, v) in pairs {
        let (Some(a), Some(b)) = (like.get(a), like.get(b)) else {
            continue;
        };
        let v = (v / 1000.0 * upem).round() as i16;
        list.extend(a.iter().flat_map(|a| b.iter().map(move |b| (*a, *b, v))));
    }
    list.sort_by_key(|p| (p.0, p.1));
    list.dedup_by_key(|p| (p.0, p.1));
    list.truncate(MOST);
    let n = list.len() as u16;
    let log = 15 - n.max(1).leading_zeros() as u16;
    let range = 6 << log;
    let mut out = vec![];
    for v in [
        0,
        1,
        0,
        14 + n * 6,
        1,
        n,
        range,
        log,
        (n * 6).saturating_sub(range),
    ] {
        out.extend(v.to_be_bytes());
    }
    for (a, b, v) in list {
        out.extend(a.to_be_bytes());
        out.extend(b.to_be_bytes());
        out.extend(v.to_be_bytes());
    }
    out
}

/// Birleşik harfin parçalarının numaraları.
fn parts(o: &[u8]) -> Vec<usize> {
    let mut out = vec![];
    if i16_at(o, 0).is_none_or(|n| n >= 0) {
        return out;
    }
    let mut i = 10;
    while let (Some(flags), Some(g)) = (u16_at(o, i), u16_at(o, i + 2)) {
        out.push(g as usize);
        i += 4 + component(flags);
        if flags & 0x20 == 0 || out.len() > 32 {
            break;
        }
    }
    out
}

/// Parçanın yer ve ölçek bilgisinin bayt sayısı.
fn component(flags: u16) -> usize {
    let place = if flags & 1 != 0 { 4 } else { 2 };
    let scale = if flags & 0x08 != 0 {
        2
    } else if flags & 0x40 != 0 {
        4
    } else if flags & 0x80 != 0 {
        8
    } else {
        0
    };
    place + scale
}

/// Birleşik harfin parçalarının yerini yatayda `k` katına çıkarır.
fn stretch(o: &[u8], k: f64) -> Option<Vec<u8>> {
    let contours = i16_at(o, 0).filter(|c| *c < 0)?;
    let to = |v: f64| (v * k).round().clamp(-32_768.0, 32_767.0) as i16;
    let mut out = contours.to_be_bytes().to_vec();
    for (i, wide) in [(2, true), (4, false), (6, true), (8, false)] {
        let v = i16_at(o, i)?;
        out.extend(if wide { to(f64::from(v)) } else { v }.to_be_bytes());
    }
    let mut i = 10;
    loop {
        let flags = u16_at(o, i)?;
        let (a, b, size) = if flags & 1 != 0 {
            (i16_at(o, i + 4)?, i16_at(o, i + 6)?, 4)
        } else {
            let (a, b) = (*o.get(i + 4)?, *o.get(i + 5)?);
            if flags & 2 != 0 {
                (i16::from(a as i8), i16::from(b as i8), 2)
            } else {
                (i16::from(a), i16::from(b), 2)
            }
        };
        // Yerler iki baytlık yazılır, ince ayar komutları atılır.
        out.extend(((flags | 1) & !0x0100).to_be_bytes());
        out.extend(o.get(i + 2..i + 4)?);
        let a = if flags & 2 != 0 { to(f64::from(a)) } else { a };
        out.extend(a.to_be_bytes());
        out.extend(b.to_be_bytes());
        let rest = component(flags) - size;
        out.extend(o.get(i + 4 + size..i + 4 + size + rest)?);
        i += 4 + size + rest;
        if flags & 0x20 == 0 {
            return Some(out);
        }
    }
}

/// Harf → çizim numarası tablosu (biçim 12).
pub(crate) fn cmap(map: &[(u32, usize)]) -> Vec<u8> {
    let mut groups: Vec<(u32, u32, u32)> = vec![];
    for (c, g) in map {
        let g = *g as u32;
        match groups.last_mut() {
            Some(l) if l.1 + 1 == *c && l.2 + (*c - l.0) == g => l.1 = *c,
            _ => groups.push((*c, *c, g)),
        }
    }
    let mut out = vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12, 0, 12, 0, 0];
    out.extend((16 + groups.len() as u32 * 12).to_be_bytes());
    out.extend([0; 4]);
    out.extend((groups.len() as u32).to_be_bytes());
    for (a, b, g) in groups {
        for v in [a, b, g] {
            out.extend(v.to_be_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fonts;

    #[test]
    fn accents_do_not_change_the_width() {
        for (c, want) in [
            ('ğ', 'g'),
            ('Ş', 'S'),
            ('ı', 'i'),
            ('İ', 'I'),
            ('ç', 'c'),
            ('Ö', 'O'),
            ('ž', 'z'),
            ('Ÿ', 'Y'),
            ('ẽ', 'e'),
            ('Ặ', 'A'),
            ('ự', 'u'),
            ('x', 'x'),
        ] {
            assert_eq!(plain(c), Some(want), "{c}");
        }
        assert_eq!((plain('œ'), plain('ß'), plain('→')), (None, None, None));
    }

    #[test]
    fn a_weight_without_a_measurement_falls_back_to_its_family() {
        assert_eq!(family("montserrat thin").unwrap(), "Montserrat pf");
        assert_eq!(
            family("Montserrat SemiBold").unwrap(),
            "Montserrat SemiBold pf"
        );
        assert_eq!(family("Aptos SemiBold").unwrap(), "Aptos pfb");
        // Birkaç harfi ölçülmüş yazı tipinin ötekileri akrabasından gelir.
        assert_eq!(family("Aptos ExtraBold").unwrap(), "Aptos ExtraBold pf");
        assert_eq!(family("Impact").unwrap(), "Impact pf");
        assert_eq!(family("Univers LT Std 57 Cn").unwrap(), "Univers pf");
        assert_eq!((family("Light"), family("Bilinmeyen")), (None, None));
        assert!(find("Arial Black").unwrap().0.heavy);
        assert!((share("Consolas").unwrap() - 0.7856).abs() < 1e-3);
    }

    #[test]
    fn file_names_of_fonts_are_understood() {
        let s = |n: &str| spelled(n).map(|(f, b, i)| format!("{f} {}{}", u8::from(b), u8::from(i)));
        for (name, want) in [
            ("ArialMT", "Arial 00"),
            ("Arial-BoldMT", "Arial 10"),
            ("Arial-BoldItalicMT", "Arial 11"),
            ("TimesNewRomanPSMT", "Times New Roman 00"),
            ("TimesNewRomanPS-ItalicMT", "Times New Roman 01"),
            ("OpenSans-Regular", "Open Sans 00"),
            ("OpenSans-SemiBold", "Open Sans SemiBold 00"),
            ("PTSans-Bold", "PT Sans 10"),
            ("SegoeUI", "Segoe UI 00"),
            ("GillSansMT-Bold", "Gill Sans MT 10"),
            ("Calibri-Light", "Calibri Light 00"),
            ("Arial MT", "Arial 00"),
        ] {
            assert_eq!(s(name).as_deref(), Some(want), "{name}");
        }
        for name in [
            "Arial",
            "Arial Black",
            "Bilinmeyen-Bold",
            "MSGothic",
            "-",
            "Yazı-Bold",
        ] {
            assert_eq!(s(name), None, "{name}");
        }
    }

    #[test]
    fn arial_narrow_is_really_narrow() {
        let fonts = Fonts::bundled().with_lookalikes(["Arial Narrow", "Arial"].into_iter());
        let wide = |f: &str| fonts.width(&crate::typeset::map_font(f, &fonts).0, false, "Merhaba");
        assert!((wide("Arial Narrow") / wide("Arial") - 0.82).abs() < 0.01);
    }

    /// Dar gövdenin adı değişse de (Arial'den kendi daralttığımız yazı tipi) dar yazı tipleri ondan türer.
    #[test]
    fn narrow_fonts_grow_from_a_renamed_body_too() {
        let same = Fit {
            scale: &|_| None,
            weight: None,
            pairs: &[],
        };
        let kin = find("Arial Narrow").unwrap().0;
        let renamed: Vec<Font> = Fonts::bundled()
            .list()
            .iter()
            .filter(|f| f.info().variant.stretch < FontStretch::NORMAL)
            .filter_map(|f| {
                let v = f.info().variant;
                let style = (
                    v.weight >= FontWeight::SEMIBOLD,
                    v.style != FontStyle::Normal,
                );
                let data = refit(f, "Pathfinder Narrow Sans", style, &same, kin)?;
                Font::new(Bytes::new(data), 0)
            })
            .collect();
        assert_eq!(renamed.len(), 4);
        for name in ["Arial Narrow", "Barlow Condensed", "Impact"] {
            let made = make([name].into_iter(), &renamed);
            assert_eq!(made.len(), if lone(name) { 2 } else { 4 }, "{name}");
        }
    }

    /// Harf çiftleri ve çizgi kalınlığı da asıl yazı tipininkidir.
    #[test]
    fn pairs_and_strokes_follow_the_original() {
        let w = Widths::read(&format!(
            "{}¦87 ¬72 ; T-78:oe _-9:A r-81:,",
            "500 ".repeat(95)
        ));
        assert_eq!(w.strokes(), Some((0.087, 0.072)));
        assert!(w.pairs.contains(&('T', 'e', -78.0)) && w.pairs.contains(&(' ', 'A', -9.0)));
        let fonts = Fonts::bundled();
        let own = fonts.with_lookalikes(["Aptos", "Aptos Black", "Calibri Light"].into_iter());
        for name in ["Aptos", "Aptos Black", "Calibri Light"] {
            let k = find(name).unwrap().0;
            let want = k.faces[0].map(Widths::read).unwrap();
            let made = make([name].into_iter(), own.list());
            let got = strokes(&made[0]).unwrap();
            let (v, h) = want.strokes().unwrap();
            assert!(
                (got.0 - v).abs() < 0.012 && (got.1 - h).abs() < 0.012,
                "{name} {got:?} {v} {h}"
            );
            // Kalını olmayan ailenin yalnız düzü ve eğiği kurulur.
            assert_eq!(made.len(), if lone(name) { 2 } else { 4 }, "{name}");
            let data = made[0].data().as_slice();
            let face = ttf_parser::Face::parse(data, 0).unwrap();
            let g = |c| face.glyph_index(c).unwrap();
            let kern = face
                .tables()
                .kern
                .and_then(|t| t.subtables.into_iter().next());
            let pair = kern.and_then(|t| t.glyphs_kerning(g('T'), g('ö')));
            if name == "Aptos" {
                let v = f64::from(pair.unwrap()) / f64::from(face.units_per_em());
                assert!((v + 0.078).abs() < 0.006, "{v}");
            }
        }
    }

    #[test]
    fn a_lookalike_has_the_measured_widths() {
        let fonts = Fonts::bundled();
        for (key, k) in KNOWN.iter() {
            let own = fonts.with_lookalikes([key.as_str()].into_iter());
            let family = family(key).unwrap();
            // Kimi ailenin yalnız satır ölçüsü bilinir.
            let drawn = k.faces.iter().any(Option::is_some);
            assert_eq!(own.has(&family), drawn, "{key}");
            for (i, bold) in [(0, false), (1, true)] {
                let Some(w) = k.faces[i].map(Widths::read) else {
                    continue;
                };
                for c in "Hamburgefonstiv 0123".chars().chain("ğüşıöç".chars()) {
                    if let Some(want) = w.get(c) {
                        let got = own.width(&family, bold, &c.to_string()) * 1000.0;
                        assert!((got - want).abs() < 2.0, "{key} {bold} {c:?}: {got} {want}");
                    }
                }
            }
        }
    }
}
