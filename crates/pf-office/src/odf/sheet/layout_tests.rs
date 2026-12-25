//! Hesap tablosu sayfaları. Beklenen yerler, LibreOffice 26.8'in aynı tablodan ürettiği PDF'ten
//! ölçülmüştür (±0,3 punto).

use super::compose;
use crate::odf::seen::{find, near, pieces, Line, FONTS};
use crate::warning::Warning;
use crate::Locale;

#[derive(Default)]
struct Doc<'a> {
    /// Kendiliğinden biçemler.
    auto: &'a str,
    /// Sayfa düzeninin üst bilgi kısmı ve sayfa biçeminin içi.
    banner: (&'a str, &'a str),
    tables: &'a str,
}

/// 15×15 cm sayfa, 1 cm kenar; sütunlar 3 cm, satırlar 1 cm; Liberation Sans 10.
fn print(d: Doc) -> (Vec<Line>, Vec<Warning>) {
    let (doc, warnings) = compose(file(&d).as_bytes(), Locale::En, &FONTS).unwrap();
    (pieces(&doc), warnings)
}

fn file(d: &Doc) -> String {
    format!(
        r#"<office:document xmlns:office="o"><styles><default-style family="table-cell"><text-properties font-family="Liberation Sans" font-size="10pt"/></default-style><style name="Default" family="table-cell"/></styles>
        <automatic-styles><page-layout name="pm"><page-layout-properties page-width="15cm" page-height="15cm" margin="1cm"/>{}</page-layout>
        <style name="ta" family="table" master-page-name="Default"/><style name="co" family="table-column"><table-column-properties column-width="3cm"/></style>
        <style name="ro" family="table-row"><table-row-properties row-height="1cm" use-optimal-row-height="false"/></style>{}</automatic-styles>
        <master-styles><master-page name="Default" page-layout-name="pm">{}</master-page></master-styles><body><spreadsheet>{}</spreadsheet></body></office:document>"#,
        d.banner.0, d.auto, d.banner.1, d.tables
    )
}

fn table(attrs: &str, cols: u32, rows: &str) -> String {
    format!(
        r#"<table name="T" style-name="ta" {attrs}><table-column style-name="co" number-columns-repeated="{cols}"/>{rows}</table>"#
    )
}

