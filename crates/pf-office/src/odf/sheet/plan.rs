//! Sayfalara bölme: yazdırma alanı, küçültme ve sayfa sonları. LibreOffice'in hesabı tamsayı
//! twip'le (punto/20) yapılır; aynı satırda bölünsün diye burada da öyledir.

use std::collections::BTreeSet;
use std::rc::Rc;

use roxmltree::Node;

use super::draw::Placed;
use super::look::{Look, Looks, Side, Up};
use super::{banner, Area, Cell, Sheet, MAX_COL, MAX_PAGES, MAX_ROW, ROW};
use crate::odf::percent;
use crate::odf::style::{Bag, Scope, Styles};
use crate::typeset::map_font;
use crate::xml::NodeExt;
use crate::{Fonts, Locale, OfficeError};

/// Başlıklar (A, B … ve 1, 2 …) basılırsa kapladıkları yer, twip.
pub(super) const HEADS: (i64, i64) = (567, 255);
/// Bundan uzun, aynı görünüşte bir boşluktan sonraki biçimler basılmaz (LibreOffice'in sınırı).
const GAP: u32 = 84;
/// Son dolu sütunun sağında bu kadar sütun aynı görünüşteyse alan onlardan önce biter.
const ALIKE: u32 = 30;

pub(super) struct Plan {
    pub sheet: usize,
    pub style: PageStyle,
    /// İlk sayfasının, sayfa numarasının son başladığı yerden sırası.
    pub from: usize,
    pub pages: Vec<Page>,
    pub arts: Vec<Placed>,
}

/// Bir sayfada basılan hücreler (yinelenen başlıklar hariç).
pub(super) struct Page {
    pub zoom: u32,
    pub area: Area,
}

/// Sayfa biçeminin basıma giren özellikleri; boylar punto.
pub(super) struct PageStyle {
    pub size: (f64, f64),
    /// Üst, sağ, alt, sol.
    pub margins: [f64; 4],
    pub back: Option<String>,
    /// Üst ve alt bilgi alanlarının aralık dahil yüksekliği; hücrelerle birlikte küçülür.
    pub bands: [banner::Band; 2],
    pub grid: bool,
    pub heads: bool,
    pub charts: bool,
    pub pictures: bool,
    pub shapes: bool,
    pub zeros: bool,
    pub center: (bool, bool),
    /// Önce sağa, sonra aşağı.
    pub across: bool,
    /// İlk sayfanın numarası; 0: önceki tablodan sürer.
    pub first: u32,
    scale: Scale,
}

/// Tablonun sayfa biçemi; adı yazılı değilse ya da yoksa "Default". O da yoksa LibreOffice'in
/// kendi biçemi geçerlidir ([`banner::Band::usual`]).
fn master<'a>(st: &Styles<'a>, name: Option<&str>) -> Option<Node<'a, 'a>> {
    let named = |n: Option<&str>| st.masters.iter().find(|m| m.attr("name") == n);
    named(name.filter(|n| !n.is_empty()))
        .or_else(|| named(Some("Default")))
        .copied()
}

fn layout<'a>(st: &Styles<'a>, master: Option<Node<'a, 'a>>) -> Option<Node<'a, 'a>> {
    st.node(
        "page-layout",
        master?.attr("page-layout-name")?,
        Scope::Master,
    )
}

/// Sayfa numaraları tablodan tabloya sürer; başka bir sayfa biçemine geçilirken, o biçem "sürdür"
/// demiyorsa baştan başlar.
#[derive(Default)]
pub(super) struct Counter<'a> {
    last: Option<&'a str>,
    pages: usize,
}

