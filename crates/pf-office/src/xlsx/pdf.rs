//! XLSX → PDF.

use std::cell::RefCell;
use std::collections::HashMap;

use super::cond::Judge;
use super::formula::Ground;
use super::grid::Grid;
use super::paint::{Folio, Sheaf};
use super::plan::{Plan, MAX_CELLS};
use super::text::Env;
use super::Workbook;
use crate::typeset::{compact, join, layout, pdf, pdf_untagged, Images, PagedDocument};
use crate::warning::{Warning, Warnings};
use crate::{Fonts, Locale, Moment, OfficeError, Printing, Rendered};

/// Bundan büyük belge parça parça dizilir; parçanın belleği sonrakinden önce geri verilir.
const PART_CELLS: usize = 12_000;

pub(crate) fn convert(
    data: &[u8],
    locale: Locale,
    fonts: &Fonts,
    printing: Printing,
) -> Result<Rendered, OfficeError> {
    let run = |careful| {
        let laid = lay_out(data, locale, fonts, printing, PART_CELLS, careful)?;
        Ok(Rendered {
            pdf: match laid.whole {
                true => pdf(&laid.doc)?,
                false => pdf_untagged(&laid.doc)?,
            },
            pages: laid.doc.pages().len(),
            warnings: laid.warnings,
        })
    };
    match run(false) {
        // Dizgi motorunun kabul etmediği tek bir grafik bütün belgeyi düşürmesin: ikinci denemede
        // grafikler ayrı ayrı sınanır, çizilemeyen uyarıyla atlanır.
        Err(OfficeError::Encode) => run(true),
        r => r,
    }
}

/// Dizilmiş belge.
struct Laid {
    doc: PagedDocument,
    /// Tek parçada mı dizildi? Erişilebilirlik etiketleri yalnız o zaman geçerlidir.
    whole: bool,
    warnings: Vec<Warning>,
}

/// Belgenin sayfaya dökülmesi. Adımlar ayrı dosyalardadır: `plan` (hangi satır hangi sayfada),
/// `paint` (sayfanın çizilmesi), `banner` (üst ve alt bilgi).
pub(super) struct Writer<'a, 'w> {
    pub wb: &'a Workbook<'a>,
    pub env: Env<'a>,
    pub grid: Grid,
    pub line_of_font: RefCell<HashMap<usize, f64>>,
    pub printing: Printing<'a>,
    pub images: &'w mut Images,
    pub names: &'w mut HashMap<String, Option<String>>,
    pub warn: &'w mut Warnings,
    pub careful: bool,
    /// Basılan, yalnız biçimi olan satırların hücreleri; belgenin sınırına sayılmaz.
    pub blank: usize,
}