fn row(cells: &str) -> String {
    format!(r#"<table-row style-name="ro">{cells}</table-row>"#)
}

fn text(t: &str) -> String {
    format!(r#"<table-cell value-type="string"><p>{t}</p></table-cell>"#)
}

fn number(v: f64, t: &str) -> String {
    format!(r#"<table-cell value-type="float" value="{v}"><p>{t}</p></table-cell>"#)
}

/// `texts`: yazı, sayfa, x, taban çizgisi.
fn expect(l: &[Line], texts: &[(&str, usize, f64, f64)]) {
    for (t, page, x, y) in texts {
        let at = find(l, t);
        assert!(
            at.0 == *page && near(at.1, *x) && near(at.2, *y),
            "{t}: {at:?}"
        );
    }
}

#[test]
fn words_go_left_numbers_right_and_long_text_into_empty_neighbours() {
    let rows = row(&(text("sol") + &number(12.0, "12")))
        + &row(&(text("uzun yazı boş hücreye taşar") + "<table-cell/>" + &text("son")))
        + &row(&(text("uzun yazı dolu hücrede kesilir") + &text("komşu")));
    let (l, warnings) = print(Doc {
        tables: &table("", 3, &rows),
        ..Default::default()
    });
    expect(
        &l,
        &[
            ("sol", 1, 29.34, 53.6),
            ("12", 1, 186.3, 53.6),
            ("uzun yazı boş", 1, 29.34, 81.94),
            ("son", 1, 199.42, 81.94),
            ("komşu", 1, 114.38, 110.29),
        ],
    );
    assert_eq!(warnings, []);
}

/// Sığmayan sayının rakamları kesilmez, yanlış okunacağına hiç okunmaz; biçimi verilmemişse
/// ondalıkları azalır.
#[test]
fn a_number_that_does_not_fit_is_never_cut() {
    let auto = r#"<number-style name="N"><number decimal-places="2" min-integer-digits="1"/></number-style><style name="K" family="table-cell" parent-style-name="Default" data-style-name="N"/>"#;
    let long = "123456789012345.68";
    let fixed = number(123_456_789_012_345.68, long);
    let rows = row(&(fixed.replace("<table-cell", r#"<table-cell style-name="K""#) + &text("yan")))
        + &row(&(number(1.0 / 3.0, "0,333333333333333333") + &text("yan")))
        + &row(&(number(123_456_789_012.0, "123456789012")));
    let (l, _) = print(Doc {
        auto,
        tables: &table("", 2, &rows),
        ..Default::default()
    });
    // Sayı sağa dayalıdır: 28,35 + 85,04 − 0,99 punto.
    let from = |w: f64| 112.4 - w;
    expect(
        &l,
        &[
            ("###", 1, from(16.68), 53.6),
            ("0,3333333333333", 1, from(80.64), 81.94),
            ("123456789012", 1, from(66.74), 110.29),
        ],
    );
}

#[test]
fn a_sheet_from_right_to_left_starts_at_the_right_edge() {
    let auto = r#"<style name="tr" family="table" master-page-name="Default"><table-properties writing-mode="rl-tb"/></style>"#;
    let rows = row(&(text("A") + &number(12.0, "12") + &text("C")));
    let tables = table("", 3, &rows).replace("\"ta\"", "\"tr\"");
    let (l, _) = print(Doc {
        auto,
        tables: &tables,
        ..Default::default()
    });
    expect(
        &l,
        &[
            ("A", 1, 312.83, 53.6),
            ("12", 1, 299.7, 53.6),
            ("C", 1, 142.75, 53.6),
        ],
    );
}

#[test]
fn heading_rows_repeat_and_headers_count_the_pages() {
    let banner = (
        r#"<header-style><header-footer-properties min-height="1cm" margin-bottom="0.2cm"/></header-style>"#,
        "<header><p>sayfa <page-number>9</page-number>/<page-count>9</page-count></p></header><header-first><p>ilk</p></header-first>",
    );
    let line =
        |i: u32| row(&(text(&format!("a{i}")) + &text(&format!("b{i}")) + &text("dışarıda")));
    let mut rows = format!("<table-header-rows>{}</table-header-rows>", line(1));
    rows.extend((2..=30).map(line));
    let (l, _) = print(Doc {
        banner,
        tables: &table(r#"print-ranges="T.A1:T.B30""#, 3, &rows),
        ..Default::default()
    });
    expect(
        &l,
        &[
            ("ilk", 1, 207.85, 43.14),
            ("a11", 1, 29.34, 365.4),
            ("sayfa 2/3", 2, 192.3, 43.14),
            ("a12", 2, 29.34, 110.29),
            ("a30", 3, 29.34, 337.06),
        ],
    );
    let titles: Vec<_> = l.iter().filter(|l| l.3 == "a1").map(|l| l.0).collect();
    assert_eq!(titles, [1, 2, 3]);
    assert!(!l.iter().any(|l| l.3.contains("dışarıda")));
}

/// Birleşik hücrenin yazısı, bir kısmı sonraki sayfada kalsa da bütün genişliğe ortalanır.
#[test]
fn merged_cells_keep_their_full_width_across_pages() {
    let auto = r#"<style name="M" family="table-cell" parent-style-name="Default"><paragraph-properties text-align="center"/></style>"#;
    let top = r#"<table-cell style-name="M" number-columns-spanned="6" value-type="string"><p>birlesik hucre yazisi ortada</p></table-cell><covered-table-cell number-columns-repeated="5"/>"#;
    let below: String = (0..6).map(|i| text(&format!("k{i}"))).collect();
    let (l, _) = print(Doc {
        auto,
        tables: &table("", 6, &(row(top) + &row(&below))),
        ..Default::default()
    });
    expect(
        &l,
        &[
            ("birlesik", 1, 224.53, 53.6),
            ("k3", 1, 284.46, 81.94),
            ("k4", 2, 29.34, 81.94),
        ],
    );
}

#[test]
fn hidden_rows_columns_and_sheets_are_not_printed_but_sheets_are_reported() {
    let cells = |r: u32| ["a", "b", "c"].map(|c| text(&format!("{c}{r}"))).concat();
    let rows = row(&cells(1))
        + &row(&cells(2)).replace("<table-row ", "<table-row visibility=\"collapse\" ")
        + &row(&cells(3));
    let cols = r#"<table-column style-name="co"/><table-column style-name="co" visibility="collapse"/><table-column style-name="co"/>"#;
    let sheet = format!(r#"<table name="T" style-name="ta">{cols}{rows}</table>"#);
    let auto = r#"<style name="gz" family="table" master-page-name="Default"><table-properties display="false"/></style>"#;
    let secret = table("", 1, &row(&text("gizli"))).replace("\"ta\"", "\"gz\"");
    let (l, warnings) = print(Doc {
        auto,
        tables: &(sheet + &secret),
        ..Default::default()
    });
    expect(
        &l,
        &[
            ("a1", 1, 29.34, 53.6),
            ("c1", 1, 114.38, 53.6),
            ("a3", 1, 29.34, 81.94),
        ],
    );
    let all: Vec<_> = l.iter().map(|l| l.3.as_str()).collect();
    assert_eq!(all, ["a1", "c1", "a3", "c3"]);
    assert_eq!(warnings, [Warning::HiddenContent]);
    // Yalnız gizli sütununda yazı olan sayfa basılmaz.
    let far = cells(1).replace("a1", "").replace("c1", "");
    let rows = row(&cells(1)) + &row("<table-cell/>").repeat(20) + &row(&far);
    let sheet = format!(r#"<table name="T" style-name="ta">{cols}{rows}</table>"#);
    let (l, _) = print(Doc {
        tables: &sheet,
        ..Default::default()
    });
    assert_eq!(l.iter().map(|l| l.0).max(), Some(1));
}

#[test]
fn repeated_cells_and_rows_are_drawn_as_often_as_they_say() {
    let cell = text("x").replace("<table-cell", r#"<table-cell number-columns-repeated="3""#);
    let rows = row(&cell).replace("<table-row", r#"<table-row number-rows-repeated="4""#);
    let empty = r#"<table-row number-rows-repeated="1048572"><table-cell number-columns-repeated="16384"/></table-row>"#;
    let (l, _) = print(Doc {
        tables: &table("", 3, &(rows + empty)),
        ..Default::default()
    });
    assert_eq!(l.len(), 12);
    assert!(l.iter().all(|l| l.0 == 1 && l.3 == "x"));
}

/// Başka programların yazdığı belgede sayfa biçemi olmayabilir; LibreOffice o zaman kendisininkini
/// kullanır: tablonun adı üstte, sayfa numarası altta.
#[test]
fn a_document_without_a_page_style_gets_the_usual_header_and_footer() {
    let rows = row(&text("a"));
    let run = |head: &str, table: &str| {
        let xml = format!(
            r#"<office:document xmlns:office="o">{head}<body><spreadsheet><table name="Tablo A" {table}>{rows}</table></spreadsheet></body></office:document>"#
        );
        pieces(&compose(xml.as_bytes(), Locale::En, &FONTS).unwrap().0)
    };
    let own = [
        ("Tablo A", 1, 288.75, 67.24),
        ("a", 1, 57.69, 87.61),
        ("Page 1", 1, 290.15, 731.64),
    ];
    let l = run("", "");
    assert_eq!(l.iter().filter(|l| l.3.trim() == "a").count(), 1);
    for (t, page, x, y) in own {
        let at = l.iter().find(|l| l.3 == t).unwrap();
        assert!(at.0 == page && near(at.1, x) && near(at.2, y), "{at:?}");
    }
    // Üst bilgisi hiç yazılmamış biçemin ayrılmış alanı boş kalır.
    let layout = |name: &str| {
        format!(
            r#"<automatic-styles><page-layout name="pm"><page-layout-properties page-width="15cm" page-height="15cm" margin="1cm"/><header-style><header-footer-properties min-height="1cm" margin-bottom="0.2cm"/></header-style></page-layout></automatic-styles><master-styles><master-page name="{name}" page-layout-name="pm"/></master-styles>"#
        )
    };
    let l = run(&layout("Default"), "");
    assert!(l.len() == 1 && near(l[0].2, 66.38), "{l:?}");
    // Tablonun istemediği biçem kullanılmaz.
    assert_eq!(run(&layout("Baska"), "").len(), 3);
}

/// Hücre yazısının büyük harf ayarı Calc'ta bir şey yapmaz.
#[test]
fn capital_letters_of_a_cell_style_are_ignored() {
    let auto = r#"<style name="u" family="table-cell"><text-properties text-transform="uppercase"/></style><style name="s" family="text"><text-properties text-transform="uppercase"/></style>"#;
    let rows = row(
        r#"<table-cell style-name="u" value-type="string"><p>ılık</p></table-cell><table-cell value-type="string"><p><span style-name="s">iğde</span></p></table-cell>"#,
    );
    let (l, _) = print(Doc {
        auto,
        tables: &table("", 2, &rows),
        ..Default::default()
    });
    find(&l, "ılık");
    find(&l, "iğde");
}

/// Veri çubukları: sıfırın yeri, eksi değerler ve gizlenen yazı LibreOffice'inki gibidir.
#[test]
fn data_bars_show_negative_values_on_the_other_side_of_zero() {
    use super::cond::Prepared;
    use super::{read, Looks, Styles};
    use crate::xml::parse;
    let bars = |attrs: &str, low: &str, high: &str| {
        let rows: String = [10.0, -5.0, 3.0, 0.0, -10.0, 7.0]
            .iter()
            .map(|v| row(&number(*v, "x")))
            .collect();
        let doc = format!(
            r##"<office:document xmlns:office="o"><body><spreadsheet>{}</spreadsheet></body></office:document>"##,
            table(
                "",
                1,
                &format!(
                    r##"{rows}<conditional-formats><conditional-format target-range-address="T.A1:T.A6"><data-bar negative-color="#ff0000" positive-color="#0000ff" {attrs}><formatting-entry {low}/><formatting-entry {high}/></data-bar></conditional-format></conditional-formats>"##
                )
            )
        );
        let parts = read::split(&doc).unwrap();
        let head = parse(&parts.head).unwrap();
        let st = Styles::load(head.root_element(), None);
        let looks = Looks::new(&st);
        let mut warn = crate::warning::Warnings::default();
        let mut m = read::Maker {
            parts: &parts,
            looks: &looks,
            locale: Locale::En,
            warn: &mut warn,
            cells: 0,
        };
        let sh = m.sheet(&parts.tables[0]).unwrap();
        let ready = Prepared::new(&sh).unwrap();
        let judge = ready.judge();
        let look = looks.cell("Default");
        let mut out = vec![];
        for (i, v) in [10.0, -5.0, 3.0, 0.0, -10.0, 7.0].iter().enumerate() {
            let hit = judge.hit(i as u32, 0, &look, Some(*v));
            out.push(hit.and_then(|h| h.bar).map(|b| {
                let whole = |v: f64| (v * 100.0).round() as i32;
                (whole(b.from), whole(b.to), b.color == "FF0000")
            }));
        }
        assert!(warn.into_vec().is_empty());
        out
    };
    let auto = [r#"type="auto-minimum""#, r#"type="auto-maximum""#];
    assert_eq!(
        bars("", auto[0], auto[1]),
        [
            Some((50, 100, false)),
            Some((25, 50, true)),
            Some((50, 65, false)),
            None,
            Some((0, 50, true)),
            Some((50, 85, false))
        ]
    );
    // Eksensiz: en küçükten en büyüğe.
    let edge = [r#"type="minimum""#, r#"type="maximum""#];
    let l = bars(r#"axis-position="none""#, edge[0], edge[1]);
    assert_eq!(l[0], Some((0, 100, false)));
    assert_eq!((l[1], l[4]), (Some((0, 25, true)), None));
    // Yazısı gizlenen sıfırın çubuğu boştur ama vardır.
    let l = bars(r#"show-value="false""#, auto[0], auto[1]);
    assert_eq!(l[3], Some((50, 50, false)));
    let fixed = [r#"type="number" value="-5""#, r#"type="number" value="5""#];
    let l = bars("", fixed[0], fixed[1]);
    assert_eq!((l[0], l[4]), (Some((50, 100, false)), Some((0, 50, true))));
}

/// Üst bilgi hücrelerin varsayılan yazı tipini alır, rengini almaz.
#[test]
fn a_page_header_does_not_take_the_colour_of_the_cells() {
    use super::{Looks, Styles};
    use crate::xml::parse;
    let doc = parse(
        r##"<document><styles><style name="Default" family="table-cell"><text-properties color="#ff0000" font-weight="bold"/></style></styles></document>"##,
    )
    .unwrap();
    let st = Styles::load(doc.root_element(), None);
    let looks = Looks::new(&st);
    let b = super::banner::Band::usual(true, &looks, Locale::En);
    let (code, _) = b.draw(
        (0.0, 0.0),
        300.0,
        true,
        (true, false),
        &|_| "Tablo".into(),
        &FONTS,
    );
    let code = code.to_lowercase();
    assert!(code.contains("bold") && !code.contains("ff0000"), "{code}");
}

/// Kendiliğinden boylu satır; dosyada yazılı boyu 0,8 cm, hesapla bulunan 0,45 cm.
const AUTO_ROW: &str = r#"<style name="oto" family="table-row"><table-row-properties row-height="0.8cm" use-optimal-row-height="true"/></style>"#;

#[test]
fn only_the_first_rows_are_resized_the_others_keep_the_written_height() {
    let auto = |n: u32, cells: &str| {
        format!(r#"<table-row style-name="oto" number-rows-repeated="{n}">{cells}</table-row>"#)
    };
    // İlk satırlar 0,8 değil 0,45 cm olur; 201'inci satıra uzanan ve sonrakiler yazılı boyda kalır.
    let l = |n: u32| {
        let rows = auto(1, &text("ilk")) + &auto(n, "<table-cell/>") + &auto(1, &text("son"));
        print(Doc {
            auto: AUTO_ROW,
            tables: &table("", 3, &rows),
            ..Default::default()
        })
        .0
    };
    let few = l(10);
    let gap = find(&few, "son").2 - find(&few, "ilk").2;
    assert!(near(gap, 11.0 * 12.8), "{few:?}");
    // 13 cm'ye 0,8 cm'lik 16 satır sığar; son yazı 14. sayfanın dördüncü satırındadır (aradaki boş
    // sayfalar basılmaz).
    let many = l(210);
    let son = find(&many, "son");
    let y = find(&many, "ilk").2 + 4.0 * 22.68 - 12.8;
    assert!(son.0 == 2 && near(son.2, y), "{many:?}");
}

#[test]
fn an_empty_paragraph_after_the_text_takes_a_line_too() {
    let cell = |inner: &str| format!(r#"<table-cell value-type="string">{inner}</table-cell>"#);
    let auto = |c: String| format!(r#"<table-row style-name="oto">{c}</table-row>"#);
    let l = |inner: &str| {
        let rows = auto(cell(inner)) + &auto(text("alt"));
        let (l, _) = print(Doc {
            auto: AUTO_ROW,
            tables: &table("", 3, &rows),
            ..Default::default()
        });
        find(&l, "alt").2
    };
    let line = l("<p>a</p><p>b</p>") - l("<p>a</p>");
    assert!(line > 10.0, "{line}");
    assert!(near(
        l("<p>a</p><p>b</p><p/>") - l("<p>a</p><p>b</p>"),
        line
    ));
}

#[test]
fn equal_columns_at_the_right_end_the_printed_area() {
    // Yazının sağındaki 40 sütunun zemini aynı: basılmazlar. 10 sütun olsaydı basılırlardı.
    let auto = r##"<style name="Z" family="table-cell"><table-cell-properties background-color="#ffff00" border="0.05pt solid #000000"/></style>"##;
    let pages = |n: u32| {
        let cells = text("yazi")
            + &format!(r#"<table-cell style-name="Z" number-columns-repeated="{n}"/>"#)
            + r#"<table-cell number-columns-repeated="100"/>"#;
        let xml = file(&Doc {
            auto,
            tables: &table("", 200, &row(&cells)),
            ..Default::default()
        });
        let (doc, _) = compose(xml.as_bytes(), Locale::En, &FONTS).unwrap();
        doc.pages().len()
    };
    assert_eq!((pages(10), pages(40)), (3, 1));
}

#[test]
fn an_empty_table_is_printed_as_an_empty_page() {
    let (l, _) = print(Doc {
        banner: (
            r#"<header-style><header-footer-properties min-height="1cm" margin-bottom="0.2cm"/></header-style>"#,
            "<header><p>ust</p></header>",
        ),
        tables: &table("", 1, &row("<table-cell/>")),
        ..Default::default()
    });
    assert_eq!(l.len(), 1, "{l:?}");
    // Hiç tablosu olmayan belge de açılır.
    let (doc, _) = compose(file(&Doc::default()).as_bytes(), Locale::En, &FONTS).unwrap();
    assert_eq!(doc.pages().len(), 1);
}

#[test]
fn letters_that_nobody_sees_are_not_written() {
    let rows = row(&(text("uzun yazı dolu hücrede kesilir") + &text("komşu")));
    let (l, _) = print(Doc {
        tables: &table("", 3, &rows),
        ..Default::default()
    });
    let long = find(&l, "uzun");
    assert!(!long.3.contains("kesilir"), "{l:?}");
    assert!(near(find(&l, "komşu").1, 114.4), "{l:?}");
    // Komşunun değil sayfanın kenarı keserse yazı bütün kalır.
    let words =
        "sayfanın sonuna dek uzayan bir yazı kopyalanınca eksik çıkmamalı, sonu da yazılmalı";
    let rows = row(&(text("a") + &text("b") + &text("c") + &text(words)));
    let (l, _) = print(Doc {
        tables: &table("", 4, &rows),
        ..Default::default()
    });
    assert!(find(&l, "sayfanın").3.ends_with("yazılmalı"), "{l:?}");
}

#[test]
fn a_merged_cell_reaching_into_a_page_keeps_it() {
    // Üç sayfa genişliğinde birleşik hücre: yazısı ilk sayfadadır, ötekiler boş da olsa basılır.
    let merged = r#"<table-cell value-type="string" number-columns-spanned="12"><p>baslik</p></table-cell><covered-table-cell number-columns-repeated="11"/>"#;
    let xml = |cells: &str| {
        file(&Doc {
            tables: &table("", 12, &row(cells)),
            ..Default::default()
        })
    };
    let pages = |x: String| {
        let (doc, _) = compose(x.as_bytes(), Locale::En, &FONTS).unwrap();
        doc.pages().len()
    };
    assert_eq!(pages(xml(merged)), 3);
    assert_eq!(pages(xml(&text("baslik"))), 1);
}

#[test]
fn turned_text_makes_its_row_taller() {
    let auto = AUTO_ROW.to_owned()
        + &["90", "45"]
            .map(|a| format!(r#"<style name="R{a}" family="table-cell"><table-cell-properties rotation-angle="{a}" wrap-option="wrap"/></style>"#))
            .concat();
    // İlk satırın yazısı alttadır: taban çizgisi satırın boyunu gösterir.
    let y = |style: &str| {
        let cells = text("x")
            + &format!(
                r#"<table-cell value-type="string" style-name="{style}"><p>Strategy and Leadership (e.g. CEO of NGO)</p></table-cell>"#
            );
        let rows = format!(r#"<table-row style-name="oto">{cells}</table-row>"#);
        let (l, _) = print(Doc {
            auto: &auto,
            tables: &table("", 3, &rows),
            ..Default::default()
        });
        l.iter().find(|l| l.3 == "x").expect("x").2
    };
    // LibreOffice'te satır 179 punto uzar; eğik yazı önce sütunun genişliğinde kaydırılır.
    let flat = y("Default");
    assert!((y("R90") - flat - 179.0).abs() < 1.0, "{} {flat}", y("R90"));
    assert!(
        (20.0..110.0).contains(&(y("R45") - flat)),
        "{} {flat}",
        y("R45")
    );
}

#[test]
fn a_cell_far_below_the_others_does_not_refuse_the_document() {
    let rows = row(&text("bas"))
        + r#"<table-row style-name="ro" number-rows-repeated="1000000"><table-cell/></table-row>"#
        + &row(&text("son"));
    let (l, _) = print(Doc {
        tables: &table("", 1, &rows),
        ..Default::default()
    });
    assert_eq!((find(&l, "bas").0, find(&l, "son").0), (1, 2));
}

/// Yazıların görünen başlangıcı; kırpılanlar yoktur.
fn starts(auto: &str, tables: &str) -> Vec<(usize, f64, f64, String, f64)> {
    let d = Doc {
        auto,
        tables,
        ..Default::default()
    };
    let (doc, _) = compose(file(&d).as_bytes(), Locale::En, &FONTS).unwrap();
    crate::xlsx::kit::starts(&doc)
}

/// Dik yazı hücresinin hangi kenarına yaslanırsa yaslansın hücrede kalır: üstten hizalı 90° ve
/// alttan hizalı 270° yazı, boyu kadar yukarı ya da aşağı düşüyordu.
#[test]
fn turned_text_stays_in_its_cell_whatever_its_side() {
    for (angle, up) in [
        (90, "top"),
        (90, "middle"),
        (90, "bottom"),
        (270, "top"),
        (270, "middle"),
        (270, "bottom"),
    ] {
        let auto = format!(
            r#"<style name="uz" family="table-row"><table-row-properties row-height="4cm" use-optimal-row-height="false"/></style><style name="R" family="table-cell"><table-cell-properties rotation-angle="{angle}" vertical-align="{up}"/></style>"#
        );
        let rows = row(&text("bas"))
            + r#"<table-row style-name="uz"><table-cell/><table-cell value-type="string" style-name="R"><p>dönmüş yazı</p></table-cell></table-row>"#;
        let l = starts(&auto, &table("", 2, &rows));
        let at = l.iter().find(|l| l.3.starts_with("dön")).expect("yok");
        // Hücre 113–198 × 57–170 punto; yazı 55 punto uzun.
        let y = match (angle, up) {
            (90, "top") | (270, "bottom") => 114.0,
            (90, "middle") => 141.0,
            (270, "middle") => 86.0,
            (90, _) => 170.0,
            _ => 57.0,
        };
        assert!((113.0..198.0).contains(&at.1), "{angle} {up}: {at:?}");
        assert!((at.2 - y).abs() < 6.0, "{angle} {up}: {at:?}");
    }
}

#[test]
fn a_merged_text_is_printed_where_its_first_row_or_page_is_not() {
    let auto = r#"<style name="yeni" family="table-row"><table-row-properties row-height="1cm" use-optimal-row-height="false" break-before="page"/></style><style name="alt" family="table-cell"><table-cell-properties vertical-align="bottom"/></style>"#;
    let cell = |t: &str| {
        format!(
            r#"<table-cell value-type="string" style-name="alt" number-rows-spanned="2"><p>{t}</p></table-cell>"#
        )
    };
    let covered = "<covered-table-cell/>";
    // İlk satırı gizli birleşim.
    let rows = format!(
        r#"<table-row style-name="ro" visibility="collapse">{}</table-row>{}"#,
        cell("gizli"),
        row(covered)
    );
    let l = starts(auto, &table("", 1, &rows));
    assert!(l.iter().any(|l| l.3 == "gizli"), "{l:?}");
    // Sayfa sonunun böldüğü birleşimin yazısı ikinci sayfadadır.
    let rows =
        row(&cell("bölünen")) + &format!(r#"<table-row style-name="yeni">{covered}</table-row>"#);
    let l = starts(auto, &table("", 1, &rows));
    let at = l.iter().find(|l| l.3 == "bölünen");
    assert_eq!(at.map(|l| l.0), Some(2), "{l:?}");
}

#[test]
fn text_of_a_hidden_column_does_not_spill_onto_the_page_before() {
    let auto = r#"<style name="sag" family="table-cell"><table-cell-properties text-align-source="fix"/><paragraph-properties text-align="end"/></style>"#;
    let book = |hidden: &str| {
        let end = |t: &str| {
            format!(r#"<table-cell value-type="string" style-name="sag"><p>{t}</p></table-cell>"#)
        };
        let long = "uzunca bir yazı buradan sola taşar mı taşmaz mı";
        let cells =
            text("bas") + "<table-cell/><table-cell/><table-cell/>" + &end(long) + &text("son");
        format!(
            r#"<table name="T" style-name="ta"><table-column style-name="co" number-columns-repeated="4"/><table-column style-name="co" {hidden}/><table-column style-name="co"/>{}</table>"#,
            row(&cells)
        )
    };
    let shown = |hidden: &str| {
        let l = starts(auto, &book(hidden));
        assert!(l.iter().any(|l| l.3 == "son"), "{l:?}");
        l.iter().any(|l| l.0 == 1 && l.3 != "bas")
    };
    assert!(shown(""));
    assert!(!shown(r#"visibility="collapse""#));
}