impl<'a> Counter<'a> {
    /// Sıradaki tablo; ilk sayfasının sırasını verir.
    pub fn enter(&mut self, st: &Styles<'a>, name: Option<&str>) -> usize {
        let m = master(st, name);
        let now = m.and_then(|m| m.attr("name"));
        let props = layout(st, m).and_then(|l| l.kid("page-layout-properties"));
        let goes_on = props.is_some_and(|p| first_number(p.attr("first-page-number")) == 0);
        if self.last.is_some() && self.last != now && !goes_on {
            self.pages = 0;
        }
        self.last = now;
        self.pages
    }

    pub fn add(&mut self, pages: usize) {
        self.pages += pages;
    }
}

fn first_number(v: Option<&str>) -> u32 {
    match v {
        Some("continue") => 0,
        v => v
            .and_then(|v| v.parse().ok())
            .filter(|n| *n < 1_000_000)
            .unwrap_or(1),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scale {
    Percent(u32),
    /// En çok kaç sayfa.
    Pages(u32),
    /// Enine ve boyuna en çok kaç sayfa; 0 sınırsız.
    Fit(u32, u32),
}

impl PageStyle {
    fn read<'a>(
        st: &Styles<'a>,
        looks: &Looks<'_, 'a>,
        name: Option<&str>,
        fonts: &Fonts,
        locale: Locale,
    ) -> Self {
        let master = master(st, name);
        let node = layout(st, master);
        let mut b = Bag::default();
        if let Some(p) = node.and_then(|n| n.kid("page-layout-properties")) {
            b.read(p);
        }
        // Yazılmamış ölçüler LibreOffice'in varsayılanıdır: bölgenin kâğıdı ve 2 cm kenar.
        let side = |k: &str| b.len(k).unwrap_or(56.7).clamp(0.0, 5000.0);
        let paper = match locale {
            Locale::En => (612.0, 792.0),
            Locale::Tr => (595.3, 841.9),
        };
        let size = (
            b.len("page-width").unwrap_or(paper.0).clamp(36.0, 14_400.0),
            b.len("page-height")
                .unwrap_or(paper.1)
                .clamp(36.0, 14_400.0),
        );
        let margins = [
            side("margin-top"),
            side("margin-right"),
            side("margin-bottom"),
            side("margin-left"),
        ];
        let print = b.get("print");
        let shows =
            |k: &str, unsaid: bool| print.map_or(unsaid, |p| p.split_whitespace().any(|w| w == k));
        let count = |k: &str| {
            b.get(k)
                .and_then(|v| v.parse::<u32>().ok())
                .map_or(0, |v| v.min(1000))
        };
        let (w, h) = (count("scale-to-X"), count("scale-to-Y"));
        let scale = if w + h > 0 {
            Scale::Fit(w, h)
        } else if count("scale-to-pages") > 0 {
            Scale::Pages(count("scale-to-pages"))
        } else {
            let p = b.get("scale-to").and_then(percent).unwrap_or(1.0);
            Scale::Percent(((p * 100.0).round() as u32).clamp(10, 400))
        };
        let center = b.get("table-centering").unwrap_or("none");
        let band = |top| match master {
            Some(m) => banner::Band::read(m, node, top, looks, fonts),
            None => banner::Band::usual(top, looks, locale),
        };
        PageStyle {
            size,
            margins,
            back: b.color("background-color"),
            bands: [band(true), band(false)],
            grid: shows("grid", false),
            heads: shows("headers", false),
            charts: shows("charts", true),
            pictures: shows("objects", true),
            shapes: shows("drawings", true),
            zeros: shows("zero-values", true),
            center: (
                matches!(center, "horizontal" | "both"),
                matches!(center, "vertical" | "both"),
            ),
            across: b.is("print-page-order", "ltr"),
            first: first_number(b.get("first-page-number")),
            scale,
        }
    }

    /// Hücrelere kalan alan, belgenin kendi ölçüsüyle (twip).
    fn room(&self, zoom: u32) -> (i64, i64) {
        let t = |v: f64| (v * 20.0).round() as i64;
        let z = i64::from(zoom);
        let [mt, mr, mb, ml] = self.margins.map(t);
        let (pw, ph) = (t(self.size.0), t(self.size.1));
        let mut w = (pw - 1 - mr) * 100 / z - ml * 100 / z + 1;
        let mut h = ((ph - 1 - mb) * 100 / z - t(self.bands[1].tall))
            - (mt * 100 / z + t(self.bands[0].tall))
            + 1;
        if self.heads {
            w -= HEADS.0;
            h -= HEADS.1;
        }
        (w.max(1), h.max(1))
    }
}

/// Aynı ölçüdeki ardışık satır ya da sütunlar.
#[derive(Clone, Copy, Debug)]
struct Span {
    first: u32,
    last: u32,
    size: i64,
    brk: bool,
}

impl<'a> Sheet<'a> {
    fn row_spans(&self, from: u32, to: u32) -> Vec<Span> {
        let mut out = vec![];
        let mut at = from;
        let i = self.rows.partition_point(|r| r.last < from);
        let plain = |first, last| Span {
            first,
            last,
            size: ROW as i64,
            brk: false,
        };
        for r in self.rows[i..].iter().take_while(|r| r.first <= to) {
            if r.first > at {
                out.push(plain(at, r.first - 1));
            }
            let last = r.last.min(to);
            out.push(Span {
                first: r.first.max(at),
                last,
                size: r.tall() as i64,
                brk: r.brk,
            });
            at = last + 1;
        }
        if at <= to {
            out.push(plain(at, to));
        }
        out
    }

    fn col_spans(&self, from: u32, to: u32) -> Vec<Span> {
        (from..=to)
            .map(|i| Span {
                first: i,
                last: i,
                size: self.width(i) as i64,
                brk: self.col(i).is_some_and(|c| c.brk),
            })
            .collect()
    }
}

/// Parçalara böler; sayfa sınırı aşılırsa `None`.
fn cuts(
    spans: &[Span],
    mut room: i64,
    manual: bool,
    repeat: Option<(u32, u32)>,
) -> Option<Vec<(u32, u32)>> {
    let from = spans.first()?.first;
    let to = spans.last()?.last;
    let mut out = vec![];
    let (mut start, mut used, mut found) = (from, 0i64, false);
    let mut skip_to = from;
    for s in spans {
        let mut i = s.first.max(skip_to);
        while i <= s.last {
            let mut begins = i == from;
            if used + s.size > room || s.brk && manual {
                if i > start {
                    out.push((start, i - 1));
                    // Aradaki boş sayfalar basılmaz: sınır basılan sayfalarınkinden geniştir.
                    if out.len() > MAX_PAGES * 50 {
                        return None;
                    }
                    start = i;
                }
                used = 0;
                begins = true;
            }
            // Yinelenen satırların yeri, ilk kez gerektikleri sayfadan başlayarak ayrılır.
            if let Some((a, b)) = repeat.filter(|r| begins && i > r.0 && !found) {
                let tall: i64 = spans
                    .iter()
                    .filter(|s| s.first <= b && s.last >= a)
                    .map(|s| s.size * i64::from(s.last.min(b) - s.first.max(a) + 1))
                    .sum();
                room -= tall;
                found = true;
                if i <= b {
                    skip_to = b + 2;
                }
            }
            used += s.size;
            i += 1;
            if i < skip_to {
                break;
            }
            // Aynı boydaki satırlar tek tek sayılmaz.
            if s.size == 0 && !(s.brk && manual) {
                break;
            }
            if !(s.brk && manual) && (found || repeat.is_none_or(|r| i <= r.0)) {
                let k = ((room - used) / s.size).clamp(0, i64::from(s.last + 1 - i));
                used += k * s.size;
                i += k as u32;
            }
        }
    }
    out.push((start, to));
    Some(out)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn plan<'a>(
    index: usize,
    from: usize,
    sh: &Sheet<'a>,
    st: &Styles<'a>,
    looks: &Looks<'_, 'a>,
    fonts: &Fonts,
    arts: Vec<Placed>,
    locale: Locale,
) -> Result<Option<Plan>, OfficeError> {
    let style = PageStyle::read(st, looks, sh.master.as_deref(), fonts, locale);
    let arts: Vec<Placed> = arts
        .into_iter()
        .filter(|a| a.shown(style.pictures, style.charts, style.shapes))
        .collect();
    let areas = if !sh.ranges.is_empty() {
        sh.ranges.clone()
    } else if sh.whole {
        printed(sh, &arts, fonts).into_iter().collect()
    } else {
        vec![]
    };
    let mut pages = vec![];
    for a in areas {
        // Bütün satır ya da sütunları kapsayan alan, kullanılan kısma iner.
        let Some(a) = trimmed(sh, a, &arts, fonts) else {
            continue;
        };
        let cols = sh.col_spans(a.left, a.right);
        let rows = sh.row_spans(a.top, a.bottom);
        let (skip_x, skip_y) = match style.scale {
            Scale::Percent(_) => (false, false),
            Scale::Pages(_) => (true, true),
            Scale::Fit(w, h) => (w > 0, h > 0),
        };
        let lay = |zoom: u32| {
            let (w, h) = style.room(zoom);
            Some((
                cuts(&cols, w, !skip_x, sh.head_cols)?,
                cuts(&rows, h, !skip_y, sh.head_rows)?,
            ))
        };
        let count =
            |zoom: u32| lay(zoom).map_or((usize::MAX, usize::MAX), |(x, y)| (x.len(), y.len()));
        let zoom = match style.scale {
            Scale::Percent(p) => p,
            Scale::Pages(n) => fit(|z| {
                let (x, y) = count(z);
                x.saturating_mul(y) <= n as usize
            }),
            Scale::Fit(w, h) => {
                let z = fit(|z| {
                    let (x, y) = count(z);
                    (w == 0 || x <= w as usize) && (h == 0 || y <= h as usize)
                });
                // Son sayfada az satır kalıyorsa biraz daha küçültülür.
                let less = (f64::from(z) * 0.98) as u32;
                if w > 0 && h == 0 && less < z && less >= 10 && count(z).1 > 1 {
                    if count(less).1 < count(z).1 {
                        less
                    } else {
                        z
                    }
                } else {
                    z
                }
            }
        };
        let Some((xs, ys)) = lay(zoom) else {
            return Err(OfficeError::TooLarge);
        };
        if xs.len().saturating_mul(ys.len()) > MAX_PAGES * 50 {
            return Err(OfficeError::TooLarge);
        }
        // Soldan taşan yazıya ve birleşik hücreye, yalnız soldaki sayfa boş değilse bakılır.
        let mut kept = vec![];
        for (j, y) in ys.iter().enumerate() {
            let mut reaches = true;
            for (i, x) in xs.iter().enumerate() {
                let area = Area {
                    top: y.0,
                    left: x.0,
                    bottom: y.1,
                    right: x.1,
                };
                reaches = !empty(sh, &area, &arts, reaches, fonts);
                if reaches {
                    kept.push((i, j, Page { zoom, area }));
                }
            }
        }
        if !style.across {
            kept.sort_by_key(|k| (k.0, k.1));
        }
        pages.extend(kept.into_iter().map(|k| k.2));
        if pages.len() > MAX_PAGES {
            return Err(OfficeError::TooLarge);
        }
    }
    Ok((!pages.is_empty()).then_some(Plan {
        sheet: index,
        from,
        style,
        pages,
        arts,
    }))
}

/// Hiçbir sayfası basılmayan belgenin tek sayfası: yalnız üst ve alt bilgi. LibreOffice de öyle yapar.
pub(super) fn blank<'a>(
    index: usize,
    sh: &Sheet<'a>,
    st: &Styles<'a>,
    looks: &Looks<'_, 'a>,
    fonts: &Fonts,
    locale: Locale,
) -> Plan {
    let area = Area {
        top: 0,
        left: 0,
        bottom: 0,
        right: 0,
    };
    Plan {
        sheet: index,
        from: 0,
        style: PageStyle::read(st, looks, sh.master.as_deref(), fonts, locale),
        pages: vec![Page { zoom: 100, area }],
        arts: vec![],
    }
}

