//! Kendiliğinden satır yükseklikleri. LibreOffice bunları belgeden almaz, açarken yeniden hesaplar
//! ve bunu ekran çözünürlüğünde (96 dpi), tam piksellerle yapar; aynı hesap burada da yapılır.

use std::fmt::Write as _;

use super::paint::{runs, Ink};
use super::{Area, Cell, Row, Sheet};
use crate::typeset::{layout, map_font, marks, pt, Images};
use crate::{Fonts, OfficeError};

/// Twip → piksel; LibreOffice'in yuvarlanmış katsayısı.
pub(super) const PX: f64 = 0.067;

/// Yatayda katsayı ayrıca düzeltilir: LibreOffice bu yazıyı belgenin varsayılan yazı tipiyle hem
/// kâğıt hem ekran ölçüsünde ölçer ve oranını kullanır.
const PROBE: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz01234567890123456789";
/// Yazının ekrandaki genişliği, piksel: 8–27 piksellik harflerde (FreeType, hinting açık).
#[rustfmt::skip]
const SCREEN: [(&str, [u16; 20]); 7] = [
    ("Liberation Sans", [317, 385, 429, 454, 508, 537, 586, 616, 671, 689, 746, 811, 821, 886, 906, 963, 984, 1046, 1063, 1128]),
    ("Carlito", [289, 339, 360, 411, 436, 481, 503, 555, 578, 627, 649, 700, 728, 770, 804, 841, 873, 915, 947, 985]),
    ("Liberation Serif", [317, 382, 390, 450, 473, 524, 549, 607, 632, 681, 707, 766, 782, 840, 865, 923, 941, 997, 1024, 1088]),
    ("Caladea", [315, 358, 398, 438, 484, 513, 559, 592, 636, 672, 715, 765, 791, 834, 866, 906, 931, 976, 1013, 1065]),
    ("DejaVu Sans", [354, 416, 442, 499, 545, 580, 634, 683, 713, 769, 793, 851, 909, 931, 983, 1044, 1070, 1121, 1175, 1212]),
    ("Liberation Mono", [360, 360, 432, 504, 504, 576, 576, 648, 720, 720, 792, 792, 864, 936, 936, 1008, 1008, 1080, 1152, 1152]),
    ("Liberation Sans Narrow", [277, 306, 349, 385, 397, 443, 469, 515, 537, 586, 603, 652, 679, 724, 746, 771, 813, 843, 889, 909]),
];

/// Yatay katsayı, belgenin varsayılan hücre yazısına göre.
pub(super) fn across(font: &str, size: f64, fonts: &Fonts) -> f64 {
    let (family, _) = map_font(font, fonts);
    let em = fonts.width(&family, false, PROBE);
    let px = (size * 96.0 / 72.0).round().max(1.0);
    let shown = SCREEN
        .iter()
        .find(|s| s.0 == family)
        .and_then(|s| s.1.get(px as usize - 8.min(px as usize)))
        .filter(|_| px >= 8.0)
        .map_or(em * px, |w| f64::from(*w));
    if em <= 0.0 {
        return PX;
    }
    // Ekran genişliği / kâğıt genişliği.
    PX * (shown / PX / 20.0) / (size * em)
}
/// Bir kerede ölçülen hücre.
const PART: usize = 3_000;
/// Süzme düğmesinin genişliği, piksel.
const BUTTON: f64 = 20.0;

struct Ask {
    row: usize,
    /// İç boşluklar, piksel.
    extra: f64,
    width: f64,
    code: String,
    /// Döndürülmüş yazının sinüs ve kosinüsü.
    turned: Option<(f64, f64)>,
}

fn px(pt: f64, k: f64) -> f64 {
    ((pt * 20.0).round() * k).floor()
}

