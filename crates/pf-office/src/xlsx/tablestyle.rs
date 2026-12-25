//! Excel tablolarının (Ctrl+T) stilleri: 60 yerleşik stil ve belgenin kendi stilleri. Yerleşikler
//! ECMA-376'nın `presetTableStyles.xml` ekindeki tanımların kurala dökülmüş hâlidir.

use super::styles::{tinted, Borders, Dxf, Line, Palette, Styles};
use super::Table;

/// Stilin öğeleri; sonra gelen öncekinin üstüne yazar.
#[derive(Clone, Copy)]
pub(super) enum Part {
    Whole,
    Col1,
    Col2,
    Row1,
    Row2,
    LastCol,
    FirstCol,
    Header,
    Total,
    FirstHeader,
    LastHeader,
    FirstTotal,
    LastTotal,
}
const PARTS: usize = 13;

impl Part {
    pub fn named(kind: &str) -> Option<Part> {
        Some(match kind {
            "wholeTable" => Part::Whole,
            "firstColumnStripe" => Part::Col1,
            "secondColumnStripe" => Part::Col2,
            "firstRowStripe" => Part::Row1,
            "secondRowStripe" => Part::Row2,
            "lastColumn" => Part::LastCol,
            "firstColumn" => Part::FirstCol,
            "headerRow" => Part::Header,
            "totalRow" => Part::Total,
            "firstHeaderCell" => Part::FirstHeader,
            "lastHeaderCell" => Part::LastHeader,
            "firstTotalCell" => Part::FirstTotal,
            "lastTotalCell" => Part::LastTotal,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct TableStyle {
    parts: [Option<Dxf>; PARTS],
    /// Şerit kalınlıkları: sütun 1 ve 2, satır 1 ve 2.
    bands: [u32; 4],
}

impl TableStyle {
    pub fn set(&mut self, p: Part, look: Dxf, size: u32) {
        let i = p as usize;
        self.parts[i] = Some(look);
        if (Part::Col1 as usize..=Part::Row2 as usize).contains(&i) {
            self.bands[i - 1] = size.clamp(1, 9);
        }
    }

    /// Belgenin kendi stili, yoksa aynı adlı yerleşik stil.
    pub fn find(name: &str, st: &Styles) -> Option<TableStyle> {
        match st.table_styles.iter().find(|t| t.0 == name) {
            Some(t) => Some(t.1.clone()),
            None => builtin(name, &st.palette),
        }
    }

    /// Tablodaki bir hücrenin biçimi; tablonun dışındaysa `None`.
    pub fn look(&self, t: &Table, row: u32, col: u32) -> Option<Dxf> {
        let a = &t.area;
        if !(a.top..=a.bottom).contains(&row) || !(a.left..=a.right).contains(&col) {
            return None;
        }
        let first = a.top + u32::from(t.header);
        let last = a.bottom.saturating_sub(u32::from(t.totals));
        let head = t.header && row == a.top;
        let total = t.totals && row == a.bottom;
        let body = !head && !total;
        // Öğenin bu hücreye düşen alanı: üst, sol, alt, sağ.
        let rows = [a.top, a.left, a.top, a.right];
        let band = |at: u32, sizes: &[u32]| {
            let (x, y) = (sizes[0].max(1), sizes[1].max(1));
            let k = at % (x + y);
            if k < x {
                (0, at - k, x)
            } else {
                (1, at - (k - x), y)
            }
        };
        let mut list: Vec<(Part, [u32; 4])> =
            vec![(Part::Whole, [a.top, a.left, a.bottom, a.right])];
        if t.columns && body {
            let (i, from, n) = band(col - a.left, &self.bands[..2]);
            let p = if i == 0 { Part::Col1 } else { Part::Col2 };
            let from = a.left + from;
            list.push((p, [first, from, last, (from + n - 1).min(a.right)]));
        }
        if t.stripes && body {
            let (i, from, n) = band(row - first, &self.bands[2..]);
            let p = if i == 0 { Part::Row1 } else { Part::Row2 };
            let from = first + from;
            list.push((p, [from, a.left, (from + n - 1).min(last), a.right]));
        }
        if t.last_col && col == a.right {
            list.push((Part::LastCol, [a.top, col, a.bottom, col]));
        }
        if t.first_col && col == a.left {
            list.push((Part::FirstCol, [a.top, col, a.bottom, col]));
        }
        if head {
            list.push((Part::Header, rows));
            if t.first_col && col == a.left {
                list.push((Part::FirstHeader, [row, col, row, col]));
            }
            if t.last_col && col == a.right {
                list.push((Part::LastHeader, [row, col, row, col]));
            }
        }
        if total {
            list.push((Part::Total, [row, a.left, row, a.right]));
            if t.first_col && col == a.left {
                list.push((Part::FirstTotal, [row, col, row, col]));
            }
            if t.last_col && col == a.right {
                list.push((Part::LastTotal, [row, col, row, col]));
            }
        }
        let mut out = Dxf::default();
        let mut lines = Borders::default();
        for (p, [top, left, bottom, right]) in list {
            let Some(d) = &self.parts[p as usize] else {
                continue;
            };
            // Dış çizgiler öğenin kenarında, iç çizgiler ortasındaki hücrelerdedir.
            let b = d.borders.clone().unwrap_or_default();
            let (flat, tall) = &d.inner;
            let pick = |edge: bool, outer: Option<Line>, inner: &Option<Line>| {
                if edge {
                    outer
                } else {
                    inner.clone()
                }
            };
            let sides = [
                pick(row == top, b.top, flat),
                pick(row == bottom, b.bottom, flat),
                pick(col == left, b.left, tall),
                pick(col == right, b.right, tall),
            ];
            let [t, m, l, r] = sides;
            lines.top = t.or(lines.top);
            lines.bottom = m.or(lines.bottom);
            lines.left = l.or(lines.left);
            lines.right = r.or(lines.right);
            let mut top = d.clone();
            top.borders = None;
            top.fill_gaps(&out);
            out = top;
        }
        out.borders = Some(lines);
        Some(out)
    }
}

fn builtin(name: &str, palette: &Palette) -> Option<TableStyle> {
    let name = name.strip_prefix("TableStyle")?;
    let at = name.find(|c: char| c.is_ascii_digit())?;
    let (family, n) = (&name[..at], name[at..].parse::<usize>().ok()?);
    let limit = match family {
        "Light" => 21,
        "Medium" => 28,
        "Dark" => 11,
        _ => return None,
    };
    if !(1..=limit).contains(&n) {
        return None;
    }
    // Yedişerli gruplar: ilki siyah beyaz, ötekiler sırayla altı vurgu rengi.
    let (group, k) = ((n - 1) / 7, (n - 1) % 7);
    let color = |i: usize, tint: f64| tinted(palette.theme.get(i).map_or("000000", |c| c), tint);
    let light = |tint| color(0, tint);
    let dark = |tint| color(1, tint);
    let own = |tint: f64| match (k, tint) {
        (0, 0.8) => light(-0.15),
        (0, 0.6) => light(-0.35),
        (0, _) => dark(0.0),
        _ => color(3 + k, tint),
    };
    let line = |width: f64, color: String| {
        Some(Line {
            width,
            dash: None,
            double: false,
            color,
        })
    };
    let thin = |c: String| line(0.45, c);
    let medium = |c: String| line(1.0, c);
    let thick = |c: String| line(1.45, c);
    let double = |c: String| line(0.45, c).map(|l| Line { double: true, ..l });
    let text = |bold: bool, color: String| Dxf {
        bold: bold.then_some(true),
        color: Some(color),
        ..Default::default()
    };
    let fill = |c: String| Dxf {
        fill: Some(c),
        ..Default::default()
    };
    let with = |mut d: Dxf, b: Borders| {
        d.borders = Some(b);
        d
    };
    let filled = |mut d: Dxf, c: String| {
        d.fill = Some(c);
        d
    };
    let top = |l: Option<Line>| Borders {
        top: l,
        ..Default::default()
    };
    let bottom = |l: Option<Line>| Borders {
        bottom: l,
        ..Default::default()
    };
    let frame = |l: &Option<Line>, sides: bool| Borders {
        top: l.clone(),
        bottom: l.clone(),
        left: l.clone().filter(|_| sides),
        right: l.clone().filter(|_| sides),
        diagonal: None,
    };
    let mut s = TableStyle::default();
    let mut set = |p, d| s.set(p, d, 1);
    let mut stripes = Some(fill(own(0.8)));
    match (family, group) {
        ("Light", 0) => {
            let ink = own(-0.25);
            let l = thin(own(0.0));
            set(
                Part::Whole,
                with(text(false, ink.clone()), frame(&l, false)),
            );
            set(
                Part::Header,
                with(text(true, ink.clone()), bottom(l.clone())),
            );
            set(Part::Total, with(text(true, ink.clone()), top(l)));
            set(Part::FirstCol, text(true, ink.clone()));
            set(Part::LastCol, text(true, ink));
        }
        ("Light", 1) => {
            let l = thin(own(0.0));
            set(Part::Whole, with(text(false, dark(0.0)), frame(&l, true)));
            set(Part::Header, filled(text(true, light(0.0)), own(0.0)));
            set(
                Part::Total,
                with(text(true, dark(0.0)), top(double(own(0.0)))),
            );
            set(Part::FirstCol, text(true, dark(0.0)));
            set(Part::LastCol, text(true, dark(0.0)));
            for p in [Part::Row1, Part::Row2] {
                set(p, with(Dxf::default(), top(l.clone())));
            }
            for p in [Part::Col1, Part::Col2] {
                let b = Borders {
                    left: l.clone(),
                    ..Default::default()
                };
                set(p, with(Dxf::default(), b));
            }
            stripes = None;
        }
        ("Light", _) => {
            let l = thin(own(0.0));
            let mut whole = with(text(false, dark(0.0)), frame(&l, true));
            whole.inner = (l.clone(), l);
            set(Part::Whole, whole);
            set(
                Part::Header,
                with(text(true, dark(0.0)), bottom(medium(own(0.0)))),
            );
            set(
                Part::Total,
                with(text(true, dark(0.0)), top(double(own(0.0)))),
            );
            set(Part::FirstCol, text(true, dark(0.0)));
            set(Part::LastCol, text(true, dark(0.0)));
        }
        ("Medium", 0) => {
            let l = thin(own(0.4));
            let mut whole = with(text(false, dark(0.0)), frame(&l, true));
            whole.inner.0 = l;
            set(Part::Whole, whole);
            set(Part::Header, filled(text(true, light(0.0)), own(0.0)));
            set(
                Part::Total,
                with(text(true, dark(0.0)), top(double(own(0.0)))),
            );
            set(Part::FirstCol, text(true, dark(0.0)));
            set(Part::LastCol, text(true, dark(0.0)));
        }
        ("Medium", 1) => {
            let l = thin(light(0.0));
            let mut whole = filled(text(false, dark(0.0)), own(0.8));
            whole.inner = (l.clone(), l);
            set(Part::Whole, whole);
            let strong = || filled(text(true, light(0.0)), own(0.0));
            set(Part::Header, with(strong(), bottom(thick(light(0.0)))));
            set(Part::Total, with(strong(), top(thick(light(0.0)))));
            set(Part::FirstCol, strong());
            set(Part::LastCol, strong());
            stripes = Some(fill(own(0.6)));
        }
        ("Medium", 2) => {
            let mut whole = with(text(false, dark(0.0)), frame(&medium(dark(0.0)), false));
            if k == 0 {
                let l = thin(dark(0.0));
                whole.inner = (l.clone(), l.clone());
                if let Some(b) = &mut whole.borders {
                    (b.left, b.right) = (l.clone(), l);
                }
            }
            set(Part::Whole, whole);
            let strong = || filled(text(true, light(0.0)), own(0.0));
            set(Part::Header, with(strong(), bottom(medium(dark(0.0)))));
            set(Part::Total, with(Dxf::default(), top(double(dark(0.0)))));
            set(Part::FirstCol, strong());
            set(Part::LastCol, strong());
            stripes = Some(fill(light(-0.15)));
        }
        ("Medium", _) => {
            let l = thin(own(0.4));
            let mut whole = with(filled(text(false, dark(0.0)), own(0.8)), frame(&l, true));
            whole.inner = (l.clone(), l);
            set(Part::Whole, whole);
            set(Part::Header, text(true, dark(0.0)));
            set(
                Part::Total,
                with(text(true, dark(0.0)), top(medium(own(0.0)))),
            );
            set(Part::FirstCol, text(true, dark(0.0)));
            set(Part::LastCol, text(true, dark(0.0)));
            stripes = Some(fill(own(0.6)));
        }
        (_, 0) => {
            // Siyah beyaz koyu stilin tonları siyahtan açılır.
            let tone = |gray: f64, tint: f64| if k == 0 { dark(gray) } else { own(tint) };
            let l = medium(light(0.0));
            set(
                Part::Whole,
                filled(text(false, light(0.0)), tone(0.45, 0.0)),
            );
            let strong = |c| filled(text(true, light(0.0)), c);
            set(Part::Header, with(strong(dark(0.0)), bottom(l.clone())));
            set(Part::Total, with(strong(tone(0.15, -0.5)), top(l.clone())));
            let side = |right: bool| Borders {
                right: l.clone().filter(|_| right),
                left: l.clone().filter(|_| !right),
                ..Default::default()
            };
            set(Part::FirstCol, with(strong(tone(0.25, -0.25)), side(true)));
            set(Part::LastCol, with(strong(tone(0.25, -0.25)), side(false)));
            stripes = Some(fill(tone(0.25, -0.25)));
        }
        _ => {
            // 8: siyah beyaz; 9–11: vurgu renklerinin çiftleri.
            let (pale, head) = match k {
                0 => ([light(-0.15), light(-0.35)], dark(0.0)),
                _ => (
                    [color(2 + 2 * k, 0.8), color(2 + 2 * k, 0.6)],
                    color(3 + 2 * k, 0.0),
                ),
            };
            let [whole, band] = pale;
            set(Part::Whole, fill(whole));
            set(Part::Header, filled(text(false, light(0.0)), head));
            set(
                Part::Total,
                with(text(true, dark(0.0)), top(double(dark(0.0)))),
            );
            set(Part::FirstCol, text(true, dark(0.0)));
            set(Part::LastCol, text(true, dark(0.0)));
            stripes = Some(fill(band));
        }
    }
    if let Some(d) = stripes {
        set(Part::Row1, d.clone());
        set(Part::Col1, d);
    }
    s.bands = [1; 4];
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::area;

    fn table(style: &str) -> Table {
        Table {
            area: area("B2:D6").unwrap(),
            style: style.into(),
            header: true,
            totals: true,
            stripes: true,
            columns: false,
            first_col: false,
            last_col: false,
        }
    }

    #[test]
    fn built_in_styles_follow_the_standard() {
        let st = Styles::default();
        let look = |name: &str, row, col| {
            let t = table(name);
            TableStyle::find(name, &st).unwrap().look(&t, row, col)
        };
        // Orta 2: vurgulu başlık, tek satırlarda açık dolgu, yatay ince çizgiler, üstte çift çizgi.
        let head = look("TableStyleMedium2", 1, 2).unwrap();
        assert_eq!(
            (head.fill.as_deref(), head.color.as_deref(), head.bold),
            (Some("4472C4"), Some("FFFFFF"), Some(true))
        );
        let odd = look("TableStyleMedium2", 2, 2).unwrap();
        assert_eq!(odd.fill.as_deref(), Some("DAE3F3"));
        let b = odd.borders.unwrap();
        assert!(b.top.is_some() && b.bottom.is_some() && b.left.is_none() && b.right.is_none());
        assert!(look("TableStyleMedium2", 3, 2).unwrap().fill.is_none());
        let total = look("TableStyleMedium2", 5, 1).unwrap().borders.unwrap();
        assert!(total.top.unwrap().double && total.left.is_some());
        // Açık 1 siyah beyazdır, koyu 9 iki vurgu rengini birlikte kullanır.
        assert_eq!(
            look("TableStyleLight1", 2, 2).unwrap().fill.as_deref(),
            Some("D9D9D9")
        );
        assert_eq!(
            look("TableStyleDark9", 1, 2).unwrap().fill.as_deref(),
            Some("ED7D31")
        );
        assert!(look("TableStyleMedium2", 0, 2).is_none());
        for bad in [
            "TableStyleMedium29",
            "TableStyleDark12",
            "TableStyleLight0",
            "none",
            "Medium2",
        ] {
            assert!(TableStyle::find(bad, &st).is_none(), "{bad}");
        }
        for (f, n) in [("Light", 21), ("Medium", 28), ("Dark", 11)] {
            for i in 1..=n {
                assert!(look(&format!("TableStyle{f}{i}"), 1, 1).is_some());
            }
        }
    }
}