/// Koşulu sağlayan en büyük yüzde; LibreOffice'in ikiye bölmeli araması.
fn fit(ok: impl Fn(u32) -> bool) -> u32 {
    let (mut zoom, mut good, mut bad) = (100, 0, 0);
    while zoom > 10 {
        if ok(zoom) {
            if zoom == 100 {
                break;
            }
            good = zoom;
            zoom = (bad + zoom) / 2;
            if good == zoom {
                break;
            }
        } else {
            if zoom - good <= 1 {
                zoom = good;
                break;
            }
            bad = zoom;
            zoom = (good + zoom) / 2;
        }
    }
    zoom.max(10)
}

fn same(a: Option<&Rc<Look>>, b: Option<&Rc<Look>>) -> bool {
    let bare = |l: Option<&Rc<Look>>| l.is_none_or(|l| !l.drawn());
    match (a, b) {
        (Some(a), Some(b)) if Rc::ptr_eq(a, b) => true,
        (Some(a), Some(b)) => a.fill == b.fill && a.lines == b.lines && a.cross == b.cross,
        (a, b) => bare(a) && bare(b),
    }
}

/// Bütün sayfanın basılan alanı: dolu hücreler, çizimler ve onlara yakın çizgi ve zeminler.
fn printed(sh: &Sheet, arts: &[Placed], fonts: &Fonts) -> Option<Area> {
    let mut right: Option<u32> = None;
    let mut bottom: Option<u32> = None;
    let mut reach = |x: u32, y: u32| {
        right = right.max(Some(x));
        bottom = bottom.max(Some(y));
    };
    let mut data = None;
    for r in &sh.rows {
        // Gizli sütundaki yazı alanı büyütmez.
        let shown = |c: &Cell| {
            (c.first..=c.last)
                .rev()
                .find(|x| sh.col(*x).is_none_or(|c| !c.hidden))
        };
        let last = r.cells.iter().rev().filter(|c| c.filled()).find_map(shown);
        if let Some(x) = last {
            reach(x, r.last);
            data = data.max(Some(x));
        }
    }
    // Biçimler: aynı sınırlardaki sütunlar birlikte bakılır.
    let mut edges = BTreeSet::from([0]);
    for c in sh.rows.iter().flat_map(|r| &r.cells) {
        if c.look.drawn() {
            edges.extend([c.first, c.last + 1]);
        }
    }
    let edges: Vec<u32> = edges.into_iter().filter(|e| *e < MAX_COL).collect();
    if edges.len().saturating_mul(sh.rows.len()) <= 60_000_000 {
        let mut seen: Vec<(u32, u32)> = vec![];
        for (i, x) in edges.iter().enumerate() {
            let hidden = sh.col(*x).is_some_and(|c| c.hidden);
            if let Some(y) = lowest(sh, *x).filter(|_| !hidden) {
                let end = edges.get(i + 1).map_or(MAX_COL, |e| *e) - 1;
                seen.push((end, y));
            }
        }
        // Sayfanın sağ ucuna kadar süren biçim genişliğe katılmaz.
        if let Some(far) = seen.iter().map(|s| s.0).max() {
            let y = seen.iter().map(|s| s.1).max().unwrap_or(0);
            let x = if far == MAX_COL - 1 {
                edges.last().map_or(0, |e| e.saturating_sub(1))
            } else {
                far
            };
            reach(alike(sh, &edges, data, x), y);
        }
    }
    for a in arts {
        reach(a.end.1, a.end.0);
    }
    let mut out = Area {
        top: 0,
        left: 0,
        bottom: bottom?,
        right: right?,
    };
    (out.right, out.bottom) = merged(sh, &out);
    out.right = spill(sh, &out, fonts);
    Some(out)
}

