//! Hesap tablosu (ODS) → PDF. Sayfalar burada doğrudan yerleştirilir; Excel motorundan geçmez:
//! ODS satır ve sütun ölçülerini, hücrelerin görünen yazısını ve sayfa düzenini açıkça yazar,
//! LibreOffice'in bölme, küçültme ve satır yüksekliği kuralları da Excel'inkinden başkadır.
//! Kurallar LibreOffice 26.8'in çıktısından ölçülmüştür.

mod banner;
mod cond;
mod draw;
#[cfg(test)]
mod layout_tests;
mod look;
mod paint;
mod plan;
mod read;
mod short;
mod tall;
mod trim;

use std::rc::Rc;

use roxmltree::Node;
use typst::layout::{Abs, Frame, FrameItem, GroupItem, Point, Ratio, Size, Transform};
use typst::visualize::Curve;
use typst_layout::Page;

use super::style::{Bag, Styles};
use super::Source;
use crate::typeset::{compact, join, layout, pdf_untagged, Images, PagedDocument};
use crate::warning::{Warning, Warnings};
use crate::xml::{parse, NodeExt};
use crate::{Fonts, Locale, OfficeError, Rendered};
use look::{Font, Look, Looks};

const MAX_ROW: u32 = 1_048_576;
const MAX_COL: u32 = 16_384;
/// Boyu yazılmamış satır ve sütun, twip (punto/20).
const ROW: f64 = 256.0;
const WIDTH: f64 = 1280.0;
/// Bir kerede dizilen parça (yazı, çizgi, zemin); sonra motorun belleği geri verilir.
const PART: usize = 6_000;
/// Belge başına en çok basılan parça ve sayfa.
const MAX_ITEMS: usize = 1_500_000;
const MAX_PAGES: usize = 20_000;

/// Uçları dahil, 0'dan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Area {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}

/// Aynı özellikteki ardışık sütunlar. Ölçüler twip.
struct Col<'a> {
    first: u32,
    last: u32,
    width: f64,
    hidden: bool,
    brk: bool,
    look: Option<Rc<Look<'a>>>,
}

/// Aynı içerikteki ardışık satırlar.
struct Row<'a> {
    first: u32,
    last: u32,
    /// `None`: içeriğine göre (LibreOffice açarken yeniden hesaplar).
    height: Option<f64>,
    /// Kendiliğinden yüksekliğin dosyada yazılı hâli.
    said: Option<f64>,
    hidden: bool,
    brk: bool,
    /// Kendiliğinden yüksekliğin en azı.
    least: f64,
    /// Sayfanın sağ ucuna kadar süren biçim: başladığı sütun ve istediği yükseklik.
    tail: Option<(u32, f64)>,
    cells: Vec<Cell<'a>>,
}

struct Cell<'a> {
    first: u32,
    last: u32,
    look: Rc<Look<'a>>,
    text: Option<Box<Text>>,
    /// Sayı, tarih ya da mantıksal değer; yazıda `None`.
    value: Option<f64>,
    formula: bool,
    /// Birleşik hücrenin sütun ve satır sayısı.
    span: (u32, u32),
    /// Başka bir birleşik hücrenin altında.
    covered: bool,
}

#[derive(Debug)]
struct Text {
    paras: Vec<Vec<Run>>,
}

#[derive(Debug, Clone)]
struct Run {
    text: String,
    font: Rc<Font>,
    /// Bağlantı; adresi açılamıyorsa boş yazı.
    link: Option<Rc<str>>,
}

impl Text {
    fn plain(&self) -> String {
        let mut out = String::new();
        for (i, p) in self.paras.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            for r in p {
                out.push_str(&r.text);
            }
        }
        out
    }

    /// Tek satır mı? (Satır sonu yok.)
    fn single(&self) -> bool {
        self.paras.len() < 2 && self.paras.iter().flatten().all(|r| !r.text.contains('\n'))
    }
}

/// Hücreye ya da sayfaya bağlı çizim; tek başına çözülebilen XML.
struct Art {
    row: u32,
    col: u32,
    code: String,
}

#[derive(Default)]
struct Sheet<'a> {
    name: String,
    /// Sayfa biçemi (`style:master-page`).
    master: Option<String>,
    hidden: bool,
    /// Sütunlar sağdan sola dizilir.
    mirrored: bool,
    /// Yazdırma alanı yoksa bütün sayfa basılır.
    whole: bool,
    ranges: Vec<Area>,
    cols: Vec<Col<'a>>,
    rows: Vec<Row<'a>>,
    /// Her sayfada yinelenen sütun ve satırlar.
    head_cols: Option<(u32, u32)>,
    head_rows: Option<(u32, u32)>,
    arts: Vec<Art>,
    rules: cond::Rules,
    /// Biçimi ya da içeriği olan sütunların sayısı (sağ uca kadar süren biçimler hariç).
    used: u32,
    /// Birleşik hücrelerin yeri: `rows` ve `cells` içindeki sıraları.
    merged: Vec<(usize, usize)>,
}