/// `kx`: yatay katsayı ([`across`]).
pub(super) fn heights(
    sh: &mut Sheet,
    filters: &[(String, Area)],
    kx: f64,
    fonts: &Fonts,
) -> Result<(), OfficeError> {
    // Sağ uca kadar süren biçim, yalnız kullanılan sütunların içinden başlıyorsa sayılır.
    let used = sh.used;
    for r in &mut sh.rows {
        if let Some((_, h)) = r.tail.filter(|t| t.0 < used) {
            r.least = r.least.max(h);
        }
    }
    let mut asks = vec![];
    for (i, r) in sh.rows.iter().enumerate() {
        if r.height.is_some() || r.hidden {
            continue;
        }
        for c in &r.cells {
            let l = &c.look;
            let Some(t) = c.text.as_ref().filter(|_| !c.covered && c.span.1 == 1) else {
                continue;
            };
            let breaks = l.breaks(c.value);
            let mixed = t
                .paras
                .iter()
                .flatten()
                .any(|r| r.font != l.fonts[0] || r.link.is_some());
            if !breaks && !l.stacked && l.turn == 0.0 && t.single() && !mixed {
                continue;
            }
            // Dik yazı kaydırılmamış boyuyla ölçülür.
            let width = if breaks && (l.turn == 0.0 || l.turn % 90.0 != 0.0) {
                let own: f64 = (c.first..c.first + c.span.0)
                    .map(|x| (sh.width(x) * kx).floor())
                    .sum();
                // Gizli sütundaki yazı satırı uzatmaz.
                if own <= 0.0 {
                    continue;
                }
                let button = filters.iter().any(|(s, a)| {
                    *s == sh.name && a.top == r.first && (a.left..=a.right).contains(&c.first)
                });
                let less = px(l.pad[1], kx) + px(l.pad[3], kx) + px(l.indent, kx) + 1.0;
                (own - less - if button { BUTTON } else { 0.0 }).max(1.0)
            } else {
                9000.0
            };
            asks.push(Ask {
                row: i,
                extra: px(l.pad[0], PX) + px(l.pad[2], PX),
                width,
                code: body(c, fonts),
                turned: (l.turn != 0.0 && !l.stacked)
                    .then(|| l.turn.to_radians().sin_cos())
                    .map(|(s, c)| (s.abs(), c.abs())),
            });
        }
    }
    for part in asks.chunks(PART) {
        for (a, h) in part.iter().zip(measure(part, fonts)?) {
            let r = &mut sh.rows[a.row];
            r.least = r.least.max(((h + a.extra) / PX).floor());
        }
    }
    settle(&mut sh.rows);
    Ok(())
}

/// Aynı yeni yüksekliği alan ardışık satırların hiçbirinde piksel farkı yoksa dosyadaki
/// yükseklikler kalır; birinde varsa hepsi değişir.
fn settle(rows: &mut [Row]) {
    let pixel = |h: f64| (h * PX).floor();
    let mut i = 0;
    while i < rows.len() {
        if rows[i].height.is_some() {
            i += 1;
            continue;
        }
        let mut n = 1;
        while rows.get(i + n).is_some_and(|r| {
            r.height.is_none() && r.least == rows[i].least && r.first == rows[i + n - 1].last + 1
        }) {
            n += 1;
        }
        let group = &mut rows[i..i + n];
        let same = |r: &Row| r.said.is_some_and(|h| pixel(h) == pixel(r.least));
        if group.iter().all(same) {
            for r in group {
                r.least = r.said.unwrap_or(r.least);
            }
        }
        i += n;
    }
}

/// Hücrenin yazısı, piksel ölçüsüyle.
fn body(c: &Cell, fonts: &Fonts) -> String {
    let mut o = String::new();
    let Some(t) = &c.text else { return o };
    for (i, p) in t.paras.iter().enumerate() {
        if i > 0 {
            o.push_str("#parbreak()");
        }
        if c.look.stacked {
            let text: String = p.iter().map(|r| r.text.as_str()).collect();
            if let Some(r) = p.first() {
                for ch in text.chars() {
                    let mut one = r.clone();
                    one.text = ch.to_string();
                    o += &runs(&[one], fonts, Ink::Pixels, None);
                    o.push_str("#linebreak()");
                }
            }
            continue;
        }
        if p.is_empty() {
            let blank = super::Run {
                text: "\u{200b}".into(),
                font: c.look.fonts[0].clone(),
                link: None,
            };
            o += &runs(&[blank], fonts, Ink::Pixels, None);
        }
        o += &runs(p, fonts, Ink::Pixels, None);
    }
    o
}

/// Her birinin yüksekliği, piksel.
fn measure(asks: &[Ask], fonts: &Fonts) -> Result<Vec<f64>, OfficeError> {
    let mut code = String::from(super::paint::PRELUDE);
    code.push_str("#set page(width: auto, height: auto)\n");
    for (i, a) in asks.iter().enumerate() {
        let _ = write!(code, "#metadata({i})");
        match a.turned {
            None => {
                let _ = writeln!(
                    code,
                    "#block(width: {}, breakable: false)[{}]",
                    pt(a.width),
                    a.code
                );
            }
            Some((s, c)) => {
                // Döndürülmüş yazının kapladığı yükseklik. İşaretler yalnız bir kutunun başında yerini
                // alır; boşluğun (`v`) önündeki işaret onun ardına düşerdi.
                let _ = writeln!(
                    code,
                    "#context {{ let m = measure(width: {}, [{}]); block(width: 1pt, height: {s:.4} * m.width + {c:.4} * m.height) }}",
                    pt(a.width),
                    a.code
                );
            }
        }
    }
    let _ = write!(code, "#metadata({})", asks.len());
    let doc = layout(code, fonts, &Images::new())?;
    typst::comemo::evict(0);
    let mut at = vec![0.0; asks.len() + 1];
    for (i, _, y) in marks(&doc) {
        if let Some(v) = usize::try_from(i).ok().and_then(|i| at.get_mut(i)) {
            *v = y;
        }
    }
    Ok(at
        .windows(2)
        .map(|w| (w[1] - w[0]).round().clamp(0.0, 60_000.0))
        .collect())
}