/// Alanın içinde başlayan birleşik hücreler alanı uzatır.
fn merged(sh: &Sheet, a: &Area) -> (u32, u32) {
    let (mut right, mut bottom) = (a.right, a.bottom);
    for (r, c) in sh
        .merged
        .iter()
        .map(|(i, k)| (&sh.rows[*i], &sh.rows[*i].cells[*k]))
    {
        if r.first <= a.bottom && c.first <= a.right {
            right = right.max((c.last + c.span.0 - 1).min(MAX_COL - 1));
            bottom = bottom.max((r.last + c.span.1 - 1).min(MAX_ROW - 1));
        }
    }
    (right, bottom)
}

/// Biçimlerin uzandığı son sütun `x`, son dolu sütunun (`data`) sağındaki aynı görünüşte
/// [`ALIKE`] sütundan önce biter. `edges`: görünüşün değişebildiği sütunlar.
fn alike(sh: &Sheet, edges: &[u32], data: Option<u32>, x: u32) -> u32 {
    let from = data.map_or(0, |d| d + 1);
    if x < from {
        return x;
    }
    let equal = |a: u32, b: u32| {
        sh.rows
            .iter()
            .all(|r| same(r.cell(a).map(|c| &c.look), r.cell(b).map(|c| &c.look)))
    };
    let mut starts: Vec<u32> = edges.iter().copied().filter(|e| *e > from).collect();
    starts.insert(0, from);
    let mut i = 0;
    while i < starts.len() {
        let mut k = i + 1;
        while k < starts.len() && equal(starts[i], starts[k]) {
            k += 1;
        }
        let end = starts.get(k).map_or(MAX_COL, |e| *e);
        if end - starts[i] >= ALIKE {
            // Ondan önceki biçimsiz sütunlar da sayılmaz.
            let mut last = starts[i].saturating_sub(1);
            while data.is_none_or(|d| last > d) && last > 0 && lowest(sh, last).is_none() {
                last -= 1;
            }
            return last.min(x);
        }
        i = k;
    }
    x
}