impl<'a> Sheet<'a> {
    fn col(&self, i: u32) -> Option<&Col<'a>> {
        let at = self.cols.partition_point(|c| c.last < i);
        self.cols.get(at).filter(|c| c.first <= i)
    }

    fn row(&self, i: u32) -> Option<&Row<'a>> {
        let at = self.rows.partition_point(|r| r.last < i);
        self.rows.get(at).filter(|r| r.first <= i)
    }

    /// `from`dan `to`ya kadar (`to` hariç) satırların toplam yüksekliği, twip. Aynı boydaki satırlar
    /// tek tek sayılmaz.
    fn tall(&self, from: u32, to: u32) -> f64 {
        let (mut at, mut sum) = (from, 0.0);
        let i = self.rows.partition_point(|r| r.last < from);
        for r in self.rows[i..].iter().take_while(|r| r.first < to) {
            sum += f64::from(r.first.saturating_sub(at)) * ROW;
            at = r.last.saturating_add(1).min(to);
            sum += f64::from(at - r.first.max(from)) * r.tall();
        }
        sum + f64::from(to.saturating_sub(at)) * ROW
    }

    /// Gizliyse 0.
    fn width(&self, i: u32) -> f64 {
        self.col(i)
            .map_or(WIDTH, |c| if c.hidden { 0.0 } else { c.width })
    }
}

impl Row<'_> {
    fn cell(&self, col: u32) -> Option<&Cell<'_>> {
        let at = self.cells.partition_point(|c| c.last < col);
        self.cells.get(at).filter(|c| c.first <= col)
    }

    fn tall(&self) -> f64 {
        if self.hidden {
            0.0
        } else {
            self.height.unwrap_or(self.least)
        }
    }
}

