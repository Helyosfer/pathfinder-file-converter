//! Sayfa planı: hangi satır ve sütunların, hangi ölçekle, hangi sayfaya düştüğü. Excel'de sayfa
//! satır ve sütun sınırlarında bölünür; burada belirlenen her şey dizgiden önce kesindir.

use std::collections::HashMap;
use std::ops::Range;

use super::draw::{anchors, twin, Artist, Corner, Span};
use super::grid::Screen;
use super::pdf::Writer;
use super::styles::FontStyle;
use super::tablestyle::TableStyle;
use super::text::{drawn_size, wrap, Line, Run};
use super::{down, numfmt, Area, Cell, Row, Sheet, SheetRef, Table, Value, MAX_COL, MAX_ROW};
use crate::drawing::{load_picture, Kit};
use crate::typeset::pt;
use crate::warning::Warning;
use crate::xml::parse;
use crate::{Locale, OfficeError};

/// Belge başına en çok hücre; aşılırsa `TooLarge`. Bir milyon hücre 23 saniye ve 900 MB tutar.
pub(super) const MAX_CELLS: usize = 1_000_000;
/// Verinin ardındaki, yalnız biçimi olan satırların tutabileceği en çok kâğıt (çalışma sayfası başına)
/// ve hücre (belge başına; [`MAX_CELLS`]'ten düşülmez).
const SPARE: (usize, usize) = (10, 250_000);
/// Yazdırma alanı verinin bundan çok satır ötesine uzanıyorsa verinin sonunda biter.
const FAR: u32 = 966;
/// Satır numarası sütununun genişliği ve sütun harfi satırının yüksekliği.
pub(super) const HEADING: (f64, f64) = (28.35, 12.8);

/// Görünen bir satır ya da sütun.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Track {
    pub index: u32,
    /// Çalışma sayfasının başından uzaklık, ölçeksiz punto.
    pub at: f64,
    pub size: f64,
}

/// Bir kâğıt: yinelenen başlıklar ve sayfanın kendi satırları (`Plan::cols` ve `rows` sıraları).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Page {
    pub cols: [Range<usize>; 2],
    pub rows: [Range<usize>; 2],
}

/// Hazır çizim; yeri çalışma sayfasının köşesinden, ölçeksiz punto.
pub(super) struct Art {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub code: String,
}

/// Bir çalışma sayfasının kâğıda yerleşimi.
pub(super) struct Plan {
    pub sheet: Sheet,
    pub name: String,
    /// Gizliler dahil bütün sütunlar.
    pub columns: Vec<Column>,
    pub cols: Vec<Track>,
    pub rows: Vec<Track>,
    pub pages: Vec<Page>,
    /// Tablolar ve stilleri; stili olmayanlar alınmaz.
    pub tables: Vec<(Table, TableStyle)>,
    pub arts: Vec<Art>,
    pub scale: f64,
    pub paper: (f64, f64),
    /// Sol, sağ, üst, alt, üst bilgi, alt bilgi; punto.
    pub margins: [f64; 6],
}

impl Plan {
    pub fn cells(&self) -> usize {
        let n = |r: &[Range<usize>; 2]| r[0].len() + r[1].len();
        self.pages.iter().map(|p| n(&p.cols) * n(&p.rows)).sum()
    }
}

/// Sayfa kâğıdı, punto.
fn paper(id: u32, locale: Locale) -> (f64, f64) {
    match id {
        // Yazılmamışsa Excel yazıcının kâğıdını kullanır.
        0 if locale.letter() => (612.0, 792.0),
        1 | 2 => (612.0, 792.0),
        3 | 4 => (792.0, 1224.0),
        5 | 14 => (612.0, 1008.0),
        6 => (396.0, 612.0),
        7 => (522.0, 756.0),
        8 => (841.89, 1190.55),
        11 => (419.53, 595.28),
        12 => (728.5, 1031.8),
        13 => (515.9, 728.5),
        16 => (720.0, 1008.0),
        17 => (792.0, 1224.0),
        20 => (297.0, 684.0),
        27 => (311.81, 623.62),
        28 => (459.21, 649.13),
        34 => (498.9, 708.66),
        66 => (1190.55, 1683.78),
        70 => (297.64, 419.53),
        _ => (595.28, 841.89),
    }
}

/// Dolu alanın son sütunu ve satırı.
type End = (u32, u32);

/// Verinin ötesindeki biçimli satır ya da sütunları sayar. Görünüşü aynı olan `limit` tanesi
/// arka arkaya gelirse (bütün sayfası boyanmış belge) onlardan önce durur.
struct Scan {
    limit: i64,
    at: i64,
    end: i64,
    key: u64,
    len: i64,
    before: i64,
    done: bool,
}

impl Scan {
    fn new(limit: i64, last: i64) -> Self {
        Scan {
            limit,
            at: last,
            end: last,
            key: 0,
            len: 0,
            before: last,
            done: false,
        }
    }

    fn see(&mut self, at: i64, key: u64) {
        if self.done || at <= self.at {
            return;
        }
        if at - self.at > self.limit {
            self.done = true;
            return;
        }
        if at == self.at + 1 && key == self.key && self.len > 0 {
            self.len += 1;
        } else {
            (self.key, self.len, self.before) = (key, 1, self.end);
        }
        self.at = at;
        if self.len >= self.limit {
            (self.end, self.done) = (self.before, true);
        } else if key != 0 {
            self.end = at;
        }
    }
}

/// Sütunun genişliği (punto), gizli olup olmadığı ve yazılmamış hücrelerinin biçimi.
#[derive(Clone, Copy)]
pub(super) struct Column {
    pub width: f64,
    pub hidden: bool,
    pub style: usize,
}

impl Writer<'_, '_> {
    /// `count` sütunun ölçüleri.
    pub(super) fn columns(&self, sh: &Sheet, count: u32, screen: Screen) -> Vec<Column> {
        let default = match sh.default_width {
            Some(w) => self.grid.column(w, screen),
            None => self.grid.default_column(sh.base_chars, screen),
        };
        let mut out = vec![
            Column {
                width: default,
                hidden: false,
                style: 0,
            };
            count as usize
        ];
        // Çakışan tanımlarda ilki geçerlidir.
        for c in sh.cols.iter().rev() {
            for o in out
                .iter_mut()
                .take(c.last as usize + 1)
                .skip(c.first as usize)
            {
                *o = Column {
                    width: c.width.map_or(default, |w| self.grid.column(w, screen)),
                    hidden: c.hidden,
                    style: c.style,
                };
            }
        }
        out
    }

    /// Biçimin sayfada iz bırakan kısmı (dolgu ve kenarlık); iz bırakmıyorsa 0.
    fn mark_of(&self, style: usize) -> u64 {
        let st = &self.wb.styles;
        let Some(x) = st.xfs.get(style) else { return 0 };
        let filled = st.fills.get(x.fill).is_some_and(Option::is_some);
        let lined = st.borders.get(x.border).is_some_and(|b| b.any());
        if filled || lined {
            1 + (x.fill as u64) * 1_000_003 + x.border as u64
        } else {
            0
        }
    }

