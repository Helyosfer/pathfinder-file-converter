//! XLSX okuma: çalışma kitabı, sayfalar, hücre değerleri.

mod banner;
pub mod cond;
pub mod csv;
pub mod draw;
pub mod formula;
mod grid;
mod icons;
#[cfg(test)]
pub(crate) mod kit;
pub mod numfmt;
mod paint;
pub mod pdf;
mod plan;
pub mod styles;
mod tablestyle;
mod text;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::package::{Package, Rel};
use crate::warning::{Warning, Warnings};
use crate::xml::{parse, real, NodeExt};
use crate::{Moment, OfficeError};
use styles::{FontStyle, Palette, Styles};

/// Excel'in kendi sınırları; daha büyük adresler bozuk dosyadır.
const MAX_ROW: u32 = 1_048_576;
const MAX_COL: u32 = 16_384;

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) enum Value {
    #[default]
    Empty,
    Number(f64),
    Text(Rc<Shared>),
    Bool(bool),
    Error(String),
}

impl Value {
    /// Görünecek bir şeyi yok.
    pub fn is_blank(&self) -> bool {
        match self {
            Value::Empty => true,
            Value::Text(t) => t.text.is_empty(),
            _ => false,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub text: String,
    /// Hücrenin içinde değişen biçimler; tek biçimse boş.
    pub runs: Vec<(String, Option<FontStyle>)>,
}

impl PartialEq for Shared {
    fn eq(&self, o: &Self) -> bool {
        self.text == o.text
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Cell {
    pub col: u32,
    pub style: usize,
    pub value: Value,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Row {
    /// 0'dan başlar.
    pub index: u32,
    pub height: Option<f64>,
    /// Satırı Excel yazmış: yüksekliği yazılmamışsa varsayılandır, yazıya göre uzamaz.
    pub settled: bool,
    pub hidden: bool,
    /// Yazılmamış hücrelerin biçimi (`customFormat`).
    pub style: Option<usize>,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Area {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Col {
    pub first: u32,
    pub last: u32,
    /// Karakter; yazılmamışsa sayfanın varsayılanı.
    pub width: Option<f64>,
    pub hidden: bool,
    pub style: usize,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PageSetup {
    pub landscape: bool,
    pub paper: u32,
    pub scale: Option<f64>,
    pub fit: bool,
    pub fit_width: u32,
    /// 0 = sınırsız.
    pub fit_height: u32,
    /// Sol, sağ, üst, alt, üst bilgi, alt bilgi (inç).
    pub margins: Option<[f64; 6]>,
    pub gridlines: bool,
    /// Satır numaraları ve sütun harfleri de basılır.
    pub headings: bool,
    /// Sayfada yatay ve düşey ortalama.
    pub center: (bool, bool),
    /// Önce sağa, sonra aşağı.
    pub across: bool,
    pub first_number: Option<u32>,
    pub header: String,
    pub footer: String,
    /// İlk sayfanın farklı üst ve alt bilgisi.
    pub first: Option<(String, String)>,
    /// Çift sayfaların farklı üst ve alt bilgisi.
    pub even: Option<(String, String)>,
    /// Üst ve alt bilgi sayfa ölçeğiyle küçülmez.
    pub banner_fixed: bool,
    /// Üst ve alt bilgi kenar boşluklarına değil kâğıda göre durur.
    pub banner_free: bool,
    /// Elle konan sayfa sonları: yeni sayfanın ilk satırı ya da sütunu.
    pub row_breaks: Vec<u32>,
    pub col_breaks: Vec<u32>,
}

#[derive(Debug, Default)]
pub(crate) struct Sheet {
    pub rows: Vec<Row>,
    pub cols: Vec<Col>,
    pub merges: Vec<Area>,
    /// Birleşik alanların sol üst hücreleri (satır, sütun).
    pub merged: HashSet<(u32, u32)>,
    pub default_width: Option<f64>,
    /// Sayfa genişlik söylemiyorsa: `baseColWidth` karakter ve hücre boşluğu.
    pub base_chars: f64,
    pub default_height: Option<f64>,
    /// Yüksekliği yazılmamış satır yazıya göre uzamaz.
    pub default_fixed: bool,
    /// Dosyada yazılmamış satırlar gizlidir.
    pub zero_height: bool,
    pub hide_zeros: bool,
    /// Sağdan sola sayfa: A sütunu en sağdadır (Arapça, İbranice, Farsça).
    pub leftward: bool,
    pub setup: PageSetup,
    pub has_conditional: bool,
    pub rules: Vec<cond::Rule>,
    pub missing_values: bool,
}

pub(crate) struct SheetRef {
    /// Çalışma kitabındaki sırası; yazdırma alanları bununla anılır.
    pub id: usize,
    pub name: String,
    pub part: String,
    pub hidden: bool,
    /// Hücresi olmayan, tek grafikten oluşan sayfa.
    pub chart: bool,
}

pub(crate) struct Workbook<'a> {
    pub pkg: Package<'a>,
    pub sheets: Vec<SheetRef>,
    pub styles: Styles,
    pub date1904: bool,
    /// Kitabı en son Excel kaydetmiş.
    by_excel: bool,
    pub print_areas: HashMap<usize, Vec<Area>>,
    pub print_titles: HashMap<usize, Titles>,
    /// Tanımlı adlar (büyük harfle) ve gösterdikleri; koşullu biçimler kullanır.
    pub names: HashMap<String, String>,
    shared: Vec<Rc<Shared>>,
}

/// Her sayfada yinelenen satırlar ve sütunlar (ilk, son).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Titles {
    pub rows: Option<(u32, u32)>,
    pub cols: Option<(u32, u32)>,
}

impl<'a> Workbook<'a> {
    pub fn open(data: &'a [u8]) -> Result<Self, OfficeError> {
        let pkg = Package::open(data)?;
        let main = pkg.main_part()?;
        let rels = pkg.rels(&main)?;
        let by_kind = |k: &str| -> Result<Option<String>, OfficeError> {
            match rels.values().find(|r| r.kind == k && !r.external) {
                Some(r) => pkg.text(&r.target),
                None => Ok(None),
            }
        };
        let palette = Palette::with_theme(by_kind("theme")?.as_deref())?;
        let styles = Styles::load(by_kind("styles")?.as_deref(), palette)?;
        let shared = match by_kind("sharedStrings")? {
            Some(t) => {
                let doc = parse(&t)?;
                doc.root_element()
                    .children()
                    .filter(|n| matches!(n.local(), "si" | "sstItem"))
                    .map(|si| Rc::new(rich(si, &styles.palette)))
                    .collect()
            }
            None => vec![],
        };
        let text = pkg.text(&main)?.ok_or(OfficeError::Decode)?;
        let doc = parse(&text)?;
        let root = doc.root_element();
        let sheets: Vec<SheetRef> = root
            .kid("sheets")
            .ok_or(OfficeError::Decode)?
            .kids("sheet")
            .enumerate()
            .filter_map(|(id, s)| {
                let rel: &Rel = rels.get(s.attr("id")?)?;
                let chart = rel.kind == "chartsheet";
                ((rel.kind == "worksheet" || chart) && !rel.external).then(|| SheetRef {
                    id,
                    chart,
                    name: s.attr("name").unwrap_or("").to_owned(),
                    part: rel.target.clone(),
                    hidden: matches!(s.attr("state"), Some("hidden" | "veryHidden")),
                })
            })
            .collect();
        let on = |v: Option<&str>| matches!(v, Some("1" | "true"));
        let told = |kid: &str, name: &str| root.kid(kid).and_then(|p| p.attr(name));
        let mut wb = Workbook {
            sheets,
            styles,
            shared,
            date1904: on(told("workbookPr", "date1904")),
            // Excel "açılınca hesapla" işaretini kaydederken siler (ECMA-376 18.2.2); XlsxWriter gibi
            // araçlar Excel'in adını yazar ama işareti bırakır.
            by_excel: told("fileVersion", "appName") == Some("xl")
                && !on(told("calcPr", "fullCalcOnLoad")),
            print_areas: HashMap::new(),
            print_titles: HashMap::new(),
            names: HashMap::new(),
            pkg,
        };
        for n in root
            .kid("definedNames")
            .iter()
            .flat_map(|d| d.kids("definedName"))
        {
            let Some(text) = n.text() else { continue };
            let local = n.attr("localSheetId").and_then(|i| i.parse().ok());
            if let Some(name) = n.attr("name").filter(|n| !n.starts_with("_xlnm.")) {
                let name = name.to_uppercase();
                if local.is_none() || !wb.names.contains_key(&name) {
                    wb.names.insert(name, text.to_owned());
                }
                continue;
            }
            let Some(id) = local else { continue };
            match n.attr("name") {
                Some("_xlnm.Print_Area") => {
                    let list: Vec<Area> = refs(text).filter_map(wide_area).collect();
                    if !list.is_empty() && !computed(text) {
                        wb.print_areas.insert(id, list);
                    }
                }
                Some("_xlnm.Print_Titles") => {
                    let mut t = Titles::default();
                    for a in refs(text).filter_map(wide_area) {
                        if (a.left, a.right) == (0, MAX_COL - 1) {
                            t.rows = Some((a.top, a.bottom));
                        } else if (a.top, a.bottom) == (0, MAX_ROW - 1) {
                            t.cols = Some((a.left, a.right));
                        }
                    }
                    wb.print_titles.insert(id, t);
                }
                _ => {}
            }
        }
        Ok(wb)
    }

    pub fn sheet(&self, r: &SheetRef, warn: &mut Warnings) -> Result<Sheet, OfficeError> {
        let text = self.pkg.text(&r.part)?.ok_or(OfficeError::Decode)?;
        let mut sheet = read_sheet(&text, self)?;
        if sheet.has_conditional {
            let (rules, all) = cond::rules(&text, &self.styles);
            sheet.rules = rules;
            sheet.has_conditional = !all;
        }
        if sheet.missing_values {
            warn.add(Warning::FormulaWithoutValue);
        }
        Ok(sheet)
    }

    /// Sayfanın çıktıya girmeyen çizimleri.
    pub fn warn_drawings(&self, r: &SheetRef, warn: &mut Warnings) -> Result<(), OfficeError> {
        for rel in self.pkg.rels(&r.part)?.values() {
            match rel.kind.as_str() {
                "drawing" => {
                    let Some(text) = self.pkg.text(&rel.target)? else {
                        continue;
                    };
                    let doc = parse(&text)?;
                    for n in doc.descendants().filter(|n| n.is_element()) {
                        if n.local() == "relIds" {
                            warn.add(Warning::Diagram);
                        }
                    }
                }
                "comments" | "threadedComment" => warn.add(Warning::Comments),
                "oleObject" | "control" => warn.add(Warning::EmbeddedObject),
                _ => {}
            }
        }
        Ok(())
    }

    /// Excel tabloları (Ctrl+T): alan, stil adı, başlık satırı var mı, şeritli mi.
    pub fn tables(&self, r: &SheetRef) -> Result<Vec<Table>, OfficeError> {
        let mut out = vec![];
        for rel in self
            .pkg
            .rels(&r.part)?
            .values()
            .filter(|r| r.kind == "table")
        {
            let Some(text) = self.pkg.text(&rel.target)? else {
                continue;
            };
            let doc = parse(&text)?;
            let t = doc.root_element();
            let Some(a) = t.attr("ref").and_then(area) else {
                continue;
            };
            let info = t.kid("tableStyleInfo");
            let on = |k: &str| matches!(info.and_then(|i| i.attr(k)), Some("1" | "true"));
            out.push(Table {
                area: a,
                style: info.and_then(|i| i.attr("name")).unwrap_or("").to_owned(),
                header: t.attr("headerRowCount") != Some("0"),
                totals: t.attr("totalsRowCount").is_some_and(|n| n != "0"),
                stripes: on("showRowStripes"),
                columns: on("showColumnStripes"),
                first_col: on("showFirstColumn"),
                last_col: on("showLastColumn"),
            });
        }
        Ok(out)
    }
}

#[derive(Debug)]
pub(crate) struct Table {
    pub area: Area,
    pub style: String,
    pub header: bool,
    pub totals: bool,
    pub stripes: bool,
    /// Şeritli sütunlar; vurgulu ilk ve son sütun.
    pub columns: bool,
    pub first_col: bool,
    pub last_col: bool,
}

/// `Sayfa!$A$1:$B$2,'A, B'!$C:$C` → sayfa adsız adresler.
fn refs(text: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    // Sayfa adı tırnak içinde virgül taşıyabilir.
    text.split(move |c| {
        quoted ^= c == '\'';
        c == ',' && !quoted
    })
    .map(|r| r.rsplit('!').next().unwrap_or(r).trim())
}

fn rich(si: roxmltree::Node, palette: &Palette) -> Shared {
    let text = |n: roxmltree::Node| unescape(n.val_text("t"));
    let runs: Vec<_> = si
        .kids("r")
        .map(|r| (text(r), r.kid("rPr").map(|p| styles::font(p, palette))))
        .collect();
    if runs.is_empty() {
        return Shared {
            text: text(si),
            runs,
        };
    }
    Shared {
        text: runs.iter().map(|r| r.0.as_str()).collect(),
        runs,
    }
}

trait ValText {
    fn val_text(&self, name: &str) -> &str;
}
impl ValText for roxmltree::Node<'_, '_> {
    fn val_text(&self, name: &str) -> &str {
        self.kid(name).and_then(|t| t.text()).unwrap_or("")
    }
}

/// Hücre yazısı: satırı `\n` bitirir, `\r` görünmez.
fn unescape(s: &str) -> String {
    decode(s).replace('\r', "")
}

/// Üst ve alt bilgi yazısı: burada tek başına `\r` de satır başıdır; Microsoft'un gizlilik etiketleri
/// böyle eklenir (`&C_x000D_&1#&10 OFFICIAL`).
fn banner_text(s: &str) -> String {
    decode(s).replace("\r\n", "\n").replace('\r', "\n")
}

/// Excel denetim karakterlerini `_x000D_` diye yazar.
fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find("_x") {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let code = tail
            .get(2..6)
            .filter(|_| tail.as_bytes().get(6) == Some(&b'_'))
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .and_then(char::from_u32);
        if let Some(c) = code {
            out.push(c);
            rest = &tail[7..];
        } else {
            out.push_str("_x");
            rest = &tail[2..];
        }
    }
    out.push_str(rest);
    out
}

/// `B12` → (satır, sütun), 0'dan.
fn address(s: &str) -> Option<(u32, u32)> {
    let mut col = 0u32;
    let mut row = 0u32;
    for b in s.bytes().filter(|b| *b != b'$') {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' if row == 0 => {
                col = col.checked_mul(26)? + u32::from(b.to_ascii_uppercase() - b'A') + 1;
            }
            b'0'..=b'9' => row = row.checked_mul(10)?.checked_add(u32::from(b - b'0'))?,
            _ => return None,
        }
    }
    ((1..=MAX_ROW).contains(&row) && (1..=MAX_COL).contains(&col)).then(|| (row - 1, col - 1))
}

fn area(s: &str) -> Option<Area> {
    let (a, b) = s.split_once(':').unwrap_or((s, s));
    let ((top, left), (bottom, right)) = (address(a)?, address(b)?);
    (top <= bottom && left <= right).then_some(Area {
        top,
        left,
        bottom,
        right,
    })
}

/// Formülle hesaplanan alan (`OFFSET(…)`) çözülmez, bütün sayfa basılır. Sayfa adındaki parantez
/// sayılmaz.
fn computed(text: &str) -> bool {
    let mut quoted = false;
    text.chars().any(|c| {
        quoted ^= c == '\'';
        c == '(' && !quoted
    })
}

/// `A1:B2`, bütün sütunlar (`$A:$C`) ya da bütün satırlar (`$1:$5`).
fn wide_area(s: &str) -> Option<Area> {
    if let Some(a) = area(s) {
        return Some(a);
    }
    let (a, b) = s.split_once(':')?;
    let (a, b) = (a.trim_start_matches('$'), b.trim_start_matches('$'));
    if let (Ok(top), Ok(bottom)) = (a.parse::<u32>(), b.parse::<u32>()) {
        return (1 <= top && top <= bottom && bottom <= MAX_ROW).then(|| Area {
            top: top - 1,
            left: 0,
            bottom: bottom - 1,
            right: MAX_COL - 1,
        });
    }
    let col = |c: &str| address(&format!("{c}1")).map(|x| x.1);
    let (left, right) = (col(a)?, col(b)?);
    (left <= right).then_some(Area {
        top: 0,
        left,
        bottom: MAX_ROW - 1,
        right,
    })
}

struct Attrs(Vec<(String, String)>);

impl Attrs {
    fn of(e: &BytesStart) -> Result<Self, OfficeError> {
        e.attributes()
            .map(|a| {
                let a = a.map_err(|_| OfficeError::Decode)?;
                let v = quick_xml::escape::unescape(&a.value).map_err(|_| OfficeError::Decode)?;
                Ok((a.key.local_name().as_ref().to_owned(), v.into_owned()))
            })
            .collect::<Result<_, _>>()
            .map(Attrs)
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.0.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    fn num<T: std::str::FromStr>(&self, k: &str) -> Option<T> {
        self.get(k)?.parse().ok()
    }
    fn real(&self, k: &str) -> Option<f64> {
        self.get(k).and_then(real)
    }
    fn on(&self, k: &str) -> bool {
        matches!(self.get(k), Some("1" | "true"))
    }
}

/// Sayfa akış hâlinde okunur: yüz binlerce satır belleğe ağaç olarak alınmaz.
fn read_sheet(text: &str, wb: &Workbook) -> Result<Sheet, OfficeError> {
    let mut rd = Reader::from_str(text);
    let mut sh = Sheet {
        base_chars: 8.0,
        ..Default::default()
    };
    let mut row_break = true;
    let mut row = Row::default();
    let mut next_row = 0u32;
    let mut cell = Cell::default();
    let mut kind = String::new();
    let mut formula = false;
    // Hangi öğenin yazısı toplanıyor.
    let mut target = 0u8;
    let mut buf = String::new();
    loop {
        let ev = rd.read_event().map_err(|_| OfficeError::Decode)?;
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            // Kaydedilmiş görünümlerin kendi kâğıt ayarları vardır; basılan sayfanın kendisidir.
            Event::Start(e) if e.local_name().as_ref() == "customSheetViews" => {
                rd.read_to_end(e.name()).map_err(|_| OfficeError::Decode)?;
            }
            Event::Start(e) | Event::Empty(e) => {
                let name = e.local_name();
                match name.as_ref() {
                    "row" => {
                        let a = Attrs::of(&e)?;
                        let index = a.num::<u32>("r").map_or(next_row, |r| r.saturating_sub(1));
                        // Satırlar sıralıdır; geri giden adres bozuk dosyadır.
                        if index >= MAX_ROW || index < next_row {
                            return Err(OfficeError::Decode);
                        }
                        next_row = index + 1;
                        row = Row {
                            index,
                            height: a.real("ht").map(|h| h.clamp(0.0, 409.5)),
                            settled: a.get("dyDescent").is_some()
                                || wb.by_excel && a.get("spans").is_some(),
                            hidden: a.on("hidden"),
                            style: a.num("s").filter(|_| a.on("customFormat")),
                            cells: vec![],
                        };
                        if empty {
                            sh.rows.push(std::mem::take(&mut row));
                        }
                    }
                    "c" => {
                        let a = Attrs::of(&e)?;
                        let next = row.cells.last().map_or(0, |c| c.col + 1);
                        let col = match a.get("r") {
                            // Satırı yazılmamış adres (`B`) da görülür; Excel sıradaki hücre sayar.
                            Some(r) => address(r).map_or(next, |a| a.1),
                            None => next,
                        };
                        if col < next || col >= MAX_COL {
                            return Err(OfficeError::Decode);
                        }
                        cell = Cell {
                            col,
                            style: a.num("s").unwrap_or(0),
                            value: Value::Empty,
                        };
                        kind = a.get("t").unwrap_or("n").to_owned();
                        formula = false;
                        buf.clear();
                        if empty {
                            row.cells.push(std::mem::take(&mut cell));
                        }
                    }
                    "f" => formula = true,
                    "v" if !empty => target = 1,
                    // Satır içi yazı; fonetik okunuş (`rPh`) alınmaz.
                    "t" if !empty && target == 0 => target = 1,
                    "rPh" if !empty => target = 9,
                    "col" => {
                        let a = Attrs::of(&e)?;
                        if let (Some(first), Some(last)) =
                            (a.num::<u32>("min"), a.num::<u32>("max"))
                        {
                            if first >= 1 && last >= first {
                                sh.cols.push(Col {
                                    first: first - 1,
                                    last: last.min(MAX_COL) - 1,
                                    width: a.real("width").map(|w| w.clamp(0.0, 255.0)),
                                    hidden: a.on("hidden"),
                                    style: a.num("style").unwrap_or(0),
                                });
                            }
                        }
                    }
                    "sheetFormatPr" => {
                        let a = Attrs::of(&e)?;
                        sh.default_width = a
                            .real("defaultColWidth")
                            .filter(|w| *w > 0.0)
                            .map(|w| w.min(255.0));
                        sh.base_chars = a.real("baseColWidth").unwrap_or(8.0).clamp(0.0, 255.0);
                        sh.default_height = a
                            .real("defaultRowHeight")
                            .map(|h| h.clamp(0.0, 409.5))
                            .filter(|h| *h > 0.0);
                        sh.default_fixed = a.on("customHeight");
                        sh.zero_height = a.on("zeroHeight");
                    }
                    "mergeCell" => {
                        if let Some(m) = Attrs::of(&e)?.get("ref").and_then(area) {
                            sh.merges.push(m);
                        }
                    }
                    "sheetView" => {
                        let a = Attrs::of(&e)?;
                        sh.hide_zeros = matches!(a.get("showZeros"), Some("0" | "false"));
                        sh.leftward = a.on("rightToLeft");
                    }
                    "rowBreaks" => row_break = true,
                    "colBreaks" => row_break = false,
                    "brk" => {
                        if let Some(id) = Attrs::of(&e)?.num::<u32>("id").filter(|i| *i > 0) {
                            if row_break {
                                sh.setup.row_breaks.push(id);
                            } else {
                                sh.setup.col_breaks.push(id);
                            }
                        }
                    }
                    "conditionalFormatting" => sh.has_conditional = true,
                    "pageSetUpPr" => sh.setup.fit = Attrs::of(&e)?.on("fitToPage"),
                    "printOptions" => {
                        let a = Attrs::of(&e)?;
                        sh.setup.gridlines = a.on("gridLines");
                        sh.setup.headings = a.on("headings");
                        sh.setup.center = (a.on("horizontalCentered"), a.on("verticalCentered"));
                    }
                    "pageMargins" => {
                        let a = Attrs::of(&e)?;
                        let m = ["left", "right", "top", "bottom", "header", "footer"]
                            .map(|k| a.real(k).unwrap_or(0.5).clamp(0.0, 4.0));
                        sh.setup.margins = Some(m);
                    }
                    "pageSetup" => {
                        let a = Attrs::of(&e)?;
                        sh.setup.landscape = a.get("orientation") == Some("landscape");
                        // Excel yalnız Letter'ı yazmaz (varsayılan 1): yazıcı ayarı da saklanmış 251
                        // sayfanın 250'sinde o ayarın kâğıdı Letter'dır. Ayar yoksa sayfayı Excel
                        // değil başka bir program yazmıştır, kâğıt bilgisayarınkidir.
                        let own = u32::from(a.get("id").is_some());
                        sh.setup.paper = a.num("paperSize").unwrap_or(own);
                        sh.setup.scale = a.real("scale").map(|s| (s / 100.0).clamp(0.1, 4.0));
                        sh.setup.fit_width = a.num("fitToWidth").unwrap_or(1);
                        sh.setup.fit_height = a.num("fitToHeight").unwrap_or(1);
                        sh.setup.across = a.get("pageOrder") == Some("overThenDown");
                        sh.setup.first_number = a
                            .num("firstPageNumber")
                            .filter(|_| a.on("useFirstPageNumber"));
                    }
                    "headerFooter" => {
                        let a = Attrs::of(&e)?;
                        sh.setup.first = a.on("differentFirst").then(Default::default);
                        sh.setup.even = a.on("differentOddEven").then(Default::default);
                        let off = |k: &str| matches!(a.get(k), Some("0" | "false"));
                        sh.setup.banner_fixed = off("scaleWithDoc");
                        sh.setup.banner_free = off("alignWithMargins");
                    }
                    "firstHeader" | "evenHeader" | "oddHeader" if !empty => {
                        buf.clear();
                        target = 2;
                    }
                    "firstFooter" | "evenFooter" | "oddFooter" if !empty => {
                        buf.clear();
                        target = 3;
                    }
                    _ => {}
                }
            }
            Event::Text(t) if matches!(target, 1..=3) => {
                buf.push_str(&t);
            }
            Event::CData(t) if matches!(target, 1..=3) => {
                buf.push_str(&t);
            }
            Event::GeneralRef(r) if matches!(target, 1..=3) => {
                let c = match r.resolve_char_ref().map_err(|_| OfficeError::Decode)? {
                    Some(c) => c,
                    None => match r.as_ref() {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(OfficeError::Decode),
                    },
                };
                buf.push(c);
            }
            Event::End(e) => match e.local_name().as_ref() {
                "v" | "t" | "rPh" => target = 0,
                k @ ("firstHeader" | "firstFooter" | "evenHeader" | "evenFooter") => {
                    let t = banner_text(&std::mem::take(&mut buf));
                    let own = if k.starts_with("first") {
                        &mut sh.setup.first
                    } else {
                        &mut sh.setup.even
                    };
                    if let Some(f) = own {
                        if target == 2 {
                            f.0 = t
                        } else {
                            f.1 = t
                        }
                    }
                    target = 0;
                }
                "oddHeader" => {
                    sh.setup.header = banner_text(&std::mem::take(&mut buf));
                    target = 0;
                }
                "oddFooter" => {
                    sh.setup.footer = banner_text(&std::mem::take(&mut buf));
                    target = 0;
                }
                "c" => {
                    cell.value = value(&kind, &buf, wb)?;
                    // Boş yazı veren formül hücreyi dolu sayar: komşu yazı üstüne taşmaz.
                    if formula && kind == "str" && buf.is_empty() {
                        cell.value = Value::Text(Rc::default());
                    }
                    sh.missing_values |= formula && buf.is_empty() && kind != "str";
                    buf.clear();
                    row.cells.push(std::mem::take(&mut cell));
                }
                "row" => sh.rows.push(std::mem::take(&mut row)),
                _ => {}
            },
            Event::DocType(_) => return Err(OfficeError::Decode),
            Event::Eof => break,
            _ => {}
        }
    }
    sh.merged = sh.merges.iter().map(|m| (m.top, m.left)).collect();
    sh.setup.row_breaks.sort_unstable();
    sh.setup.col_breaks.sort_unstable();
    Ok(sh)
}

/// 96 dpi ekranda satır tam pikseldir: yükseklik 0,75 puntonun katına iner.
fn down(h: f64) -> f64 {
    if h < 0.75 {
        h
    } else {
        ((h / 0.75 + 1e-6).floor() * 0.75).min(409.5)
    }
}

/// `1990-01-01T06:30:00Z` → Excel'in gün sayısı; katı (Strict) belgelerde tarihler böyledir.
fn iso_day(s: &str, date1904: bool) -> Option<f64> {
    let s = s.trim().trim_end_matches('Z');
    let (day, clock) = s.split_once('T').unwrap_or((s, "0"));
    let mut d = day.splitn(3, '-').map(|p| p.parse::<u32>().ok());
    let (year, month, day) = (d.next()??, d.next()??, d.next()??);
    if year > 9999 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut seconds = 0.0;
    for (p, unit) in clock.splitn(3, ':').zip([3600.0, 60.0, 1.0]) {
        seconds += p.parse::<f64>().ok().filter(|v| (0.0..61.0).contains(v))? * unit;
    }
    let midnight = Moment {
        year: year as i32,
        month,
        day,
        hour: 0,
        minute: 0,
        second: 0,
    };
    let days = midnight.serial();
    let base = match date1904 {
        true => 1462.0,
        // Excel 1900'ün şubatını 29 gün sayar.
        false if (2.0..61.0).contains(&days) => 1.0,
        false => 0.0,
    };
    Some(days - base + seconds / 86_400.0).filter(|v| *v >= 0.0)
}

fn value(kind: &str, raw: &str, wb: &Workbook) -> Result<Value, OfficeError> {
    if raw.is_empty() {
        return Ok(Value::Empty);
    }
    let text = |s: String| {
        Value::Text(Rc::new(Shared {
            text: s,
            runs: vec![],
        }))
    };
    Ok(match kind {
        "s" => {
            let i: usize = raw.trim().parse().map_err(|_| OfficeError::Decode)?;
            Value::Text(wb.shared.get(i).ok_or(OfficeError::Decode)?.clone())
        }
        "b" => Value::Bool(raw.trim() == "1"),
        "e" => Value::Error(raw.to_owned()),
        "d" => match iso_day(raw, wb.date1904) {
            Some(v) => Value::Number(v),
            None => text(unescape(raw)),
        },
        "str" | "inlineStr" => text(unescape(raw)),
        _ => match raw.trim().parse::<f64>() {
            Ok(v) if v.is_finite() => Value::Number(v),
            _ => return Err(OfficeError::Decode),
        },
    })
}

impl Sheet {
    pub fn row(&self, index: u32) -> Option<&Row> {
        self.rows
            .binary_search_by_key(&index, |r| r.index)
            .ok()
            .map(|i| &self.rows[i])
    }

    /// Değer taşıyan alan.
    pub fn used(&self) -> Option<Area> {
        let mut a: Option<Area> = None;
        for r in &self.rows {
            for c in r.cells.iter().filter(|c| !c.value.is_blank()) {
                let x = a.get_or_insert(Area {
                    top: r.index,
                    left: c.col,
                    bottom: r.index,
                    right: c.col,
                });
                x.bottom = r.index;
                x.left = x.left.min(c.col);
                x.right = x.right.max(c.col);
            }
        }
        a
    }

    pub fn col(&self, i: u32) -> Option<&Col> {
        self.cols.iter().find(|c| (c.first..=c.last).contains(&i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(address("A1"), Some((0, 0)));
        assert_eq!(address("$AA$10"), Some((9, 26)));
        assert_eq!(address("XFD1048576"), Some((1_048_575, 16_383)));
        for bad in [
            "",
            "A",
            "1",
            "A0",
            "XFE1",
            "A1048577",
            "A1B",
            "AAAAAAAAAAAA1",
            "É1",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
        assert_eq!(area("B2:A1"), None);
    }

    #[test]
    fn control_characters() {
        assert_eq!(unescape("a_x000D_\nb"), "a\nb");
        assert_eq!(unescape("a_x0041_b_xyz"), "aAb_xyz");
        assert_eq!(unescape("_xğğ"), "_xğğ");
        assert_eq!(unescape("a\r\nb_x000D_"), "a\nb");
        assert_eq!(banner_text("_x000D_&1#&10 İÇ"), "\n&1#&10 İÇ");
        assert_eq!(banner_text("a_x000D_\nb"), "a\nb");
        assert_eq!(banner_text("8/12_x005F_x000D_"), "8/12_x000D_");
    }

    #[test]
    fn strict_dates_are_numbers() {
        assert_eq!(iso_day("1990-01-01", false), Some(32874.0));
        assert_eq!(iso_day("2026-12-24T06:00:00Z", false), Some(46380.25));
        assert_eq!(iso_day("2026-12-24T06:00", true), Some(44918.25));
        assert_eq!(iso_day("1899-12-30T12:00:00.000", false), Some(0.5));
        assert_eq!(iso_day("1900-01-01", false), Some(1.0));
        assert_eq!(iso_day("1900-03-01", false), Some(61.0));
        for bad in [
            "",
            "1990",
            "1990-13-01",
            "x-1-1",
            "1990-01-01T",
            "1800-01-01",
        ] {
            assert_eq!(iso_day(bad, false), None, "{bad}");
        }
    }

    #[test]
    fn print_area_names() {
        let list = |t| refs(t).filter_map(wide_area).collect::<Vec<_>>();
        assert_eq!(
            list("'A, B''s'!$A$1:$C$5,X!$B$2"),
            [area("A1:C5").unwrap(), area("B2").unwrap()]
        );
        assert_eq!(list("Sayfa1!$A$1:$C$5"), [area("A1:C5").unwrap()]);
        assert_eq!(list("S!$B:$C"), [area("B1:C1048576").unwrap()]);
        assert_eq!(list("S!$2:$3"), [area("A2:XFD3").unwrap()]);
        assert_eq!(list("#REF!,S!$3:$2"), []);
        assert!(computed("OFFSET(S!$A$1,0,0,5,5)") && !computed("'2.7 (Aylık)'!$A$1:$B$2"));
    }
}