/// Sütundaki son dolu hücrenin altında kalan, görünen son biçim.
fn lowest(sh: &Sheet, x: u32) -> Option<u32> {
    let last = sh
        .rows
        .iter()
        .rev()
        .find(|r| r.cell(x).is_some_and(Cell::filled))
        .map(|r| r.last);
    let mut found = None;
    let mut run: Option<(u32, u32, Option<&Rc<Look>>)> = None;
    let mut at = last.map_or(0, |l| l + 1);
    let from = sh.rows.partition_point(|r| r.last < at);
    // Koşunun bittiği yer: çok uzunsa altına bakılmaz.
    let end = |run: &Option<(u32, u32, Option<&Rc<Look>>)>, found: &mut Option<u32>| match run {
        Some((a, b, _)) if b - a + 1 >= GAP => false,
        Some((_, b, Some(l))) if l.drawn() => {
            *found = Some(*b);
            true
        }
        _ => true,
    };
    let mut add = |a: u32, b: u32, l, found: &mut Option<u32>| -> bool {
        match &mut run {
            Some(r) if same(r.2, l) => r.1 = b,
            _ => {
                if !end(&run, found) {
                    return false;
                }
                run = Some((a, b, l));
            }
        }
        true
    };
    for r in &sh.rows[from..] {
        if r.first > at && !add(at, r.first - 1, None, &mut found) {
            return found;
        }
        let l = r.cell(x).map(|c| &c.look);
        if !add(r.first.max(at), r.last, l, &mut found) {
            return found;
        }
        at = r.last + 1;
    }
    end(&run, &mut found);
    found
}