    /// Değer ya da görünür biçim taşıyan alanın sonu; ikincisi yalnız değerlerinki.
    fn extent(&self, sh: &Sheet) -> Option<(End, Option<End>)> {
        const ROWS: i64 = 84;
        const COLS: i64 = 30;
        /// Satır ve biçiminin karışımı; toplamları sütunun görünüşünü anlatır.
        fn print(row: u32, key: u64) -> u64 {
            let x = (u64::from(row) << 40 ^ key).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            x ^ x >> 29
        }
        /// Sütunun görünüşü: karışım ve iz bırakan satır sayısı.
        type Face = (u64, i64);
        fn add(f: &mut Face, row: u32, key: u64, sign: i64) {
            if key != 0 {
                let p = print(row, key);
                f.0 = if sign > 0 {
                    f.0.wrapping_add(p)
                } else {
                    f.0.wrapping_sub(p)
                };
                f.1 += sign;
            }
        }
        // Bütün satıra verilen biçim, o satırda hücresi olmayan her sütunda görünür.
        let mut blank: Face = (0, 0);
        let mut cols: HashMap<u32, (Scan, Face)> = HashMap::new();
        // Sütunun kendi biçimi sayfanın sonuna dek sürer; onu yineleyen hücre alanı uzatmaz.
        let mut own = vec![0; MAX_COL as usize];
        for c in sh.cols.iter().rev() {
            let to = (c.last as usize + 1).min(own.len());
            if let Some(o) = own.get_mut(c.first as usize..to) {
                o.fill(self.mark_of(c.style));
            }
        }
        let mut data: Option<(u32, u32)> = None;
        for r in &sh.rows {
            let whole = r.style.map_or(0, |s| self.mark_of(s));
            add(&mut blank, r.index, whole, 1);
            for c in &r.cells {
                let key = self.mark_of(c.style);
                let key = if own.get(c.col as usize) == Some(&key) {
                    0
                } else {
                    key
                };
                let filled = c.value != Value::Empty;
                if !filled && key == 0 && whole == 0 {
                    continue;
                }
                let e = cols
                    .entry(c.col)
                    .or_insert_with(|| (Scan::new(ROWS, -1), (0, 0)));
                add(&mut e.1, r.index, whole, -1);
                add(&mut e.1, r.index, key, 1);
                if filled {
                    e.0 = Scan::new(ROWS, i64::from(r.index));
                    let d = data.get_or_insert((0, 0));
                    *d = (d.0.max(c.col), d.1.max(r.index));
                } else {
                    e.0.see(i64::from(r.index), key);
                }
            }
        }
        if cols.is_empty() {
            return None;
        }
        let mut down = Scan::new(ROWS, data.map_or(-1, |d| i64::from(d.1)));
        for r in &sh.rows {
            down.see(i64::from(r.index), r.style.map_or(0, |s| self.mark_of(s)));
        }
        let key = |f: Face| if f.1 > 0 { f.0 | 1 } else { 0 };
        let first = data.map_or(-1, |d| i64::from(d.0));
        let last = cols.keys().max().map_or(-1, |c| i64::from(*c));
        let mut wide = Scan::new(COLS, first);
        // Son hücreden sonraki sütunların hepsi aynı görünür.
        for c in first + 1..=last + COLS + 1 {
            let own = cols.get(&(c as u32)).map_or((0, 0), |x| x.1);
            wide.see(c, key((blank.0.wrapping_add(own.0), blank.1 + own.1)));
        }
        let bottom = cols.values().map(|x| x.0.end).max().unwrap_or(-1);
        let bottom = bottom.max(down.end);
        // Sayfanın tamamı aynı biçimdeyse ilk sütunu gösterilir.
        let right = wide.end.max(if blank.1 > 0 { 0 } else { -1 });
        (right >= 0 && bottom >= 0).then_some(((right as u32, bottom as u32), data))
    }

