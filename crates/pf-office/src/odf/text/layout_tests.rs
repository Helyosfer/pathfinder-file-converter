//! LibreOffice'in düzen kuralları. Beklenen konumlar LibreOffice 26.8'in aynı belgeden ürettiği
//! PDF'ten ölçülmüştür (±0,3 punto).

use super::to_docx;
use crate::docx::compose;
use crate::odf::seen::{self, find, near, Line, FONTS};

#[derive(Default)]
struct Doc<'a> {
    auto: &'a str,
    /// Sayfa düzeninin üst/alt bilgi kısmı ve sayfa biçeminin içi.
    banner: (&'a str, &'a str),
    page: &'a str,
    /// `page-layout-properties` öznitelikleri.
    paper: &'a str,
    settings: &'a str,
    body: &'a str,
}

/// 15×15 cm sayfa, 1 cm kenar; Liberation Serif 12 (satır 13,8 punto).
fn lines(d: Doc) -> Vec<Line> {
    // Aynı satırdaki parçalar birleştirilir.
    let mut out: Vec<Line> = vec![];
    for (p, x, y, t, b) in pieces(d) {
        match out.last_mut() {
            Some(l) if l.0 == p && (l.2 - y).abs() < 0.1 && l.1 <= x => l.3 += &t,
            _ => out.push((p, x, y, t, b)),
        }
    }
    out
}

fn pieces(d: Doc) -> Vec<Line> {
    let set = if d.settings.is_empty() {
        String::new()
    } else {
        let list: String = d
            .settings
            .split(' ')
            .map(|s| format!("<config-item name=\"{s}\">true</config-item>"))
            .collect();
        format!("<settings><config-item-set name=\"ooo:configuration-settings\">{list}</config-item-set></settings>")
    };
    let xml = format!(
        r#"<office:document xmlns:office="o">{set}<styles><default-style family="paragraph"><paragraph-properties tab-stop-distance="1.25cm"/><text-properties font-family="Liberation Serif" font-size="12pt"/></default-style>
        <style name="Standard" family="paragraph"/><style name="H" family="paragraph" default-outline-level="1"/></styles>
        <automatic-styles>{}<page-layout name="pm" {}><page-layout-properties page-width="15cm" page-height="15cm" margin="1cm" {}/>{}</page-layout></automatic-styles>
        <master-styles><master-page name="Standard" page-layout-name="pm">{}</master-page></master-styles><body><text>{}</text></body></office:document>"#,
        d.auto, d.page, d.paper, d.banner.0, d.banner.1, d.body
    );
    shown(&to_docx(xml.as_bytes()).unwrap().data)
}

fn shown(docx: &[u8]) -> Vec<Line> {
    seen::pieces(&compose(docx, &FONTS).unwrap().0)
}

/// Yazının ilk satırın tabanından uzaklığı; LibreOffice'in ilk satırı 1 cm + 11,2 puntoda.
fn below(l: &[Line], text: &str) -> f64 {
    find(l, text).2 - 28.35 - 11.2
}

fn style(name: &str, paragraph: &str, text: &str) -> String {
    format!(
        r#"<style name="{name}" family="paragraph" parent-style-name="Standard"><paragraph-properties {paragraph}/><text-properties {text}/></style>"#
    )
}