/// Sütun sırası → harfleri (0 → A, 26 → AA).
fn letters(mut i: u32) -> String {
    let mut out = vec![];
    loop {
        out.push(char::from(b'A' + (i % 26) as u8));
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    out.iter().rev().collect()
}

pub(crate) fn to_pdf(data: &[u8], locale: Locale, fonts: &Fonts) -> Result<Rendered, OfficeError> {
    let (doc, warnings) = compose(data, locale, fonts)?;
    Ok(Rendered {
        pdf: pdf_untagged(&doc)?,
        pages: doc.pages().len(),
        warnings,
    })
}

fn compose(
    data: &[u8],
    locale: Locale,
    fonts: &Fonts,
) -> Result<(PagedDocument, Vec<Warning>), OfficeError> {
    let src = Source::open(data)?;
    let parts = read::split(&src.content)?;
    let head = parse(&parts.head)?;
    let styles = src.styles.as_deref().map(parse).transpose()?;
    let roots = (
        head.root_element(),
        styles.as_ref().map(|d| d.root_element()),
    );
    let st = Styles::load(roots.0, roots.1);
    let looks = Looks::new(&st);
    let mut warn = Warnings::default();

    let mut sheets = vec![];
    let mut cells = 0;
    for raw in &parts.tables {
        let mut m = read::Maker {
            parts: &parts,
            looks: &looks,
            locale,
            warn: &mut warn,
            cells,
        };
        let sh = m.sheet(raw)?;
        cells = m.cells;
        sheets.push(sh);
    }

    // LibreOffice tablosu olmayan hesap tablosunu tek boş tabloyla açar.
    if sheets.is_empty() {
        if !parts.spreadsheet {
            return Err(OfficeError::Empty);
        }
        sheets.push(Sheet {
            name: "Sheet1".into(),
            whole: true,
            ..Default::default()
        });
    }
    // Hiçbir sayfaya yazdırma izni verilmemişse hepsi basılır.
    if sheets.iter().all(|s| !s.whole && s.ranges.is_empty()) {
        sheets.iter_mut().for_each(|s| s.whole = true);
    }
    let mut plans = vec![];
    let mut total = 0;
    let filters = parts.filters()?;
    let kx = probe(roots, src.styles.is_none(), fonts);
    let mut counter = plan::Counter::default();
    for (i, sh) in sheets.iter_mut().enumerate() {
        let from = counter.enter(&st, sh.master.as_deref());
        if sh.hidden {
            warn.add(Warning::HiddenContent);
            continue;
        }
        tall::heights(sh, &filters, kx, fonts)?;
        let arts = draw::arts(sh, &mut warn)?;
        if let Some(p) = plan::plan(i, from, sh, &st, &looks, fonts, arts, locale)? {
            counter.add(p.pages.len());
            total += p.pages.len();
            if total > MAX_PAGES {
                return Err(OfficeError::TooLarge);
            }
            plans.push(p);
        }
    }
    if plans.is_empty() {
        let first = sheets.iter().position(|s| !s.hidden).unwrap_or(0);
        let sh = sheets.get(first).ok_or(OfficeError::Empty)?;
        plans.push(plan::blank(first, sh, &st, &looks, fonts, locale));
        total = 1;
    }

    let meta = src.meta.as_deref().map(parse).transpose()?;
    let title = meta.as_ref().map_or(roots.0, |d| d.root_element());
    let title = title.find("title").and_then(|t| t.text()).unwrap_or("");
    let mut w = paint::Writer {
        looks: &looks,
        fonts,
        warn,
        sheets: &sheets,
        title,
        total,
        items: 0,
        edge: 0.0,
    };
    let photos = crate::drawing::slim::room();
    let mut press = Press {
        fonts,
        code: String::from(paint::PRELUDE),
        size: 0,
        waiting: vec![],
        pages: vec![],
    };
    for p in &plans {
        let sh = &sheets[p.sheet];
        let frames = draw::frames(sh, &p.arts, &src, roots, fonts, &photos, &mut w.warn)?;
        let ready = cond::Prepared::new(sh)?;
        let judge = ready.judge();
        for k in 0..p.pages.len() {
            let (size, over) = w.page(&mut press.code, p, k, &judge)?;
            press.size += size;
            press.waiting.push(
                over.into_iter()
                    .filter_map(|o| Some((frames.get(o.art)?.clone(), o)))
                    .collect(),
            );
            if press.size > PART {
                press.print()?;
            }
        }
        if !judge.clear() {
            w.warn.add(Warning::ConditionalFormatting);
        }
    }
    press.print()?;
    Ok((join(press.pages, None), w.warn.into_vec()))
}

/// Satır yüksekliği hesabının yatay katsayısı. LibreOffice bunu varsayılan hücre yazısından çizim
/// katmanı açılırken hesaplar; biçemlerde çizimle ilgili bir şey yoksa düzeltme yapılmaz.
fn probe(roots: (Node, Option<Node>), flat: bool, fonts: &Fonts) -> f64 {
    let list = roots.1.unwrap_or(roots.0).kid("styles");
    let mut bag = Bag::default();
    // Düz XML belge okunurken varsayılan biçem henüz bilinmez.
    if !flat {
        let drawing = |n: &Node| {
            n.attr("family") == Some("graphic")
                || n.tag_name()
                    .namespace()
                    .is_some_and(|n| n.contains(":drawing:"))
        };
        let nodes = || {
            list.iter()
                .flat_map(|l| l.children())
                .filter(Node::is_element)
        };
        if !nodes().any(|n| drawing(&n)) {
            return tall::PX;
        }
        let base = nodes()
            .find(|n| n.attr("family") == Some("table-cell") && n.attr("name") == Some("Default"));
        if let Some(p) = base.and_then(|n| n.kid("text-properties")) {
            bag.read(p);
        }
    }
    let st = Styles::load(roots.0, roots.1);
    tall::across(
        &st.font(&bag, "").unwrap_or("Liberation Sans".into()),
        bag.len("font-size").unwrap_or(10.0).clamp(1.0, 400.0),
        fonts,
    )
}

/// Sayfalar parça parça dizilir; dizilen parçanın belleği geri verilir.
struct Press<'f> {
    fonts: &'f Fonts,
    code: String,
    size: usize,
    /// Henüz dizilmemiş sayfaların üstüne konacaklar.
    waiting: Vec<Vec<(Frame, paint::Over)>>,
    pages: Vec<Page>,
}

impl Press<'_> {
    fn print(&mut self) -> Result<(), OfficeError> {
        if self.waiting.is_empty() {
            return Ok(());
        }
        let code = std::mem::replace(&mut self.code, String::from(paint::PRELUDE));
        let doc = layout(code, self.fonts, &Images::new())?;
        typst::comemo::evict(0);
        for (page, over) in doc.pages().iter().zip(self.waiting.drain(..)) {
            let mut page = compact(&trim::trimmed(page));
            for (frame, o) in over {
                lay(&mut page.frame, frame, &o);
            }
            self.pages.push(page);
        }
        self.size = 0;
        Ok(())
    }
}

/// Çizimi sayfanın üstüne koyar; hücre alanının dışı görünmez.
fn lay(page: &mut Frame, art: Frame, o: &paint::Over) {
    let p = |(x, y): (f64, f64)| Point::new(Abs::pt(x), Abs::pt(y));
    let (from, to) = (p(o.clip.0), p(o.clip.1));
    let size = Size::new(
        (to.x - from.x).max(Abs::zero()),
        (to.y - from.y).max(Abs::zero()),
    );
    let mut inner = GroupItem::new(art);
    inner.transform = Transform::scale(Ratio::new(o.zoom), Ratio::new(o.zoom));
    let mut outer = Frame::soft(size);
    outer.push(p(o.at) - from, FrameItem::Group(inner));
    let mut group = GroupItem::new(outer);
    group.clip = Some(Curve::rect(size));
    page.push(from, FrameItem::Group(group));
}