    pub(super) fn plan(
        &mut self,
        r: &SheetRef,
        sh: Sheet,
        bare: bool,
    ) -> Result<Option<Plan>, OfficeError> {
        if r.chart {
            return self.chart_page(r, sh);
        }
        let parts = self.wb.drawings(r)?;
        let docs = parts
            .iter()
            .map(|p| parse(&p.text))
            .collect::<Result<Vec<_>, _>>()?;
        let anchors: Vec<_> = docs
            .iter()
            .zip(&parts)
            .flat_map(|(d, p)| anchors(d.root_element()).into_iter().map(move |a| (a, p)))
            .collect();
        let mut previews = self.wb.previews(r)?;
        for p in &mut previews {
            let exact = docs.iter().find_map(|d| twin(d.root_element(), &p.id));
            (p.from, p.to) = exact.unwrap_or((p.from, p.to));
        }
        let areas = self.wb.print_areas.get(&r.id);
        let extent = self.extent(&sh);
        let lonely = bare
            && !(sh.setup.header.is_empty()
                && sh.setup.footer.is_empty()
                && sh.setup.first.is_none());
        if extent.is_none() && anchors.is_empty() && previews.is_empty() && !lonely {
            return Ok(None);
        }
        let ((mut right, mut bottom), data) = extent.unwrap_or_default();
        let data = data.unwrap_or((right, bottom));
        for m in &sh.merges {
            if m.top <= bottom && m.left <= right {
                right = right.max(m.right.min(data.0 + 50));
                bottom = bottom.max(m.bottom.min(data.1 + 50));
            }
        }
        // Çizimler ve taşan yazılar alanı genişletebilir; ölçüler onları da kapsar.
        let boxes: Vec<_> = anchors
            .iter()
            .map(|(a, _)| match a.span {
                Span::To(c) => (a.from, c),
                // Punto boyunca kaplayabileceği sütun ve satırlar; fazlası zararsızdır.
                Span::Size(w, h) => {
                    let mut to = a.from;
                    to.col = to.col.saturating_add(((to.dx + w) / 8.0) as u32);
                    to.row = to.row.saturating_add(((to.dy + h) / 4.0) as u32);
                    (a.from, to)
                }
            })
            .chain(previews.iter().map(|p| (p.from, p.to)))
            .map(|(a, b)| ((a.col, a.row), (b.col, b.row)))
            .collect();
        let far = reach((right, bottom), boxes);
        let near = |c: &Corner| c.col <= far.0 + GAP.0 && c.row <= far.1 + GAP.1;
        let lost = anchors.iter().any(|(a, _)| !near(&a.from));
        if areas.is_none() && (lost || previews.iter().any(|p| !near(&p.from))) {
            self.warn.add(Warning::SheetImage);
        }
        let screen = self.grid.screen(&self.env, &sh);
        let most = (right.max(far.0) + 400).min(super::MAX_COL);
        let mut columns = self.columns(&sh, most, screen);
        let mut rows = self.tracks(&sh, bottom.max(far.1), &columns, screen);
        let mut cols = shown(&columns);
        // Uzaklığın düştüğü son sütun ya da satır.
        let last = |t: &[Track], end: f64| {
            t.iter()
                .take_while(|t| t.at < end - 0.01)
                .last()
                .map_or(0, |t| t.index)
        };
        for (a, _) in anchors.iter().filter(|(a, _)| near(&a.from)) {
            let (x1, y1) = match a.span {
                Span::To(c) => place(&cols, &rows, &c, screen),
                Span::Size(w, h) => {
                    let (x, y) = place(&cols, &rows, &a.from, screen);
                    (x + w * screen.wide, y + h * screen.tall)
                }
            };
            // Yüksekliği puntoyla verilen çizim son satırı aşabilir.
            let over = rows.last().map_or(0.0, |t| t.at + t.size);
            if y1 > over {
                let one = self.grid.row(self.default_row(&sh), screen).max(1.0);
                let more = ((y1 - over) / one).ceil().min(400.0) as u32;
                let to = (rows.last().map_or(0, |t| t.index) + more).min(MAX_ROW - 1);
                rows = self.tracks(&sh, to, &columns, screen);
            }
            right = right.max(last(&cols, x1).min(far.0));
            bottom = bottom.max(last(&rows, y1).min(far.1));
        }
        for p in previews.iter().filter(|p| near(&p.from)) {
            right = right.max(p.to.col.min(far.0));
            bottom = bottom.max(p.to.row.min(far.1));
        }
        // Son sütundan sağa taşan yazı da basılır; alan onu kapsayacak kadar genişler.
        let spill = self.spill(&sh, data.0, &columns).max(right);
        // Yalnız biçimi olan hücreler de sayılınca son satır; çok uzaktakiler sayılmaz.
        let used = sh.rows.iter().rev().find(|r| !r.cells.is_empty());
        let used = used.map_or(bottom, |r| r.index.max(bottom));
        let used = if used > bottom + FAR { bottom } else { used };
        // `end`: bütün sütunların seçildiği alanın son satırı.
        let within = |end: u32| match areas {
            Some(list) => list
                .iter()
                .map(|a| Area {
                    right: if a.right == super::MAX_COL - 1 {
                        spill
                    } else {
                        a.right
                    },
                    // Verinin çok ötesi yazılmışsa dolu kısım basılır.
                    bottom: match a.bottom {
                        b if b == MAX_ROW - 1 => end,
                        b if a.top == 0 && b > bottom + FAR => bottom,
                        b => b,
                    },
                    ..*a
                })
                .collect(),
            // Excel her zaman A1'den basar.
            None => vec![Area {
                top: 0,
                left: 0,
                bottom,
                right: spill,
            }],
        };
        let (mut ranges, longer) = (within(bottom), within(used));
        let (max_r, max_b) = longer.iter().fold((0, 0), |(r, b), a| {
            (r.max(a.right), b.max(a.bottom.min(MAX_ROW - 1)))
        });
        if rows.last().is_none_or(|t| t.index < max_b) {
            rows = self.tracks(&sh, max_b, &columns, screen);
        }
        if max_r as usize >= columns.len() {
            // Yazdırma alanı dolu sütunların çok sağında.
            columns = self.columns(&sh, max_r + 1, screen);
            cols = shown(&columns);
        }
        let hidden = columns.iter().take(right as usize + 1).any(|c| c.hidden)
            || sh.rows.iter().any(|r| r.hidden && r.index <= bottom);
        if hidden {
            self.warn.add(Warning::HiddenContent);
        }
        if cols.is_empty() || rows.is_empty() {
            return Ok(None);
        }

        let s = &sh.setup;
        let mut paper = paper(s.paper, self.env.locale);
        if s.landscape {
            paper = (paper.1, paper.0);
        }
        // Dosya söylemiyorsa Excel'in eski varsayılanları.
        let margins = s
            .margins
            .unwrap_or([0.748, 0.748, 0.984, 0.984, 0.512, 0.512])
            .map(|v| v * 72.0);
        let head = if s.headings { HEADING } else { (0.0, 0.0) };
        // Excel'de kâğıdın son çizgisine de yer kalır: 6106 noktalık satırlar 6114 noktaya sığar,
        // 6108'lik sığmaz.
        let edge = self.grid.edge();
        let room = (
            (paper.0 - margins[0] - margins[1] - edge).max(36.0),
            (paper.1 - margins[2] - margins[3] - edge).max(36.0),
        );
        let titles = self.wb.print_titles.get(&r.id).copied().unwrap_or_default();
        let split = |ranges: &[Area], percent: u32| {
            let k = f64::from(percent) / 100.0;
            let size = |t: &Track| self.grid.scaled(t.size, k);
            // Sığdırma istenen yönde elle konan sayfa sonları geçersizdir.
            let manual = |on: bool, list: &[u32]| if on { vec![] } else { list.to_vec() };
            let (cb, rb) = (
                manual(s.fit && s.fit_width > 0, &s.col_breaks),
                manual(s.fit && s.fit_height > 0, &s.row_breaks),
            );
            ranges
                .iter()
                .map(|a| {
                    (
                        divide(
                            &cols,
                            &size,
                            (a.left, a.right),
                            room.0 - head.0 * k,
                            titles.cols,
                            &cb,
                        ),
                        divide(
                            &rows,
                            &size,
                            (a.top, a.bottom),
                            room.1 - head.1 * k,
                            titles.rows,
                            &rb,
                        ),
                    )
                })
                .collect::<Vec<_>>()
        };
        let fit = |ranges: &[Area]| {
            if !s.fit {
                return (s.scale.unwrap_or(1.0) * 100.0).round().max(10.0) as u32;
            }
            let fits = |p: u32| {
                split(ranges, p).iter().all(|(c, r)| {
                    (s.fit_width == 0 || c.len() <= s.fit_width as usize)
                        && (s.fit_height == 0 || r.len() <= s.fit_height as usize)
                })
            };
            if fits(100) {
                return 100;
            }
            let (mut low, mut high) = (10, 100);
            while high - low > 1 {
                let mid = (low + high) / 2;
                if fits(mid) {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            low
        };
        let mut percent = fit(&ranges);
        if longer != ranges {
            // Bütün sütunlar seçilmişse Excel kullanılan son satıra dek basar: yalnız biçimi olan hücreler
            // de sayılır, boş sayfalar da çıkar. Verinin ölçeğinde çok kâğıt tutan ya da belgeyi sınıra
            // dayayan boş satırlar basılmaz.
            let load = |ranges: &[Area]| {
                let n = |l: &[[Range<usize>; 2]]| l.iter().flatten().map(Range::len).sum::<usize>();
                let parts = split(ranges, percent);
                let sum =
                    |(p, k), (c, r): &(Vec<_>, Vec<_>)| (p + c.len() * r.len(), k + n(c) * n(r));
                parts.iter().fold((0, 0), sum)
            };
            let (own, all) = (load(&ranges), load(&longer));
            let blank = self.blank + all.1.saturating_sub(own.1);
            if all.0 <= MAX_PAGES.min(own.0 + SPARE.0) && blank <= SPARE.1 {
                self.blank = blank;
                percent = fit(&longer);
                ranges = longer;
            }
        }
        let scale = f64::from(percent) / 100.0;

        let place = |c: &Corner| place(&cols, &rows, c, screen);
        let mut arts = vec![];
        for p in &previews {
            let ((x, y), to) = (place(&p.from), place(&p.to));
            let (w, h) = (to.0 - x, to.1 - y);
            if !(w > 0.5 && h > 0.5) {
                continue;
            }
            match load_picture(&self.wb.pkg, &p.target, self.images, self.names)? {
                Some(n) => arts.push(Art {
                    x,
                    y,
                    w,
                    h,
                    code: format!(
                        "#image(\"{n}\", width: {}, height: {}, fit: \"stretch\")",
                        pt(w),
                        pt(h)
                    ),
                }),
                None => self.warn.add(Warning::UnsupportedImage),
            }
        }
        let known = std::cell::RefCell::new(HashMap::new());
        let cells = |f: &str| self.wb.values(f, &mut known.borrow_mut());
        for (a, part) in &anchors {
            let (x, y) = place(&a.from);
            let (w, h) = match a.span {
                Span::Size(w, h) => (w * screen.wide, h * screen.tall),
                Span::To(c) => {
                    let to = place(&c);
                    (to.0 - x, to.1 - y)
                }
            };
            if w < 0.0 || h < 0.0 || w + h < 0.5 {
                continue;
            }
            let mut artist = Artist {
                wb: self.wb,
                careful: self.careful,
                kit: Kit {
                    palette: &self.wb.styles.palette,
                    fonts: self.env.fonts,
                    locale: self.env.locale,
                    cells: Some(&cells),
                },
                rels: &part.rels,
                images: self.images,
                names: self.names,
                warn: self.warn,
            };
            let code = artist.draw(a, w, h)?;
            if !code.is_empty() {
                arts.push(Art { x, y, w, h, code });
            }
        }
        let tables = self
            .wb
            .tables(r)?
            .into_iter()
            .filter_map(|t| Some((TableStyle::find(&t.style, &self.wb.styles)?, t)))
            .map(|(s, t)| (t, s))
            .collect();

        let mut pages = vec![];
        for (across, down) in split(&ranges, percent) {
            if across.len() * down.len() > MAX_PAGES {
                return Err(OfficeError::TooLarge);
            }
            let mut add = |c: &[Range<usize>; 2], r: &[Range<usize>; 2]| {
                pages.push(Page {
                    cols: c.clone(),
                    rows: r.clone(),
                })
            };
            if s.across {
                for r in &down {
                    across.iter().for_each(|c| add(c, r));
                }
            } else {
                for c in &across {
                    down.iter().for_each(|r| add(c, r));
                }
            }
        }
        // Sondaki boş sayfalar basılmaz; dolu bir sayfadan önce gelen boş sayfa basılır (Microsoft:
        // "Blank pages are unexpectedly printed in Excel").
        let full = |p: &Page| self.has_content(&sh, &cols, &rows, p, &arts);
        if !self.grid.excel() && pages.iter().any(full) {
            pages.retain(full);
        } else {
            pages.truncate(pages.iter().rposition(full).map_or(1, |i| i + 1));
        }
        let plan = Plan {
            name: r.name.clone(),
            sheet: sh,
            columns,
            cols,
            rows,
            pages,
            tables,
            arts,
            scale,
            paper,
            margins,
        };
        if plan.pages.is_empty() {
            return Ok(None);
        }
        if plan.cells() > MAX_CELLS + self.blank {
            return Err(OfficeError::TooLarge);
        }
        Ok(Some(plan))
    }

    fn default_row(&self, sh: &Sheet) -> f64 {
        sh.default_height.unwrap_or(self.grid.line).max(1.0)
    }

    /// Görünen satırlar ve yükseklikleri, `last` dahil.
    fn tracks(&self, sh: &Sheet, last: u32, columns: &[Column], screen: Screen) -> Vec<Track> {
        let default = self.default_row(sh);
        let mut out = Vec::with_capacity(last as usize + 1);
        let mut at = 0.0;
        let mut own = sh.rows.iter().peekable();
        for i in 0..=last {
            while own.peek().is_some_and(|r| r.index < i) {
                own.next();
            }
            let row = own.peek().filter(|r| r.index == i);
            let size = match row {
                Some(r) if r.hidden => 0.0,
                Some(r) => match r.height {
                    // Dosyada yazan yükseklik, yazı sığmasa da geçerlidir.
                    Some(h) => h,
                    None if sh.default_fixed || r.settled && self.grid.excel() => default,
                    None => self.natural(sh, r, default, columns),
                },
                None if sh.zero_height => 0.0,
                None => default,
            };
            let size = self.grid.row(size, screen);
            if size > 0.0 {
                out.push(Track { index: i, at, size });
                at += size;
            }
        }
        out
    }

    /// Yüksekliği yazılmamış satır, içindeki en yüksek yazıya göre uzar. Birleşik hücre sayılmaz.
    fn natural(&self, sh: &Sheet, r: &Row, default: f64, columns: &[Column]) -> f64 {
        let st = &self.wb.styles;
        // Dosya başka ekran ölçeğinde kaydedilmişse (14,4 gibi) bütün satırlar o oranda değişir.
        let k = (default / self.grid.line).clamp(0.9, 1.1);
        let pad = self.grid.pad.0 + self.grid.pad.1;
        let mut h = default;
        for c in &r.cells {
            let xf = st.xf(c.style);
            let base = st.font(xf.font);
            if self.grid.excel() && sh.merged.contains(&(r.index, c.col)) {
                continue;
            }
            let tall = match self.line_of_font.borrow_mut().entry(xf.font) {
                std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                std::collections::hash_map::Entry::Vacant(e) => *e.insert(self.env.line(&base)),
            };
            h = h.max(tall * k);
            if !xf.wraps() && xf.rotation == 0 || sh.merged.contains(&(r.index, c.col)) {
                continue;
            }
            let runs: Vec<Run> = match &c.value {
                Value::Text(t) if !t.runs.is_empty() => t
                    .runs
                    .iter()
                    .map(|(s, f)| Run {
                        text: s.clone(),
                        font: f.clone().unwrap_or_else(|| base.clone()),
                    })
                    .collect(),
                Value::Text(t) => vec![Run {
                    text: t.text.clone(),
                    font: base.clone(),
                }],
                // Döndürülen sayı da satırı uzatır.
                Value::Number(v) if xf.rotation != 0 => {
                    let code = st.code(c.style, self.env.locale);
                    vec![Run {
                        text: numfmt::number(*v, &code, self.env.locale, self.wb.date1904).text,
                        font: base.clone(),
                    }]
                }
                _ => continue,
            };
            // Kaydırılmayan yazıda satır sonu geçersizdir; hepsi tek satırdır.
            let mut runs = runs;
            if !xf.wraps() && xf.rotation != 255 {
                runs.iter_mut()
                    .for_each(|r| r.text = r.text.replace('\n', ""));
            }
            let width = columns.get(c.col as usize).map_or(48.0, |c| c.width);
            h = h.max(if xf.rotation == 0 {
                let sides = self.grid.sides(true, 1.0);
                let room = (width - sides.0 - sides.1 - xf.indent * self.indent()).max(1.0);
                let line = |l: &Line| {
                    let fonts = l.parts.iter().map(|p| self.env.line(&runs[p.0].font));
                    fonts.reduce(f64::max).unwrap_or(tall) * k
                };
                wrap(&self.env, &runs, room, 1.0).iter().map(line).sum()
            } else {
                let lines = wrap(&self.env, &runs, f64::INFINITY, 1.0);
                let long = lines.iter().map(|l| l.width).fold(0.0, f64::max);
                let thick = drawn_size(&base) * 1.2 * lines.len() as f64;
                let turned = |a: f64| {
                    let a = a.to_radians();
                    long * a.sin().abs() + thick * a.cos().abs() + pad
                };
                match xf.rotation {
                    255 => {
                        let letters: usize = runs.iter().map(|r| r.text.chars().count()).sum();
                        (tall * letters as f64).min(409.5)
                    }
                    r if r > 90 => turned(f64::from(r - 90)),
                    r => turned(f64::from(r)),
                }
            });
        }
        (down(h / k) * k).max(default)
    }

    /// Bir girinti basamağı: varsayılan yazı tipinin üç boşluğu (ECMA-376 18.8.1).
    pub(super) fn indent(&self) -> f64 {
        let space = self.env.width(&self.wb.styles.font(0), " ");
        3.0 * (space * 20.0).floor() / 20.0
    }

    /// Son sütundan sağa taşan yazıların ulaştığı sütun.
    fn spill(&self, sh: &Sheet, right: u32, columns: &[Column]) -> u32 {
        let st = &self.wb.styles;
        let mut far = right;
        for r in sh.rows.iter().filter(|r| !r.hidden) {
            let Some(c) = r.cells.iter().rev().find(|c| c.value != Value::Empty) else {
                continue;
            };
            let Value::Text(t) = &c.value else { continue };
            let xf = st.xf(c.style);
            let share = match xf.horizontal.as_deref() {
                None | Some("left" | "general") => 1.0,
                Some("center") => 0.5,
                _ => continue,
            };
            let hidden = |i: u32| columns.get(i as usize).is_none_or(|c| c.hidden);
            if xf.wraps() || xf.rotation != 0 || hidden(c.col) {
                continue;
            }
            let width = |i: u32| columns.get(i as usize).map_or(48.0, |c| c.width);
            let font: FontStyle = st.font(xf.font);
            let text: String = t.text.chars().take(2000).collect();
            // Kısa yazıda ölçmeye gerek yok.
            if text.chars().count() as f64 * font.size * 1.3 < width(c.col) {
                continue;
            }
            let pad = self.grid.pad.0 + self.grid.pad.1;
            let long = self.env.width(&font, &text) + pad + xf.indent * self.indent();
            let mut need = (long - width(c.col)) * share;
            let mut at = c.col;
            if need <= 0.0 || sh.merged.contains(&(r.index, c.col)) {
                continue;
            }
            while need > 0.0 && (at as usize) + 1 < columns.len() {
                at += 1;
                if !hidden(at) {
                    need -= width(at).max(0.1);
                }
            }
            far = far.max(at);
        }
        far
    }

    /// Sayfada değer, boya, çizim ya da soldan taşan yazı var mı. Gizli satır ve sütunlardaki
    /// değerler sayılmaz.
    fn has_content(
        &self,
        sh: &Sheet,
        cols: &[Track],
        rows: &[Track],
        p: &Page,
        arts: &[Art],
    ) -> bool {
        let (c, r) = (&p.cols[1], &p.rows[1]);
        let (Some(c0), Some(c1), Some(r0), Some(r1)) = (
            cols.get(c.start),
            cols.get(c.end.wrapping_sub(1)),
            rows.get(r.start),
            rows.get(r.end.wrapping_sub(1)),
        ) else {
            return false;
        };
        let (x0, x1) = (c0.at, c1.at + c1.size);
        let (y0, y1) = (r0.at, r1.at + r1.size);
        if arts
            .iter()
            .any(|a| a.x < x1 && a.x + a.w > x0 && a.y < y1 && a.y + a.h > y0)
        {
            return true;
        }
        // Yazısı bu kâğıtta görünmeyen bir hücrede duran birleşim: solda, yukarıda ya da gizli.
        let away = |m: &Area| {
            let col = |t: &Track| t.index == m.left;
            let row = |t: &Track| t.index == m.top;
            !cols[c.clone()].iter().any(col) || !rows[r.clone()].iter().any(row)
        };
        if sh.merges.iter().any(|m| {
            m.left <= c1.index
                && m.right >= c0.index
                && m.top <= r1.index
                && m.bottom >= r0.index
                && away(m)
                && sh.row(m.top).is_some_and(|r| {
                    r.cells
                        .iter()
                        .any(|c| c.col == m.left && c.value != Value::Empty)
                })
        }) {
            return true;
        }
        let st = &self.wb.styles;
        let across = &cols[c.clone()];
        let from = sh.rows.partition_point(|r| r.index < r0.index);
        sh.rows[from..]
            .iter()
            .take_while(|r| r.index <= r1.index)
            .filter(|r| rows.binary_search_by_key(&r.index, |t| t.index).is_ok())
            .any(|r| {
                let shown = |c: &&Cell| across.binary_search_by_key(&c.col, |t| t.index).is_ok();
                let mut own = r.cells.iter().filter(shown);
                if own.any(|c| c.value != Value::Empty || self.mark_of(c.style) != 0) {
                    return true;
                }
                // Soldaki hücreden taşan yazı.
                let i = r.cells.partition_point(|c| c.col < c0.index);
                let Some(c) = r.cells[..i].iter().rev().find(|c| c.value != Value::Empty) else {
                    return false;
                };
                let xf = st.xf(c.style);
                let Value::Text(t) = &c.value else {
                    return false;
                };
                let left = matches!(xf.horizontal.as_deref(), None | Some("left" | "general"));
                left && !xf.wraps()
                    && xf.rotation == 0
                    && edge(cols, c.col)
                        + self.env.width(
                            &st.font(xf.font),
                            &t.text.chars().take(2000).collect::<String>(),
                        )
                        + self.grid.pad.0
                        > x0 + 0.5
            })
    }

    /// Grafik sayfası: tek grafik, kenar boşlukları arasındaki alanı doldurur.
    fn chart_page(&mut self, r: &SheetRef, sh: Sheet) -> Result<Option<Plan>, OfficeError> {
        let (ph, pw) = paper(sh.setup.paper, self.env.locale);
        let margins = sh
            .setup
            .margins
            .unwrap_or([0.7, 0.7, 0.75, 0.75, 0.3, 0.3])
            .map(|v| v * 72.0);
        // Excel'in kaydettiği altı belgede grafik, basılan alandan her yönde 8–9 punto küçüktür.
        const INSET: (f64, f64) = (8.0, 9.0);
        let (w, h) = (
            (pw - margins[0] - margins[1] - INSET.0).max(36.0),
            (ph - margins[2] - margins[3] - INSET.1).max(36.0),
        );
        let parts = self.wb.drawings(r)?;
        let known = std::cell::RefCell::new(HashMap::new());
        let cells = |f: &str| self.wb.values(f, &mut known.borrow_mut());
        let mut arts = vec![];
        for p in &parts {
            let doc = parse(&p.text)?;
            for a in anchors(doc.root_element()) {
                let mut artist = Artist {
                    wb: self.wb,
                    careful: self.careful,
                    kit: Kit {
                        palette: &self.wb.styles.palette,
                        fonts: self.env.fonts,
                        locale: self.env.locale,
                        cells: Some(&cells),
                    },
                    rels: &p.rels,
                    images: self.images,
                    names: self.names,
                    warn: self.warn,
                };
                let code = artist.draw(&a, w, h)?;
                if !code.is_empty() {
                    arts.push(Art {
                        x: 0.0,
                        y: 0.0,
                        w,
                        h,
                        code,
                    });
                }
            }
        }
        if arts.is_empty() {
            return Ok(None);
        }
        let whole = |size: f64| {
            vec![Track {
                index: 0,
                at: 0.0,
                size,
            }]
        };
        Ok(Some(Plan {
            name: r.name.clone(),
            sheet: sh,
            columns: vec![],
            cols: whole(w),
            rows: whole(h),
            pages: vec![Page {
                cols: [0..0, 0..1],
                rows: [0..0, 0..1],
            }],
            tables: vec![],
            arts,
            scale: 1.0,
            paper: (pw, ph),
            margins,
        }))
    }
}

fn shown(columns: &[Column]) -> Vec<Track> {
    let mut at = 0.0;
    let mut out = vec![];
    for (i, c) in columns.iter().enumerate() {
        if !c.hidden && c.width > 0.0 {
            out.push(Track {
                index: i as u32,
                at,
                size: c.width,
            });
            at += c.width;
        }
    }
    out
}

/// `index` numaralı satır ya da sütunun başladığı yer; gizliyse kendinden sonra gelenin.
pub(super) fn edge(tracks: &[Track], index: u32) -> f64 {
    match tracks.get(tracks.partition_point(|t| t.index < index)) {
        Some(t) => t.at,
        None => tracks.last().map_or(0.0, |t| t.at + t.size),
    }
}

/// Çizimin köşesi. Hücre içindeki uzaklık ekran ölçüsüyledir, hücresiyle birlikte büyür.
fn place(cols: &[Track], rows: &[Track], c: &Corner, screen: Screen) -> (f64, f64) {
    (
        spot(cols, c.col, c.dx * screen.wide, c.loose),
        spot(rows, c.row, c.dy * screen.tall, c.loose),
    )
}

/// Hücre içindeki noktanın yeri. Gizli satır ya da sütundaki uzaklık sayılmaz; ötekilerde kendi
/// şeridini aşamaz: sütun sonradan daralmışsa çizim de onunla daralır.
fn spot(tracks: &[Track], index: u32, away: f64, loose: bool) -> f64 {
    let own = match tracks.binary_search_by_key(&index, |t| t.index) {
        Ok(k) if !loose => away.min(tracks[k].size),
        Ok(_) => away,
        Err(_) => 0.0,
    };
    edge(tracks, index) + own
}

/// Hücrelerin (`far`) ve çizimlerin ulaştığı son sütun ve satır. Çizimler ilk ve son köşeleriyle
/// verilir; önündekilere uzak kalan sayılmaz.
fn reach(mut far: End, mut boxes: Vec<(End, End)>) -> End {
    boxes.sort_unstable_by_key(|(from, _)| (from.1, from.0));
    // Bir çizim, satır sırasında kendinden sonra gelen komşusuna tutunuyor olabilir.
    for _ in 0..50 {
        let before = boxes.len();
        boxes.retain(|(from, to)| {
            let near = from.0 <= far.0 + GAP.0 && from.1 <= far.1 + GAP.1;
            if near {
                far.0 = far.0.max(to.0.min(from.0 + SPAN.0)).min(MAX_COL - 1);
                far.1 = far.1.max(to.1.min(from.1 + SPAN.1)).min(MAX_ROW - 1);
            }
            !near
        });
        if boxes.len() == before {
            break;
        }
    }
    far
}

/// Şeritleri kâğıtlara böler: `room`a sığmayan ya da elle ayrılan şerit yeni kâğıda geçer.
/// Yinelenen başlıklar, kendilerinden sonraki kâğıtlarda yer tutar.
fn divide(
    tracks: &[Track],
    size: &dyn Fn(&Track) -> f64,
    (first, last): (u32, u32),
    room: f64,
    titles: Option<(u32, u32)>,
    breaks: &[u32],
) -> Vec<[Range<usize>; 2]> {
    let find = |i: u32| tracks.partition_point(|t| t.index < i);
    let body = find(first)..find(last.saturating_add(1));
    let head = titles.map_or(0..0, |(a, b)| find(a)..find(b.saturating_add(1)));
    let tall: f64 = tracks[head.clone()].iter().map(size).sum();
    // Kâğıdı dolduran başlık yinelenmez, yoksa hiçbir satır sığmaz.
    let head = if tall > room * 0.8 { 0..0 } else { head };
    let mut out: Vec<[Range<usize>; 2]> = vec![];
    let (mut from, mut used) = (body.start, 0.0);
    let mut own = 0..0;
    let mut free = room;
    for i in body.clone() {
        let t = &tracks[i];
        let before = if i > body.start {
            tracks[i - 1].index
        } else {
            t.index
        };
        let next = breaks.get(breaks.partition_point(|b| *b <= before));
        let manual = i > from && next.is_some_and(|b| *b <= t.index);
        if i > from && (used + size(t) > free + 0.01 || manual) {
            out.push([own.clone(), from..i]);
            (from, used) = (i, 0.0);
            if !head.is_empty() && i >= head.end {
                own = head.clone();
                free = room - tracks[own.clone()].iter().map(size).sum::<f64>();
            }
        }
        used += size(t);
    }
    if from < body.end {
        out.push([own, from..body.end]);
    }
    out
}

/// Bir çalışma sayfasının en çok kâğıdı.
const MAX_PAGES: usize = 20_000;
/// Önceki içerikle arasında bundan çok boş sütun ya da satır olan çizim başıboştur: onun için onlarca
/// boş sayfa basılmaz, uyarı verilir.
const GAP: End = (60, 1000);
/// Tek çizimin alana katabileceği en çok sütun ve satır.
const SPAN: End = (400, 2000);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::kit;

    fn tracks(sizes: &[f64]) -> Vec<Track> {
        let mut at = 0.0;
        sizes
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let t = Track {
                    index: i as u32,
                    at,
                    size: *s,
                };
                at += s;
                t
            })
            .collect()
    }

    #[test]
    fn pages_end_where_rows_no_longer_fit() {
        let t = tracks(&[10.0; 10]);
        let body = |room, titles, breaks: &[u32]| -> Vec<_> {
            divide(&t, &|t| t.size, (0, 9), room, titles, breaks)
                .into_iter()
                .map(|[a, b]| (a, b))
                .collect()
        };
        assert_eq!(
            body(40.0, None, &[]),
            [(0..0, 0..4), (0..0, 4..8), (0..0, 8..10)]
        );
        // Yinelenen iki satır sonraki sayfalarda yer tutar.
        assert_eq!(
            body(40.0, Some((0, 1)), &[]),
            [(0..0, 0..4), (0..2, 4..6), (0..2, 6..8), (0..2, 8..10)]
        );
        assert_eq!(body(80.0, None, &[3]), [(0..0, 0..3), (0..0, 3..10)]);
        // Tek satır kâğıttan büyük olsa da ilerler.
        assert_eq!(body(5.0, None, &[]).len(), 10);
        assert!(divide(&t, &|t| t.size, (20, 30), 40.0, None, &[]).is_empty());
    }

    /// Sayfaların satır ve sütun aralıkları (Excel numarasıyla) ve ölçek.
    fn pages(sheet: &str, names: &str) -> (f64, Vec<[u32; 4]>) {
        kit::with_plan(&kit::book(sheet, STYLES, names), |_, p| {
            let end =
                |t: &[Track], r: &Range<usize>| [t[r.start].index + 1, t[r.end - 1].index + 1];
            let list = p.pages.iter().map(|g| {
                let ([a, b], [c, d]) = (end(&p.rows, &g.rows[1]), end(&p.cols, &g.cols[1]));
                [a, b, c, d]
            });
            (p.scale, list.collect())
        })
    }

    const STYLES: &str = r#"<fonts><font><name val="Calibri"/><sz val="11"/></font><font><name val="Calibri"/><sz val="18"/></font></fonts>
        <cellXfs><xf/><xf><alignment wrapText="1"/></xf><xf fontId="1"/></cellXfs>"#;

    fn cells(rows: u32) -> String {
        let row =
            |r| format!(r#"<row r="{r}"><c r="A{r}"><v>1</v></c><c r="L{r}"><v>2</v></c></row>"#);
        format!(
            "<sheetData>{}</sheetData>",
            (1..=rows).map(row).collect::<String>()
        )
    }

    #[test]
    fn stored_row_heights_win_over_the_text() {
        let long = "uzun yazı ".repeat(12);
        let cell = |r: u32, s: u32| {
            format!(r#"<c r="A{r}" s="{s}" t="inlineStr"><is><t>{long}</t></is></c>"#)
        };
        let sheet = format!(
            r#"<sheetFormatPr defaultRowHeight="15"/><cols><col min="1" max="1" width="20"/></cols><sheetData>
            <row r="1" ht="20">{}</row><row r="2">{}</row><row r="3">{}</row><row r="4" hidden="1">{}</row></sheetData>"#,
            cell(1, 1),
            cell(2, 1),
            cell(3, 2),
            cell(4, 0)
        );
        let rows = kit::with_plan(&kit::book(&sheet, STYLES, ""), |_, p| {
            p.rows.iter().map(|t| (t.index, t.size)).collect::<Vec<_>>()
        });
        // Yazılı yükseklik yazı sığmasa da kalır. Kâğıttaki ölçüler: 15 punto 14,52'dir.
        let near = |i: usize, h: f64| assert!((rows[i].1 - h).abs() < 0.07, "{i}: {rows:?}");
        near(0, 20.0 * 0.968);
        // Yazılmamışsa satır, yazının satır sayısı kadar uzar; büyük yazı da satırı büyütür.
        let lines = (rows[1].1 / 14.52).round();
        assert!(lines >= 5.0, "{rows:?}");
        near(1, lines * 14.52);
        near(2, 23.25 * 0.968);
        assert_eq!(rows.len(), 3);
    }

    /// Harfleri alt alta duran kısa yazı, yanındaki uzun yazının satırını kısaltmaz; döndürülen sayı
    /// da satırı uzatır, kaydırılmayan yazının satır sonu ise sayılmaz.
    #[test]
    fn turned_cells_make_their_row_taller() {
        let styles = r#"<cellXfs><xf/><xf><alignment wrapText="1"/></xf><xf><alignment textRotation="255"/></xf><xf numFmtId="4"><alignment textRotation="90"/></xf></cellXfs>"#;
        let text = |a: &str, s: u32, t: &str| {
            format!(r#"<c r="{a}" s="{s}" t="inlineStr"><is><t>{t}</t></is></c>"#)
        };
        let tall = |cells: &str| {
            let sheet = format!(
                r#"<sheetFormatPr defaultRowHeight="15"/><cols><col min="1" max="1" width="10"/></cols><sheetData><row r="1">{cells}</row></sheetData>"#
            );
            kit::with_plan(&kit::book(&sheet, styles, ""), |_, p| p.rows[0].size)
        };
        let long = text("A1", 1, &"uzun yazı ".repeat(12));
        let alone = tall(&long);
        assert!(alone > 100.0, "{alone}");
        assert_eq!(tall(&(long + &text("B1", 2, "ab"))), alone);
        let number = tall(r#"<c r="A1" s="3"><v>1234567.5</v></c>"#);
        assert!(number > 45.0, "{number}");
        let (one, two) = ("döndürülen başlık", "&#10;ikinci satırı");
        let both = tall(&text("A1", 3, &format!("{one}{two}")));
        assert!(both > tall(&text("A1", 3, one)) + 30.0, "{both}");
    }

    /// Excel'in kendi yazdığı satırda yükseklik yoksa satır varsayılan boydadır; başka programın
    /// yazdığı satırı Excel açarken yazıya göre uzatır. Birleşik hücre satırı hiç uzatmaz.
    #[test]
    fn rows_written_by_excel_keep_their_default_height() {
        let cell = |r: u32| {
            let long = "uzun yazı ".repeat(12);
            format!(r#"<c r="A{r}" s="1" t="inlineStr"><is><t>{long}</t></is></c>"#)
        };
        let excel = r#"<fileVersion appName="xl"/>"#;
        let writer = r#"<fileVersion appName="xl"/><calcPr fullCalcOnLoad="1"/>"#;
        for (by, row, grows) in [
            ("", r#"x14ac:dyDescent="0.25""#, false),
            (excel, r#"spans="1:1""#, false),
            (excel, "", true),
            (writer, r#"spans="1:1""#, true),
            ("", r#"spans="1:1""#, true),
        ] {
            let sheet = format!(
                r#"<sheetFormatPr defaultRowHeight="15"/><sheetData><row r="1" {row}>{}</row><row r="2">{}</row></sheetData>
                <mergeCells><mergeCell ref="A2:B2"/></mergeCells>"#,
                cell(1),
                cell(2),
            );
            let data = kit::book_by(by, &sheet, STYLES, "");
            let rows = kit::with_plan(&data, |_, p| {
                p.rows.iter().map(|t| t.size).collect::<Vec<_>>()
            });
            let near = |a: f64| (a - 14.52).abs() < 0.01;
            assert_eq!(near(rows[0]), !grows, "{by} {row} {rows:?}");
            assert!(!grows || rows[0] > 100.0, "{rows:?}");
            assert!(near(rows[1]), "{rows:?}");
        }
    }

    /// Alt alta yapıştırılmış ekran görüntülerinin hepsi basılır; binlerce satır ötede unutulmuş
    /// çizim için boş sayfalar basılmaz, uyarısı verilir.
    #[test]
    fn stacked_drawings_are_all_printed() {
        let look = |sheet: &str, rows: &[u32], hidden: u8| {
            let shape = |r: &u32| {
                format!(
                    r#"<twoCellAnchor><from><col>0</col><row>{r}</row></from><to><col>2</col><row>{}</row></to><sp><nvSpPr><cNvPr id="1" hidden="{hidden}"/></nvSpPr><spPr><prstGeom prst="rect"/><solidFill><srgbClr val="112233"/></solidFill></spPr></sp></twoCellAnchor>"#,
                    r + 20
                )
            };
            let data = kit::draw(
                kit::book(sheet, STYLES, ""),
                &rows.iter().map(shape).collect::<String>(),
            );
            kit::with_plan(&data, |w, p| {
                let told = std::mem::take(&mut *w.warn).into_vec();
                (p.pages.len(), told.contains(&Warning::SheetImage))
            })
        };
        let cell = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>"#;
        let stack: Vec<u32> = (0..14).map(|i| i * 60).collect();
        // 800 ve 920 satır, sayfada 44.
        assert_eq!(look("<sheetData/>", &stack, 0), (19, false));
        assert_eq!(look(cell, &[900], 0), (21, false));
        assert_eq!(look(cell, &[5000], 0), (1, true));
        assert_eq!(look(cell, &[5000], 1), (1, false));
        // Sırası karışık çizimler birbirine tutunur.
        let far = |b: &[(End, End)]| reach((0, 10), b.to_vec());
        assert_eq!(far(&[((100, 5), (110, 9)), ((50, 6), (60, 90))]), (110, 90));
        assert_eq!(far(&[((0, 1200), (1, 1210))]), (0, 10));
        assert_eq!(far(&[((0, 0), (0, u32::MAX))]), (0, 2000));
    }

    /// Varsayılan satır yazı tipinin satırından çok farklıysa da satır ondan kısa olmaz.
    #[test]
    fn rows_are_never_lower_than_the_default() {
        for (name, size, height) in [("Arial", 12, 12.75), ("Arial", 10, 15.75)] {
            let styles = format!(
                r#"<fonts><font><sz val="{size}"/><name val="{name}"/></font><font><sz val="8"/><name val="{name}"/></font></fonts>
                <cellXfs><xf/><xf fontId="1"/></cellXfs>"#
            );
            let sheet = format!(
                r#"<sheetFormatPr defaultRowHeight="{height}"/><sheetData><row r="1"><c r="A1" s="1"><v>1</v></c></row><row r="2"/></sheetData>"#
            );
            let (a, b) = kit::with_plan(&kit::book(&sheet, &styles, ""), |w, p| {
                let screen = w.grid.screen(&w.env, &p.sheet);
                (p.rows[0].size, w.grid.row(height, screen))
            });
            assert!((a - b).abs() < 0.01, "{name} {size}: {a} {b}");
        }
    }

    /// Yalnız biçimden oluşan sayfanın sınırı LibreOffice'inkidir (`ScTable::GetPrintArea`).
    #[test]
    fn formats_alone_end_the_page() {
        const FILLS: &str = r#"<fills><fill/><fill/><fill><patternFill patternType="solid"><fgColor rgb="FF00FF00"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FF0000FF"/></patternFill></fill></fills><cellXfs><xf/><xf fillId="2"/><xf fillId="3"/></cellXfs>"#;
        let last = |sheet: &str| {
            kit::with_plan(&kit::book(sheet, FILLS, ""), |_, p| {
                let end = |t: &[Track], r: &Range<usize>| t[r.end - 1].index;
                let last = p.pages.last().unwrap();
                (end(&p.cols, &last.cols[1]), end(&p.rows, &last.rows[1]))
            })
        };
        let row = |r: u32, cells: &[u32]| -> String {
            let one =
                |c: &u32| format!(r#"<c r="{}{r}" s="1"/>"#, ["A", "B", "C", "D"][*c as usize]);
            let list: String = cells.iter().map(one).collect();
            format!(r#"<row r="{r}">{list}</row>"#)
        };
        // Boyalı üç sütun; boyalı satır bütün sütunlarda aynı olduğundan aşağıya uzatır.
        let data = format!(
            r#"<sheetData>{}<row r="4" s="2" customFormat="1"/></sheetData>"#,
            row(1, &[0, 1, 2])
        );
        assert_eq!(last(&data), (2, 3));
        // Sütunun kendi rengini yineleyen hücreler sayılmaz.
        let cols = r#"<cols><col min="2" max="9" style="1"/></cols>"#;
        let data = format!("{cols}<sheetData>{}</sheetData>", row(2, &[0, 1, 2, 3]));
        assert_eq!(last(&data), (0, 1));
    }

    /// Microsoft'un anlattığı kural: dolu sayfadan önceki boş sayfalar basılır, sondakiler ve yalnız
    /// gizli sütunda değer taşıyanlar basılmaz.
    #[test]
    fn blank_pages_before_data_are_printed() {
        let count = |cols: &str, rows: &str| {
            let cols: String = (1..=3)
                .map(|i| {
                    let more = if cols.contains(&i.to_string()) {
                        r#"hidden="1""#
                    } else {
                        ""
                    };
                    format!(r#"<col min="{i}" max="{i}" width="80" {more}/>"#)
                })
                .collect();
            let sheet = format!("<cols>{cols}</cols><sheetData>{rows}</sheetData>");
            kit::with_plan(&kit::book(&sheet, "", ""), |_, p| p.pages.len())
        };
        let cell = |r: u32, c: char| format!(r#"<row r="{r}"><c r="{c}{r}"><v>5</v></c></row>"#);
        let (first, far) = (cell(1, 'A'), cell(99, 'C'));
        // Yan yana üç, alt alta iki sayfa: A1 ile C99 arasındaki boş sayfalar da basılır.
        assert_eq!(count("", &format!("{first}{far}")), 6);
        assert_eq!(count("", &first), 1);
        assert_eq!(count("3", &format!("{first}{far}")), 1);
    }

    #[test]
    fn breaks_areas_and_titles_shape_the_pages() {
        let area = |t: &str| {
            format!(r#"<definedName name="_xlnm.Print_Area" localSheetId="0">{t}</definedName>"#)
        };
        let paper = r#"<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup paperSize="1"/>"#;
        let (scale, list) = pages(&(cells(50) + paper), "");
        // Letter kâğıda Excel'deki gibi 47 satır ve 9 sütun (A–I) sığar; önce aşağı, sonra sağa.
        assert_eq!(scale, 1.0);
        assert_eq!(
            list,
            [
                [1, 47, 1, 9],
                [48, 50, 1, 9],
                [1, 47, 10, 12],
                [48, 50, 10, 12]
            ]
        );
        let breaks = r#"<rowBreaks><brk id="20" man="1"/></rowBreaks><colBreaks><brk id="3" man="1"/></colBreaks>"#;
        let (_, list) = pages(&(cells(30) + paper + breaks), "");
        // D–K arasında hiçbir şey yok ama L o kâğıttadır.
        assert_eq!(
            list,
            [
                [1, 20, 1, 3],
                [21, 30, 1, 3],
                [1, 20, 4, 12],
                [21, 30, 4, 12]
            ]
        );
        // İki yazdırma alanı ayrı kâğıtlara çıkar.
        let (_, list) = pages(&(cells(50) + paper), &area("V!$A$3:$B$9,V!$L$1:$L$2"));
        assert_eq!(list, [[3, 9, 1, 2], [1, 2, 12, 12]]);
        // Bütün sütunlar seçilmişse kullanılan son satıra dek basılır; yalnız biçimi olan hücre de
        // sayılır (gerçek PDF'te verinin ardından üç boş sayfa vardı).
        let (_, list) = pages(&(cells(5) + paper), &area("V!$A:$C"));
        assert_eq!(list, [[1, 5, 1, 3]]);
        let used = cells(5).replace(
            "</sheetData>",
            r#"<row r="60"><c r="B60" s="1"/></row></sheetData>"#,
        );
        let (_, list) = pages(&(used.clone() + paper), &area("V!$A:$L"));
        let blank = [48, 60, 1, 9];
        assert_eq!(list, [[1, 47, 1, 9], blank, [1, 47, 10, 12]]);
        let (_, list) = pages(&(used + paper), "");
        assert_eq!(list[0][1], 5);
    }

    /// Bütün sütunlar seçiliyken uzaktaki boyalı boş hücre ne binlerce boş sayfa çıkarır ne de belgeyi
    /// "çok büyük" diye düşürür: o zaman verinin sonuna dek basılır.
    #[test]
    fn far_formatted_rows_never_fail_the_sheet() {
        const PAINT: &str = r#"<fonts><font><name val="Calibri"/><sz val="11"/></font></fonts>
            <fills><fill/><fill/><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills>
            <cellXfs><xf/><xf fillId="2"/></cellXfs>"#;
        let book = |area: &str, last: &str, row: u32, setup: &str| {
            let sheet = format!(
                r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="{last}1"><v>1</v></c></row><row r="{row}"><c r="B{row}" s="1"/></row></sheetData>
                <pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup paperSize="1" {setup}/>"#
            );
            let fit = format!(r#"<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr>{sheet}"#);
            let sheet = if setup.is_empty() { sheet } else { fit };
            let name = format!(
                r#"<definedName name="_xlnm.Print_Area" localSheetId="0">V!{area}</definedName>"#
            );
            kit::book(&sheet, PAINT, &name)
        };
        // Kâğıt sayısı, son satır ve ölçek.
        let plan = |area: &str, last: &str, row: u32, setup: &str| {
            kit::with_plan(&book(area, last, row, setup), |_, p| {
                let end = p.pages.iter().map(|g| p.rows[g.rows[1].end - 1].index + 1);
                (p.pages.len(), end.max().unwrap(), p.scale)
            })
        };
        for area in ["$A:$C", "$A$1:$C$1048576"] {
            for row in [3_000, 100_000, MAX_ROW] {
                assert_eq!(plan(area, "C", row, ""), (1, 1, 1.0), "{area} {row}");
            }
            // Bir kâğıda 47 satır sığar: 400 satır dokuz, 600 satır on üç kâğıttır.
            assert_eq!(plan(area, "C", 400, ""), (9, 400, 1.0));
            assert_eq!(plan(area, "C", 600, ""), (1, 1, 1.0));
        }
        // Tek kâğıda sığdırılan sayfa uzaktaki hücre yüzünden okunmayacak kadar küçülmez.
        assert_eq!(plan("$A:$C", "C", 900, r#"fitToHeight="1""#), (1, 1, 1.0));
        // 900 satır × 2.000 sütun tek başına belge sınırını aşar; veri bir satırdır.
        assert_eq!(plan("$A:$XFD", "BXX", 900, "").1, 1);
        // Boş satırların hücreleri belgenin sınırına sayılmaz, payları bitince de basılmazlar.
        let data = book("$A:$C", "C", 400, "");
        kit::with_plan(&data, |w, p| {
            assert_eq!((p.pages.len(), w.blank), (9, 399 * 3));
            w.blank = SPARE.1;
            let sheet = w.wb.sheet(&w.wb.sheets[0], w.warn).unwrap();
            let again = w.plan(&w.wb.sheets[0], sheet, false).unwrap().unwrap();
            assert_eq!(again.pages.len(), 1);
        });
    }

    /// Kâğıdını yazmayan sayfa: yazıcı ayarı da varsa onu Excel kaydetmiştir ve yazmadığı tek kâğıt
    /// Letter'dır; yoksa bilgisayarın kâğıdı geçerlidir.
    #[test]
    fn a_sheet_without_a_paper_name() {
        for (setup, want) in [
            ("", 0),
            (r#"<pageSetup orientation="landscape"/>"#, 0),
            (r#"<pageSetup orientation="landscape" r:id="rId1"/>"#, 1),
            (r#"<pageSetup paperSize="9" r:id="rId1"/>"#, 9),
        ] {
            let book = kit::book(&(cells(1) + setup), STYLES, "");
            kit::with_plan(&book, |_, p| {
                assert_eq!(p.sheet.setup.paper, want, "{setup}")
            });
        }
        assert_eq!(paper(0, Locale::Tr), paper(9, Locale::Tr));
        assert_eq!(paper(1, Locale::Tr), (612.0, 792.0));
        // Yazılmamışsa yazıcının kâğıdı: Amerika'da Letter, İngiltere'de ve Almanya'da A4.
        for (region, id) in [("en-US", 1), ("en-CA", 1), ("en-GB", 9), ("de-DE", 9)] {
            let l = Locale::named(region);
            assert_eq!(paper(0, l), paper(id, l), "{region}");
        }
    }

    /// Sütundan geniş yazılmış uzaklık sütunun sonunda kesilir (gerçek PDF'te 508 punto yazan metin
    /// kutusu 485 puntoluk ilk sütunda bitiyordu); kâğıda bağlı çizim kesilmez.
    #[test]
    fn a_corner_stays_in_its_column() {
        let t = tracks(&[100.0, 50.0]);
        assert_eq!(spot(&t, 0, 150.0, false), 100.0);
        assert_eq!(spot(&t, 0, 150.0, true), 150.0);
        assert_eq!(spot(&t, 1, 20.0, false), 120.0);
        assert_eq!(spot(&t, 1, 90.0, false), 150.0);
    }

    /// Son satırın altındaki çizgi de kâğıda sığmalıdır (gerçek PDF'te 6106 nokta sığmış, 6108 nokta
    /// ertesi sayfaya kalmıştı). Bu sayfada 6115 nokta yer var.
    #[test]
    fn the_last_border_needs_room() {
        let count = |last: f64| {
            let row = |r: u32| format!(r#"<row r="{r}"><c r="A{r}"><v>1</v></c></row>"#);
            let rows: String = (1..=50).map(row).collect();
            let sheet = format!(
                r#"<sheetFormatPr defaultRowHeight="15"/><sheetData>{rows}<row r="51" ht="{last}" customHeight="1"><c r="A51"><v>1</v></c></row></sheetData>
                <pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75"/><pageSetup paperSize="9"/>"#
            );
            pages(&sheet, "").1.len()
        };
        // 50 × 121 nokta ve 55 ya da 58 noktalık son satır.
        assert_eq!((count(6.8), count(7.2)), (1, 2));
    }

    #[test]
    fn fitting_uses_whole_percents_and_ignores_breaks() {
        let setup = r#"<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr>"#;
        let tail = r#"<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75"/><pageSetup paperSize="1" fitToHeight="0"/><colBreaks><brk id="3" man="1"/></colBreaks>"#;
        let (scale, list) = pages(&format!("{setup}{}{tail}", cells(50)), "");
        // 12 sütun × 51,6 pt, 511,2 pt'lik alana %82 ile sığar.
        assert_eq!(scale, 0.82);
        assert_eq!(list, [[1, 50, 1, 12]]);
        // Sığan sayfa büyütülmez.
        let (scale, _) = pages(
            &format!(
                r#"{setup}<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>{tail}"#
            ),
            "",
        );
        assert_eq!(scale, 1.0);
    }

    #[test]
    fn painted_sheets_end() {
        let mut s = Scan::new(84, 4);
        (5..12).for_each(|r| s.see(r, 7));
        assert_eq!(s.end, 11);
        // Aynı biçimli uzun dizi ve ötesi sayılmaz.
        (12..2000).for_each(|r| s.see(r, 9));
        assert_eq!(s.end, 11);
        let mut s = Scan::new(84, 4);
        s.see(500, 7);
        assert_eq!(s.end, 4);
    }
}