fn p(style: &str, text: &str) -> String {
    format!(r#"<p style-name="{style}">{text}</p>"#)
}

const ALL: &str = "AddExternalLeading AddParaTableSpacing AddParaTableSpacingAtStart AddParaSpacingToTableCells TabsRelativeToIndent PropLineSpacingShrinksFirstLine";

#[test]
fn spacing_adds_up_or_takes_the_larger_one() {
    let auto = style("A", r#"margin-top="0.5cm" margin-bottom="0.3cm""#, "")
        + &style("B", r#"margin-top="0.2cm" margin-bottom="0.1cm""#, "");
    let body = p("Standard", "bas") + &p("A", "a1") + &p("A", "a2") + &p("B", "b1");
    let run = |settings: &str| {
        lines(Doc {
            auto: &auto,
            body: &body,
            settings,
            ..Default::default()
        })
    };
    let l = run("");
    for (t, y) in [("bas", 0.0), ("a1", 27.95), ("a2", 64.4), ("b1", 92.35)] {
        assert!(near(below(&l, t), y), "{t}: {l:?}");
    }
    let l = run("AddParaTableSpacingAtStart AddExternalLeading");
    for (t, y) in [("a1", 27.95), ("a2", 55.95), ("b1", 78.25)] {
        assert!(near(below(&l, t), y), "{t}: {l:?}");
    }
}

#[test]
fn space_above_stays_at_a_forced_page_top_if_the_document_says_so() {
    let auto = style("A", r#"margin-top="0.5cm""#, "")
        + &style("C", r#"margin-top="0.5cm" break-before="page""#, "");
    let body = p("A", "ilk") + &p("C", "yeni");
    let run = |settings: &str| {
        lines(Doc {
            auto: &auto,
            body: &body,
            settings,
            ..Default::default()
        })
    };
    let l = run(ALL);
    assert_eq!(find(&l, "yeni").0, 2);
    assert!(
        near(below(&l, "ilk"), 14.15) && near(below(&l, "yeni"), 14.15),
        "{l:?}"
    );
    let l = run("AddParaTableSpacing AddExternalLeading");
    assert!(
        near(below(&l, "ilk"), 0.0) && near(below(&l, "yeni"), 0.0),
        "{l:?}"
    );
}

#[test]
fn list_labels_and_text_stand_where_the_level_says() {
    let level = |x: &str| {
        format!(
            r#"<list-style name="N"><list-level-style-number level="1" num-format="1" num-suffix=".">{x}</list-level-style-number></list-style>"#
        )
    };
    let item = |ps: &str| {
        format!(
            r#"<list style-name="N"><list-item>{}</list-item></list>"#,
            p(ps, "yazi")
        )
    };
    let extra = style("M", r#"margin-left="2cm" text-indent="1cm""#, "");
    // (düzey, paragraf biçemi, etiketin ve yazının yeri, cm)
    for (props, ps, label, text) in [
        (
            r#"<list-level-properties list-level-position-and-space-mode="label-alignment"><list-level-label-alignment label-followed-by="listtab" text-indent="-0.635cm" margin-left="1.27cm"/></list-level-properties>"#,
            "Standard",
            0.64,
            1.27,
        ),
        (
            r#"<list-level-properties list-level-position-and-space-mode="label-alignment"><list-level-label-alignment label-followed-by="listtab" list-tab-stop-position="3cm" text-indent="-0.5cm" margin-left="2cm"/></list-level-properties>"#,
            "Standard",
            1.5,
            3.0,
        ),
        (
            r#"<list-level-properties list-level-position-and-space-mode="label-alignment"><list-level-label-alignment label-followed-by="listtab" list-tab-stop-position="1.27cm" text-indent="-0.635cm" margin-left="1.27cm"/></list-level-properties>"#,
            "M",
            3.0,
            4.51,
        ),
        (
            r#"<list-level-properties space-before="0.5cm" min-label-width="0.635cm"/>"#,
            "Standard",
            0.5,
            1.14,
        ),
        (
            r#"<list-level-properties space-before="0.5cm" min-label-width="0.635cm"/>"#,
            "M",
            3.5,
            4.14,
        ),
    ] {
        let l = pieces(Doc {
            auto: &(level(props) + &extra),
            body: &item(ps),
            ..Default::default()
        });
        let cm = |t: &str| (find(&l, t).1 - 28.35) / 28.35;
        assert!(
            (cm("1.") - label).abs() < 0.02,
            "etiket {ps} {props}: {l:?}"
        );
        assert!((cm("yazi") - text).abs() < 0.02, "yazı {ps} {props}: {l:?}");
    }
}

#[test]
fn table_rows_include_the_border_in_their_least_height() {
    let auto = r##"<style name="T" family="table"><table-properties width="8cm" align="left"/></style><style name="K" family="table-column"><table-column-properties column-width="4cm"/></style>
        <style name="R" family="table-row"><table-row-properties min-row-height="1.5cm"/></style>
        <style name="C" family="table-cell"><table-cell-properties padding="0.1cm" border="2pt solid #000000"/></style>"##;
    let row = |st: &str, a: &str| {
        format!(
            r#"<table-row style-name="{st}"><table-cell style-name="C"><p>{a}</p></table-cell><table-cell style-name="C"><p>x</p></table-cell></table-row>"#
        )
    };
    let table = |st: &str| {
        format!(
            r#"{}<table style-name="T"><table-column style-name="K" number-columns-repeated="2"/>{}{}</table>{}"#,
            p("Standard", "once"),
            row(st, "r1"),
            row(st, "r2"),
            p("Standard", "sonra")
        )
    };
    let run = |st: &str| {
        lines(Doc {
            auto,
            body: &table(st),
            ..Default::default()
        })
    };
    let l = run("yok");
    // Satır 13,8 + 2×2,85 + 2 = 21,5; yazı yalnız iç boşluk kadar içeride.
    assert!(near(find(&l, "r2").2 - find(&l, "r1").2, 21.5), "{l:?}");
    assert!(near(find(&l, "r1").1, 31.3), "{l:?}");
    assert!(near(find(&l, "sonra").2 - find(&l, "r2").2, 18.65), "{l:?}");
    let l = run("R");
    assert!(near(find(&l, "r2").2 - find(&l, "r1").2, 42.5), "{l:?}");
}

#[test]
fn header_and_footer_areas_have_a_least_height() {
    let hf = r#"<header-style><header-footer-properties min-height="1cm" margin-bottom="0.5cm"/></header-style><footer-style><header-footer-properties min-height="1.5cm" margin-top="0.5cm"/></footer-style>"#;
    let l = lines(Doc {
        banner: (hf, "<header><p>ust</p></header><footer><p>alt</p></footer>"),
        body: &p("Standard", "govde"),
        ..Default::default()
    });
    assert!(
        near(below(&l, "ust"), 0.0) && near(below(&l, "govde"), 28.35),
        "{l:?}"
    );
    // Alt bilgi, alanının tepesinde: 15 cm − 1 cm − 1,5 cm + 0,5 cm.
    assert!(near(find(&l, "alt").2, 13.0 * 28.35 + 11.2), "{l:?}");
}

#[test]
fn margins_swap_on_even_pages_of_a_mirrored_layout() {
    let hf = r#"</page-layout><page-layout name="q" page-usage="mirrored"><page-layout-properties page-width="15cm" page-height="15cm" margin="1cm" margin-left="3cm"/>"#;
    let auto = r#"<style name="Q" family="paragraph" master-page-name="Ayna"/><style name="B" family="paragraph"><paragraph-properties break-before="page"/></style>"#;
    let l = lines(Doc {
        auto,
        banner: (
            hf,
            r#"</master-page><master-page name="Ayna" page-layout-name="q">"#,
        ),
        body: &(p("Q", "tek") + &p("B", "cift")),
        ..Default::default()
    });
    assert!(
        near(find(&l, "tek").1, 85.05) && near(find(&l, "cift").1, 28.35),
        "{l:?}"
    );
}

#[test]
fn an_empty_line_takes_the_size_of_its_own_break() {
    let auto = r#"<style name="S" family="text"><text-properties font-size="24pt"/></style>"#;
    let body = r#"<p><span style-name="S">buyuk<line-break/></span><line-break/>son</p>"#;
    let l = lines(Doc {
        auto,
        body,
        ..Default::default()
    });
    // 24 puntoluk satırın altı (5,2) + 12 puntoluk boş satır (13,8) + son satırın üstü (11,2).
    assert!(near(find(&l, "son").2 - find(&l, "buyuk").2, 30.2), "{l:?}");
}

/// Word motorunun hatasıydı: kalın olmayan başlık kalın basılıyordu.
#[test]
fn headings_are_bold_only_if_the_document_says_so() {
    let auto = style("K", "", r#"font-weight="bold""#);
    let body = r#"<h style-name="H" outline-level="1">ince</h><h style-name="K" outline-level="1">kalin</h>"#;
    let l = lines(Doc {
        auto: &auto,
        body,
        ..Default::default()
    });
    assert!(!find(&l, "ince").4 && find(&l, "kalin").4, "{l:?}");
}

#[test]
fn raised_text_and_lowered_pictures_move_by_the_written_amount() {
    let auto =
        r#"<style name="U" family="text"><text-properties text-position="33% 58%"/></style>"#;
    let l = lines(Doc {
        auto,
        body: r#"<p>x<span style-name="U">us</span></p>"#,
        ..Default::default()
    });
    assert!(near(find(&l, "x").2 - find(&l, "us").2, 3.96), "{l:?}");
}

/// Yüksekliği yazılmamış kutu içeriği kadar büyür; ardındaki yazı altından sürer.
#[test]
fn a_text_box_grows_with_its_content() {
    let auto = r#"<style name="G" family="graphic"><graphic-properties wrap="none" vertical-pos="top" vertical-rel="paragraph" horizontal-pos="left" horizontal-rel="paragraph" border="none" padding="0cm"/></style>"#;
    let body = format!(
        r#"<p><frame style-name="G" anchor-type="paragraph" width="5cm"><text-box min-height="0.5cm">{}</text-box></frame>alttaki</p>"#,
        (0..4)
            .map(|i| p("Standard", &format!("kutu{i}")))
            .collect::<String>()
    );
    let l = lines(Doc {
        auto,
        body: &body,
        ..Default::default()
    });
    assert!(near(below(&l, "kutu3"), 41.4), "{l:?}");
    assert!(near(below(&l, "alttaki"), 55.2), "{l:?}");
}

#[test]
fn hidden_paragraphs_leave_no_gap() {
    let auto = style("G", "", r#"display="none""#)
        + r#"<style name="g" family="text"><text-properties display="none"/></style>"#;
    let body = p("Standard", "ilk")
        + &p("G", "saklı")
        + &p("Standard", r#"<span style-name="g">saklı</span>"#)
        + &p("Standard", "son");
    let l = lines(Doc {
        auto: &auto,
        body: &body,
        ..Default::default()
    });
    assert!(l.len() == 2 && near(below(&l, "son"), 13.8), "{l:?}");
}

#[test]
fn spaces_at_the_end_count_for_the_alignment_if_they_fit() {
    let auto = style("E", r#"text-align="end""#, "") + &style("C", r#"text-align="center""#, "");
    let body = p("E", "tek")
        + &p("E", r#"dolu<s c="5"/>"#)
        + &p("C", r#"orta<s c="6"/>"#)
        + &p("E", r#"taşar<s c="200"/>"#);
    let l = lines(Doc {
        auto: &auto,
        body: &body,
        ..Default::default()
    });
    let end = |t: &str| {
        let bare = t.trim_end();
        find(&l, bare).1 + FONTS.width("Liberation Serif", false, bare) * 12.0
    };
    assert!(
        near(end("tek"), 396.85) && near(end("dolu"), 381.85),
        "{l:?}"
    );
    // Sayfanın ortası 212,6; altı boşluğun yarısı kadar solda.
    let half = FONTS.width("Liberation Serif", false, "orta") * 6.0;
    assert!(near(find(&l, "orta").1 + half, 203.6), "{l:?}");
    assert!(near(end("taşar"), 396.85), "{l:?}");
}

#[test]
fn spaces_before_a_line_break_hang_into_the_margin() {
    let words = "aaaa bbbb cccc dddd";
    let full = FONTS.width("Liberation Serif", false, words) * 12.0;
    let auto = style(
        "N",
        &format!(r#"margin-right="{:.2}pt""#, 368.5 - full - 1.0),
        "",
    );
    let l = lines(Doc {
        auto: &auto,
        body: &p("N", &format!(r#"{words}<s c="3"/><line-break/>son"#)),
        ..Default::default()
    });
    assert!(near(below(&l, "son") - below(&l, "dddd"), 13.8), "{l:?}");
}

#[test]
fn leaders_fill_the_whole_gap_before_the_stop() {
    let auto = r#"<style name="T" family="paragraph" parent-style-name="Standard"><paragraph-properties><tab-stops><tab-stop position="8cm" type="right" leader-style="dotted" leader-text="."/></tab-stops></paragraph-properties></style>"#;
    let l = pieces(Doc {
        auto,
        body: &p("T", "bir<tab/>9"),
        ..Default::default()
    });
    let x: Vec<f64> = l.iter().filter(|l| l.3 == ".").map(|l| l.1).collect();
    let dot = FONTS.width("Liberation Serif", false, ".") * 12.0;
    let from = 28.35 + FONTS.width("Liberation Serif", false, "bir") * 12.0;
    let to = find(&l, "9").1;
    assert!(near(x[0], from) && near(x[x.len() - 1] + dot, to), "{x:?}");
    assert_eq!(x.len(), ((to - from) / dot) as usize);
}

#[test]
fn an_empty_paragraph_takes_the_size_of_its_empty_span() {
    let auto = r#"<style name="B" family="text"><text-properties font-size="28pt"/></style>"#;
    let body =
        p("Standard", "ilk") + &p("Standard", r#"<span style-name="B"/>"#) + &p("Standard", "son");
    let l = lines(Doc {
        auto,
        body: &body,
        ..Default::default()
    });
    assert!(near(below(&l, "son"), 46.0), "{l:?}");
}

#[test]
fn a_table_that_must_not_break_moves_to_the_next_page_as_a_whole() {
    let run = |may: &str| {
        let auto = format!(
            r##"<style name="T" family="table"><table-properties width="8cm" align="left" may-break-between-rows="{may}"/></style><style name="C" family="table-cell"><table-cell-properties padding="0.1cm" border="0.5pt solid #000000"/></style>{}"##,
            style("U", r#"margin-bottom="11cm""#, "")
        );
        let rows: String = (0..4)
            .map(|i| format!(r#"<table-row><table-cell style-name="C"><p style-name="Standard">r{i}</p></table-cell></table-row>"#))
            .collect();
        let body =
            p("U", "ust") + &format!(r#"<table style-name="T"><table-column/>{rows}</table>"#);
        let l = lines(Doc {
            auto: &auto,
            body: &body,
            ..Default::default()
        });
        ["r0", "r1", "r2", "r3"].map(|r| find(&l, r).0)
    };
    assert_eq!(run("false"), [2, 2, 2, 2]);
    assert_eq!(run("true"), [1, 1, 2, 2]);
}

#[test]
fn a_continued_list_goes_on_counting_at_every_level() {
    let level = |n: u32| {
        format!(
            r#"<list-level-style-number level="{n}" num-format="1" num-suffix="." display-levels="{n}"><list-level-properties list-level-position-and-space-mode="label-alignment"><list-level-label-alignment label-followed-by="space"/></list-level-properties></list-level-style-number>"#
        )
    };
    let auto = format!(
        r#"<list-style name="L">{}{}</list-style>"#,
        level(1),
        level(2)
    );
    let item = |x: &str| format!("<list-item>{x}</list-item>");
    let text = |t: &str| p("Standard", t);
    let body = format!(
        r#"<list style-name="L">{}</list><list style-name="L" continue-numbering="true">{}</list><list style-name="L" continue-numbering="true">{}</list>"#,
        item(&format!(
            "{}<list>{}{}</list>",
            text("a"),
            item(&text("b")),
            item(&text("c"))
        )),
        item(&format!("<list>{}</list>", item(&text("d")))),
        item(&text("e")),
    );
    let l = lines(Doc {
        auto: &auto,
        body: &body,
        ..Default::default()
    });
    let all: Vec<_> = l.iter().map(|l| l.3.as_str()).collect();
    assert_eq!(all, ["1. a", "1.1. b", "1.2. c", "1.3. d", "2. e"]);
}

#[test]
fn negative_section_margins_widen_the_text() {
    let auto = r#"<style name="S" family="section"><section-properties margin-left="-0.5cm" margin-right="1cm"/></style>"#;
    let body = format!(
        r#"<section style-name="S" name="s">{}</section>{}"#,
        p("Standard", "bölüm"),
        p("Standard", "dış")
    );
    let l = lines(Doc {
        auto,
        body: &body,
        ..Default::default()
    });
    assert!(
        near(find(&l, "bölüm").1, 14.2) && near(find(&l, "dış").1, 28.35),
        "{l:?}"
    );
}

#[test]
fn a_column_break_works_in_the_columns_of_a_page_style() {
    let auto = r#"<style name="Q" family="paragraph" master-page-name="Iki"/><style name="K" family="paragraph"><paragraph-properties break-before="column"/></style>"#;
    let l = pieces(Doc {
        auto,
        banner: (
            r#"</page-layout><page-layout name="q"><page-layout-properties page-width="15cm" page-height="15cm" margin="1cm"><columns column-count="2" column-gap="1cm"/></page-layout-properties>"#,
            r#"</master-page><master-page name="Iki" page-layout-name="q">"#,
        ),
        body: &(p("Q", "sol") + &p("K", "sağ")),
        ..Default::default()
    });
    let (a, b) = (find(&l, "sol"), find(&l, "sağ"));
    assert!(
        (a.0, b.0) == (1, 1) && near(a.2, b.2) && near(b.1, 226.77),
        "{l:?}"
    );
}

/// Sütun sonu yalnız sütunlu sayfada geçerlidir; paragrafın ardındaki de, tablonunki de.
#[test]
fn a_column_break_needs_columns() {
    let auto = r#"<style name="K" family="paragraph"><paragraph-properties break-before="column"/></style><style name="A" family="paragraph"><paragraph-properties break-after="column"/></style><style name="T" family="table"><table-properties break-before="column"/></style>"#;
    let table = r#"<table style-name="T"><table-row><table-cell><p>son</p></table-cell></table-row></table>"#;
    let run = |columns: &str, body: &str| {
        let xml = format!(
            r#"<office:document xmlns:office="o"><automatic-styles>{auto}<page-layout name="pm"><page-layout-properties page-width="15cm" page-height="15cm" margin="1cm">{columns}</page-layout-properties></page-layout></automatic-styles>
            <master-styles><master-page name="Standard" page-layout-name="pm"/></master-styles><body><text>{body}</text></body></office:document>"#
        );
        let l = shown(&to_docx(xml.as_bytes()).unwrap().data);
        let (a, b) = (find(&l, "ilk").clone(), find(&l, "son").clone());
        (a.0, b.0, near(a.1, b.1))
    };
    let two = r#"<columns column-count="2" column-gap="1cm"/>"#;
    for body in [
        p("", "ilk") + &p("K", "son"),
        p("A", "ilk") + &p("", "son"),
        p("", "ilk") + table,
    ] {
        assert_eq!(run("", &body), (1, 1, true), "{body}");
        assert_eq!(run(two, &body), (1, 1, false), "{body}");
    }
}

#[test]
fn an_address_longer_than_the_line_breaks_after_a_slash() {
    let body = p(
        "Standard",
        "https://www.ornek.gov.tr/uzun/adres/burada/devam/eden/bir/adres/daha/uzun/olsun/diye/ekler/var.html",
    );
    let l = lines(Doc {
        body: &body,
        ..Default::default()
    });
    assert_eq!(l.len(), 2, "{l:?}");
    assert!(
        l[0].3.ends_with("/daha/") && l[1].3 == "uzun/olsun/diye/ekler/var.html",
        "{l:?}"
    );
}

/// İşaretin yazı tipi satırı yükseltmez; ardındaki nokta yazılmaz.
#[test]
fn a_symbol_bullet_keeps_the_line_as_it_is() {
    let auto = r#"<list-style name="M"><list-level-style-bullet level="1" bullet-char="•" num-suffix="."><list-level-properties list-level-position-and-space-mode="label-alignment"><list-level-label-alignment label-followed-by="listtab" list-tab-stop-position="1.27cm" text-indent="-0.635cm" margin-left="1.27cm"/></list-level-properties><text-properties font-family="OpenSymbol"/></list-level-style-bullet></list-style>"#;
    let item = |t: &str| format!("<list-item>{}</list-item>", p("Standard", t));
    let body = format!(
        r#"<list style-name="M">{}{}</list>{}"#,
        item("madde"),
        item("ikinci"),
        p("Standard", "son")
    );
    let l = pieces(Doc {
        auto,
        body: &body,
        ..Default::default()
    });
    assert!(
        near(find(&l, "•").1, 46.35) && near(find(&l, "madde").1, 64.35),
        "{l:?}"
    );
    assert!(
        near(below(&l, "ikinci"), 13.8) && near(below(&l, "son"), 27.6),
        "{l:?}"
    );
    assert!(!l.iter().any(|l| l.3.trim() == "."), "{l:?}");
}

/// Aynı kenarlıklı paragraflar tek kutudadır; çizgisi olmayan yanın iç boşluğu da sayılır.
#[test]
fn boxes_of_like_paragraphs_join_and_padding_counts_without_a_line() {
    let auto = style("X", r##"padding="0.2cm" border="0.5pt solid #000000""##, "")
        + &style(
            "Y",
            r##"padding="0.3cm" border-top="0.5pt solid #000000" border-bottom="none" border-left="none" border-right="none""##,
            "",
        );
    let body = p("X", "bir")
        + &p("X", "iki")
        + &p("Standard", "dış")
        + &p("Y", "pay")
        + &p("Standard", "son");
    let l = lines(Doc {
        auto: &auto,
        body: &body,
        ..Default::default()
    });
    for (t, x, y) in [
        ("bir", 34.6, 6.15),
        ("iki", 34.6, 19.95),
        ("dış", 28.35, 39.9),
        ("pay", 36.9, 62.7),
        ("son", 28.35, 85.0),
    ] {
        assert!(
            near(find(&l, t).1, x) && near(below(&l, t), y),
            "{t}: {l:?}"
        );
    }
}

/// Üst bilgi sayfanın başında, alt bilgi sonunda geçerli olan bölümün adını gösterir.
#[test]
fn headers_show_the_chapter_of_their_page() {
    let hf = r#"<header-style><header-footer-properties min-height="1cm"/></header-style><footer-style><header-footer-properties min-height="1cm"/></footer-style>"#;
    let chapter = r#"<chapter display="name" outline-level="1">eski</chapter>"#;
    let auto =
        r#"<style name="N" family="paragraph"><paragraph-properties break-before="page"/></style>"#;
    let head = |t: &str| format!(r#"<h style-name="H" outline-level="1">{t}</h>"#);
    let body = p("Standard", "önce")
        + &head("Bir")
        + &p("N", "x")
        + &p("Standard", "x").repeat(8)
        + &head("İki")
        + &p("N", "y");
    let l = lines(Doc {
        auto,
        banner: (
            hf,
            &format!("<header><p>üst {chapter}</p></header><footer><p>alt {chapter}</p></footer>"),
        ),
        body: &body,
        ..Default::default()
    });
    let seen: Vec<_> = l
        .iter()
        .filter(|l| l.3.starts_with("üst") || l.3.starts_with("alt"))
        .map(|l| (l.0, l.3.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            (1, "üst Bir"),
            (1, "alt Bir"),
            (2, "üst Bir"),
            (2, "alt İki"),
            (3, "üst İki"),
            (3, "alt İki")
        ]
    );
}

/// Arapça ve İbranice belgelerde yön yalnız sayfada yazılıdır; paragraf, liste ve tablo ona uyar.
#[test]
fn text_lists_and_tables_follow_the_direction_of_the_page() {
    let auto = r#"<list-style name="L"><list-level-style-number level="1" num-format="1" num-suffix="."><list-level-properties list-level-position-and-space-mode="label-alignment"><list-level-label-alignment label-followed-by="listtab" list-tab-stop-position="1.27cm" text-indent="-0.635cm" margin-left="1.27cm"/></list-level-properties></list-level-style-number></list-style>
        <style name="T" family="table"><table-properties width="9cm" align="left" writing-mode="page"/></style><style name="TL" family="table"><table-properties width="9cm" align="left" writing-mode="lr-tb"/></style>
        <style name="C1" family="table-column"><table-column-properties column-width="6cm"/></style><style name="C2" family="table-column"><table-column-properties column-width="3cm"/></style>
        <style name="E" family="table-cell"><table-cell-properties padding-left="1cm"/></style>"#
        .to_owned()
        + &style("LR", r#"writing-mode="lr-tb""#, "");
    let table = |s: &str, a: &str, b: &str| {
        format!(
            r#"<table style-name="{s}"><table-column style-name="C1"/><table-column style-name="C2"/><table-row><table-cell style-name="E">{}</table-cell><table-cell>{}</table-cell></table-row></table>"#,
            p("LR", a),
            p("LR", b)
        )
    };
    let body = p("Standard", "düz")
        + &format!(
            r#"<list style-name="L"><list-item>{}</list-item></list>"#,
            p("Standard", "madde")
        )
        + &table("T", "bir", "iki")
        + &table("TL", "üç", "dört")
        + &p("LR", "son");
    let l = pieces(Doc {
        auto: &auto,
        paper: r#"writing-mode="rl-tb""#,
        body: &body,
        ..Default::default()
    });
    for (t, x) in [
        ("düz", 379.5),
        ("madde", 328.85),
        ("1", 372.9),
        ("bir", 113.9),
        ("iki", 28.45),
        ("üç", 56.8),
        ("dört", 198.1),
        ("son", 28.45),
    ] {
        assert!((find(&l, t).1 - x).abs() < 0.6, "{t}: {l:?}");
    }
}

#[test]
fn large_paper_keeps_its_size() {
    let doc = |w: &str, h: &str| {
        let xml = format!(
            r#"<office:document xmlns:office="o"><automatic-styles><page-layout name="pm"><page-layout-properties page-width="{w}" page-height="{h}" margin="0.2cm"/></page-layout></automatic-styles><master-styles><master-page name="Standard" page-layout-name="pm"/></master-styles><body><text><p>a</p></text></body></office:document>"#
        );
        let (doc, _) = compose(&to_docx(xml.as_bytes()).unwrap().data, &FONTS).unwrap();
        let size = doc.pages()[0].frame.size();
        (size.x.to_pt(), size.y.to_pt())
    };
    // A0, 2 metrelik pankart ve adres etiketi.
    for (w, h, want) in [
        ("84.1cm", "118.9cm", (2383.95, 3370.4)),
        ("200cm", "90cm", (5669.3, 2551.2)),
        ("2.4cm", "5.4cm", (68.05, 153.05)),
    ] {
        let got = doc(w, h);
        assert!(near(got.0, want.0) && near(got.1, want.1), "{w}: {got:?}");
    }
}

#[test]
fn page_numbers_can_name_another_page() {
    let n = |select: &str, by: i32| {
        format!(r#"<page-number select-page="{select}" page-adjust="{by}">x</page-number>"#)
    };
    let line = || {
        format!(
            "[{}|{}|{}|{}]",
            n("previous", 0),
            n("current", 0),
            n("next", 0),
            n("current", -1)
        )
    };
    let auto = style("B", r#"break-before="page""#, "");
    let body = p("Standard", &line()) + &p("B", &line());
    let l = lines(Doc {
        auto: &auto,
        body: &body,
        ..Default::default()
    });
    // Son sayfadan sonrası yoktur.
    let texts: Vec<&str> = l.iter().map(|l| l.3.as_str()).collect();
    assert_eq!(texts, ["[0|1|2|0]", "[1|2||1]"]);
}

/// Sayfa numarasını baştan başlatan bölümün ilk sayfasında da üst bilgi doğru numarayı gösterir.
/// Sayfaya gönderme, o sayfanın numarası Romen rakamıyla yazılsa da düz sayıdır.
#[test]
fn restarted_page_numbers_reach_the_header_and_references_stay_plain() {
    let layout = |n: &str, form: &str| {
        format!(
            r#"<page-layout name="{n}"><page-layout-properties page-width="15cm" page-height="15cm" margin="1cm" num-format="{form}"/><header-style><header-footer-properties min-height="1cm"/></header-style></page-layout>"#
        )
    };
    let head = r#"<header><p>ust <page-number select-page="current">x</page-number>|<page-number select-page="previous">x</page-number></p></header>"#;
    let page =
        |n: &str| format!(r#"<master-page name="{n}" page-layout-name="{n}">{head}</master-page>"#);
    let new_page = |n: &str, master: &str, number: u32| {
        format!(
            r#"<style name="{n}" family="paragraph" master-page-name="{master}"><paragraph-properties page-number="{number}"/></style>"#
        )
    };
    let refer = r#"<bookmark-ref reference-format="page" ref-name="yer">x</bookmark-ref>"#;
    let body = p("Standard", &format!("gonder {refer}"))
        + &p("R", "romen")
        + &p("B", r#"<bookmark name="yer"/>hedef"#)
        + &p("S", "son");
    let xml = format!(
        r#"<office:document xmlns:office="o"><styles><default-style family="paragraph"><text-properties font-family="Liberation Serif" font-size="12pt"/></default-style><style name="Standard" family="paragraph"/></styles>
        <automatic-styles>{}{}{}{}{}</automatic-styles>
        <master-styles>{}{}</master-styles><body><text>{body}</text></body></office:document>"#,
        layout("Standard", "1"),
        layout("Romen", "I"),
        new_page("R", "Romen", 5),
        r#"<style name="B" family="paragraph"><paragraph-properties break-before="page"/></style>"#,
        new_page("S", "Standard", 1),
        page("Standard"),
        page("Romen"),
    );
    let l = shown(&to_docx(xml.as_bytes()).unwrap().data);
    let on = |page: usize, t: &str| {
        let line: String = l
            .iter()
            .filter(|x| x.0 == page && (x.2 - find(&l, t).2).abs() < 0.1)
            .map(|x| x.3.as_str())
            .collect();
        line
    };
    let heads = [1, 2, 3, 4].map(|page| on(page, "ust"));
    assert_eq!(
        heads,
        ["ust 1|0", "ust V|IV", "ust VI|V", "ust 1|0"],
        "{l:?}"
    );
    assert_eq!(on(1, "gonder"), "gonder 6");
}

/// Notu sayfaya sığmayan satır yerinde kalır, notu sonraki sayfada başlar; paragrafın satırı ise notuyla
/// birlikte sonraki sayfaya geçer.
#[test]
fn a_footnote_waits_for_its_row_but_goes_with_its_line() {
    // 13,8 puntoluk 26 satır sığar, altında 10 punto kalır.
    let text = |i: usize| {
        let note = r#"<note note-class="footnote"><note-citation>1</note-citation><note-body><p>altnot</p></note-body></note>"#;
        p(
            "Standard",
            &format!("satir{i}.{}", if i == 25 { note } else { "" }),
        )
    };
    let rows: String = (0..30)
        .map(|i| {
            format!(
                "<table-row><table-cell>{}</table-cell></table-row>",
                text(i)
            )
        })
        .collect();
    for (body, page) in [
        (format!("<table><table-column/>{rows}</table>"), 1),
        ((0..30).map(text).collect(), 2),
    ] {
        let l = lines(Doc {
            body: &body,
            ..Default::default()
        });
        assert_eq!((find(&l, "satir24.").0, find(&l, "satir25.").0), (1, page));
        assert_eq!(find(&l, "altnot").0, 2);
    }
}

/// Paragrafının üstünde duran nesne önündeki yazıyı örtmez, o yazı da yanından akar. Çapası bu yüzden
/// sayfada kalamıyorsa ikisi birlikte sonraki sayfaya geçer.
#[test]
fn text_before_the_anchor_flows_around_an_object_too() {
    let shown = |from: &str, y: &str, height: u32, text: &str, count: usize| {
        let auto = format!(
            r#"<style name="G" family="graphic"><graphic-properties wrap="parallel" vertical-pos="from-top" vertical-rel="{from}" horizontal-pos="from-left" horizontal-rel="paragraph" padding="0cm" border="none"/></style>"#
        );
        let object = format!(
            r#"<frame style-name="G" anchor-type="char" x="0cm" y="{y}" width="100pt" height="{height}pt"><text-box><p>kutu</p></text-box></frame>"#
        );
        let before: String = (0..count)
            .map(|i| p("Standard", &format!("satir{i}. {text}")))
            .collect();
        lines(Doc {
            auto: &auto,
            body: &(before + &p("Standard", &format!("{object}capa"))),
            ..Default::default()
        })
    };
    // Nesne dördüncü satırın ortasında başlar, çapanın üstünde biter.
    let l = shown("paragraph", "-60pt", 60, "", 8);
    for i in 0..8 {
        let at = find(&l, &format!("satir{i}."));
        let x = if i < 3 { 28.35 } else { 128.35 };
        assert!(
            near(at.1, x) && near(at.2, 39.55 + 13.8 * f64::from(i)),
            "{i} {l:?}"
        );
    }
    assert!(near(find(&l, "capa").1, 28.35));
    // Yazı yanına sığarken iki katı satır tutar; çapaya yer kalmaz.
    let l = shown("page-content", "0cm", 360, &"kelime ".repeat(8), 14);
    for i in 0..14 {
        let at = find(&l, &format!("satir{i}."));
        assert!(at.0 == 1 && near(at.1, 28.35), "{i} {l:?}");
    }
    assert_eq!((find(&l, "kutu").0, find(&l, "capa").0), (2, 2), "{l:?}");
}

/// Boyu kesin satırın sığmayan yazısı alttaki satırın üstüne basılmaz, satırın kenarında kesilir ve bu
/// söylenir. Satırdaki yüzen nesne kesilmez.
#[test]
fn a_row_of_fixed_height_cuts_its_text_but_not_its_objects() {
    let auto = r##"<style name="T" family="table"><table-properties width="10cm"/></style>
        <style name="C" family="table-column"><table-column-properties column-width="10cm"/></style>
        <style name="R" family="table-row"><table-row-properties row-height="24pt"/></style>
        <style name="M" family="table-row"><table-row-properties min-row-height="24pt"/></style>
        <style name="G" family="graphic"><graphic-properties wrap="run-through" run-through="foreground" vertical-pos="from-top" vertical-rel="paragraph" horizontal-pos="from-left" horizontal-rel="paragraph" fill="solid" fill-color="#ff0000" padding="0cm" border="none"/></style>"##;
    let object = r#"<frame style-name="G" anchor-type="paragraph" x="4cm" y="0cm" width="60pt" height="60pt"><text-box/></frame>"#;
    let table = |row: &str, lines: usize| {
        let text: String = (1..lines)
            .map(|i| p("Standard", &format!("satir{i}")))
            .collect();
        let xml = format!(
            r#"<office:document xmlns:office="o"><styles><default-style family="paragraph"><text-properties font-family="Liberation Serif" font-size="12pt"/></default-style><style name="Standard" family="paragraph"/></styles>
            <automatic-styles>{auto}</automatic-styles><body><text><table style-name="T"><table-column style-name="C"/>
            <table-row style-name="{row}"><table-cell>{}{text}</table-cell></table-row></table>{}</text></body></office:document>"#,
            p("Standard", &format!("{object}satir0")),
            p("Standard", "son")
        );
        let (doc, warnings) = compose(&to_docx(xml.as_bytes()).unwrap().data, &FONTS).unwrap();
        let (text, objects) = seen::uncut(&doc);
        assert!((objects[0] - 60.0).abs() < 0.1, "{row} {lines} {objects:?}");
        let hidden = warnings.contains(&crate::Warning::HiddenContent);
        assert!(text.iter().any(|t| t == "son"));
        (
            text.iter().filter(|t| t.starts_with("satir")).count(),
            hidden,
        )
    };
    assert_eq!(table("R", 1), (1, false));
    assert_eq!(table("R", 4), (2, true));
    assert_eq!(table("M", 4), (4, false));
}

/// Kapak sayfası kendi biçemiyle, sonraki sayfaların üst ve alt bilgisinden etkilenmeden dizilir.
#[test]
fn a_cover_page_and_the_pages_after_it_keep_their_own_headers() {
    let layout = |n: &str, foot: &str| {
        format!(
            r#"<page-layout name="{n}"><page-layout-properties page-width="15cm" page-height="15cm" margin="1cm"/><header-style><header-footer-properties min-height="1cm"/></header-style><footer-style><header-footer-properties min-height="{foot}"/></footer-style></page-layout>"#
        )
    };
    let page = |n: &str, next: &str, inside: &str| {
        format!(r#"<master-page name="{n}" page-layout-name="{n}" {next}>{inside}</master-page>"#)
    };
    let new_page = |n: &str, attrs: &str| {
        format!(
            r#"<style name="{n}" family="paragraph" {attrs}><paragraph-properties break-before="page"/></style>"#
        )
    };
    let body = p("K", "kapak")
        + &p("U", "dipte")
        + &p("S", "ikinci")
        + &p("S", "üçüncü <soft-page-break/>")
        + &p("S", "son");
    let xml = format!(
        r#"<office:document xmlns:office="o"><styles><default-style family="paragraph"><text-properties font-family="Liberation Serif" font-size="12pt"/></default-style></styles>
        <automatic-styles>{}{}{}{}{}<style name="U" family="paragraph"><paragraph-properties margin-top="10.8cm"/></style></automatic-styles>
        <master-styles>{}{}{}</master-styles><body><text use-soft-page-breaks="true">{body}</text></body></office:document>"#,
        layout("Kapak", "0cm"),
        layout("Boş", "3cm"),
        layout("Sürekli", "3cm"),
        new_page("K", r#"master-page-name="Kapak""#),
        new_page("S", ""),
        page(
            "Kapak",
            r#"next-style-name="Boş""#,
            "<header><p>antet</p></header>"
        ),
        page("Boş", r#"next-style-name="Sürekli""#, ""),
        page(
            "Sürekli",
            "",
            "<header><p>üstte</p></header><footer><p>altta</p></footer>"
        ),
    );
    let l = shown(&to_docx(xml.as_bytes()).unwrap().data);
    let on = |t: &str| -> Vec<usize> {
        let of = l.iter().filter(|l| l.3.contains(t));
        of.map(|l| l.0).collect()
    };
    // Sonraki sayfanın 3 cm'lik alt bilgisi kapaktaki son satırı itmez.
    assert_eq!((on("kapak"), on("dipte")), (vec![1], vec![1]));
    // Kapağın anteti, üst bilgisi olmayan ikinci sayfaya geçmez.
    assert_eq!((on("antet"), on("ikinci")), (vec![1], vec![2]));
    assert_eq!((on("üstte"), on("altta")), (vec![3, 4], vec![3, 4]));
}

/// Sonraki sayfa biçemi daha geniş; belge tek sayfada bitince tablo ilk sayfanın kâğıdına göredir.
#[test]
fn a_table_is_as_wide_as_the_paper_the_section_gets() {
    let layout = |n: &str, width: &str| {
        format!(
            r#"<page-layout name="{n}"><page-layout-properties page-width="{width}" page-height="15cm" margin="1cm"/></page-layout>"#
        )
    };
    let run = |body: &str| {
        let xml = format!(
            r#"<office:document xmlns:office="o"><styles><default-style family="paragraph"><text-properties font-family="Liberation Serif" font-size="12pt"/></default-style></styles>
            <automatic-styles>{}{}</automatic-styles>
            <master-styles><master-page name="Standard" page-layout-name="dar" next-style-name="S"/><master-page name="S" page-layout-name="genis"/></master-styles><body><text>{body}</text></body></office:document>"#,
            layout("dar", "15cm"),
            layout("genis", "25cm"),
        );
        shown(&to_docx(xml.as_bytes()).unwrap().data)
    };
    let table = "<table><table-column/><table-column/><table-row><table-cell><p>sol</p></table-cell><table-cell><p>sag</p></table-cell></table-row></table>";
    // Uzun belgede bütün sayfalar sonraki biçemin kâğıdındadır.
    let long = p("", &"kelime ".repeat(400));
    for (body, x) in [(table.to_owned(), 212.6), (format!("{table}{long}"), 354.3)] {
        let l = run(&body);
        assert!(near(find(&l, "sag").1, x), "{x}: {l:?}");
    }
}

/// Paragrafa bağlı, 0,1 cm iç boşluklu çerçeve; ölçüler cm. Boyu 0 ise içeriğiyle büyür.
fn frame(name: &str, x: f64, [w, h]: [f64; 2], next: &str, body: &str) -> String {
    let height = if h > 0.0 {
        format!(r#"height="{h}cm""#)
    } else {
        String::new()
    };
    format!(
        r#"<frame style-name="{}" name="{name}" anchor-type="paragraph" x="{x}cm" y="0cm" width="{w}cm" {height}><text-box min-height="1cm" chain-next-name="{next}">{body}</text-box></frame>"#,
        &name[..1]
    )
}

fn frame_styles() -> String {
    ["F", "K"]
        .map(|name| {
            let columns = if name == "K" {
                r#"<columns column-count="2" column-gap="0.5cm"/>"#
            } else {
                ""
            };
            format!(
                r#"<style name="{name}" family="graphic" parent-style-name="Frame"><graphic-properties margin="0cm" padding="0.1cm" wrap="none" vertical-pos="from-top" vertical-rel="paragraph" horizontal-pos="from-left" horizontal-rel="paragraph">{columns}</graphic-properties></style>"#
            )
        })
        .concat()
}

#[test]
fn text_flows_from_one_linked_frame_to_the_next() {
    let list = |name: &str, n: usize| -> String {
        (0..n)
            .map(|i| p("Standard", &format!("{name} {i}")))
            .collect()
    };
    let words: Vec<String> = (0..40).map(|i| format!("w{i}")).collect();
    let text = list("satir", 6) + &p("Standard", &words.join(" ")) + &list("son", 5);
    let empty = p("Standard", "");
    // Son çerçeve belgede ortadakinden önce de durabilir; bağlı çerçevenin boyu en az boyudur.
    let body = p(
        "Standard",
        &(frame("F1", 0.0, [5.0, 2.5], "F2", &text)
            + &frame("F3", 9.0, [5.0, 0.0], "", &empty)
            + &frame("F2", 5.0, [5.0, 0.0], "F3", &empty)),
    );
    let auto = frame_styles();
    let l = lines(Doc {
        auto: &auto,
        body: &body,
        settings: ALL,
        ..Default::default()
    });
    // Her çerçevenin ilk satırı aynı yerdedir; kutudan çıkan satır yoktur.
    for (t, x, y) in [
        ("satir 0", 31.2, 0.0),
        ("satir 3", 31.2, 41.4),
        ("satir 4", 172.9, 0.0),
        ("satir 5", 286.3, 0.0),
        ("w0 ", 286.3, 13.8),
        ("w38", 286.3, 110.4),
        ("son 4", 286.3, 179.4),
    ] {
        let line = find(&l, t);
        assert!(
            near(line.1, x) && near(below(&l, t), y + 2.83),
            "{t}: {l:?}"
        );
    }
    assert_eq!(l.iter().filter(|l| l.3.contains("satir 0")).count(), 1);
}

#[test]
fn text_that_does_not_fit_into_a_frame_is_neither_piled_up_nor_written() {
    let row = |i: usize| {
        format!(
            "<table-row><table-cell>{}</table-cell></table-row>",
            p("Standard", &format!("hucre{i}-"))
        )
    };
    let rows: String = (0..14).map(row).collect();
    let auto = frame_styles();
    let run = |frame: String| {
        lines(Doc {
            auto: &auto,
            body: &(p("Standard", &frame) + &p("Standard", "govde")),
            settings: ALL,
            ..Default::default()
        })
    };
    // Boyu sabit çerçeve: altıncı satır yarım görünür, ardındakiler hiç.
    let table = format!("<table>{rows}</table>");
    let l = run(frame("F1", 0.0, [5.0, 3.0], "", &table));
    let seen: Vec<&Line> = l.iter().filter(|l| l.3.contains("hucre")).collect();
    assert_eq!(seen.len(), 6, "{l:?}");
    for (i, line) in seen.iter().enumerate() {
        assert!(near(line.2 - seen[0].2, 13.8 * i as f64), "{l:?}");
    }
    // Sütunlu çerçeve: boyu sabitse önce ilk sütun dolar, değilse sütunlar eşittir.
    let list: String = (0..14)
        .map(|i| p("Standard", &format!("satir{i}-")))
        .collect();
    let l = run(frame("K1", 0.0, [9.0, 3.0], "", &list));
    assert!(near(find(&l, "satir0-").1, 31.2) && near(find(&l, "satir4-").1, 31.2));
    assert!(near(find(&l, "satir5-").1, 163.0), "{l:?}");
    assert!(l.iter().all(|l| !l.3.contains("satir12-")), "{l:?}");
    let l = run(frame("K1", 0.0, [9.0, 0.0], "", &list));
    assert!(near(find(&l, "satir7-").1, 163.0), "{l:?}");
    assert!(near(find(&l, "satir7-").2, find(&l, "satir0-").2), "{l:?}");
}

/// Alta dayanan kutu içeriğiyle yukarı doğru büyür; en az boyuna göre konsaydı kâğıttan taşardı.
#[test]
fn a_growing_frame_at_the_bottom_of_the_page_grows_upward() {
    let run = |pos: &str| {
        let auto = format!(
            r#"<style name="F" family="graphic" parent-style-name="Frame"><graphic-properties padding="0cm" wrap="none" vertical-pos="{pos}" vertical-rel="page-content" horizontal-pos="left" horizontal-rel="paragraph"/></style>"#
        );
        let text: String = (0..5)
            .map(|i| p("Standard", &format!("satir{i}")))
            .collect();
        let body = p(
            "Standard",
            &(frame("F1", 0.0, [5.0, 0.0], "", &text) + "govde"),
        );
        lines(Doc {
            auto: &auto,
            body: &body,
            settings: ALL,
            ..Default::default()
        })
    };
    // Yazı alanı 1 ile 14 cm arasında, kutu 5 satır.
    for (pos, last) in [("bottom", 368.5 - 13.8), ("middle", 184.25 + 1.5 * 13.8)] {
        let l = run(pos);
        assert!(near(below(&l, "satir4"), last), "{pos} {last}: {l:?}");
        assert!(near(below(&l, "govde"), 0.0), "{l:?}");
    }
}

/// Gömme baş harf paragrafın satırlarından yüksek olmaz.
#[test]
fn a_drop_cap_is_not_higher_than_its_paragraph() {
    let auto = r#"<style name="B" family="paragraph" parent-style-name="Standard"><paragraph-properties><drop-cap lines="4" length="1"/></paragraph-properties></style>"#;
    let long = "Ankara ".repeat(60);
    let body = p("B", "Bursa") + &p("B", "Kars") + &p("B", &long) + &p("Standard", "son");
    let l = lines(Doc {
        auto,
        body: &body,
        settings: ALL,
        ..Default::default()
    });
    // Tek satırlık paragrafta harf büyümez, uzununda büyür.
    assert!(near(below(&l, "Bursa"), 0.0) && near(below(&l, "Kars"), 13.8));
    assert!(near(below(&l, "nkara"), 27.6), "{l:?}");
    assert!(l.iter().any(|l| l.3 == "A"), "{l:?}");
}

/// Belge tabloyla başlıyorsa sayfaya tutturulmuş kutu yine ilk sayfada, tablonun yanındadır.
#[test]
fn a_frame_on_the_page_does_not_wait_for_the_end_of_a_table() {
    let auto = r#"<style name="F" family="graphic" parent-style-name="Frame"><graphic-properties padding="0cm" wrap="none" vertical-pos="top" vertical-rel="page-content" horizontal-pos="left" horizontal-rel="page-content"/></style>"#;
    let row = |i: usize| {
        format!(
            "<table-row><table-cell>{}</table-cell></table-row>",
            p("Standard", &format!("hucre{i}-"))
        )
    };
    let rows: String = (0..40).map(row).collect();
    let kutu = r#"<frame style-name="F" anchor-type="page" anchor-page-number="1" width="5cm" height="2cm"><text-box><p>kutu</p></text-box></frame>"#;
    let l = lines(Doc {
        auto,
        body: &format!("{kutu}<table>{rows}</table>{}", p("Standard", "son")),
        settings: ALL,
        ..Default::default()
    });
    assert_eq!(find(&l, "kutu").0, 1, "{l:?}");
    assert!(below(&l, "hucre0-") > 56.0, "{l:?}");
    assert_eq!(find(&l, "son").0, 2, "{l:?}");
}

/// Sayfadan yüksek kutunun içindeki tablonun satırları üst üste binmez, kaybolmaz.
#[test]
fn a_table_in_a_box_higher_than_the_page_keeps_its_rows() {
    let auto = frame_styles();
    let cell = |inside: &str| format!("<table-row><table-cell>{inside}</table-cell></table-row>");
    let text = |name: &str, n: usize| -> String {
        (0..n)
            .map(|i| p("Standard", &format!("{name}{i}-")))
            .collect()
    };
    let rows = cell(&text("a", 12)) + &cell(&text("b", 12)) + &cell(&text("c", 12));
    let body = frame(
        "F1",
        0.0,
        [5.0, 0.0],
        "",
        &format!("<table>{}</table>", cell(&format!("<table>{rows}</table>"))),
    );
    let l = lines(Doc {
        auto: &auto,
        body: &p("Standard", &(body + "govde")),
        settings: ALL,
        ..Default::default()
    });
    let top = find(&l, "a0-").2;
    for (i, name) in ["a0-", "a11-", "b0-", "b11-", "c0-", "c11-"]
        .iter()
        .enumerate()
    {
        let line = [0, 11, 12, 23, 24, 35][i];
        assert!(
            near(find(&l, name).2 - top, 13.8 * f64::from(line)),
            "{name}: {l:?}"
        );
    }
}

#[test]
fn undeclared_prefixes_odd_bodies_and_unknown_numbers_do_not_fail_the_document() {
    let list = |format: &str| {
        format!(
            r#"<automatic-styles><list-style name="N"><list-level-style-number level="1" num-format="{format}" num-suffix="."><list-level-properties list-level-position-and-space-mode="label-alignment"><list-level-label-alignment label-followed-by="space"/></list-level-properties></list-level-style-number></list-style></automatic-styles>"#
        )
    };
    let items = r#"<text:list style-name="N"><text:list-item><text:p>bir</text:p></text:list-item><text:list-item><text:p>iki</text:p></text:list-item></text:list>"#;
    // `text:` ve `xlink:` önekleri bildirilmemiş; gövde öğesinin adı da bilinmiyor.
    let run = |format: &str, body: &str| {
        let xml = format!(
            r##"<?xml version="1.0"?><!-- <x:y> --><office:document xmlns:office="o">{}<office:body><office:{body}>{items}<text:p><text:a xlink:href="#a">bag</text:a></text:p></office:{body}></office:body></office:document>"##,
            list(format)
        );
        to_docx(xml.as_bytes()).map(|d| shown(&d.data))
    };
    for (format, first) in [
        ("1", "1."),
        ("?, ??, ???, ...", "1."),
        ("𐳺, 𐳺𐳺, 𐳺𐳺𐳺, ...", "𐳺"),
    ] {
        for body in ["text", "texture-mode"] {
            let l = run(format, body).unwrap();
            assert!(find(&l, "iki").0 == 1 && find(&l, "bag").0 == 1, "{l:?}");
            assert!(l.iter().any(|l| l.3.starts_with(first)), "{format}: {l:?}");
        }
    }
    assert!(run("1", "spreadsheet").is_err());
}