impl Cell<'_> {
    pub(super) fn filled(&self) -> bool {
        self.text.is_some() || self.value.is_some() || self.formula
    }

    /// Yazının tek satırdaki genişliği (punto); kaydırılan ya da döndürülen yazıda `None`.
    pub(super) fn wide(&self, fonts: &Fonts) -> Option<f64> {
        let t = self.text.as_ref()?;
        let l = &self.look;
        if l.wrap
            || l.stacked
            || l.turn != 0.0
            || l.repeat
            || l.shrink
            || l.side == Some(Side::Justify)
        {
            return None;
        }
        let line = |p: &Vec<super::Run>| {
            p.iter()
                .map(|r| {
                    let (family, _) = map_font(&r.font.name, fonts);
                    let k = r.font.raise.map_or(1.0, |r| r.1);
                    // Aşırı uzun yazıyı ölçmeye gerek yok.
                    let text: String = r.text.chars().take(4000).collect();
                    fonts.width(&family, r.font.bold, &text) * r.font.size * k
                        + r.font.spacing * text.chars().count() as f64
                })
                .sum::<f64>()
        };
        Some(t.paras.iter().map(line).fold(0.0, f64::max))
    }
}

/// Sağa taşan yazılarla genişleyen alanın son sütunu.
fn spill(sh: &Sheet, a: &Area, fonts: &Fonts) -> u32 {
    let mut far = a.right;
    for r in &sh.rows {
        if r.hidden || r.first > a.bottom {
            continue;
        }
        let Some(c) = r.cells.iter().rev().find(|c| c.text.is_some()) else {
            continue;
        };
        if c.value.is_some() {
            continue;
        }
        // Sağdan sola tabloda sonraki sütunlar soldadır: oraya sağa dayalı yazı taşar.
        let half = match (c.look.side, sh.mirrored) {
            (Some(Side::Center), _) => 0.5,
            (None | Some(Side::Start), false) | (Some(Side::End), true) => 1.0,
            _ => continue,
        };
        let Some(w) = c.wide(fonts) else { continue };
        let own: f64 = (c.last..c.last + c.span.0).map(|i| sh.width(i)).sum();
        let pads = (c.look.pad[1] + c.look.pad[3] + c.look.indent) * 20.0;
        let mut missing = (w * 20.0 + pads - own) * half;
        let mut x = c.last + c.span.0 - 1;
        while missing > 0.0 && x + 1 < MAX_COL && x < a.right + 200 {
            x += 1;
            missing -= sh.width(x);
        }
        far = far.max(x);
    }
    far
}