fn lay_out(
    data: &[u8],
    locale: Locale,
    fonts: &Fonts,
    printing: Printing,
    part_cells: usize,
    careful: bool,
) -> Result<Laid, OfficeError> {
    let wb = Workbook::open(data)?;
    let mut warn = Warnings::default();
    let mut images = Images::new();
    let mut names = HashMap::new();
    let env = Env::new(fonts, locale, printing.cells);
    let base = wb.styles.font(0);
    let mut w = Writer {
        grid: Grid::new(&env, base, printing.cells),
        line_of_font: RefCell::default(),
        env,
        wb: &wb,
        printing,
        images: &mut images,
        names: &mut names,
        warn: &mut warn,
        careful,
        blank: 0,
    };
    let mut plans: Vec<Plan> = vec![];
    let mut cells = 0;
    // Hiç hücresi olmayan belgede, yalnız üst ya da alt bilgi taşıyan ilk sayfa basılır.
    for bare in [false, true] {
        for r in &wb.sheets {
            if r.hidden {
                w.warn.add(Warning::HiddenContent);
                continue;
            }
            let sheet = wb.sheet(r, w.warn)?;
            wb.warn_drawings(r, w.warn)?;
            if sheet.has_conditional {
                w.warn.add(Warning::ConditionalFormatting);
            }
            if let Some(p) = w.plan(r, sheet, bare)? {
                cells += p.cells();
                if cells > MAX_CELLS + w.blank {
                    return Err(OfficeError::TooLarge);
                }
                plans.push(p);
                if bare {
                    break;
                }
            }
        }
        if !plans.is_empty() {
            break;
        }
    }
    if plans.is_empty() {
        return Err(OfficeError::Empty);
    }

    let total = plans.iter().map(|p| p.pages.len()).sum();
    let mut parts = vec![];
    let mut now = Sheaf::default();
    let (mut size, mut number, mut done) = (0, 0, 0);
    let known = RefCell::new(HashMap::new());
    let cells = |f: &str| wb.values(f, &mut known.borrow_mut());
    for p in &plans {
        let ground = Ground {
            name: &p.name,
            names: Some(&wb.names),
            cells: Some(&cells),
            now: printing.now.map(Moment::serial),
            ..Ground::new(&p.sheet)
        };
        let judge = Judge::new(ground);
        for (nth, page) in p.pages.iter().enumerate() {
            // Numara çalışma sayfaları boyunca sürer; sayfa kendi başlangıcını söyleyebilir.
            number = match p.sheet.setup.first_number {
                Some(n) if nth == 0 => n as usize,
                _ => number + 1,
            };
            w.page(&mut now, p, &judge, page, Folio { number, nth, total });
            size += (page.cols[1].len() * page.rows[1].len()).max(1);
            done += 1;
            if size > part_cells || done == total {
                wb.pkg.budget.report(w.warn);
                crate::drawing::slim::slim(w.images);
            }
            if size > part_cells && done < total {
                let doc = layout(std::mem::take(&mut now).source(), fonts, w.images)?;
                parts.extend(doc.pages().iter().map(compact));
                typst::comemo::evict(0);
                size = 0;
            }
        }
        if judge.unclear.get() {
            w.warn.add(Warning::ConditionalFormatting);
        }
    }
    let mut doc = layout(now.source(), fonts, w.images)?;
    let whole = parts.is_empty();
    if !whole {
        parts.extend(doc.pages().iter().map(compact));
        doc = join(parts, None);
    }
    Ok(Laid {
        doc,
        whole,
        warnings: warn.into_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::kit;
    use std::fmt::Write as _;
    use typst::layout::{Frame, FrameItem, Point};
    use typst_layout::Page;

    /// Uzayan satırlar, birleşik hücreler, yinelenen başlık ve üst bilgiyle karışık bir tablo.
    fn book(rows: u32) -> Vec<u8> {
        let mut data = String::new();
        let mut merges = String::new();
        for r in 1..=rows {
            let long = if r % 7 == 0 {
                "uzun yazı ".repeat((r % 40) as usize)
            } else {
                format!("s{r}")
            };
            // Boş satır ve büyük aralık da olsun.
            if r % 11 != 0 {
                let _ = write!(
                    data,
                    r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c><c r="B{r}" s="1" t="inlineStr"><is><t>{long}</t></is></c></row>"#
                );
            }
            if r % 50 == 20 {
                let _ = write!(merges, r#"<mergeCell ref="C{r}:C{}"/>"#, r + 9);
            }
        }
        let sheet = format!(
            r#"<cols><col min="2" max="2" width="30"/></cols><sheetData>{data}</sheetData><mergeCells>{merges}</mergeCells><headerFooter><oddHeader>&amp;P / &amp;N</oddHeader></headerFooter>"#
        );
        kit::book(
            &sheet,
            r#"<cellXfs><xf/><xf><alignment wrapText="1"/></xf></cellXfs>"#,
            r#"<definedName name="_xlnm.Print_Titles" localSheetId="0">V!$1:$2</definedName>"#,
        )
    }

    /// Her sayfanın yazıları ve yerleri.
    fn pages(data: &[u8], part: usize) -> Vec<Vec<String>> {
        fn walk(f: &Frame, at: Point, out: &mut Vec<String>) {
            for (pos, item) in f.items() {
                let p = at + *pos;
                match item {
                    FrameItem::Group(g) => walk(&g.frame, p, out),
                    FrameItem::Text(t) => {
                        let (x, y) = (p.x.to_pt(), p.y.to_pt());
                        out.push(format!("{x:.1} {y:.1} {}", t.text));
                    }
                    _ => {}
                }
            }
        }
        let own = Printing::default();
        let laid = lay_out(data, Locale::Tr, kit::fonts(), own, part, false).unwrap();
        let page = |p: &Page| {
            let mut out = vec![];
            walk(&compact(p).frame, Point::zero(), &mut out);
            out
        };
        laid.doc.pages().iter().map(page).collect()
    }

    /// Sağdan sola sayfada A sütunu sağ kenardadır; Latin yazı hücresinin soluna, Arapça yazı ve sayı
    /// sağına yaslanır. Yerler LibreOffice'inkiyle aynı, sütunların sırası gerçek Excel PDF'inden.
    #[test]
    fn right_to_left_sheets_are_mirrored() {
        let sheet = |view: &str| {
            let text =
                |a: &str, t: &str| format!(r#"<c r="{a}" t="inlineStr"><is><t>{t}</t></is></c>"#);
            let cells = format!(
                r#"<row r="1">{}<c r="B1"><v>5</v></c>{}</row><row r="2">{}</row>"#,
                text("A1", "bir"),
                text("C1", "son"),
                text("A2", "سلام")
            );
            let book = format!(
                r#"<sheetViews><sheetView {view} workbookViewId="0"/></sheetViews><cols><col min="1" max="3" width="15" customWidth="1"/></cols><sheetData>{cells}</sheetData><pageMargins left="1" right="0.5" top="1" bottom="1" header="0.3" footer="0.3"/><pageSetup paperSize="9"/>"#
            );
            pages(&kit::book(&book, "", ""), usize::MAX).remove(0)
        };
        let at = |p: &[String], t: &str| -> f64 {
            let one = p.iter().find(|l| l.ends_with(t)).unwrap();
            one.split(' ').next().unwrap().parse().unwrap()
        };
        let (plain, turned) = (sheet(""), sheet(r#"rightToLeft="1""#));
        // Üç sütun da 82,8 punto; kâğıdın sağ kenar boşluğu 36 punto.
        let left = |n: f64| 595.3 - 36.0 - n * 82.8;
        assert!((at(&plain, "bir") - 74.4).abs() < 1.0, "{plain:?}");
        assert!(
            (at(&turned, "bir") - left(1.0) - 2.4).abs() < 1.0,
            "{turned:?}"
        );
        assert!(
            (at(&turned, "son") - left(3.0) - 2.4).abs() < 1.0,
            "{turned:?}"
        );
        let number = at(&turned, " 5");
        assert!(
            number > left(2.0) + 60.0 && number < left(1.0),
            "{turned:?}"
        );
        for p in [&plain, &turned] {
            let arabic = p.last().unwrap().split(' ').next().unwrap();
            assert!(
                arabic.parse::<f64>().unwrap() > at(p, "bir") + 40.0,
                "{p:?}"
            );
        }
    }

    /// Kaydedilmiş özel görünümün satır sonları, ızgarası ve üst bilgisi basılmaz.
    #[test]
    fn saved_views_do_not_change_the_print() {
        let own: String = (1..=30)
            .map(|r| format!(r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c></row>"#))
            .collect();
        let view = r#"<customSheetViews><customSheetView guid="g"><rowBreaks count="2"><brk id="5"/><brk id="9"/></rowBreaks><pageMargins left="2"/><printOptions gridLines="1" headings="1"/><pageSetup orientation="landscape"/><headerFooter><oddHeader>GIZLI</oddHeader></headerFooter></customSheetView></customSheetViews>"#;
        let book = |view: &str| {
            let sheet = format!(
                "<sheetData>{own}</sheetData>{view}<pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\"/>"
            );
            pages(&kit::book(&sheet, "", ""), usize::MAX)
        };
        let plain = book("");
        assert_eq!(plain.len(), 1);
        assert_eq!(plain, book(view));
    }

    #[test]
    fn parts_give_the_same_pages() {
        let data = book(1200);
        let one = pages(&data, usize::MAX);
        assert!(one.len() > 10, "{}", one.len());
        assert!(one.iter().all(|p| p.len() > 3));
        let last = one.last().unwrap();
        let foot = format!("{} / {}", one.len(), one.len());
        let of = |p: &[String]| p.iter().any(|t| t.ends_with(&foot));
        assert!(of(last) && !of(&one[0]), "{last:?}");
        for part in [1, 300, 2500] {
            let many = pages(&data, part);
            assert_eq!(one.len(), many.len(), "parça {part}");
            for (i, (a, b)) in one.iter().zip(&many).enumerate() {
                assert_eq!(a, b, "parça {part}, sayfa {}", i + 1);
            }
        }
    }

    /// Yazıların yeri; kırpılıp görünmeyenler yoktur.
    fn seen(sheet: &str, styles: &str) -> Vec<(usize, f64, f64, String, f64)> {
        seen_in(&kit::book(sheet, styles, ""))
    }

    fn seen_in(data: &[u8]) -> Vec<(usize, f64, f64, String, f64)> {
        let own = Printing::default();
        let laid = lay_out(data, Locale::Tr, kit::fonts(), own, usize::MAX, false).unwrap();
        kit::starts(&laid.doc)
    }

    /// Sayfa sonunun böldüğü birleşik hücrenin yazısı altta durur: yalnız onu taşıyan son sayfa boş
    /// sayılıp atılıyor, yazı kayboluyordu. İlk satırı gizli birleşimde de öyle.
    #[test]
    fn a_merge_over_the_page_break_keeps_its_last_page() {
        for (first, hidden) in [(2, ""), (3, r#"hidden="1""#)] {
            let sheet = format!(
                r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row><row r="{first}" {hidden}><c r="A{first}" t="inlineStr"><is><t>birlesik</t></is></c></row></sheetData>
                <mergeCells><mergeCell ref="A{first}:A4"/></mergeCells><rowBreaks count="1"><brk id="{}" man="1"/></rowBreaks>"#,
                if first == 2 { 2 } else { 1 }
            );
            let l = seen(&sheet, "");
            let at = l.iter().find(|l| l.3 == "birlesik");
            assert_eq!(at.map(|l| l.0), Some(2), "{l:?}");
        }
    }

    /// Satırına sığmayan dik yazı kesilir ama yerinden oynamaz: motor, dar kesme kutusunda yazıyı
    /// kendi ortası yerine kutunun ortasından döndürüyor, yazı hücrenin dışına düşüyordu.
    #[test]
    fn turned_text_longer_than_its_row_stays_in_the_cell() {
        let long = "doksan derece dönmüş uzunca bir başlık yazısı";
        for (turn, up) in [(90, true), (180, false)] {
            let styles = format!(
                r#"<cellXfs><xf/><xf><alignment textRotation="{turn}" vertical="{}"/></xf></cellXfs>"#,
                if up { "bottom" } else { "top" }
            );
            let sheet = format!(
                r#"<cols><col min="1" max="3" width="6" customWidth="1"/></cols><sheetData><row r="1" ht="60" customHeight="1"><c r="C1" s="1" t="inlineStr"><is><t>{long}</t></is></c></row></sheetData><pageMargins left="1" right="1" top="1" bottom="1"/>"#
            );
            let l = seen(&sheet, &styles);
            let at = l.iter().find(|l| long.starts_with(&l.3));
            let at = at.unwrap_or_else(|| panic!("{turn}: {l:?}"));
            // C sütunu 72 puntoluk kenardan sonra üçüncüdür; satır 72–132 arasındadır.
            assert!((140.0..190.0).contains(&at.1), "{turn}: {at:?}");
            let edge = if up { 130.0 } else { 74.0 };
            assert!((at.2 - edge).abs() < 4.0, "{turn}: {at:?}");
        }
    }

    /// "Sığdırmak için küçült" parçalı biçimli yazıyı da küçültür.
    #[test]
    fn rich_text_shrinks_to_its_cell_too() {
        let styles = r#"<fonts><font><name val="Calibri"/><sz val="11"/></font></fonts><cellXfs><xf/><xf><alignment shrinkToFit="1"/></xf></cellXfs>"#;
        let sheet = r#"<cols><col min="1" max="1" width="12" customWidth="1"/></cols><sheetData><row r="1"><c r="A1" s="1" t="s"><v>0</v></c><c r="B1"><v>1</v></c></row></sheetData>"#;
        let size = |text: &str| {
            let book = kit::share(kit::book(sheet, styles, ""), &format!("<si>{text}</si>"));
            let l = seen_in(&book);
            let at = l.iter().find(|l| l.3.starts_with("uzunca"));
            at.expect("uzunca").4
        };
        let plain = size("<t>uzunca bir yazı burada duruyor</t>");
        let rich = size(
            r#"<r><t>uzunca bir yazı </t></r><r><rPr><b/><sz val="11"/><rFont val="Calibri"/></rPr><t>burada duruyor</t></r>"#,
        );
        assert!(plain < 8.0 && (plain - rich).abs() < 0.5, "{plain} {rich}");
    }
}