/// Bütün sütunları ya da satırları seçen yazdırma alanı kullanılan kısma iner.
fn trimmed(sh: &Sheet, a: Area, arts: &[Placed], fonts: &Fonts) -> Option<Area> {
    let cols = a.left == 0 && a.right == MAX_COL - 1;
    let rows = a.top == 0 && a.bottom >= 65_535;
    if !cols && !rows {
        return Some(a);
    }
    let p = printed(sh, arts, fonts)?;
    Some(Area {
        right: if cols { p.right } else { a.right },
        bottom: if rows { p.bottom } else { a.bottom },
        ..a
    })
}

/// Basılacak bir şeyi olmayan sayfa atlanır. Yalnız zemin rengi sayfa açmaz.
/// `reaches`: soldaki sayfa basılıyor.
fn empty(sh: &Sheet, a: &Area, arts: &[Placed], reaches: bool, fonts: &Fonts) -> bool {
    // Tam sayfa sınırında başlayan çizim önceki sayfaya da değer.
    if arts.iter().any(|p| {
        p.touch.0 <= a.bottom && p.end.0 >= a.top && p.touch.1 <= a.right && p.end.1 >= a.left
    }) {
        return false;
    }
    // Soldan bu sayfaya uzanan birleşik hücre, boş olsa da sayfa açar.
    let joined = |(i, k): &(usize, usize)| {
        let (r, c) = (&sh.rows[*i], &sh.rows[*i].cells[*k]);
        r.first <= a.bottom && r.last >= a.top && c.first < a.left && c.last + c.span.0 > a.left
    };
    let reaches = reaches && a.left > 0;
    if reaches && sh.merged.iter().any(joined) {
        return false;
    }
    // Yazısı aşağıda duran, yukarıdaki sayfada başlamış birleşik hücre.
    let above = |(i, k): &(usize, usize)| {
        let (r, c) = (&sh.rows[*i], &sh.rows[*i].cells[*k]);
        let across = c.first <= a.right && c.last + c.span.0 > a.left;
        let down = r.first < a.top && r.first + c.span.1 > a.top;
        across && down && c.text.is_some() && c.look.up != Up::Top
    };
    if sh.merged.iter().any(above) {
        return false;
    }
    let from = sh.rows.partition_point(|r| r.last < a.top);
    for r in sh.rows[from..].iter().take_while(|r| r.first <= a.bottom) {
        let i = r.cells.partition_point(|c| c.last < a.left);
        let here = r.cells[i..].iter().take_while(|c| c.first <= a.right);
        // Gizli sütundaki yazı sayılmaz (gizli satırdaki sayılır).
        let seen =
            |c: &Cell| (c.first.max(a.left)..=c.last.min(a.right)).any(|i| sh.width(i) > 0.0);
        if here
            .clone()
            .any(|c| (c.filled() || c.look.lined()) && seen(c))
        {
            return false;
        }
        // Soldan taşan yazı.
        if let Some(c) = r.cells[..i]
            .iter()
            .rev()
            .find(|c| c.text.is_some())
            .filter(|_| reaches && !r.hidden)
        {
            let start = matches!(c.look.side, None | Some(Side::Start)) && c.value.is_none();
            if let Some(w) = c.wide(fonts).filter(|_| start) {
                let gap: f64 = (c.last..a.left).map(|i| sh.width(i)).sum();
                if w * 20.0 > gap {
                    return false;
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(n: u32, size: i64) -> Vec<Span> {
        vec![Span {
            first: 0,
            last: n - 1,
            size,
            brk: false,
        }]
    }

    #[test]
    fn pages_are_cut_like_libreoffice_does() {
        // 40 satır, 16'sı sığar.
        assert_eq!(
            cuts(&spans(40, 454), 7370, true, None),
            Some(vec![(0, 15), (16, 31), (32, 39)])
        );
        // İlk iki satır yinelenir: ikinci sayfadan başlayarak iki satırlık yer eksilir.
        assert_eq!(
            cuts(&spans(40, 454), 7370, true, Some((0, 1))),
            Some(vec![(0, 15), (16, 29), (30, 39)])
        );
        // Elle konan sayfa sonu; satırı kâğıttan uzunsa tek başına kalır.
        let mut s = spans(5, 100);
        s.push(Span {
            first: 5,
            last: 5,
            size: 9000,
            brk: true,
        });
        s.push(Span {
            first: 6,
            last: 7,
            size: 100,
            brk: false,
        });
        assert_eq!(
            cuts(&s, 1000, true, None),
            Some(vec![(0, 4), (5, 5), (6, 7)])
        );
        // Milyon satır hızlıdır; sayfa sınırı aşılınca vazgeçilir.
        assert_eq!(cuts(&spans(MAX_ROW, 0), 10, true, None).unwrap().len(), 1);
        assert_eq!(cuts(&spans(MAX_ROW, 9), 10, true, None), None);
    }

    #[test]
    fn the_largest_scale_that_fits_is_found() {
        assert_eq!(fit(|z| z <= 62), 62);
        assert_eq!(fit(|_| true), 100);
        assert_eq!(fit(|z| z <= 99), 99);
        assert_eq!(fit(|_| false), 10);
    }
}
