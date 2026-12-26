//! Word'ün düzen kuralları: satır kırma, aralıklar, yanından yazı akan nesneler, notlar.

use std::io::{Cursor, Write};
use std::sync::LazyLock;

use typst::layout::{Frame, FrameItem, Point};
use typst::visualize::Geometry;

use super::compose;
use crate::typeset::PagedDocument;
use crate::Fonts;

static FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::bundled);

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;

/// Sayfa (1'den), x, taban çizgisi ve yazı.
type Line = (usize, f64, f64, String);

#[derive(Default)]
struct Parts<'a> {
    body: &'a str,
    /// 0: yeni kip (15).
    compat: u32,
    numbering: &'a str,
    footnotes: &'a str,
    endnotes: &'a str,
    styles: &'a str,
    /// Belgeyi Word kaydetmiş.
    from_word: bool,
    /// Üst ve alt bilgi dosyaları; belgede `h1`, `h2`… diye çağrılır.
    banners: &'a [&'a str],
    settings: &'a str,
    /// `w:compat` içindeki eski ayarlar.
    flags: &'a str,
    theme: &'a str,
}

/// 400 punto genişlikte, 400 punto yükseklikte yazı alanı; Times 10, satır yüksekliği 11,5.
fn made(p: Parts) -> (PagedDocument, Vec<crate::Warning>) {
    let rel = |id: &str, kind: &str, to: &str| {
        format!(r#"<Relationship Id="{id}" Type="http://x/{kind}" Target="{to}"/>"#)
    };
    let parts = [
        (
            "_rels/.rels",
            format!(
                "<Relationships>{}</Relationships>",
                rel("a", "officeDocument", "word/document.xml")
            ),
        ),
        (
            "word/_rels/document.xml.rels",
            format!(
                "<Relationships>{}{}{}{}{}{}{}</Relationships>",
                rel("m", "theme", "theme.xml"),
                rel("s", "settings", "settings.xml"),
                rel("t", "styles", "styles.xml"),
                rel("n", "numbering", "numbering.xml"),
                rel("f", "footnotes", "footnotes.xml"),
                rel("e", "endnotes", "endnotes.xml"),
                (1..=p.banners.len())
                    .map(|i| rel(&format!("h{i}"), "header", &format!("h{i}.xml")))
                    .collect::<String>(),
            ),
        ),
        (
            "word/settings.xml",
            format!(
                r#"<w:settings {NS}>{}<w:compat>{}<w:compatSetting w:name="compatibilityMode" w:val="{}"/></w:compat></w:settings>"#,
                p.settings,
                p.flags,
                if p.compat == 0 { 15 } else { p.compat }
            ),
        ),
        ("word/theme.xml", format!("<theme>{}</theme>", p.theme)),
        (
            "word/styles.xml",
            format!("<w:styles {NS}>{}</w:styles>", p.styles),
        ),
        (
            "docProps/app.xml",
            format!(
                "<Properties><Application>{}</Application></Properties>",
                if p.from_word {
                    "Microsoft Office Word"
                } else {
                    "x"
                }
            ),
        ),
        (
            "word/numbering.xml",
            format!("<w:numbering {NS}>{}</w:numbering>", p.numbering),
        ),
        (
            "word/footnotes.xml",
            format!("<w:footnotes {NS}>{}</w:footnotes>", p.footnotes),
        ),
        (
            "word/endnotes.xml",
            format!("<w:endnotes {NS}>{}</w:endnotes>", p.endnotes),
        ),
        (
            "word/document.xml",
            format!(
                r#"<w:document {NS}><w:body>{}<w:sectPr><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/></w:sectPr></w:body></w:document>"#,
                p.body
            ),
        ),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    let extra = p.banners.iter().enumerate().map(|(i, t)| {
        let name = format!("word/h{}.xml", i + 1);
        (name, format!("<w:hdr {NS}>{t}</w:hdr>"))
    });
    for (n, t) in parts
        .into_iter()
        .map(|(n, t)| (n.to_owned(), t))
        .chain(extra)
    {
        z.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    let data = z.finish().unwrap().into_inner();
    compose(&data, &FONTS).unwrap()
}

fn pages(p: Parts) -> PagedDocument {
    made(p).0
}

/// Yazı parçaları.
fn pieces(p: Parts) -> Vec<Line> {
    pieces_of(&pages(p))
}

fn pieces_of(doc: &PagedDocument) -> Vec<Line> {
    fn walk(f: &Frame, at: Point, page: usize, out: &mut Vec<Line>) {
        for (pos, item) in f.items() {
            let pos = at + *pos;
            match item {
                FrameItem::Group(g) => walk(&g.frame, pos, page, out),
                FrameItem::Text(t) => {
                    out.push((page, pos.x.to_pt(), pos.y.to_pt(), t.text.to_string()))
                }
                _ => {}
            }
        }
    }
    let mut out = vec![];
    for (i, p) in doc.pages().iter().enumerate() {
        walk(&p.frame, Point::zero(), i + 1, &mut out);
    }
    out
}

/// Satırlar: aynı satırdaki parçalar birleştirilir.
fn lines(p: Parts) -> Vec<Line> {
    text_lines(&pages(p))
}

fn text_lines(doc: &PagedDocument) -> Vec<Line> {
    let mut out: Vec<Line> = vec![];
    for (p, x, y, t) in pieces_of(doc) {
        let t = t.replace('\u{200b}', "");
        match out.last_mut() {
            Some(l) if l.0 == p && (l.2 - y).abs() < 0.1 && l.1 <= x => l.3 += &t,
            _ => out.push((p, x, y, t)),
        }
    }
    out.retain(|l| !l.3.trim().is_empty());
    out
}

fn body(xml: &str) -> Vec<Line> {
    lines(Parts {
        body: xml,
        ..Default::default()
    })
}

fn p(ppr: &str, text: &str) -> String {
    format!(r#"<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

fn find<'a>(l: &'a [Line], text: &str) -> &'a Line {
    l.iter()
        .find(|l| l.3.contains(text))
        .unwrap_or_else(|| panic!("{text:?} yok: {l:?}"))
}

/// Yaslı satıra bir sözcük daha sığsın diye boşluklar en çok dörtte bir sıkışır; yalnız yeni kipte.
#[test]
fn justified_lines_squeeze_one_more_word_in() {
    let words = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj";
    let full = FONTS.width("Liberation Serif", false, words) * 10.0;
    let space = FONTS.width("Liberation Serif", false, " ") * 10.0;
    let text = |over: f64| {
        // Satır, dokuz boşluğun `over` katı kadar dar.
        let right = ((400.0 - full + 9.0 * space * over) * 20.0) as i64;
        p(
            &format!(r#"<w:ind w:right="{right}"/><w:jc w:val="both"/>"#),
            &format!("{words} kkkk"),
        )
    };
    let first = |over: f64, compat: u32| {
        lines(Parts {
            body: &text(over),
            compat,
            ..Default::default()
        })[0]
            .3
            .clone()
    };
    assert!(first(0.2, 15).contains("jjjj"), "%20 sıkıştırılır");
    assert!(!first(0.3, 15).contains("jjjj"), "%30 çok fazla");
    assert!(!first(0.2, 14).contains("jjjj"), "eski kipte sıkışmaz");
}

#[test]
fn a_word_wider_than_the_line_is_broken() {
    let long = "x".repeat(300);
    let l = body(&p("", &format!("once {long} son")));
    assert_eq!(l[0].3.trim(), "once", "uzun sözcük kendi satırında başlar");
    assert!(l.len() >= 4, "{l:?}");
    let all: String = l.iter().map(|l| l.3.trim()).collect();
    let count = all.matches('x').count();
    assert_eq!(
        count,
        300,
        "harf kaybolmaz: {:?}",
        l.iter()
            .map(|l| (l.0, l.1, l.2, l.3.len()))
            .collect::<Vec<_>>()
    );
    assert!(all.ends_with("son"));
}

#[test]
fn slashes_do_not_break_and_hyphens_do() {
    let pad = "m".repeat(46);
    let l = body(&p("", &format!("{pad} alfa/beta/gama/delta")));
    assert!(l[1].3.starts_with("alfa/beta"), "{l:?}");
    let l = body(&p("", &format!("{pad} 1997-05-12-1998-06-13")));
    assert!(l[0].3.ends_with('-'), "{l:?}");
}

/// Harf çiftleri ancak belge isterse sıkışır.
#[test]
fn kerning_is_off_unless_asked_for() {
    let run = |rpr: &str| {
        let l = body(&format!(
            r#"<w:p><w:r><w:rPr>{rpr}</w:rPr><w:t>AVAVAVAVAV</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>son</w:t></w:r></w:p>"#
        ));
        l
    };
    let width = |l: &[Line]| l.len();
    // İki koşuda da tek satır; asıl denetim genişliktedir.
    assert_eq!(width(&run("")), 1);
    let plain = FONTS.width("Liberation Serif", false, "AVAVAVAVAV") * 10.0;
    let tab = |rpr: &str| {
        let l = body(&format!(
            r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:rPr>{rpr}</w:rPr><w:t>AVAVAVAVAV</w:t></w:r></w:p>"#
        ));
        450.0 - l[0].1
    };
    assert!((tab("") - plain).abs() < 0.05);
    assert!(tab(r#"<w:kern w:val="2"/>"#) < plain - 3.0);
}

/// Motor (typst 0.15.1) sağdan sola yazıda kerning kapalıyken çöküyordu.
#[test]
fn right_to_left_text_with_missing_glyphs_does_not_panic() {
    for t in [
        "ab\u{10926}cd",
        "\u{5e2}\u{5d5}\u{5dc}\u{5dd} \u{263a} \u{5e9}\u{5dc}\u{5d5}\u{5dd}",
        "\u{200f}\u{e123}\u{e124}",
    ] {
        body(&p("", t));
        body(&p("<w:bidi/>", t));
    }
    // Kırılmadan süren karışık yazı: bilgisayarın yazı tiplerinden alınan harflerin sırası bozulunca
    // satıra bölünürken çöküyordu.
    let long: String = ('\u{4e8}'..'\u{6dc}').collect();
    let l = body(&p("", &long));
    assert!(l.len() > 3, "{l:?}");
}

/// Satır aralığının payı sayfanın altından taşabilir: 400 puntoya 2 kat aralıkla 17 satır düşer
/// (16 × 23 + 11,5), 18. satır yeni sayfadadır.
#[test]
fn extra_line_spacing_may_hang_below_the_page() {
    let sp = r#"<w:widowControl w:val="0"/><w:spacing w:line="480" w:lineRule="auto"/>"#;
    let text: String = (0..20).map(|i| p(sp, &format!("satir{i:02}"))).collect();
    let l = body(&text);
    assert_eq!(find(&l, "satir16").0, 1);
    assert_eq!(find(&l, "satir17").0, 2);
}

#[test]
fn space_before_is_dropped_after_a_page_break() {
    let sp = r#"<w:spacing w:before="720"/>"#;
    let br = r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#;
    let l = body(&format!(
        "{}{br}{}{}",
        p(sp, "bir"),
        p(sp, "iki"),
        p(sp, "uc")
    ));
    let (a, b, c) = (find(&l, "bir"), find(&l, "iki"), find(&l, "uc"));
    assert_eq!((a.0, b.0, c.0), (1, 2, 2));
    assert!(
        (a.2 - b.2 - 36.0).abs() < 0.1,
        "belgenin başında kalır, sayfa sonundan sonra yutulur"
    );
    assert!((c.2 - b.2 - 11.5 - 36.0).abs() < 0.2);
}

#[test]
fn an_empty_section_break_after_a_page_break_adds_no_page() {
    let l = body(
        r#"<w:p><w:r><w:t>bir</w:t><w:br w:type="page"/></w:r></w:p>
        <w:p><w:pPr><w:sectPr><w:pgSz w:w="10000" w:h="10000"/></w:sectPr></w:pPr></w:p>
        <w:p><w:r><w:t>iki</w:t></w:r></w:p>"#,
    );
    assert_eq!(find(&l, "iki").0, 2);
}

fn floating(pr: &str, rows: usize, height: u32) -> String {
    let row = |i: usize| {
        format!(
            r#"<w:tr><w:trPr><w:trHeight w:val="{height}"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>{}</w:tc></w:tr>"#,
            p("", &format!("hucre{i}"))
        )
    };
    format!(
        r#"<w:tbl><w:tblPr><w:tblpPr {pr}/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>{}</w:tbl>"#,
        (0..rows).map(row).collect::<String>()
    )
}

/// Yazı yüzen tablonun yanından akar, altına inince bütün genişliği kullanır.
#[test]
fn text_flows_around_a_floating_table() {
    let long = "kelime ".repeat(120);
    let t = floating(
        r#"w:rightFromText="200" w:vertAnchor="text" w:tblpY="230""#,
        1,
        600,
    );
    let l = body(&format!("{t}{}", p("", &long)));
    let text: Vec<_> = l.iter().filter(|l| l.3.contains("kelime")).collect();
    // Tablo 11,5 punto aşağıda başlar ve 30 punto sürer: ilk satır tam, sonraki üçü dar.
    let x: Vec<_> = text.iter().map(|l| l.1.round()).collect();
    assert_eq!(x[..6], [50.0, 160.0, 160.0, 160.0, 50.0, 50.0], "{l:?}");
    assert!((find(&l, "hucre0").2 - text[1].2).abs() < 1.0);
}

/// Sayfaya sığmayan yüzen tablo bölünür; yazı son parçasının yanından sürer.
#[test]
fn a_tall_floating_table_breaks_across_pages() {
    let t = floating(r#"w:vertAnchor="text" w:tblpY="1""#, 5, 3000);
    let l = body(&format!("{t}{}", p("", "yazi")));
    let pages: Vec<_> = (0..5).map(|i| find(&l, &format!("hucre{i}")).0).collect();
    assert_eq!(pages, [1, 1, 2, 2, 3]);
    assert_eq!(find(&l, "yazi").0, 3);
}

/// Yanından yazı akan nesne, paragrafıyla birlikte yeni sayfaya geçer.
#[test]
fn a_table_after_an_object_goes_below_it() {
    let table = format!(
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="7000"/></w:tblGrid><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>"#,
        p("", "akis")
    );
    let t = floating(r#"w:vertAnchor="text" w:tblpY="1""#, 1, 2000);
    let l = body(&format!("{t}{}{table}", p("", "yan")));
    assert!((find(&l, "yan").2 - find(&l, "hucre0").2).abs() < 1.0);
    assert!(find(&l, "akis").2 > find(&l, "hucre0").2 + 90.0);
}

#[test]
fn rows_kept_with_the_next_move_together() {
    let row = |keep: &str, t: &str| format!("<w:tr><w:tc>{}</w:tc></w:tr>", p(keep, t));
    let fill: String = (0..33).map(|i| p("", &format!("dolgu{i}"))).collect();
    let table = |keep: &str| {
        format!(
            r#"{fill}<w:tbl><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{}{}{}</w:tbl>"#,
            row(keep, "satir0"),
            row(keep, "satir1"),
            row("", "satir2")
        )
    };
    let page = |l: &[Line]| [0, 1, 2].map(|i| find(l, &format!("satir{i}")).0);
    assert_eq!(page(&body(&table(""))), [1, 2, 2]);
    assert_eq!(page(&body(&table("<w:keepNext/>"))), [2, 2, 2]);
}

/// Bağlı satırlar bir sayfaya sığdığı sürece bir aradadır. Sayfadan uzun zincir yeni sayfada başlar,
/// onu doldurur ve sonunda bölünür (docx4j'nin Word'de ölçtüğü kural); bağ yalnız iki satır bir
/// sayfaya sığmıyorsa yoktur.
#[test]
fn a_chain_of_rows_may_be_as_tall_as_the_page() {
    let table = |rows: usize, more: &str, head: &str| -> Vec<Line> {
        let rows: String = (0..rows)
            .map(|i| {
                let (more, head) = if i == 0 { (more, head) } else { ("", "") };
                let t = p("<w:keepNext/>", &format!("satir{i}."));
                format!("<w:tr><w:trPr>{head}</w:trPr><w:tc>{t}{more}</w:tc></w:tr>")
            })
            .collect();
        let fill: String = (0..20).map(|i| p("", &format!("dolgu{i}"))).collect();
        body(&format!("{fill}<w:tbl>{rows}</w:tbl>{}", p("", "son")))
    };
    let page = |l: &[Line], i: usize| find(l, &format!("satir{i}.")).0;
    // Birinci sayfada 14 satırlık yer var; bir sayfa 34 satırdır.
    for n in [10, 20, 25, 33] {
        for head in ["", "<w:tblHeader/>"] {
            let l = table(n, "", head);
            let to = if n == 10 { 1 } else { 2 };
            assert_eq!((page(&l, 0), page(&l, n - 1)), (to, to), "{n} {head}");
        }
    }
    let l = table(50, "", "");
    assert_eq!((page(&l, 0), page(&l, 33), page(&l, 34)), (2, 2, 3));
    let l = table(3, &p("", "uzun").repeat(40), "");
    assert_eq!(page(&l, 0), 1);
}

/// Dipnot sayfanın, son not belgenin sonundadır; dipnottaki liste gövdeninkini ilerletmez.
#[test]
fn notes_and_their_lists_are_separate() {
    let num = r#"<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1)"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>"#;
    let li = r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#;
    let foot = format!(
        r#"<w:footnote w:id="5"><w:p><w:r><w:footnoteRef/><w:t xml:space="preserve"> altnot</w:t></w:r></w:p>{}</w:footnote>"#,
        p(li, "notliste")
    );
    let end = r#"<w:endnote w:id="7"><w:p><w:r><w:endnoteRef/><w:t xml:space="preserve"> sonnot</w:t></w:r></w:p></w:endnote>"#;
    let text = format!(
        r#"{}<w:p><w:r><w:t>govde</w:t><w:footnoteReference w:id="5"/><w:endnoteReference w:id="7"/></w:r></w:p>{}<w:p><w:r><w:br w:type="page"/></w:r></w:p>{}"#,
        p(li, "ilk"),
        p(li, "ikinci"),
        p("", "sonsayfa")
    );
    let l = lines(Parts {
        body: &text,
        numbering: num,
        footnotes: &foot,
        endnotes: end,
        ..Default::default()
    });
    assert!(find(&l, "ilk").3.starts_with("1)"));
    assert!(find(&l, "ikinci").3.starts_with("2)"), "{l:?}");
    assert!(find(&l, "notliste").3.starts_with("1)"));
    assert_eq!(find(&l, "govde").3, "govde1i");
    let note = find(&l, "altnot");
    assert_eq!((note.0, note.3.as_str()), (1, "1 altnot"));
    assert!(note.2 > 400.0, "sayfanın altında");
    let last = find(&l, "sonnot");
    assert_eq!((last.0, last.3.as_str()), (2, "i sonnot"));
    assert!(last.2 > find(&l, "sonsayfa").2);
}

fn sect(kind: &str, extra: &str, left: u32) -> String {
    format!(
        r#"<w:sectPr><w:type w:val="{kind}"/><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="{left}"/>{extra}</w:sectPr>"#
    )
}

/// Dul/yetim denetimi kapalı paragraf sayfa sonunda tek satır bırakabilir.
#[test]
fn widow_control_can_be_turned_off() {
    let fill: String = (0..33).map(|i| p("", &format!("dolgu{i}"))).collect();
    let long = "kelime ".repeat(40);
    let first = |ppr: &str| {
        let l = body(&format!("{fill}{}", p(ppr, &long)));
        find(&l, "kelime").0
    };
    assert_eq!(first(""), 2);
    assert_eq!(first(r#"<w:widowControl w:val="0"/>"#), 1);
}

/// Sürekli bölüm, kenar boşluğu değişse de aynı sayfada sürer; sütunları eşitlenir.
#[test]
fn continuous_sections_stay_on_the_page() {
    let cols: String = (0..10).map(|i| p("", &format!("sutun{i}"))).collect();
    let text = format!(
        "{}<w:p><w:pPr>{}</w:pPr></w:p>{cols}<w:p><w:pPr>{}</w:pPr></w:p>{}<w:p><w:pPr>{}</w:pPr></w:p>",
        p("", "once"),
        sect("nextPage", "", 1000),
        sect("continuous", r#"<w:cols w:num="2" w:space="400"/>"#, 1000),
        p("", "sonra"),
        sect("continuous", "", 2000),
    );
    let l = body(&format!("{text}{}", p("", "yeni")));
    let (a, b) = (find(&l, "sutun0"), find(&l, "sonra"));
    assert_eq!((find(&l, "once").0, a.0, b.0), (1, 1, 1));
    // On satır iki sütunda beşer satırdır.
    assert!((b.2 - a.2 - 5.0 * 11.5).abs() < 1.5, "{l:?}");
    assert_eq!(l.iter().filter(|l| (l.2 - a.2).abs() < 0.1).count(), 2);
    assert!(
        (b.1 - find(&l, "once").1 - 50.0).abs() < 0.1,
        "daha içeriden"
    );
}

/// Sütunların içindeki sayfa sonu öteki sütuna değil, yeni sayfaya geçer.
#[test]
fn a_page_break_inside_columns_skips_the_other_column() {
    let l = body(&format!(
        "{}<w:p><w:pPr>{}</w:pPr></w:p>{}<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>{}<w:p><w:pPr>{}</w:pPr></w:p>{}",
        p("", "once"),
        sect("nextPage", "", 1000),
        p("", "bir"),
        p("", "iki"),
        sect("continuous", r#"<w:cols w:num="2" w:space="400"/>"#, 1000),
        p("", "son"),
    ));
    let (a, b) = (find(&l, "bir"), find(&l, "iki"));
    assert_eq!((a.0, b.0), (1, 2));
    assert!((a.1 - b.1).abs() < 0.1, "ilk sütunda");
}

#[test]
fn odd_page_sections_leave_a_blank_page() {
    let l = body(&format!(
        "{}<w:p><w:pPr>{}</w:pPr></w:p>{}<w:p><w:pPr>{}</w:pPr></w:p>",
        p("", "bir"),
        sect("nextPage", "", 1000),
        p("", "iki"),
        sect("oddPage", "", 1000),
    ));
    assert_eq!((find(&l, "bir").0, find(&l, "iki").0), (1, 3));
}

/// Aynı kenarlığı taşıyan ardışık paragraflar tek kutudur: aralarına çizgi ve boşluk girmez.
#[test]
fn paragraphs_with_the_same_border_share_a_box() {
    let bdr = |space: u32| {
        format!(
            r#"<w:pBdr><w:top w:val="single" w:sz="8" w:space="{space}"/><w:bottom w:val="single" w:sz="8" w:space="{space}"/></w:pBdr>"#
        )
    };
    let gap = |a: u32, b: u32| {
        let l = body(&format!("{}{}", p(&bdr(a), "bir"), p(&bdr(b), "iki")));
        find(&l, "iki").2 - find(&l, "bir").2
    };
    assert!((gap(10, 10) - 11.5).abs() < 0.1);
    assert!((gap(10, 9) - 11.5 - 10.0 - 9.0 - 2.0).abs() < 0.1);
}

/// "En az" yükseklikli satıra üst kenarlık eklenir; genişliği yazılı tablo sayfaya sığdırılmaz.
#[test]
fn table_rows_and_widths_follow_what_is_written() {
    let row = |t: &str| {
        // Sağdaki yazı alt satırda durur; soldakiyle tek satır sayılmasın.
        let w = r#"<w:tcPr><w:tcW w:w="5000" w:type="dxa"/></w:tcPr>"#;
        format!(
            r#"<w:tr><w:trPr><w:trHeight w:val="600"/></w:trPr><w:tc>{w}{}</w:tc><w:tc>{w}{}{}</w:tc></w:tr>"#,
            p("", t),
            p("", ""),
            p("", &format!("sag{t}"))
        )
    };
    let table = |w: &str| {
        format!(
            r#"<w:tbl><w:tblPr>{w}<w:tblBorders><w:top w:val="single" w:sz="8"/><w:insideH w:val="single" w:sz="8"/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="5000"/><w:gridCol w:w="5000"/></w:tblGrid>{}{}</w:tbl>"#,
            row("ust"),
            row("alt")
        )
    };
    let l = body(&table(r#"<w:tblW w:w="10000" w:type="dxa"/>"#));
    assert!((find(&l, "alt").2 - find(&l, "ust").2 - 31.0).abs() < 0.1);
    let x = |l: &[Line]| find(l, "sagust").1 - l[0].1;
    assert!((x(&l) - 250.0).abs() < 0.5);
    let auto = body(&table(r#"<w:tblW w:w="0" w:type="auto"/>"#));
    assert!((x(&auto) - 200.0).abs() < 3.0, "{auto:?}");
}

/// Hücredeki çerçeve ayarı yazıları üst üste bindirmez.
#[test]
fn frames_inside_cells_stay_in_the_flow() {
    let fr = r#"<w:framePr w:w="2000" w:vAnchor="page" w:hAnchor="page" w:x="1000" w:y="3000"/>"#;
    let cell = format!("{}{}", p(fr, "bir"), p(fr, "iki"));
    let l = body(&format!(
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc>{cell}</w:tc></w:tr></w:tbl>"#
    ));
    assert!((find(&l, "iki").2 - find(&l, "bir").2 - 11.5).abs() < 0.1);
}

/// Çizilemeyen satır içi nesnenin yeri boş kalır.
#[test]
fn undrawable_objects_keep_their_space() {
    let d = r#"<w:p><w:r><w:drawing><inline xmlns="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><extent cx="1270000" cy="1270000"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData><d:relIds xmlns:d="http://schemas.openxmlformats.org/drawingml/2006/diagram"/></a:graphicData></a:graphic></inline></w:drawing></w:r></w:p>"#;
    let l = body(&format!("{}{d}{}", p("", "ust"), p("", "alt")));
    assert!(find(&l, "alt").2 - find(&l, "ust").2 > 100.0);
}

fn cells(text: &[&str]) -> String {
    let c: String = text
        .iter()
        .map(|t| format!("<w:tc>{}</w:tc>", p("", t)))
        .collect();
    format!("<w:tr>{c}</w:tr>")
}

/// Genişliği yazılmamış tablo içeriği kadardır; sığmıyorsa uzun yazıya kalan yer verilir. Word'ün
/// kaydettiği ızgara ise olduğu gibi kullanılır.
#[test]
fn columns_follow_their_content() {
    let grid = r#"<w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="4000"/></w:tblGrid>"#;
    let long = "kelime ".repeat(60);
    let x = |rows: &str, from_word: bool| {
        let l = lines(Parts {
            body: &format!("<w:tbl>{grid}{rows}</w:tbl>"),
            from_word,
            ..Default::default()
        });
        find(&l, "ikinci").1 - find(&l, "bir").1
    };
    let width = |t: &str| FONTS.width("Liberation Serif", false, t) * 10.0;
    // Metin aynı satıra birleşmesin diye ikinci sütunun yazısı bir satır aşağıdadır.
    let row = |a: &str, b: &str| {
        format!(
            "<w:tr><w:tc>{}</w:tc><w:tc>{}{}</w:tc></w:tr>",
            p("", a),
            p("", ""),
            p("", b)
        )
    };
    let short = row("bir", "ikinci");
    assert!((x(&short, false) - width("bir") - 10.8).abs() < 0.1);
    let tall = row("bir", &format!("ikinci {long}"));
    assert!((x(&tall, false) - width("bir") - 10.8).abs() < 0.1);
    // Izgara bu içeriğin otomatik düzeni olabilir: Word'ün hesabına güvenilir.
    let both = row(&format!("bir {long}"), &format!("ikinci {long}"));
    assert!((x(&both, true) - 150.0).abs() < 0.1);
    assert!((x(&both, false) - 200.0).abs() < 8.0);
}

/// Hücre aralığı satırların ve sütunların arasına, tablonun çevresine de girer.
#[test]
fn cell_spacing_separates_the_cells() {
    let table = |pr: &str| {
        let l = body(&format!(
            r#"<w:tbl><w:tblPr>{pr}</w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{}{}</w:tbl>{}"#,
            cells(&["ust"]),
            cells(&["alt"]),
            p("", "sonra")
        ));
        let y = |t: &str| find(&l, t).2;
        (
            y("alt") - y("ust"),
            y("sonra") - y("alt"),
            find(&l, "ust").1,
        )
    };
    let plain = table("");
    let spaced = table(r#"<w:tblCellSpacing w:w="60" w:type="dxa"/>"#);
    assert!((spaced.0 - plain.0 - 6.0).abs() < 0.1, "{spaced:?}");
    assert!((spaced.1 - plain.1 - 6.0).abs() < 0.1, "{spaced:?}");
    assert!((spaced.2 - plain.2 - 6.0).abs() < 0.1, "{spaced:?}");
    assert_eq!(
        table(r#"<w:tblCellSpacing w:w="60" w:type="auto"/>"#),
        plain
    );
}

/// Şerit biçimleri ancak bir şeridin kaç satır olduğu yazılıysa uygulanır.
#[test]
fn table_bands_need_a_size() {
    let styles = |size: &str| {
        format!(
            r#"<w:style w:type="table" w:styleId="T"><w:name w:val="T"/><w:tblPr>{size}</w:tblPr>
            <w:tblStylePr w:type="band2Horz"><w:pPr><w:jc w:val="right"/></w:pPr></w:tblStylePr></w:style>"#
        )
    };
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="T"/><w:tblW w:w="6000" w:type="dxa"/><w:tblLook w:val="0000"/></w:tblPr><w:tblGrid><w:gridCol w:w="6000"/></w:tblGrid>{}</w:tbl>"#,
        ["a0", "a1", "a2", "a3"].map(|t| cells(&[t])).concat()
    );
    let right = |size: &str| {
        let l = lines(Parts {
            body: &table,
            styles: &styles(size),
            ..Default::default()
        });
        ["a0", "a1", "a2", "a3"].map(|t| find(&l, t).1 > 200.0)
    };
    assert_eq!(right(""), [false; 4]);
    assert_eq!(
        right(r#"<w:tblStyleRowBandSize w:val="1"/>"#),
        [false, true, false, true]
    );
    assert_eq!(
        right(r#"<w:tblStyleRowBandSize w:val="2"/>"#),
        [false, false, true, true]
    );
}

/// Kalın paragraf stilinin içinde kalın karakter stili ince yazar; doğrudan verilen biçim kesindir.
#[test]
fn switches_flip_between_style_levels() {
    let styles = r#"<w:style w:type="paragraph" w:styleId="P"><w:rPr><w:b/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="C"><w:rPr><w:b/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="D"><w:rPr><w:b w:val="0"/></w:rPr></w:style>"#;
    let text = "mmmmmmmmmm";
    let bold = |ppr: &str, rpr: &str| {
        let l = lines(Parts {
            body: &format!(
                r#"<w:p><w:pPr>{ppr}<w:jc w:val="right"/></w:pPr><w:r><w:rPr>{rpr}</w:rPr><w:t>{text}</w:t></w:r></w:p>"#
            ),
            styles,
            ..Default::default()
        });
        let width = (450.0 - l[0].1) / 10.0;
        (width - FONTS.width("Liberation Serif", true, text)).abs() < 0.01
    };
    let p = r#"<w:pStyle w:val="P"/>"#;
    assert!(bold(p, ""));
    assert!(!bold(p, r#"<w:rStyle w:val="C"/>"#));
    assert!(bold("", r#"<w:rStyle w:val="C"/>"#));
    assert!(bold(p, r#"<w:rStyle w:val="D"/>"#));
    assert!(bold(p, r#"<w:rStyle w:val="C"/><w:b/>"#));
}

const LIST: &str = r#"<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1)"/><w:pPr><w:ind w:left="1000" w:hanging="1000"/></w:pPr>RPR</w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>"#;

/// Bir liste düzeyi, onu ilk kullanan stilindir; aynı numarayı yazan öteki stil etiket almaz ve
/// sayılmaz, ama düzeyin girintisini korur.
#[test]
fn a_level_numbers_only_its_own_style() {
    let style = |id: &str| {
        format!(
            r#"<w:style w:type="paragraph" w:styleId="{id}"><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>"#
        )
    };
    let styled = |id: &str, t: &str| p(&format!(r#"<w:pStyle w:val="{id}"/>"#), t);
    let l = lines(Parts {
        body: &format!(
            "{}{}{}",
            styled("B", "yabanci"),
            styled("A", "ilk"),
            styled("A", "ikinci")
        ),
        styles: &format!("{}{}", style("A"), style("B")),
        numbering: LIST,
        ..Default::default()
    });
    assert_eq!(find(&l, "yabanci").3, "yabanci");
    assert_eq!(find(&l, "ilk").3, "1)ilk");
    assert_eq!(find(&l, "ikinci").3, "2)ikinci");
}

/// Büyük etiket satırı yalnız yukarı doğru büyütür.
#[test]
fn a_list_label_raises_its_line_only_upwards() {
    let li = r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#;
    let gaps = |rpr: &str| {
        let l = lines(Parts {
            body: &format!("{}{}{}", p("", "ust"), p(li, "madde"), p("", "alt")),
            numbering: &LIST.replace("RPR", rpr),
            ..Default::default()
        });
        let y = |t: &str| find(&l, t).2;
        (y("madde") - y("ust"), y("alt") - y("madde"))
    };
    let small = gaps("");
    let large = gaps(r#"<w:rPr><w:sz w:val="40"/></w:rPr>"#);
    assert!((small.0 - 11.5).abs() < 0.05, "{small:?}");
    // Times 20'nin çıkıntısı 10'unkinden 9,3 punto fazladır.
    assert!((large.0 - small.0 - 9.33).abs() < 0.05, "{large:?}");
    assert!((large.1 - small.1).abs() < 0.05, "{large:?}");
}

/// Birleşik hücrenin devamındaki satır da bir satır yazı kadar yüksektir.
#[test]
fn rows_inside_a_merge_keep_their_height() {
    let cell = |merge: &str, t: &str| {
        format!(
            "<w:tr><w:tc><w:tcPr>{merge}</w:tcPr>{}</w:tc></w:tr>",
            p("", t)
        )
    };
    let l = body(&format!(
        "<w:tbl>{}{}{}</w:tbl>",
        cell(r#"<w:vMerge w:val="restart"/>"#, "ust"),
        cell("<w:vMerge/>", ""),
        cell("", "alt")
    ));
    assert!(
        (find(&l, "alt").2 - find(&l, "ust").2 - 23.0).abs() < 0.1,
        "{l:?}"
    );
}

/// Harf genişlikleri ve satır yüksekliği asıl yazı tipinindir, çizen başka olsa da.
#[test]
fn missing_fonts_keep_their_own_measures() {
    let run = |font: &str, t: &str| {
        format!(
            r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}"/></w:rPr><w:t>{t}</w:t></w:r></w:p>"#
        )
    };
    let l = body(&format!("{}{}", run("Aptos", "Cam"), run("Aptos", "alt")));
    let face = crate::faces::face("Aptos", false, false).unwrap();
    let want: f64 = "Cam"
        .chars()
        .filter_map(|c| crate::faces::advance(face, c))
        .sum();
    // Harf, yerinin ortasında durur; ilk harfin solunda pay kalabilir.
    assert!((450.0 - l[0].1 - want * 10.0).abs() < 0.8, "{l:?}");
    assert!((l[1].2 - l[0].2 - 12.21).abs() < 0.05, "{l:?}");
}

/// Bölüm sonunu taşıyan boş paragraf satır açmaz.
#[test]
fn an_empty_paragraph_that_ends_a_section_takes_no_line() {
    let l = body(&format!(
        "{}<w:p><w:pPr>{}</w:pPr></w:p>{}<w:p><w:pPr>{}</w:pPr></w:p>",
        p("", "bir"),
        sect("nextPage", "", 1000),
        p("", "iki"),
        sect("continuous", "", 1000),
    ));
    assert!((find(&l, "iki").2 - find(&l, "bir").2 - 11.5).abs() < 0.1);
}

/// Üst simge yükselir ama satırı büyütmez; kendi boyu büyükse satırda o boyla yer tutar.
#[test]
fn superscripts_count_with_their_full_size() {
    let line = |rpr: &str| {
        let l = body(&format!(
            r#"{}<w:p><w:r><w:t>govde</w:t></w:r><w:r><w:rPr>{rpr}<w:vertAlign w:val="superscript"/></w:rPr><w:t>2</w:t></w:r></w:p>"#,
            p("", "ust")
        ));
        let y = |t: &str| find(&l, t).2;
        (y("govde") - y("ust"), y("govde") - y("2"))
    };
    let (pitch, raise) = line("");
    assert!((pitch - 11.5).abs() < 0.05);
    assert!(
        (raise - 3.5).abs() < 0.05,
        "yarım puntoya yuvarlanır: {raise}"
    );
    assert!((line(r#"<w:sz w:val="40"/>"#).0 - 11.5 - 9.33).abs() < 0.05);
}

/// Her sayfa kendi antetinin yüksekliği kadar daralır.
#[test]
fn each_page_makes_room_for_its_own_header() {
    let tall = |n: usize| p("", "antet").repeat(n);
    let banners = [tall(6), tall(10), tall(14)];
    let refs = r#"<w:headerReference w:type="default" r:id="h1"/><w:headerReference w:type="even" r:id="h2"/><w:headerReference w:type="first" r:id="h3"/>"#;
    let text: String = (0..5)
        .map(|i| p("<w:pageBreakBefore/>", &format!("sayfa{i}")))
        .collect();
    let l = lines(Parts {
        body: &format!(
            r#"{text}<w:p><w:pPr><w:sectPr>{refs}<w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="400"/><w:titlePg/></w:sectPr></w:pPr></w:p>"#
        ),
        banners: &[&banners[0], &banners[1], &banners[2]],
        settings: "<w:evenAndOddHeaders/>",
        ..Default::default()
    });
    let y: Vec<_> = (0..5)
        .map(|i| (find(&l, &format!("sayfa{i}")).2 - 20.0) / 11.5)
        .map(|v| v.floor() as i64)
        .collect();
    assert_eq!(y, [14, 10, 6, 10, 6]);
}

/// "Strict" dosyalar uzunlukları birimiyle yazar; otomatik satır aralığında 12pt tek satırdır.
#[test]
fn line_spacing_may_be_written_with_a_unit() {
    let two = r#"<w:spacing w:line="24pt" w:lineRule="auto"/>"#;
    let l = body(&(p(two, "one") + &p("", "two")));
    assert!(
        (find(&l, "two").2 - find(&l, "one").2 - 23.0).abs() < 0.1,
        "{l:?}"
    );
}

/// Değişiklik izlemede işareti silinmiş paragraf sonrakiyle birleşir; bütünüyle silinmiş olan yer tutmaz.
#[test]
fn a_deleted_paragraph_mark_joins_the_paragraphs() {
    let gone = |inner: &str| {
        format!(r#"<w:p><w:pPr><w:rPr><w:del w:id="1" w:author="a"/></w:rPr></w:pPr>{inner}</w:p>"#)
    };
    let l = body(
        &(p("", "top")
            + &gone(r#"<w:del w:id="2"><w:r><w:delText>never</w:delText></w:r></w:del>"#)
            + &gone(r#"<w:r><w:t xml:space="preserve">one </w:t></w:r>"#)
            + &p("", "two")),
    );
    assert_eq!(l.len(), 2, "{l:?}");
    assert_eq!(l[1].3, "one two");
    assert!((l[1].2 - l[0].2 - 11.5).abs() < 0.1, "{l:?}");
}

/// Otomatik aralık 14 puntodur; metnin başında ve aynı listenin satırları arasında yoktur.
#[test]
fn automatic_spacing_is_dropped_at_the_top_and_inside_a_list() {
    let auto = r#"<w:spacing w:beforeAutospacing="1" w:afterAutospacing="1"/>"#;
    let item = |n: u32, t: &str| {
        let num = format!(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{n}"/></w:numPr>"#);
        p(&(num + auto), t)
    };
    let list = |n: u32| {
        format!(
            r#"<w:abstractNum w:abstractNumId="{n}"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="-"/></w:lvl></w:abstractNum>"#
        )
    };
    let nums: String = (1..=2)
        .map(|n| format!(r#"<w:num w:numId="{n}"><w:abstractNumId w:val="{n}"/></w:num>"#))
        .collect();
    let l = lines(Parts {
        body: &(p(auto, "top") + &item(1, "aa") + &item(1, "bb") + &item(2, "cc")),
        numbering: &(list(1) + &list(2) + &nums),
        ..Default::default()
    });
    let plain = body(&p("", "top"));
    assert!((l[0].2 - plain[0].2).abs() < 0.1, "{l:?}");
    let y = |t: &str| find(&l, t).2;
    assert!((y("aa") - l[0].2 - 25.5).abs() < 0.1, "{l:?}");
    assert!((y("bb") - y("aa") - 11.5).abs() < 0.1, "{l:?}");
    assert!((y("cc") - y("bb") - 25.5).abs() < 0.1, "{l:?}");
}

/// Otomatik aralık 14 puntodur ve iki paragrafın arasında büyük olan sayılır; "HTML aralığı kullanma"
/// ayarıyla 5 puntodur ve toplanır.
#[test]
fn automatic_spacing_can_be_fixed() {
    let auto = r#"<w:spacing w:beforeAutospacing="1" w:afterAutospacing="1"/>"#;
    let step = |flags: &str| {
        let l = pieces(Parts {
            body: &(p(auto, "bir") + &p(auto, "iki")),
            flags,
            ..Default::default()
        });
        find(&l, "iki").2 - find(&l, "bir").2 - 11.5
    };
    assert!((step("") - 14.0).abs() < 0.1);
    assert!((step("<w:doNotUseHTMLParagraphAutoSpacing/>") - 10.0).abs() < 0.1);
}

/// "Aynı stilde aralık bırakma" yalnız kendi paragrafının payını kaldırır ve hücre sınırlarını aşar.
#[test]
fn contextual_spacing_drops_only_its_own_share() {
    let gap = |own: &str, other: &str| {
        let l = body(&(p(own, "one") + &p(other, "two")));
        find(&l, "two").2 - find(&l, "one").2 - 11.5
    };
    let sp = |b: u32, a: u32| format!(r#"<w:spacing w:before="{b}" w:after="{a}"/>"#);
    let tight = "<w:contextualSpacing/>";
    let near = |a: f64, b: f64| assert!((a - b).abs() < 0.1, "{a} {b}");
    near(gap(&sp(0, 240), &(sp(360, 0) + tight)), 12.0);
    near(gap(&(sp(0, 240) + tight), &sp(360, 0)), 6.0);
    near(gap(&(sp(0, 240) + tight), &(sp(360, 0) + tight)), 0.0);

    let cell = |t: &str| {
        format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>{}</w:tc>"#,
            p(&(sp(200, 200) + tight), t)
        )
    };
    let l = body(
        &(p(&(sp(0, 200) + tight), "top")
            + &format!(
                r#"<w:tbl><w:tblPr/><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>"#,
                cell("a1"),
                cell("b1"),
                cell("a2"),
                cell("b2")
            )),
    );
    let y = |t: &str| find(&l, t).2;
    near(y("a1") - y("top"), 11.5);
    near(y("b1"), y("a1"));
    // Satır sonundaki işaret başka stildedir: ondan sonraki hücre üst aralığını korur.
    near(y("a2") - y("b2"), 10.0);
}

/// Latin harfleri temanın sağdan sola yazı tipine bağlanabilir; adı boşsa dilin yazısından bulunur.
#[test]
fn theme_fonts_for_other_scripts_are_resolved_by_language() {
    let theme = r#"<majorFont><latin typeface="Cambria"/><cs typeface=""/><font script="Arab" typeface="Courier New"/></majorFont>"#;
    let text = r#"<w:p><w:r><w:rPr><w:rFonts w:asciiTheme="majorBidi" w:hAnsiTheme="majorBidi"/></w:rPr><w:t>aaaaaaaaaa</w:t></w:r><w:r><w:t>end</w:t></w:r></w:p>"#;
    let x = |settings: &str| {
        let l = lines(Parts {
            body: &format!("{text}{}", p("", "x")),
            theme,
            settings,
            ..Default::default()
        });
        find(&l, "x").2 - find(&l, "aaa").2
    };
    // Courier New'un kuyruğu Times New Roman'ınkinden uzundur; dil yazılmamışsa Times New Roman'dır.
    let (known, unknown) = (x(r#"<w:themeFontLang w:bidi="ar-SA"/>"#), x(""));
    assert!((unknown - 11.5).abs() < 0.1, "{unknown}");
    assert!(known - unknown > 0.3, "{known} {unknown}");
}

/// Yatay çizginin satırı, çevresindeki yazı tipi ne olursa olsun Times New Roman yüksekliğindedir.
#[test]
fn a_horizontal_rule_has_a_line_of_its_own_height() {
    let tall = r#"<w:rPr><w:rFonts w:ascii="Comic Sans MS" w:hAnsi="Comic Sans MS"/><w:sz w:val="40"/></w:rPr>"#;
    let rule = format!(
        r#"<w:p><w:r>{tall}<w:pict><v:rect xmlns:v="v" xmlns:o="o" style="width:0;height:1.5pt" o:hr="t" stroked="f"/></w:pict></w:r></w:p>"#
    );
    let l = body(&(p("", "one") + &rule + &p("", "two")));
    let step = find(&l, "two").2 - find(&l, "one").2;
    assert!((step - 11.5 - 23.0).abs() < 0.2, "{l:?}");
}

/// `|` yerinde sekme olan paragraf.
fn tabbed(ppr: &str, text: &str) -> String {
    let runs: Vec<String> = text
        .split('|')
        .map(|t| format!(r#"<w:r><w:t xml:space="preserve">{t}</w:t></w:r>"#))
        .collect();
    format!(
        "<w:p><w:pPr>{ppr}</w:pPr>{}</w:p>",
        runs.join("<w:r><w:tab/></w:r>")
    )
}

fn stop(kind: &str, at: f64, more: &str) -> String {
    format!(
        r#"<w:tabs><w:tab w:val="{kind}" w:pos="{}" {more}/></w:tabs>"#,
        at * 20.0
    )
}

fn wide(text: &str) -> f64 {
    FONTS.width("Liberation Serif", false, text) * 10.0
}

/// Sekme duraklarının dört türü. Yerleri girintiden değil yazı alanının kenarından ölçülür; kenarın
/// dışındaki sağ durak kenara çekilir, duraklar bitince her 36 puntoda bir durak vardır.
#[test]
fn tabs_go_to_their_stops() {
    let x = |ppr: &str, text: &str, part: &str| {
        let l = pieces(Parts {
            body: &tabbed(ppr, text),
            ..Default::default()
        });
        find(&l, part).1 - 50.0
    };
    let near = |a: f64, b: f64| assert!((a - b).abs() < 0.1, "{a} {b}");
    near(x(&stop("left", 100.0, ""), "a|b", "b"), 100.0);
    near(
        x(&stop("right", 300.0, ""), "a|99", "99"),
        300.0 - wide("99"),
    );
    near(
        x(&stop("center", 200.0, ""), "a|wwww", "wwww"),
        200.0 - wide("ww"),
    );
    near(
        x(&stop("decimal", 200.0, ""), "a|12.75", "12.75"),
        200.0 - wide("12"),
    );
    near(
        x(&stop("right", 500.0, ""), "a|99", "99"),
        400.0 - wide("99"),
    );
    near(x(&stop("left", 100.0, ""), "a||b", "b"), 108.0);
    near(x(r#"<w:ind w:left="400"/>"#, "a|b", "b"), 36.0);
    // Asılı girinti de bir duraktır; durağı aşan yazı sonrakine gider.
    let hang = r#"<w:ind w:left="1000" w:hanging="1000"/>"#;
    near(x(hang, "a|b", "b"), 50.0);
    near(x(hang, "wwwwwwww|b", "b"), 72.0);
}

/// Satırda varacak durağı kalmayan sekme satırı bitirir; ardındaki yazı yeni satırda ilk durağa
/// gider. Üst bilgide satır bitmez.
#[test]
fn a_tab_without_a_stop_ends_the_line() {
    let long = "w".repeat(54);
    let l = body(&tabbed("", &format!("{long}|son")));
    let (a, b) = (find(&l, "www"), find(&l, "son"));
    assert!((b.2 - a.2 - 11.5).abs() < 0.2, "{l:?}");
    assert!((b.1 - 86.0).abs() < 0.1, "{l:?}");
    let head = tabbed("", &format!("{long}|"));
    let tall = |banner: &str| {
        let l = lines(Parts {
            body: r#"<w:p><w:r><w:t>govde</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="900"/></w:sectPr></w:pPr></w:p>"#,
            banners: &[banner],
            ..Default::default()
        });
        find(&l, "govde").2
    };
    assert_eq!(tall(&head), tall(&p("", "x")));
}

/// Dolgu harfleri sayfanın kenarından başlayan bir ızgarada durur; altı çizili sekme çizgiyle dolar.
#[test]
fn leaders_stand_on_a_grid() {
    let row = |text: &str| {
        let ppr = stop("right", 400.0, r#"w:leader="dot""#);
        let l = pieces(Parts {
            body: &tabbed(&ppr, text),
            ..Default::default()
        });
        l.into_iter()
            .filter(|l| l.3 == ".")
            .map(|l| l.1)
            .collect::<Vec<_>>()
    };
    let (a, b) = (row("bir|9"), row("daha uzun bir satir|12"));
    // Nokta 2,5 punto; Word onu inçin 300'de birine yuvarlayıp 2,4 aralıkla dizer.
    assert!((a[1] - a[0] - 2.4).abs() < 0.01, "{a:?}");
    for x in a.iter().chain(&b) {
        let off = x / 2.4 - (x / 2.4).round();
        assert!(off.abs() < 0.01, "{x}");
    }
    assert!(a.len() > b.len() + 10);
}

/// Yaslı satırda yalnız son sekmeden sonraki boşluklar açılır. Elle bölünen satır da yaslanır;
/// eski bir ayar bunu kapatır.
#[test]
fn justified_lines_with_tabs_and_breaks() {
    let words = "kelime ".repeat(20);
    let l = pieces(Parts {
        body: &tabbed(
            &format!("{}<w:jc w:val=\"both\"/>", stop("left", 100.0, "")),
            &format!("a b|{words}"),
        ),
        ..Default::default()
    });
    assert!((find(&l, "kelime").1 - 150.0).abs() < 0.1, "{l:?}");
    let last = |flags: &str| {
        let l = pieces(Parts {
            body: r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:r><w:t xml:space="preserve">bir </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>iki</w:t><w:br/><w:t>uc</w:t></w:r></w:p>"#,
            flags,
            ..Default::default()
        });
        find(&l, "iki").1
    };
    let bold = FONTS.width("Liberation Serif", true, "iki") * 10.0;
    assert!((last("") - (450.0 - bold)).abs() < 0.1);
    assert!(last("<w:doNotExpandShiftReturn/>") < 80.0);
}

/// Yalnız satır sonu olan satır onun boyundadır; yazı olan satırı satır sonu büyütmez. Sonda kalan
/// boş satır paragraf işaretinindir (Word'de ölçülen değerler: docx4j t2b01, t2b05).
#[test]
fn a_break_sizes_only_an_empty_line() {
    let big = r#"<w:r><w:rPr><w:sz w:val="48"/></w:rPr><w:br/></w:r>"#;
    let l = body(&format!(
        "<w:p><w:r><w:t>bir</w:t></w:r>{big}{big}<w:r><w:t>iki</w:t></w:r></w:p>{}",
        p("", "uc")
    ));
    let y = |t: &str| find(&l, t).2;
    let one = FONTS.line_metrics("Liberation Serif");
    let one = one.ascent + one.descent;
    assert!((y("iki") - y("bir") - 34.0 * one).abs() < 0.1, "{l:?}");
    assert!((y("uc") - y("iki") - 10.0 * one).abs() < 0.1, "{l:?}");
    let l = body(&format!("{}<w:p>{big}</w:p>{}", p("", "bir"), p("", "iki")));
    let gap = find(&l, "iki").2 - find(&l, "bir").2;
    assert!((gap - 44.0 * one).abs() < 0.1, "{gap}");
}

/// Birkaç sayfa süren sütunlar son sayfalarında eşitlenir.
#[test]
fn columns_are_balanced_on_their_last_page() {
    let rows: String = (0..100).map(|i| p("", &format!("satir{i:03}"))).collect();
    let section = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/><w:cols w:num="2" w:space="400"/></w:sectPr></w:pPr></w:p>"#;
    let after = r#"<w:p><w:pPr><w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/></w:sectPr></w:pPr></w:p>"#;
    let l = body(&format!("{rows}{section}{}{after}", p("", "ardindan")));
    // Sütun başına 34 satır: ilk sayfada 68, ikincide kalan 32 satır 16'şar.
    let (first, last) = (find(&l, "satir068"), find(&l, "satir084"));
    assert_eq!((first.0, last.0), (2, 2));
    assert!((first.2 - last.2).abs() < 0.1 && last.1 > 250.0, "{l:?}");
    let end = find(&l, "ardindan");
    assert_eq!(end.0, 2);
    assert!((end.2 - first.2 - 16.0 * 11.5).abs() < 1.5, "{end:?}");
}

/// Sayfa sonuyla başlayan paragraf önündeki sayfada satır tutmaz; numarası sayfa sonunun ardındadır.
#[test]
fn a_break_that_opens_a_paragraph() {
    let full: String = (0..34).map(|i| p("", &format!("dolu{i}"))).collect();
    let l = body(&format!(
        r#"{full}<w:p><w:r><w:br w:type="page"/><w:t>yeni sayfa</w:t></w:r></w:p>"#
    ));
    assert_eq!(find(&l, "yeni sayfa").0, 2);
    let l = lines(Parts {
        body: &format!(
            r#"{}<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:br w:type="page"/><w:t>madde</w:t></w:r></w:p>"#,
            p("", "once")
        ),
        numbering: r#"<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="7"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>"#,
        ..Default::default()
    });
    let item = find(&l, "madde");
    assert_eq!(item.0, 2);
    assert!(item.3.starts_with("7."), "{l:?}");
}

/// Başlık düzeyi yazıyı kalınlaştırmaz; kalınlık yalnız belgenin söylediğidir.
#[test]
fn headings_are_not_bold_by_themselves() {
    let l = body(&p(
        r#"<w:jc w:val="right"/><w:outlineLvl w:val="0"/>"#,
        "Giriş ve amaç",
    ));
    assert!(
        (450.0 - l[0].1 - wide("Giriş ve amaç")).abs() < 0.1,
        "{l:?}"
    );
}

/// Word'ün UAX #14'ten ayrıldığı yerler: `-/` arası ve noktalamanın önündeki boşluk.
#[test]
fn words_own_break_places() {
    let pad = "m".repeat(49);
    let l = body(&p("", &format!("{pad} ab-/cdefgh")));
    assert!(
        l[0].3.ends_with("ab-") && l[1].3.starts_with("/cdefgh"),
        "{l:?}"
    );
    let pad = "m".repeat(51);
    let l = body(&p("", &format!("{pad} :")));
    assert_eq!(l[1].3.trim(), ":", "{l:?}");
}

/// Tek sütunun yazılı genişliği kenar boşluğunun belirlediğini yener; antet değişmez.
#[test]
fn a_single_column_has_its_own_width() {
    let l = body(&format!(
        r#"{}<w:p><w:pPr><w:sectPr><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/><w:cols w:equalWidth="0"><w:col w:w="8400"/></w:cols></w:sectPr></w:pPr></w:p>"#,
        p(r#"<w:jc w:val="right"/>"#, "kenar")
    ));
    assert!((find(&l, "kenar").1 + wide("kenar") - 470.0).abs() < 0.1);
}

/// 100 x 100 puntoluk, sütunun solunda duran şekil ve ardından gelen yazı.
fn beside(attrs: &str, wrap: &str) -> Vec<Line> {
    body(&format!(
        r#"<w:p><w:r><w:drawing xmlns:wp="wp" xmlns:a="a" xmlns:wps="wps"><wp:anchor {attrs}>
        <wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>
        <wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>
        <wp:extent cx="1270000" cy="1270000"/>{wrap}<wp:docPr id="1" name="x"/>
        <a:graphic><a:graphicData uri="x"><wps:wsp><wps:spPr><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></wps:spPr></wps:wsp></a:graphicData></a:graphic>
        </wp:anchor></w:drawing></w:r><w:r><w:t>{}</w:t></w:r></w:p>"#,
        "kelime ".repeat(120)
    ))
}

/// Sıkı sarılan nesnede yazı dış çizgiyi izler; "yalnız solda" denmişse nesnenin sağına yazı girmez.
/// "Yazının arkasında" işareti sarmayı kapatmaz.
#[test]
fn text_follows_the_outline_of_an_object() {
    let shape = r#"<wp:wrapPolygon><wp:start x="0" y="0"/><wp:lineTo x="21600" y="21600"/><wp:lineTo x="0" y="21600"/></wp:wrapPolygon>"#;
    let tight = |more: &str| {
        beside(
            r#"distL="0" distR="0" behindDoc="1""#,
            &format!("<wp:wrapTight {more}>{shape}</wp:wrapTight>"),
        )
    };
    let l = tight(r#"wrapText="bothSides""#);
    let x: Vec<f64> = l.iter().map(|l| l.1).collect();
    assert!(x[0] > 60.0 && x[0] < 67.0, "{x:?}");
    assert!(x[1] > x[0] + 8.0 && x[5] > x[4] + 8.0, "{x:?}");
    assert!((x[9] - 50.0).abs() < 0.1, "{x:?}");
    let square = |side: &str| {
        beside(
            r#"distL="0" distR="0""#,
            &format!(r#"<wp:wrapSquare wrapText="{side}"/>"#),
        )
    };
    assert!((square("right")[0].1 - 150.0).abs() < 0.1);
    let below = square("left");
    assert!((below[0].1 - 50.0).abs() < 0.1);
    assert!(below[0].2 > 150.0, "{below:?}");
}

/// Kutunun yerini gösteren, içinde yazı olan şekil. `inline`: satırın içinde.
fn shape(inline: bool, (w, h): (u32, u32), rot: i32, wrap: &str, text: &str) -> String {
    let name = if inline { "inline" } else { "anchor" };
    let place = if inline {
        ""
    } else {
        r#"<wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#
    };
    format!(
        r#"<w:drawing xmlns:wp="wp" xmlns:a="a" xmlns:wps="wps"><wp:{name} distL="0" distR="0">{place}
        <wp:extent cx="{}" cy="{}"/>{wrap}<wp:docPr id="1" name="x"/>
        <a:graphic><a:graphicData uri="x"><wps:wsp><wps:spPr><a:xfrm rot="{}"><a:off x="0" y="0"/><a:ext cx="{0}" cy="{1}"/></a:xfrm><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></wps:spPr>
        <wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx><wps:bodyPr lIns="0" tIns="0" rIns="0" bIns="0"/></wps:wsp></a:graphicData></a:graphic></wp:{name}></w:drawing>"#,
        w * 12700,
        h * 12700,
        rot * 60_000
    )
}

fn run(inner: &str) -> String {
    format!("<w:r>{inner}</w:r>")
}

/// Üst bilgideki yazı da resmin yanından akar; resim üst bilgiyi uzatmaz ve gövdeyi itmez.
#[test]
fn header_text_flows_around_a_picture() {
    let drawing = shape(
        false,
        (100, 90),
        0,
        r#"<wp:wrapSquare wrapText="bothSides"/>"#,
        "",
    );
    let head = format!(
        "<w:p>{}{}</w:p>",
        run(&drawing),
        run("<w:t>antet yazisi</w:t>")
    );
    let page = |banner: &str| {
        lines(Parts {
            body: r#"<w:p><w:r><w:t>govde</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="400"/></w:sectPr></w:pPr></w:p>"#,
            banners: &[banner],
            ..Default::default()
        })
    };
    let (with, without) = (page(&head), page(&p("", "antet yazisi")));
    assert!((find(&with, "antet").1 - 150.0).abs() < 0.1, "{with:?}");
    assert_eq!(find(&with, "govde").2, find(&without, "govde").2);
}

/// Kâğıda göre duran nesne, üst bilgisi yazıyı iten sayfada da kâğıttaki yerindedir. Yazı alanından
/// yukarıda duran tablo sayfanın başındaysa oraya çıkar.
#[test]
fn objects_placed_on_the_paper_ignore_a_tall_header() {
    let tall = |n: usize| p("", "antet").repeat(n);
    let refs = r#"<w:headerReference w:type="default" r:id="h1"/><w:headerReference w:type="even" r:id="h2"/><w:headerReference w:type="first" r:id="h3"/>"#;
    let paper = |body: &str, banners: &[&str]| {
        lines(Parts {
            body: &format!(
                r#"{body}<w:p><w:pPr><w:sectPr>{refs}<w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="400"/><w:titlePg/></w:sectPr></w:pPr></w:p>"#
            ),
            banners,
            settings: "<w:evenAndOddHeaders/>",
            ..Default::default()
        })
    };
    let wrap = r#"<wp:wrapSquare wrapText="bothSides"/>"#;
    let body: String = (0..3)
        .map(|i| {
            let drawn = shape(false, (100, 30), 0, wrap, &p("", &format!("kutu{i}"))).replace(
                r#"relativeFrom="paragraph"><wp:posOffset>0"#,
                &format!(r#"relativeFrom="page"><wp:posOffset>{}"#, 250 * 12_700),
            );
            let text = format!("<w:r><w:t>sayfa{i}</w:t></w:r>");
            format!(
                "<w:p><w:pPr><w:pageBreakBefore/></w:pPr>{}{text}</w:p>",
                run(&drawn)
            )
        })
        .collect();
    let l = paper(&body, &[&tall(6), &tall(10), &tall(14)]);
    let y = |t: &str| (find(&l, t).2 * 10.0).round() / 10.0;
    assert!(y("sayfa0") > y("sayfa1") + 40.0 && y("sayfa1") > y("sayfa2") + 40.0);
    assert_eq!([y("kutu1"), y("kutu2")], [y("kutu0"); 2], "{l:?}");
    assert!((y("kutu0") - 250.0 - 9.0).abs() < 1.0, "{}", y("kutu0"));

    // Yazı alanı 50 puntoda başlar, tablo 30 puntoda.
    let at = |y: u32| {
        let pr = format!(r#"w:vertAnchor="page" w:tblpY="{y}""#);
        find(
            &paper(&(floating(&pr, 1, 20) + &p("", "govde")), &["", "", ""]),
            "hucre0",
        )
        .2
    };
    assert!(
        (at(1000) - at(600) - 20.0).abs() < 0.1,
        "{} {}",
        at(1000),
        at(600)
    );
}

/// Yüzen kutunun içindeki yazı, kutunun kendisi yazının yanından aksa da bütün eni kullanır.
#[test]
fn text_in_a_box_ignores_the_objects_outside() {
    let wrap = r#"<wp:wrapSquare wrapText="bothSides"/>"#;
    let text = p("", "kutu yazisi");
    let xml = format!(
        "<w:p>{}{}{}</w:p>",
        run(&shape(false, (100, 60), 0, wrap, "")),
        run(&shape(false, (300, 40), 0, "<wp:wrapNone/>", &text)),
        run("<w:t>yandaki yazi</w:t>")
    );
    let l = pieces(Parts {
        body: &xml,
        ..Default::default()
    });
    assert!((find(&l, "kutu").1 - 50.0).abs() < 0.1, "{l:?}");
    assert!((find(&l, "yandaki").1 - 150.0).abs() < 0.1, "{l:?}");
}

/// Yan yatırılmış nesne satırda yatık boyutuyla yer tutar.
#[test]
fn a_turned_picture_takes_its_turned_size() {
    let tall = |rot: i32| {
        let l = body(&format!(
            "<w:p>{}</w:p>{}",
            run(&shape(true, (40, 200), rot, "", "")),
            p("", "alttaki")
        ));
        find(&l, "alttaki").2
    };
    assert!((tall(0) - tall(90) - 160.0).abs() < 0.1);
    assert_eq!(tall(0), tall(180));
}

/// Yükseltilen ya da alçaltılan yazı, yanında düz yazı varsa satırı o kadar uzatır; yüksekliği sabit
/// satır aynı kalır.
#[test]
fn raised_and_lowered_text_makes_its_line_taller() {
    let at = |up: i32, ppr: &str| {
        let l = body(&format!(
            r#"{}<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>satir</w:t></w:r><w:r><w:rPr><w:position w:val="{up}"/></w:rPr><w:t>oynak</w:t></w:r></w:p>{}"#,
            p("", "ust"),
            p("", "alt")
        ));
        let y = |t: &str| find(&l, t).2 - find(&l, "ust").2;
        [y("satir"), y("oynak"), y("alt")].map(|v| (v * 10.0).round() / 10.0)
    };
    assert_eq!(at(0, ""), [11.5, 11.5, 23.0]);
    assert_eq!(at(6, ""), [14.5, 11.5, 26.0]);
    assert_eq!(at(-6, ""), [11.5, 14.5, 26.0]);
    let exact = r#"<w:spacing w:line="400" w:lineRule="exact"/>"#;
    let [line, _, below] = at(0, exact);
    assert_eq!(at(6, exact), [line, line - 3.0, below]);
    let alone = r#"<w:p><w:r><w:rPr><w:position w:val="2"/></w:rPr><w:t>oynak</w:t></w:r></w:p>"#;
    let l = body(&(p("", "ust") + alone + &p("", "alt")));
    assert!((find(&l, "alt").2 - find(&l, "ust").2 - 23.0).abs() < 0.1);
}

/// Paragrafın ya da elle bölünen satırın sonundaki boşluk satıra sığmasa da son sözcük alt satıra
/// inmez; yalnız boşluk olan paragraf işareti kadar yüksektir.
#[test]
fn spaces_at_the_end_of_a_paragraph() {
    let words = "aaaa bbbb cccc dddd";
    let right = ((400.0 - wide(words) - 1.0) * 20.0) as i64;
    let narrow = format!(r#"<w:ind w:right="{right}"/>"#);
    let l = body(&p(&narrow, &format!("{words}   ")));
    assert_eq!(l.len(), 1, "{l:?}");
    let broken = p(&narrow, &format!("{words}   |son"))
        .replace('|', r#"</w:t><w:br/><w:t xml:space="preserve">"#);
    let l = body(&broken);
    let one = find(&l, "son").2 - find(&l, "dddd").2;
    assert!((one - 11.5).abs() < 0.1, "{l:?}");
    let small = r#"<w:rPr><w:sz w:val="20"/></w:rPr>"#;
    let big = r#"<w:r><w:rPr><w:sz w:val="80"/></w:rPr><w:t xml:space="preserve">  </w:t></w:r>"#;
    let l = body(&format!(
        "{}<w:p><w:pPr>{small}</w:pPr>{big}</w:p>{}",
        p("", "ust"),
        p("", "alt")
    ));
    let gap = find(&l, "alt").2 - find(&l, "ust").2;
    assert!((gap - 23.0).abs() < 0.1, "{gap}");
}

/// Hücrelerin hepsinde yazan ve tablonun genişliğini tutan ölçüler, eski kalmış ızgarayı yener.
#[test]
fn cell_widths_win_over_a_stale_grid() {
    let cell = |w: u32, t: &str| {
        format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="{w}" w:type="dxa"/></w:tcPr>{}</w:tc>"#,
            p("", t)
        )
    };
    let table = |second: u32| {
        let rows: String = [1, 2]
            .iter()
            .map(|i| {
                let w = if *i == 2 { second } else { 3000 };
                format!(
                    "<w:tr>{}{}</w:tr>",
                    cell(w, &format!("a{i}")),
                    cell(6000 - w, &format!("b{i}"))
                )
            })
            .collect();
        let xml = format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="6000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="4000"/></w:tblGrid>{rows}</w:tbl>"#
        );
        let l = pieces(Parts {
            body: &xml,
            from_word: true,
            ..Default::default()
        });
        find(&l, "b1").1 - 50.0
    };
    assert!((table(3000) - 150.0 - 5.4).abs() < 0.1);
    assert!(
        (table(2000) - 100.0 - 5.4).abs() < 0.1,
        "satırlar anlaşmıyorsa ızgara"
    );
}

fn row(ppr: &str, texts: &[String]) -> String {
    let cells: String = texts.iter().map(|t| p(ppr, t)).collect();
    format!(r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>{cells}</w:tc></w:tr>"#)
}

/// "Sonrakiyle birlikte tut" satırı, sonraki satırın yalnız başıyla aynı sayfada olmak ister.
#[test]
fn a_kept_row_needs_only_the_start_of_the_next() {
    let many: Vec<String> = (0..20).map(|i| format!("uzun{i}")).collect();
    let table = |lines_above: usize| {
        let above: String = (0..lines_above)
            .map(|i| p("", &format!("ust{i}")))
            .collect();
        body(&format!(
            r#"{above}<w:tbl><w:tblPr><w:tblW w:w="4000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{}{}</w:tbl>"#,
            row("<w:keepNext/>", &["baslik".into()]),
            row("", &many)
        ))
    };
    let l = table(24);
    assert_eq!((find(&l, "baslik").0, find(&l, "uzun0").0), (1, 1));
    assert_eq!(find(&l, "uzun19").0, 2);
    let l = table(33);
    assert_eq!((find(&l, "baslik").0, find(&l, "uzun0").0), (2, 2));
}

/// Yinelenen başlık satırındaki dipnot yalnız ilk sayfadadır; ardındaki satırların notları kalır.
#[test]
fn a_note_in_a_repeated_header_appears_once() {
    let note = r#"<w:r><w:footnoteReference w:id="1"/></w:r>"#;
    let head = format!(
        r#"<w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>sutun</w:t></w:r>{note}</w:p></w:tc></w:tr>"#
    );
    let rows: String = (0..60)
        .map(|i| {
            let row = row("", &[format!("satir{i}")]);
            match i {
                45 => row.replace(
                    "</w:p>",
                    r#"<w:r><w:footnoteReference w:id="2"/></w:r></w:p>"#,
                ),
                _ => row,
            }
        })
        .collect();
    let l = lines(Parts {
        body: &format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="4000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{head}{rows}</w:tbl>"#
        ),
        footnotes: r#"<w:footnote w:id="1"><w:p><w:r><w:t>dipnot metni</w:t></w:r></w:p></w:footnote><w:footnote w:id="2"><w:p><w:r><w:t>hucre notu</w:t></w:r></w:p></w:footnote>"#,
        ..Default::default()
    });
    let count = |t: &str| l.iter().filter(|l| l.3.contains(t)).count();
    assert_eq!((count("sutun"), count("dipnot metni")), (2, 1), "{l:?}");
    assert_eq!(count("hucre notu"), 1, "{l:?}");
    assert_eq!(find(&l, "satir45").0, 2, "{l:?}");
}

/// Sürekli bölüm sayfanın ortasında başlarsa kenar boşluğu ve anteti sonraki sayfadan geçerlidir;
/// sayfanın tepesinde başlarsa o sayfadan.
#[test]
fn a_continuous_section_changes_the_next_pages() {
    let section = |top: u32, head: &str, kind: &str| {
        format!(
            r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="{head}"/>{kind}<w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="{top}" w:right="1000" w:bottom="1000" w:left="1000" w:header="200"/></w:sectPr></w:pPr></w:p>"#
        )
    };
    let text = |from: usize, n: usize| -> String {
        (from..from + n)
            .map(|i| p("", &format!("satir{i:03}")))
            .collect()
    };
    let page = |first: usize| {
        lines(Parts {
            body: &format!(
                "{}{}{}{}",
                text(0, first),
                section(1000, "h1", ""),
                text(first, 60),
                section(3000, "h2", r#"<w:type w:val="continuous"/>"#)
            ),
            banners: &[&p("", "birinci antet"), &p("", "ikinci antet")],
            ..Default::default()
        })
    };
    let y = |l: &[Line], page: usize| {
        l.iter()
            .find(|l| l.0 == page && l.3.contains("satir"))
            .unwrap()
            .2
    };
    let l = page(10);
    assert!((y(&l, 2) - y(&l, 1) - 100.0).abs() < 0.1, "{l:?}");
    assert_eq!((find(&l, "birinci").0, find(&l, "ikinci").0), (1, 2));
    // İkinci sayfanın yüksekliği 300 punto: 26 satır.
    assert_eq!(
        l.iter()
            .filter(|l| l.0 == 2 && l.3.contains("satir"))
            .count(),
        26
    );
    let l = page(34);
    assert!((y(&l, 2) - y(&l, 1) - 100.0).abs() < 0.1, "{l:?}");
    assert_eq!(find(&l, "ikinci").0, 2);
}

/// Yalnız resim olan satır, resim yazıdan kısaysa yazının satırı kadar; uzunsa resim kadar yüksektir.
#[test]
fn a_line_with_only_a_picture() {
    let tall = |h: u32| {
        let l = body(&format!(
            r#"<w:p><w:r><w:rPr><w:sz w:val="80"/></w:rPr>{}</w:r></w:p>{}"#,
            shape(true, (40, h), 0, "", ""),
            p("", "alttaki")
        ));
        find(&l, "alttaki").2
    };
    assert!((tall(100) - tall(60) - 40.0).abs() < 0.1);
    assert!(
        (tall(60) - tall(5) - 14.0).abs() < 0.1,
        "40 punto yazının satırı 46 punto"
    );
}

/// Yazı alanından geniş olup sola taşan resmin sağında yer yoktur; yazı altına geçer.
#[test]
fn a_picture_wider_than_the_text_leaves_no_gap() {
    let picture = shape(
        false,
        (450, 60),
        0,
        r#"<wp:wrapSquare wrapText="bothSides"/>"#,
        "",
    )
    .replacen("<wp:posOffset>0<", "<wp:posOffset>-508000<", 1);
    let l = body(&format!(
        "<w:p><w:r>{picture}<w:t>a b c d</w:t></w:r></w:p>{}",
        p("", "e f g")
    ));
    assert!(l.iter().all(|l| l.2 > 110.0 && l.1 < 100.0), "{l:?}");
}

/// Satır içi resmin çerçeve ve gölge payı (`effectExtent`) satırda yer tutar (Word'ün yazdığı
/// PDF'lerle ölçüldü).
#[test]
fn the_margin_of_an_inline_picture_takes_room() {
    let at = |more: &str| {
        let picture = shape(true, (40, 60), 0, more, "");
        let l = body(&format!(
            "<w:p><w:r>{picture}<w:t>yan</w:t></w:r></w:p>{}",
            p("", "alttaki")
        ));
        (find(&l, "yan").1, find(&l, "alttaki").2)
    };
    let (plain, wide) = (
        at(""),
        at(r#"<wp:effectExtent l="12700" t="25400" r="38100" b="50800"/>"#),
    );
    assert!((wide.0 - plain.0 - 4.0).abs() < 0.1, "{plain:?} {wide:?}");
    assert!((wide.1 - plain.1 - 6.0).abs() < 0.1, "{plain:?} {wide:?}");
}

/// Yeri sayfadan ölçülen yüzen tablo, yazı o yeri geçmişse ve altına da sığmıyorsa bölünmez;
/// sonraki sayfada yerine konur.
#[test]
fn a_floating_table_waits_for_its_place() {
    let above: String = (0..30).map(|i| p("", &format!("ust{i}"))).collect();
    let t = floating(
        r#"w:vertAnchor="page" w:horzAnchor="margin" w:tblpY="1400""#,
        4,
        600,
    );
    let l = body(&format!("{above}{t}{}", p("", "sonraki")));
    let (a, b) = (find(&l, "hucre0"), find(&l, "hucre3"));
    assert_eq!((a.0, b.0), (2, 2), "{l:?}");
    assert!((a.2 - 79.3).abs() < 1.0, "{a:?}");
}

/// Hücredeki paragrafın son satırı, altındaki aralık da sığmıyorsa sonraki sayfaya geçer; hücre
/// dışında aralık sayfa sonunda yok sayılır.
#[test]
fn space_after_counts_at_the_page_end_in_cells() {
    let sp = r#"<w:spacing w:after="300"/>"#;
    let above: String = (0..33).map(|i| p("", &format!("ust{i}"))).collect();
    let cell = |ppr: &str| {
        format!(
            r#"{above}<w:tbl><w:tblPr><w:tblW w:w="4000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{}</w:tbl>"#,
            row(ppr, &["bir".into(), "iki".into()])
        )
    };
    assert_eq!(find(&body(&cell("")), "bir").0, 1);
    assert_eq!(find(&body(&cell(sp)), "bir").0, 2);
    let l = body(&format!("{above}{}", p(sp, "bir")));
    assert_eq!(find(&l, "bir").0, 1);
}

/// Yaslı satırda yalnız olağan boşluklar açılır; bölünemez boşluk kendi genişliğinde kalır (gerçek
/// Word PDF'lerinde ölçüldü).
#[test]
fn no_break_spaces_are_never_stretched() {
    let run = |bold: &str, text: &str| {
        format!(r#"<w:r><w:rPr>{bold}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
    };
    let gap = |space: &str| {
        let rest =
            " eeeeeeee ffffffff gggggggg hhhhhhhh iiiiiiii jjjjjjjj kkkkkkkk llllllll mmmmmmmm";
        let l = pieces(Parts {
            body: &format!(
                r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr>{}{}{}{}{}</w:p>"#,
                run("", "aaaaaaaa "),
                run("<w:b/>", "xx"),
                run("", space),
                run("<w:b/>", "yy"),
                run("", &rest.repeat(3)),
            ),
            ..Default::default()
        });
        find(&l, "yy").1 - find(&l, "xx").1 - FONTS.width("Liberation Serif", true, "xx") * 10.0
    };
    let own = wide(" ");
    assert!((gap("\u{a0}") - own).abs() < 0.05, "{}", gap("\u{a0}"));
    assert!(gap(" ") > own + 0.2, "{}", gap(" "));
}

/// Harf aralığı her harfin ardına eklenir: sonuncunun ve tek başına duran boşluğun da. Boşluk en çok
/// kendi genişliği kadar daralır.
#[test]
fn every_letter_gets_its_spacing() {
    let run = |spacing: i32, text: &str| {
        format!(
            r#"<w:r><w:rPr><w:spacing w:val="{spacing}"/></w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#
        )
    };
    let at = |runs: &[String]| {
        let l = pieces(Parts {
            body: &format!("<w:p>{}</w:p>", runs.concat()),
            ..Default::default()
        });
        find(&l, "x").1 - 50.0
    };
    let near = |a: f64, b: f64| assert!((a - b).abs() < 0.05, "{a} {b}");
    near(at(&[run(40, "ab"), run(0, "x")]), wide("ab") + 4.0);
    near(
        at(&[run(0, "ab"), run(20, " "), run(0, "x")]),
        wide("ab ") + 1.0,
    );
    near(at(&[run(0, "ab"), run(-200, " "), run(0, "x")]), wide("ab"));
}

/// Sayfa kenarlığı: dış yüzü sayfanın kenarına yazılan uzaklıkta, istenirse yalnız ilk sayfada
/// (Word'ün yazdığı PDF'lerden: 24 punto aralık ve 1 punto çizgi, 24–25 puntoda durur).
#[test]
fn page_borders() {
    let lines = |attrs: &str| -> Vec<Vec<[f64; 4]>> {
        let side =
            |k: &str| format!(r#"<w:{k} w:val="single" w:sz="8" w:space="24" w:color="auto"/>"#);
        let frame = ["top", "left", "bottom", "right"].map(side).concat();
        let doc = pages(Parts {
            body: &format!(
                r#"{}<w:p><w:pPr><w:sectPr><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/><w:pgBorders {attrs}>{frame}</w:pgBorders></w:sectPr></w:pPr></w:p>"#,
                p("", "bir") + &p("<w:pageBreakBefore/>", "iki")
            ),
            ..Default::default()
        });
        fn walk(f: &Frame, at: Point, out: &mut Vec<[f64; 4]>) {
            for (pos, item) in f.items() {
                let pos = at + *pos;
                match item {
                    FrameItem::Group(g) => walk(&g.frame, pos, out),
                    FrameItem::Shape(s, _) => {
                        if let Geometry::Line(to) = s.geometry {
                            let v = [pos.x, pos.y, to.x, to.y].map(|v| v.to_pt());
                            out.push(v.map(|v| (v * 10.0).round() / 10.0));
                        }
                    }
                    _ => {}
                }
            }
        }
        let page = |i: usize| {
            let mut out = vec![];
            if let Some(p) = doc.pages().get(i) {
                walk(&p.frame, Point::zero(), &mut out);
            }
            out
        };
        vec![page(0), page(1)]
    };
    let l = lines(r#"w:offsetFrom="page""#);
    assert_eq!(l[0].len(), 4, "{l:?}");
    assert!(l[0].contains(&[24.0, 24.5, 452.0, 0.0]), "{l:?}");
    assert!(l[0].contains(&[475.5, 24.0, 0.0, 452.0]), "{l:?}");
    assert_eq!(l[0], l[1]);
    // Yazıdan ölçülen aralık: 50 punto kenar boşluğunun 24 punto dışında.
    let l = lines("");
    assert!(l[0].contains(&[25.0, 25.5, 450.0, 0.0]), "{l:?}");
    let l = lines(r#"w:offsetFrom="page" w:display="firstPage""#);
    assert_eq!((l[0].len(), l[1].len()), (4, 0), "{l:?}");
}

/// Formülün yazısı; `more` harfin matematik biçimidir.
fn letters(more: &str, text: &str) -> String {
    format!(r#"<m:r><m:rPr>{more}</m:rPr><m:t xml:space="preserve">{text}</m:t></m:r>"#)
}

/// Yazının içindeki formül.
fn inline_math(inner: &str) -> Vec<Line> {
    pieces(Parts {
        body: &format!(
            "<w:p><w:r><w:t>yazi</w:t></w:r><m:oMath>{inner}</m:oMath></w:p>{}",
            p("", "son")
        ),
        ..Default::default()
    })
}

fn shown_math(inner: &str) -> Vec<Line> {
    pieces(Parts {
        body: &format!(
            "<w:p><m:oMathPara><m:oMath>{inner}</m:oMath></m:oMathPara></w:p>{}",
            p("", "son")
        ),
        ..Default::default()
    })
}

/// Kesir, üst simge, toplam ve dizi, satırın üstüne ve altına taşan yerlerine konur.
#[test]
fn equations_are_built_in_two_dimensions() {
    let x = letters("", "x");
    let half =
        "<m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den><m:r><m:t>2</m:t></m:r></m:den></m:f>";
    let l = inline_math(&(x.clone() + "<m:r><m:t>=</m:t></m:r>" + half));
    let (x0, one, two) = (find(&l, "𝑥"), find(&l, "1"), find(&l, "2"));
    assert!(one.2 < x0.2 - 2.0 && two.2 > x0.2 + 2.0, "{l:?}");
    assert!((one.1 - two.1).abs() < 0.1, "{l:?}");
    // Kesirli satır düz satırdan yüksektir.
    let plain = inline_math(&x);
    let step = |l: &[Line]| find(l, "son").2 - find(l, "𝑥").2;
    assert!(step(&l) > step(&plain) + 2.0, "{l:?} {plain:?}");
    // Üst simge: Cambria Math'in 760/2048 em'i kadar yukarıda.
    let l = inline_math(&format!(
        "<m:sSup><m:e>{x}</m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup>"
    ));
    let up = find(&l, "𝑥").2 - find(&l, "2").2;
    assert!((up - 3.71).abs() < 0.1, "{l:?}");
    // Gösterim toplamının sınırları işlecin altında ve üstünde, satır içinde yanında durabilir.
    let sum = |place: &str| {
        format!(
            r#"<m:nary><m:naryPr><m:chr m:val="∑"/><m:limLoc m:val="{place}"/></m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{x}</m:e></m:nary>"#,
            letters("", "k"),
            letters("", "n"),
        )
    };
    let l = shown_math(&sum("undOvr"));
    let (big, low, high) = (find(&l, "∑"), find(&l, "𝑘"), find(&l, "𝑛"));
    assert!(high.2 < big.2 - 8.0 && low.2 > big.2 + 5.0, "{l:?}");
    assert!((high.1 - low.1).abs() < 4.0, "{l:?}");
    let l = shown_math(&sum("subSup"));
    assert!(find(&l, "𝑘").1 > find(&l, "∑").1 + 5.0, "{l:?}");
    let cell = |t: &str| format!("<m:e>{}</m:e>", letters("", t));
    let l = shown_math(&format!(
        "<m:m><m:mr>{}{}</m:mr><m:mr>{}{}</m:mr></m:m>",
        cell("a"),
        cell("b"),
        cell("c"),
        cell("d")
    ));
    let (a, b, c, d) = (find(&l, "𝑎"), find(&l, "𝑏"), find(&l, "𝑐"), find(&l, "𝑑"));
    assert!(a.2 == b.2 && c.2 == d.2 && c.2 > a.2 + 8.0, "{l:?}");
    assert!(b.1 > a.1 + 10.0 && (b.1 - d.1).abs() < 2.0, "{l:?}");
}

/// Word'ün ve PowerPoint'in PDF'lerinden ölçüldü (71 ayraç): ayraç, içindekinin %82'sini örttüğü sürece
/// kendi boyunda kalır; ondan sonra gelen üst simge de harfinki kadar yukarıdadır.
#[test]
fn parentheses_grow_only_around_what_they_do_not_cover() {
    let squared = |inner: &str| {
        let base = format!("<m:d><m:e>{inner}</m:e></m:d>");
        let code = format!(
            "<m:sSup><m:e>{base}</m:e><m:sup>{}</m:sup></m:sSup>",
            letters("", "k")
        );
        let l = inline_math(&code);
        find(&l, "𝑦").2 - find(&l, "𝑘").2
    };
    let y = letters("", "y");
    let power = |n: &str| {
        format!(
            "<m:sSup><m:e>{y}</m:e><m:sup>{}</m:sup></m:sSup>",
            letters("", n)
        )
    };
    assert!((squared(&y) - 3.71).abs() < 0.1, "{}", squared(&y));
    assert!((squared(&power("n")) - 3.71).abs() < 0.1);
    let half = format!("<m:f><m:num>{y}</m:num><m:den>{y}</m:den></m:f>");
    // Büyüyen ayracın simgesi payın da üstündedir.
    assert!(squared(&half) > 2.0, "{}", squared(&half));
}

/// Gösterim formülünün simgesindeki kesir simge boyunda kalır, satır içindekinde bir boy daha küçülür.
#[test]
fn a_fraction_in_a_script_keeps_its_size_in_display() {
    let code = format!(
        "<m:sSup><m:e>{}</m:e><m:sup><m:f><m:num>{}</m:num><m:den>{}</m:den></m:f></m:sup></m:sSup>",
        letters("", "x"),
        letters("", "ab"),
        letters("", "c")
    );
    // Yan yana iki harfin arası yazının boyuyla orantılıdır.
    let step = |l: &[Line]| find(l, "𝑏").1 - find(l, "𝑎").1;
    let (shown, inline) = (step(&shown_math(&code)), step(&inline_math(&code)));
    assert!(shown > inline * 1.1, "{shown} {inline}");
}

/// Harfler Cambria Math'teki kadar yer tutar: genişliği ve italik payı, em'in 2048'de biri.
#[test]
fn equation_letters_take_the_room_of_the_wanted_font() {
    let l = inline_math(&letters("", "xyx"));
    let x: Vec<f64> = l
        .iter()
        .filter(|l| "𝑥𝑦".contains(&l.3))
        .map(|l| l.1)
        .collect();
    let em = 10.0 / 2048.0;
    assert!(
        (x[1] - x[0] - f64::from(1090 + 62) * em).abs() < 0.02,
        "{l:?}"
    );
    assert!(
        (x[2] - x[1] - f64::from(1146 + 35) * em).abs() < 0.02,
        "{l:?}"
    );
}

/// Belgedeki yazı hiçbir zaman kod sayılmaz; çok derin formülün yazısı kaybolmaz.
#[test]
fn equation_text_is_never_code() {
    let l = inline_math(&letters("<m:nor/>", r#"#panic() $x$ "\u{41}""#));
    let all: String = l.iter().map(|l| l.3.as_str()).collect();
    assert!(all.contains("#panic() $x$"), "{all}");
    let l = inline_math(&letters("", "$ab\\"));
    let all: String = l.iter().map(|l| l.3.as_str()).collect();
    assert!(all.contains('$') && all.contains('\\'), "{all}");
    let deep = 40;
    let l = inline_math(&format!(
        "{}{}{}",
        "<m:rad><m:e>".repeat(deep),
        letters("", "q"),
        "</m:e></m:rad>".repeat(deep)
    ));
    assert!(
        l.iter().any(|l| l.3.contains('q') || l.3.contains('𝑞')),
        "{l:?}"
    );
}

/// Uzun formül satır içinde işlecin ardından, gösterimde önünden bölünür.
#[test]
fn long_equations_break_at_their_operators() {
    let long = letters("", &["abcdefgh"; 12].join("+"));
    let ends = |l: &[Line]| {
        let first = l[0].2;
        let mut row: Vec<&Line> = l.iter().filter(|l| (l.2 - first).abs() < 2.0).collect();
        row.sort_by(|a, b| a.1.total_cmp(&b.1));
        row.last().unwrap().3.clone()
    };
    let (inline, shown) = (inline_math(&long), shown_math(&long));
    assert_eq!(ends(&inline), "+", "{inline:?}");
    assert_ne!(ends(&shown), "+", "{shown:?}");
    assert!(find(&shown, "son").2 > shown[0].2 + 18.0, "{shown:?}");
}

/// `#(1)` ile numaralanan denklem ortada, numarası satırın sonundadır.
#[test]
fn a_numbered_equation() {
    let l = shown_math(&format!(
        "<m:eqArr><m:e>{}</m:e></m:eqArr>",
        letters("", "a=b#(7)")
    ));
    let end = l.iter().map(|l| l.1).fold(0.0, f64::max);
    assert!(end > 440.0, "{l:?}");
    assert!((find(&l, "=").1 - 250.0).abs() < 12.0, "{l:?}");
    assert!(l.iter().all(|l| !l.3.contains('#')), "{l:?}");
}

/// Satırın "en az" yüksekliği 2013 kipinde hücrenin üst ve alt boşluğunu kapsamaz (Word'ün yazdığı
/// PDF'le ölçüldü); sayfadan uzun olanı sayfada kesilir.
#[test]
fn the_least_height_of_a_row_leaves_out_the_cell_margins() {
    let rows = |compat: u32, high: u32| {
        let row = |t: &str| {
            format!(
                r#"<w:tr><w:trPr><w:trHeight w:val="{high}"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/><w:tcMar><w:top w:w="200" w:type="dxa"/><w:bottom w:w="200" w:type="dxa"/></w:tcMar></w:tcPr>{}</w:tc></w:tr>"#,
                p("", t)
            )
        };
        pieces(Parts {
            body: &format!(
                r#"<w:tbl><w:tblPr><w:tblW w:w="4000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{}{}</w:tbl>{}"#,
                row("bir"),
                row("iki"),
                p("", "son")
            ),
            compat,
            ..Default::default()
        })
    };
    let step = |compat| {
        let l = rows(compat, 800);
        find(&l, "iki").2 - find(&l, "bir").2
    };
    assert!((step(15) - 60.0).abs() < 0.1, "{}", step(15));
    assert!((step(14) - 40.0).abs() < 0.1, "{}", step(14));
    let l = rows(15, 9000);
    let page = |t: &str| find(&l, t).0;
    assert_eq!((page("bir"), page("iki"), page("son")), (1, 2, 3), "{l:?}");
}

/// Paragrafta tek başına duran satır içi formülü de gösterim formülüdür: ortada, ilk satır girintisi
/// olmadan durur. Yanında yazı varsa satırın parçasıdır.
#[test]
fn an_equation_alone_in_its_paragraph_is_centred() {
    let at = |ppr: &str, more: &str| {
        let l = pieces(Parts {
            body: &format!(
                "<w:p><w:pPr>{ppr}</w:pPr><m:oMath>{}</m:oMath>{more}</w:p>",
                letters("", "a=b")
            ),
            ..Default::default()
        });
        find(&l, "=").1
    };
    let centred = at("", "");
    assert!((centred - 246.0).abs() < 4.0, "{centred}");
    let indent = r#"<w:ind w:firstLine="1000"/><w:jc w:val="right"/>"#;
    assert_eq!(at(indent, ""), centred);
    assert!(at("", "<w:r><w:t>yazi</w:t></w:r>") < 65.0);
}

/// Başlıklı ya da birleşik hücreli tablo, bütün satırları sonrakine bağlıysa sayfada bölünmez.
#[test]
fn a_kept_table_with_a_header_stays_together() {
    let line = |t: &str| p("<w:keepNext/>", t);
    let table: String = (0..6)
        .map(|i| {
            let head = if i == 0 {
                "<w:trPr><w:tblHeader/></w:trPr>"
            } else {
                ""
            };
            format!(
                "<w:tr>{head}<w:tc>{}</w:tc></w:tr>",
                line(&format!("satir{i}"))
            )
        })
        .collect();
    let above: String = (0..31).map(|i| p("", &format!("ust{i}"))).collect();
    let l = body(&format!("{above}<w:tbl>{table}</w:tbl>{}", p("", "son")));
    assert_eq!(find(&l, "satir0").0, 2, "{l:?}");
    assert_eq!(find(&l, "satir5").0, 2, "{l:?}");
}

/// Yazının sardığı, 100 x `tall` puntoluk şekil taşıyan paragraf. `from`: düşey dayanak, `y`: punto.
fn holder(from: &str, y: f64, tall: u32, wrap: &str, text: &str) -> String {
    format!(
        r#"<w:p><w:r><w:drawing xmlns:wp="wp" xmlns:a="a" xmlns:wps="wps"><wp:anchor distL="0" distR="0">
        <wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>
        <wp:positionV relativeFrom="{from}"><wp:posOffset>{}</wp:posOffset></wp:positionV>
        <wp:extent cx="1270000" cy="{}"/><wp:{wrap}/><wp:docPr id="1" name="x"/>
        <a:graphic><a:graphicData uri="x"><wps:wsp><wps:spPr><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></wps:spPr></wps:wsp></a:graphicData></a:graphic>
        </wp:anchor></w:drawing></w:r><w:r><w:t>{text}</w:t></w:r></w:p>"#,
        (y * 12700.0) as i64,
        tall * 12700
    )
}

/// Çapası aşağıdaki paragrafta olan nesne, o paragraftan önceki yazıyı da kendi yerinden iter. Yeri,
/// yazı itilmeden önce bulunan yerdir.
#[test]
fn an_object_pushes_the_text_before_its_anchor_too() {
    let before: String = (0..5).map(|i| p("", &format!("once{i}"))).collect();
    let at = |from: &str, y: f64, wrap: &str| {
        body(&format!("{before}{}", holder(from, y, 60, wrap, "capa")))
    };
    let y = |l: &[Line], t: &str| find(l, t).2;
    let plain = body(&before);
    // Sayfanın 73. puntosundan 133'e kadar: ilk iki satır yerinde kalır, üçüncüsü altına iner.
    let l = at("page", 73.0, "wrapTopAndBottom");
    assert_eq!(y(&l, "once1"), y(&plain, "once1"), "{l:?}");
    assert!(
        (y(&l, "once2") - y(&l, "once1") - 60.0).abs() < 12.0,
        "{l:?}"
    );
    assert!((y(&l, "capa") - y(&l, "once4") - 11.5).abs() < 0.1);
    // Çapanın 34,5 punto üstünde: paragraf aşağı itilse de nesne ilk bulunan yerindedir.
    let l = at("paragraph", -34.5, "wrapTopAndBottom");
    assert_eq!(y(&l, "once1"), y(&plain, "once1"), "{l:?}");
    assert!(
        (y(&l, "once2") - y(&plain, "once2") - 60.0).abs() < 0.5,
        "{l:?}"
    );
    // Yanından akılan nesnede önceki satırlar yana kayar.
    let l = at("paragraph", -34.5, "wrapSquare");
    assert_eq!(find(&l, "once1").1, 50.0);
    assert_eq!(find(&l, "once2").1, 150.0, "{l:?}");
}

/// Kendi çapasını sayfadan itecek nesne, paragrafıyla birlikte sonraki sayfaya geçer; yazıyı örtmez.
#[test]
fn an_object_that_would_push_its_anchor_away_moves_with_it() {
    let before: String = (0..32).map(|i| p("", &format!("once{i:02}"))).collect();
    let shown = holder("page", 100.0, 60, "wrapTopAndBottom", "capa");
    let l = body(&format!("{before}{shown}"));
    assert_eq!(find(&l, "once31").0, 1, "{l:?}");
    assert_eq!(find(&l, "capa").0, 2);
    let step = find(&l, "once05").2 - find(&l, "once04").2;
    assert!((step - 11.5).abs() < 0.1, "{l:?}");
}

/// Üst bilgideki yüzen tablo: dayanağı yazılmamışsa yazı alanının tepesidir; satırın zemini bütün
/// yüksekliğini kaplar.
#[test]
fn a_floating_table_in_a_header() {
    let table = |anchor: &str| {
        format!(
            r#"{}<w:tbl><w:tblPr><w:tblpPr {anchor} w:tblpY="-900"/></w:tblPr><w:tblGrid><w:gridCol w:w="8000"/></w:tblGrid><w:tr><w:trPr><w:trHeight w:val="800"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="8000" w:type="dxa"/><w:shd w:fill="00AFF0"/><w:vAlign w:val="center"/></w:tcPr>{}</w:tc></w:tr></w:tbl>{}"#,
            p("", ""),
            p("", "serit"),
            p("", "")
        )
    };
    let page = |banner: &str| {
        let doc = pages(Parts {
            body: r#"<w:p><w:r><w:t>govde</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="200"/></w:sectPr></w:pPr></w:p>"#,
            banners: &[banner],
            ..Default::default()
        });
        fn fills(f: &Frame, at: Point, out: &mut Vec<(f64, f64)>) {
            for (pos, item) in f.items() {
                let pos = at + *pos;
                match item {
                    FrameItem::Group(g) => fills(&g.frame, pos, out),
                    FrameItem::Shape(s, _) if s.fill.is_some() => {
                        if let Geometry::Rect(size) = s.geometry {
                            out.push((pos.y.to_pt(), size.y.to_pt()));
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut out = vec![];
        fills(&doc.pages()[0].frame, Point::zero(), &mut out);
        out
    };
    // Yazı alanı 50. puntoda başlar; şerit 45 punto yukarısında, 40 punto yüksektir.
    let [(y, tall)] = page(&table(""))[..] else {
        panic!("tek zemin beklenir");
    };
    assert!(
        (y - 5.0).abs() < 0.1 && (tall - 40.0).abs() < 0.6,
        "{y} {tall}"
    );
    assert!((page(&table(r#"w:vertAnchor="page""#))[0].0 + 45.0).abs() < 0.1);
}

fn field(kind: &str) -> String {
    format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#)
}

fn code(text: &str) -> String {
    format!(r#"<w:r><w:instrText xml:space="preserve"> {text} </w:instrText></w:r>"#)
}

fn word(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

/// Sonu yazılmamış alan ardındaki yazıyı gizlemez; üst bilgideki, nottaki ve hücredeki gövdeye geçmez.
#[test]
fn an_unclosed_field_hides_nothing() {
    let open = field("begin") + &code("REF x");
    let all = |p: Parts| {
        lines(p)
            .into_iter()
            .map(|l| l.3)
            .collect::<Vec<_>>()
            .join("|")
    };
    let head = format!("<w:p>{}{open}{}</w:p>", word("head "), word("more"));
    let note = r#"<w:r><w:footnoteReference w:id="1"/></w:r>"#;
    let table = format!(
        "<w:tbl><w:tr><w:tc><w:p>{}{open}{}</w:p></w:tc></w:tr></w:tbl>",
        word("cell "),
        word("rest")
    );
    let section = r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:pgSz w:w="10000" w:h="10000"/></w:sectPr></w:pPr></w:p>"#;
    let text = all(Parts {
        body: &format!(
            "<w:p>{}{note}</w:p>{table}<w:p>{}{open}{}</w:p>{}{section}",
            word("one"),
            word("two "),
            word("three"),
            p("", "four"),
        ),
        footnotes: &format!(
            r#"<w:footnote w:id="1"><w:p>{}{open}{}</w:p></w:footnote>"#,
            word("note "),
            word("end")
        ),
        banners: &[&head],
        ..Default::default()
    });
    for t in [
        "head more",
        "one",
        "cell rest",
        "two three",
        "four",
        "note end",
    ] {
        assert!(text.contains(t), "{t}: {text}");
    }
    assert!(!text.contains("REF"), "{text}");
    // Birkaç paragrafa yayılan, sonu olan alanın kodu gizli kalır, sonucu görünür.
    let l = body(&format!(
        "<w:p>{}{}</w:p>{}<w:p>{}{}</w:p><w:p>{}{}</w:p>",
        field("begin"),
        word("code"),
        p("", "more code"),
        field("separate"),
        word("result"),
        word("last"),
        field("end")
    ));
    let l: Vec<&str> = l.iter().map(|l| l.3.as_str()).collect();
    assert_eq!(l, ["result", "last"]);
}

/// İç içe `depth` tablo; her düzeyin kendi yazısı var.
fn nested(depth: usize, row: &str, table: &str, ppr: &str) -> String {
    (0..depth).rev().fold(p(ppr, "endip"), |inner, i| {
        format!(
            r#"<w:tbl><w:tblPr>{table}<w:tblBorders><w:top w:val="single" w:sz="4"/><w:left w:val="single" w:sz="4"/></w:tblBorders></w:tblPr><w:tr><w:trPr>{row}</w:trPr><w:tc>{}{inner}<w:p/></w:tc></w:tr></w:tbl>"#,
            p("", &format!("kat{i}."))
        )
    })
}

/// Ne kadar iç içe olursa olsun tablonun yazısı kaybolmaz; motorun sınırını aşan düzeyler
/// paragraflara açılır ve bu söylenir.
#[test]
fn tables_inside_tables_never_stop_the_document() {
    let height = r#"<w:trHeight w:val="300"/>"#;
    let spacing = r#"<w:tblCellSpacing w:w="15" w:type="dxa"/><w:jc w:val="center"/>"#;
    let border = r#"<w:pBdr><w:top w:val="single" w:sz="4"/></w:pBdr><w:ind w:left="100"/>"#;
    for (row, table, ppr) in [("", "", ""), (height, "", ""), (height, spacing, border)] {
        for depth in [5, 8, 12, 30, 200] {
            let xml = nested(depth, row, table, ppr) + &p("", "son");
            let (doc, warnings) = made(Parts {
                body: &xml,
                ..Default::default()
            });
            let l = text_lines(&doc);
            for i in 0..depth {
                find(&l, &format!("kat{i}."));
            }
            assert!(find(&l, "endip").2 < find(&l, "son").2 || depth > 20);
            let told = warnings.contains(&crate::Warning::Nesting);
            assert!(told || depth <= 12, "{depth}");
            assert!(!told || depth > 5, "{depth}");
        }
    }
}

/// Üstünde birleşme olmayan "devam" hücresinin yazısı görünür; gerçek devamınkini Word de gizler, ama
/// bu söylenir.
#[test]
fn a_merge_without_a_start_keeps_its_text() {
    let row = |merge: &str, a: &str, b: &str| {
        format!(
            "<w:tr><w:tc><w:tcPr>{merge}</w:tcPr>{}</w:tc><w:tc>{}</w:tc></w:tr>",
            p("", a),
            p("", b)
        )
    };
    let go_on = "<w:vMerge/>";
    let read = |rows: &str| {
        let (doc, warnings) = made(Parts {
            body: &format!("<w:tbl>{rows}</w:tbl>{}", p("", "son")),
            ..Default::default()
        });
        let t: String = text_lines(&doc).into_iter().map(|l| l.3 + "|").collect();
        (t, warnings.contains(&crate::Warning::HiddenContent))
    };
    let (t, hidden) =
        read(&(row(go_on, "yetim", "b1") + &row("", "duz", "b2") + &row(go_on, "ikinci", "b3")));
    for w in ["yetim", "duz", "ikinci", "b1", "b2", "b3"] {
        assert!(t.contains(w), "{w}: {t}");
    }
    assert!(!hidden);
    let (t, hidden) = read(&(row(go_on, "bir", "b1") + &row(go_on, "iki", "b2")));
    assert!(t.contains("bir") && t.contains("iki") && !hidden, "{t}");
    let start = r#"<w:vMerge w:val="restart"/>"#;
    let (t, hidden) = read(&(row(start, "bas", "b1") + &row(go_on, "gizli", "b2")));
    assert!(t.contains("bas") && !t.contains("gizli") && hidden, "{t}");
}

/// Seçenekli içerik, gövdedeki formül ve çok derin içerik denetimi okunur; okunamayan yapıdaki yazı
/// ve silinmiş satır söylenir.
#[test]
fn unusual_structures_are_read_or_reported() {
    let told = |xml: &str| {
        let (doc, warnings) = made(Parts {
            body: &format!("{}{xml}{}", p("", "once"), p("", "sonra")),
            ..Default::default()
        });
        let l = text_lines(&doc);
        assert!(find(&l, "once").2 < find(&l, "sonra").2);
        let t: String = l.into_iter().map(|l| l.3 + "|").collect();
        (t, warnings)
    };
    let choice = |a: &str, b: &str| {
        format!(
            r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice>{a}</mc:Choice><mc:Fallback>{b}</mc:Fallback></mc:AlternateContent>"#
        )
    };
    let wrap = |depth: usize, inner: &str| {
        let open = "<w:sdt><w:sdtContent>".repeat(depth);
        format!("{open}{inner}{}", "</w:sdtContent></w:sdt>".repeat(depth))
    };
    for (xml, text) in [
        (choice(&p("", "yeni"), &p("", "eski")), "yeni"),
        (
            format!(
                "<w:p>{}{}</w:p>",
                word("a "),
                choice(&word("yeni"), &word("eski"))
            ),
            "a yeni",
        ),
        (wrap(300, &p("", "derin")), "derin"),
        (format!("<w:p>{}</w:p>", wrap(300, &word("derin"))), "derin"),
        (
            "<m:oMathPara><m:oMath><m:r><m:t>7</m:t></m:r></m:oMath></m:oMathPara>".into(),
            "7",
        ),
    ] {
        let (t, warnings) = told(&xml);
        assert!(t.contains(text) && !t.contains("eski"), "{text}: {t}");
        assert!(!warnings.contains(&crate::Warning::HiddenContent), "{text}");
    }
    let (_, warnings) = told(&format!("<w:yabanci>{}</w:yabanci>", p("", "gorunmez")));
    assert!(warnings.contains(&crate::Warning::HiddenContent));
    let (_, warnings) = told("<w:altChunk/>");
    assert!(warnings.contains(&crate::Warning::EmbeddedObject));
    let row = |pr: &str, t: &str| {
        format!(
            "<w:tr><w:trPr>{pr}</w:trPr><w:tc>{}</w:tc></w:tr>",
            p("", t)
        )
    };
    let (t, warnings) = told(&format!(
        "<w:tbl>{}{}</w:tbl>",
        row("", "kalan"),
        row("<w:del/>", "silinen")
    ));
    assert!(t.contains("kalan") && !t.contains("silinen"), "{t}");
    assert_eq!(warnings, [crate::Warning::TrackedChanges]);
}

/// Kenar boşluğu ya da sütun aralığı değişen yüzlerce bölüm motorun iç içelik sınırına çarpmaz.
#[test]
fn a_thousand_changing_sections() {
    let sections = |kind: &str| -> String {
        (0..1000)
            .map(|i| {
                format!(
                    r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:type w:val="{kind}"/><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="{}" w:right="1000" w:bottom="1000" w:left="1000" w:header="300"/><w:cols w:space="{}"/></w:sectPr></w:pPr>{}</w:p>"#,
                    1000 + i % 2 * 20,
                    700 + i % 2 * 20,
                    word(&format!("bolum{i}."))
                )
            })
            .collect()
    };
    for (kind, pages) in [("continuous", 20..40), ("nextPage", 1000..1003)] {
        let l = lines(Parts {
            body: &sections(kind),
            banners: &[&p("", "ust")],
            ..Default::default()
        });
        assert!(pages.contains(&find(&l, "bolum999.").0), "{kind}");
        assert_eq!(l.iter().filter(|l| l.3 == "ust").count(), l[l.len() - 1].0);
    }
}

/// Paragraftaki dipnot, ortak kutuyu ikiye bölmez.
#[test]
fn a_note_does_not_tear_a_shared_box() {
    let border = r#"<w:pBdr><w:top w:val="single" w:sz="8"/><w:left w:val="single" w:sz="8"/><w:bottom w:val="single" w:sz="8"/><w:right w:val="single" w:sz="8"/></w:pBdr>"#;
    let strokes = |note: &str| {
        let first = format!("<w:p><w:pPr>{border}</w:pPr>{}{note}</w:p>", word("bir"));
        let doc = pages(Parts {
            body: &(first + &p(border, "iki") + &p(border, "uc")),
            footnotes: r#"<w:footnote w:id="1"><w:p><w:r><w:t>not</w:t></w:r></w:p></w:footnote>"#,
            ..Default::default()
        });
        fn count(f: &Frame) -> usize {
            f.items()
                .map(|(_, i)| match i {
                    FrameItem::Group(g) => count(&g.frame),
                    FrameItem::Shape(s, _) => usize::from(s.stroke.is_some()),
                    _ => 0,
                })
                .sum()
        }
        count(&doc.pages()[0].frame)
    };
    let note = r#"<w:r><w:footnoteReference w:id="1"/></w:r>"#;
    // Notun üstündeki ayırıcı çizgi de sayılır.
    assert_eq!(strokes(note), strokes("") + 1);
}

/// Boyu kesin satır yazısını kenarında keser (Word'ün kendi PDF'inde de öyle); sığan yazıya
/// dokunulmaz.
#[test]
fn a_row_of_exact_height_cuts_its_text() {
    let table = |height: u32, lines: usize| {
        let text: String = (0..lines).map(|i| p("", &format!("satir{i}"))).collect();
        let (doc, warnings) = made(Parts {
            body: &format!(
                r#"<w:tbl><w:tr><w:trPr><w:trHeight w:val="{height}" w:hRule="exact"/></w:trPr><w:tc>{text}</w:tc></w:tr></w:tbl>{}"#,
                p("", "son")
            ),
            ..Default::default()
        });
        fn clips(f: &Frame, out: &mut Vec<f64>) {
            for (_, item) in f.items() {
                if let FrameItem::Group(g) = item {
                    out.extend(g.clip.as_ref().map(|_| g.frame.height().to_pt()));
                    clips(&g.frame, out);
                }
            }
        }
        let mut out = vec![];
        clips(&doc.pages()[0].frame, &mut out);
        let end = find(&text_lines(&doc), "son").2;
        (out, end, warnings.contains(&crate::Warning::HiddenContent))
    };
    let (clips, end, hidden) = table(600, 6);
    assert!((clips[0] - 30.0).abs() < 0.1 && hidden, "{clips:?}");
    let (clips, same, hidden) = table(600, 2);
    assert!(clips.is_empty() && !hidden && same == end);
    // Yalnız son satırın altı kesilir; okunmayan yazı kalmaz.
    let (clips, _, hidden) = table(600, 3);
    assert!(clips.len() == 1 && !hidden);
}

/// Boyu kesin satırdaki yüzen nesne kesilmez, yazısı taşsa da sığsa da (LibreOffice da böyle yapar).
/// Kesilen yazı söylenir; kesilmeyen nesne için uyarı yoktur.
#[test]
fn a_row_of_exact_height_does_not_cut_its_objects() {
    let square = r#"<wp:wrapSquare wrapText="bothSides"/>"#;
    for wrap in ["<wp:wrapNone/>", square] {
        for lines in [1, 3] {
            let more: String = (1..lines).map(|i| p("", &format!("satir{i}"))).collect();
            let object = shape(false, (60, 60), 0, wrap, "");
            let (doc, warnings) = made(Parts {
                body: &format!(
                    r#"<w:tbl><w:tr><w:trPr><w:trHeight w:val="400" w:hRule="exact"/></w:trPr><w:tc><w:p><w:r>{object}</w:r>{}</w:p>{more}</w:tc></w:tr></w:tbl>{}"#,
                    word("satir0"),
                    p("", "son")
                ),
                ..Default::default()
            });
            let (text, objects) = crate::odf::seen::uncut(&doc);
            assert!(
                (objects[0] - 60.0).abs() < 0.1,
                "{wrap} {lines} {objects:?}"
            );
            let seen = ["satir0", "satir1", "satir2"].map(|t| text.iter().any(|s| s == t));
            assert_eq!(seen, [true, lines == 3, false], "{wrap} {lines} {text:?}");
            let hidden = warnings.contains(&crate::Warning::HiddenContent);
            assert_eq!(hidden, lines == 3, "{wrap} {lines}");
        }
    }
}

/// Sonucu kayıtlı alan.
fn stored(code_: &str, result: &str) -> String {
    [
        field("begin"),
        code(code_),
        field("separate"),
        word(result),
        field("end"),
    ]
    .concat()
}

/// Bölümün sayfa sayısı ve sırası, sayı biçimleri; hesaplayamadığımız alanın kayıtlı sonucu.
#[test]
fn fields_count_sections_and_write_numbers_as_asked() {
    let section = |form: &str| {
        format!(
            r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:pgSz w:w="10000" w:h="10000"/><w:pgNumType w:fmt="{form}" w:start="1"/></w:sectPr></w:pPr></w:p>"#
        )
    };
    let line = |parts: &[String]| format!("<w:p>{}</w:p>", parts.concat());
    let toc = line(&[
        stored("PAGEREF son \\h", "x"),
        word("|"),
        stored("PAGEREF yok \\h", "77"),
        word("|"),
        stored("PAGE \\* CardText", "one"),
        word("|"),
        stored("PAGE \\* ALPHABETIC", "x"),
        word("|"),
        stored("PAGE \\# \"000\"", "x"),
    ]);
    let mark = r#"<w:bookmarkStart w:id="1" w:name="son"/><w:bookmarkEnd w:id="1"/>"#.to_owned();
    let l = lines(Parts {
        body: &[
            toc,
            p("<w:pageBreakBefore/>", "x"),
            section("lowerRoman"),
            line(&[mark, word("ikinci")]),
            section("numberInDash"),
        ]
        .concat(),
        banners: &[&line(&[
            stored("PAGE", "x"),
            word(" of "),
            stored("SECTIONPAGES", "x"),
            word(" in "),
            stored("SECTION", "x"),
        ])],
        ..Default::default()
    });
    for (page, text) in [
        (1, "- 1 -|77|one|A|001"),
        (1, "i of 2 in 1"),
        (2, "ii of 2 in 1"),
        (3, "- 1 - of 1 in 2"),
    ] {
        assert!(
            l.iter().any(|l| (l.0, l.3.as_str()) == (page, text)),
            "{text}: {l:?}"
        );
    }
}

/// Dipnotların biçimi, başlangıcı ve her sayfada ya da bölümde baştan sayılması.
#[test]
fn notes_are_numbered_as_asked() {
    let line = |i: usize, ppr: &str| {
        format!(
            r#"<w:p><w:pPr>{ppr}</w:pPr>{}<w:r><w:footnoteReference w:id="{i}"/></w:r></w:p>"#,
            word(&format!("p{i}:"))
        )
    };
    let notes: String = (1..=4)
        .map(|i| {
            format!(
                r#"<w:footnote w:id="{i}"><w:p><w:r><w:footnoteRef/></w:r>{}</w:p></w:footnote>"#,
                word(&format!("=n{i}"))
            )
        })
        .collect();
    let read = |settings: &str, section: &str| {
        let own = format!(r#"<w:sectPr>{section}<w:pgSz w:w="10000" w:h="10000"/></w:sectPr>"#);
        let l = lines(Parts {
            body: &[
                line(1, ""),
                line(2, &own),
                line(3, ""),
                line(4, "<w:pageBreakBefore/>"),
            ]
            .concat(),
            footnotes: &notes,
            settings: &format!("<w:footnotePr>{settings}</w:footnotePr>"),
            ..Default::default()
        });
        [1, 2, 3, 4].map(|i| {
            let body = &find(&l, &format!("p{i}:")).3;
            let note = &find(&l, &format!("=n{i}")).3;
            let (a, b) = (&body[3..], &note[..note.find('=').unwrap()]);
            assert_eq!(a, b);
            a.to_owned()
        })
    };
    assert_eq!(read("", ""), ["1", "2", "3", "4"]);
    let letters = r#"<w:numFmt w:val="lowerLetter"/><w:numStart w:val="3"/>"#;
    assert_eq!(read(letters, ""), ["c", "d", "e", "f"]);
    let each = r#"<w:numRestart w:val="eachSect"/>"#;
    assert_eq!(read(each, ""), ["1", "2", "1", "2"]);
    let each = r#"<w:numRestart w:val="eachPage"/>"#;
    assert_eq!(read(each, ""), ["1", "2", "1", "1"]);
    let own = format!("<w:footnotePr>{letters}</w:footnotePr>");
    assert_eq!(read("", &own), ["c", "d", "5", "6"]);
}

/// Genişlikleri farklı sütunlar eşit dizilir ve bu söylenir; aralık sütunların kendi yazdığıdır.
#[test]
fn uneven_columns_are_reported() {
    let read = |a: u32, b: u32| {
        let xml = format!(
            r#"{}<w:p><w:pPr><w:sectPr><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/><w:cols w:num="2" w:equalWidth="0"><w:col w:w="{a}" w:space="400"/><w:col w:w="{b}"/></w:cols></w:sectPr></w:pPr></w:p>"#,
            (0..40)
                .map(|i| p("", &format!("satir{i}.")))
                .collect::<String>()
        );
        let (doc, warnings) = made(Parts {
            body: &xml,
            ..Default::default()
        });
        let x = find(&text_lines(&doc), "satir39.").1;
        (x, warnings.contains(&crate::Warning::Columns))
    };
    // 190 punto sütun, 20 punto aralık.
    assert_eq!(read(3800, 3800), (50.0 + 190.0 + 20.0, false));
    assert_eq!(read(2000, 5600), (50.0 + 190.0 + 20.0, true));
}

/// Her satırında dipnot olan uzun tablo: her not bir kez, kendi satırının sayfasında ya da
/// sonrakindedir. (Eski yerleşimlerin bellekte birikmesi bu tabloda ölçüldü.)
#[test]
fn a_long_table_with_a_note_in_each_row() {
    let note = |i: usize| {
        format!(
            r#"<w:footnote w:id="{i}">{}</w:footnote>"#,
            p("", &format!("not{i}."))
        )
    };
    let notes: String = (1..=200).map(note).collect();
    // Birbirine bağlı ve bölünmeyen satırlarda da: notlar sayfayı küçültünce yer değiştiren satır
    // eskiden kayboluyordu.
    for (keep, whole, rows) in [
        ("", "", 200),
        ("<w:keepNext/>", "", 60),
        ("", "<w:cantSplit/>", 60),
        ("<w:keepNext/>", "<w:cantSplit/>", 20),
    ] {
        let row = |i: usize| {
            format!(
                r#"<w:tr><w:trPr>{whole}</w:trPr><w:tc><w:p><w:pPr>{keep}</w:pPr>{}<w:r><w:footnoteReference w:id="{i}"/></w:r></w:p>{}</w:tc></w:tr>"#,
                word(&format!("satir{i}.")),
                if whole.is_empty() {
                    String::new()
                } else {
                    p("", "x").repeat(i % 30)
                }
            )
        };
        let table: String = (1..=rows).map(row).collect();
        let l = lines(Parts {
            body: &format!(
                "{}<w:tbl>{table}</w:tbl>{}",
                p("", "ust").repeat(20),
                p("", "son")
            ),
            footnotes: &notes,
            ..Default::default()
        });
        for i in 1..=rows {
            for t in [format!("satir{i}."), format!("not{i}.")] {
                let count = l.iter().filter(|l| l.3.starts_with(&t)).count();
                assert_eq!(count, 1, "{t} {keep} {whole}");
            }
        }
        find(&l, "son");
    }
}

/// Birbirine bağlı satırların dipnotları da sayfada yer tutar: tablo notlarıyla birlikte sığmıyorsa
/// sonraki sayfaya bütün geçer, sayfadan uzunsa onu doldurur; her not işaretinin sayfasındadır.
/// (LibreOffice da böyle dizer.)
#[test]
fn a_kept_table_takes_its_footnotes_along() {
    let notes: String = (1..=7)
        .map(|i| {
            let text = p("", &format!("not{i}."));
            format!(r#"<w:footnote w:id="{i}">{text}</w:footnote>"#)
        })
        .collect();
    let table = |fill: usize, rows: usize, merged: bool| {
        let row = |i: usize| {
            let mark = if i.is_multiple_of(6) {
                format!(r#"<w:r><w:footnoteReference w:id="{}"/></w:r>"#, i / 6 + 1)
            } else {
                String::new()
            };
            let merge = match i % 3 {
                _ if !merged => "",
                0 => r#"<w:vMerge w:val="restart"/>"#,
                _ => "<w:vMerge/>",
            };
            format!(
                r#"<w:tr><w:tc><w:tcPr>{merge}</w:tcPr>{}</w:tc><w:tc><w:p><w:pPr><w:keepNext/></w:pPr>{}{mark}</w:p></w:tc></w:tr>"#,
                p("<w:keepNext/>", ""),
                word(&format!("satir{i}."))
            )
        };
        let rows: String = (0..rows).map(row).collect();
        lines(Parts {
            body: &format!(
                r#"{}<w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid>{rows}</w:tbl>{}"#,
                p("", "ust").repeat(fill),
                p("", "son")
            ),
            footnotes: &notes,
            ..Default::default()
        })
    };
    // Bir sayfa 34 satırdır; tablo notları olmadan ilk sayfanın kalanına sığar.
    for merged in [false, true] {
        for (fill, rows) in [
            (15, 18),
            (11, 22),
            (0, 18),
            (0, 33),
            (1, 33),
            (4, 40),
            (0, 40),
        ] {
            let l = table(fill, rows, merged);
            let at = |t: String| {
                let all: Vec<_> = l.iter().filter(|l| l.3.contains(&t)).collect();
                assert_eq!(all.len(), 1, "{t} {fill} {rows} {merged}");
                all[0].0
            };
            for i in 0..rows.div_ceil(6) {
                let pages = (at(format!("satir{}.", 6 * i)), at(format!("not{}.", i + 1)));
                assert_eq!(pages.0, pages.1, "not{} {fill} {rows} {merged}", i + 1);
            }
            let (first, last) = (at("satir0.".into()), at(format!("satir{}.", rows - 1)));
            let whole = rows < 30;
            assert_eq!(last - first, usize::from(!whole), "{fill} {rows} {merged}");
            let begins = if fill == 0 || (merged && rows == 40) {
                1
            } else {
                2
            };
            assert_eq!(first, begins, "{fill} {rows} {merged}");
        }
    }
}

/// Birbirine bağlı, notlu satırların arasında sayfadan yüksek bir satır: dizgi biter, hiçbir satır ve
/// not kaybolmaz. (Boş bir yerleşim sayfaya kabul edilince sayfalar bitmiyordu.)
#[test]
fn a_row_higher_than_the_page_among_kept_rows_with_footnotes() {
    let notes: String = (0..40)
        .map(|i| {
            let text = p("", &format!("not{i}."));
            format!(r#"<w:footnote w:id="{i}">{text}</w:footnote>"#)
        })
        .collect();
    let rows: String = (0..40)
        .map(|i| {
            let space = if i == 1 { r#"<w:spacing w:before="10000"/>"# } else { "" };
            format!(
                r#"<w:tr><w:tc><w:p><w:pPr><w:keepNext/>{space}</w:pPr>{}<w:r><w:footnoteReference w:id="{i}"/></w:r></w:p></w:tc></w:tr>"#,
                word(&format!("satir{i}."))
            )
        })
        .collect();
    let l = lines(Parts {
        body: &format!("{}<w:tbl>{rows}</w:tbl>{}", p("", "ust"), p("", "son")),
        footnotes: &notes,
        ..Default::default()
    });
    for i in 0..40 {
        for t in [format!("satir{i}."), format!("not{i}.")] {
            find(&l, &t);
        }
    }
    find(&l, "son");
}

/// Hücredeki yazının üstünde sayfadan yüksek bir şey (resim, boşluk) varsa yazı sonraki sayfada, kendi
/// satırında durur. Satırın parçaları ölçülürken başka, dizilirken başka yerden bölünüyordu: resmin
/// altındaki yazı sonraki satırın üstüne basılıyor, boşluğun altındaki sayfanın dışına çıkıp kayboluyordu.
#[test]
fn text_below_something_higher_than_the_page_stays_in_its_row() {
    let gap = r#"<w:spacing w:before="10000" w:after="0"/>"#;
    let picture = format!("<w:p>{}</w:p>", run(&shape(true, (40, 430), 0, "", "")));
    let cases = [
        format!("{picture}{}{}", p("", "alti"), p("", "ikinci")),
        format!("{}{}", p(gap, "alti"), p("", "ikinci")),
    ];
    for cell in &cases {
        for merged in [false, true] {
            for keep in ["", "<w:keepNext/>"] {
                let row = |i: usize| {
                    let merge = match i % 3 {
                        _ if !merged => "",
                        0 => r#"<w:vMerge w:val="restart"/>"#,
                        _ => "<w:vMerge/>",
                    };
                    let text = if i == 4 {
                        cell.clone()
                    } else {
                        p(keep, &format!("satir{i}."))
                    };
                    format!(
                        "<w:tr><w:tc><w:tcPr>{merge}</w:tcPr>{}</w:tc><w:tc>{text}</w:tc></w:tr>",
                        p(keep, "")
                    )
                };
                let rows: String = (0..9).map(row).collect();
                let l = body(&format!(
                    "{}<w:tbl>{rows}</w:tbl>{}",
                    p("", "ust"),
                    p("", "son")
                ));
                let at = |t: &str| {
                    let l = find(&l, t);
                    (l.0, l.2)
                };
                let (below, second, next) = (at("alti"), at("ikinci"), at("satir5."));
                assert_eq!(at("satir3.").0 + 2, below.0, "{merged} {keep} {l:?}");
                assert_eq!((below.0, below.0), (second.0, next.0), "{merged} {keep}");
                assert!((below.1 - 59.336).abs() < 0.1, "{merged} {keep} {l:?}");
                assert!((second.1 - below.1 - 11.5).abs() < 0.1, "{merged} {keep}");
                assert!((next.1 - second.1 - 11.5).abs() < 0.1, "{merged} {keep}");
            }
        }
    }
}

/// Sütunun başındaki resim sütundan yüksekse de orada durur; öteki sütun da daha yüksek değildir.
#[test]
fn a_picture_higher_than_the_column_leaves_no_column_empty() {
    let l = body(&format!(
        r#"<w:p>{}</w:p>{}<w:p><w:pPr><w:sectPr><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/><w:cols w:num="2" w:space="400"/></w:sectPr></w:pPr></w:p>"#,
        run(&shape(true, (40, 430), 0, "", "")),
        p("", "alti")
    ));
    let below = find(&l, "alti");
    assert_eq!(below.0, 1, "{l:?}");
    assert!(below.1 > 250.0 && below.2 < 70.0, "{l:?}");
}

/// Yinelenen başlıktaki hücre aşağıdaki satırlarla birleşikse belge yine çevrilir; yalnız başlık diye
/// işaretlenmiş satır yinelenir (LibreOffice da böyle dizer). Yazısı başlığa sığmayan birleşme
/// başlığı kendi sonuna kadar uzatır; o da uzaksa başlık yinelenmez.
#[test]
fn a_merged_cell_may_reach_out_of_the_repeated_header() {
    // Kaç satırın başlık, birleşmenin kaç satır olduğu ve yazısı → 2. sayfanın başı.
    let table = |rows: usize, tall: usize, text: &str| {
        let row = |i: usize| {
            let (merge, first) = match i {
                0 => (r#"<w:vMerge w:val="restart"/>"#, p("", text)),
                _ if i < tall => ("<w:vMerge/>", p("", "")),
                _ => ("", p("", &format!("sol{i}."))),
            };
            let head = if i == 0 { "<w:tblHeader/>" } else { "" };
            format!(
                r#"<w:tr><w:trPr>{head}</w:trPr><w:tc><w:tcPr>{merge}</w:tcPr>{first}</w:tc><w:tc>{}</w:tc></w:tr>"#,
                p("", &format!("sag{i}."))
            )
        };
        body(&format!(
            r#"<w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>{}</w:tbl>"#,
            (0..rows).map(row).collect::<String>()
        ))
    };
    let on = |l: &[Line], page: usize, t: &str| {
        l.iter()
            .filter(|l| (page == 0 || l.0 == page) && l.3.contains(t))
            .count()
    };
    let long = "uzun ".repeat(12);
    for (rows, tall, text, repeats) in [
        (60, 2, "BAS", 1),
        (60, 4, "BAS", 1),
        (60, 60, "BAS", 1),
        (60, 2, &long as &str, 2),
        (60, 60, &long, 0),
        (6, 2, "BAS", 1),
        (6, 6, "BAS", 1),
    ] {
        let l = table(rows, tall, text);
        let what = format!("{rows} {tall} {text}: {l:?}");
        for i in 0..rows {
            let t = format!("sag{i}.");
            let times = if i < repeats && rows > 6 { 2 } else { 1 };
            assert_eq!(on(&l, 0, &t), times, "{t} {what}");
            assert_eq!(on(&l, 0, &format!("sol{i}.")), usize::from(i >= tall));
        }
        assert_eq!(find(&l, &format!("sag{}.", rows - 1)).0, 1 + rows / 60);
        let word = text.split(' ').next().unwrap();
        assert!(on(&l, 1, word) > 0, "{what}");
        assert_eq!(on(&l, 2, word) > 0, rows > 6 && repeats > 0, "{what}");
        // Satır aralığı bozulmaz: birleşik hücrenin yazısı başlığı yükseltmez.
        if text == "BAS" {
            let gap = find(&l, "sag2.").2 - find(&l, "sag0.").2;
            assert!((gap - 23.0).abs() < 0.1, "{gap} {what}");
        }
    }
}

/// Her yazı bir kez, sayfanın yazı alanında.
fn each_once(l: &[Line], texts: &[&str], what: &str) {
    for t in texts {
        let all: Vec<_> = l.iter().filter(|l| l.3.contains(t)).collect();
        assert_eq!(all.len(), 1, "{t} {what} {l:?}");
        let y = all[0].2;
        assert!((50.0..451.0).contains(&y), "{t} {y} {what} {l:?}");
    }
}

/// Yinelenen başlığın altına sığmayan satır (resimli ya da bölünmeyen) sayfasını başlıksız alır, sayfadan
/// uzun başlık öteki satırlar gibi bölünür. Bunlar sayfanın altına taşıp kayboluyordu.
#[test]
fn what_does_not_fit_below_a_header_gets_a_page_without_it() {
    let table = |head: &str, row: &str, pr: &str| {
        let rows: String = (0..3)
            .map(|i| {
                format!(
                    "<w:tr><w:trPr>{pr}</w:trPr><w:tc>{row}{}</w:tc></w:tr>",
                    p("", &format!("satir{i}."))
                )
            })
            .collect();
        body(&format!(
            "<w:tbl><w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc>{head}</w:tc></w:tr>{rows}</w:tbl>{}",
            p("", "son")
        ))
    };
    let picture = |h: u32| format!("<w:p>{}</w:p>", run(&shape(true, (40, h), 0, "", "")));
    let texts = ["satir0.", "satir1.", "satir2.", "son"];
    let head = p("", "BAS").repeat(16);
    for (row, pr) in [
        (picture(300), ""),
        (picture(300), "<w:cantSplit/>"),
        (p("", "ust").repeat(24), "<w:cantSplit/>"),
        (picture(100), ""),
    ] {
        let l = table(&head, &row, pr);
        let what = format!("{} {pr}", row.len());
        each_once(&l, &texts, &what);
        let heads = l.iter().filter(|l| l.3.contains("BAS")).count();
        let times = if row == picture(100) { 2 } else { 1 };
        assert_eq!(heads, 16 * times, "{what}");
    }
    let long: String = (0..60).map(|i| p("", &format!("bas{i}."))).collect();
    let l = table(&long, &p("", "ust"), "");
    let heads: Vec<String> = (0..60).map(|i| format!("bas{i}.")).collect();
    each_once(
        &l,
        &heads.iter().map(String::as_str).collect::<Vec<_>>(),
        "",
    );
    each_once(&l, &texts, "uzun");
}

/// Birleşik hücredeki resim sayfadan uzunsa altındaki yazı, birleşmenin son satırı bölünmese de kaybolmaz.
#[test]
fn text_below_a_tall_picture_in_a_merged_cell() {
    let cell = |merge: &str, inner: &str| {
        format!("<w:tc><w:tcPr><w:vMerge{merge}/></w:tcPr>{inner}</w:tc>")
    };
    let picture = format!("<w:p>{}</w:p>", run(&shape(true, (40, 430), 0, "", "")));
    for tall in [2000, 6000, 8000] {
        let l = body(&format!(
            r#"<w:tbl><w:tr><w:trPr><w:trHeight w:val="{tall}"/></w:trPr>{}<w:tc>{}</w:tc></w:tr><w:tr><w:trPr><w:cantSplit/></w:trPr>{}<w:tc>{}</w:tc></w:tr></w:tbl>{}"#,
            cell(
                r#" w:val="restart""#,
                &format!("{picture}{}", p("", "alti"))
            ),
            p("", "yan0"),
            cell("", &p("", "")),
            p("", "yan1"),
            p("", "son")
        ));
        each_once(&l, &["yan0", "yan1", "alti", "son"], &tall.to_string());
    }
}

/// Dipnotu yüzünden sonraki sayfaya geçen hücre yazısı kaybolmaz: not o sayfayı alçaltınca satır,
/// çoktan basılmış sayfada kalacakmış gibi yeniden diziliyordu.
#[test]
fn text_that_moves_on_with_its_footnote_is_not_lost() {
    let notes: String = (0..2)
        .map(|i| {
            let text = p("", &format!("not{i}. {}", "uzun not ".repeat(20)));
            format!(r#"<w:footnote w:id="{i}">{text}</w:footnote>"#)
        })
        .collect();
    let gap = r#"<w:spacing w:before="0" w:after="6000"/>"#;
    let row = |i: usize| {
        format!(
            r#"<w:tr><w:tc><w:p><w:pPr>{gap}</w:pPr>{}<w:r><w:footnoteReference w:id="{i}"/></w:r></w:p>{}</w:tc></w:tr>"#,
            word(&format!("satir{i}.")),
            p("", &format!("alti{i}."))
        )
    };
    for fill in 0..12 {
        let l = lines(Parts {
            body: &format!(
                "{}<w:tbl>{}{}</w:tbl>{}",
                p("", "ust").repeat(fill),
                row(0),
                row(1),
                p("", "son")
            ),
            footnotes: &notes,
            ..Default::default()
        });
        let texts = [
            "satir0.", "satir1.", "alti0.", "alti1.", "not0.", "not1.", "son",
        ];
        each_once(&l, &texts, &fill.to_string());
    }
}

/// Yazısı yanından akan nesne, paragrafı sonraki sayfaya geçince onunla gider: iki sayfaya birden
/// basılmaz, paragrafının büyük üst aralığı yüzünden kâğıdın dışında da kalmaz.
#[test]
fn an_object_goes_with_its_paragraph_once() {
    let square = r#"<wp:wrapSquare wrapText="bothSides"/>"#;
    let words = "sozcuk ".repeat(60);
    for fill in 18..34 {
        for (from, y, height, gap) in [("page", 60, 300, 0), ("paragraph", 0, 30, 2000)] {
            let object = shape(false, (60, height), 0, square, &p("", "kutu"))
                .replacen("\"paragraph\"", &format!("\"{from}\""), 1)
                .replacen(
                    "<wp:posOffset>0</wp:posOffset></wp:positionV>",
                    &format!("<wp:posOffset>{}</wp:posOffset></wp:positionV>", y * 12700),
                    1,
                );
            let l = body(&format!(
                r#"{}{}<w:p><w:pPr><w:spacing w:before="{gap}"/></w:pPr>{}{}</w:p>{}"#,
                p("", "ust").repeat(fill),
                p("<w:keepNext/>", "bagli"),
                run(&object),
                word(&words),
                p("", "son")
            ));
            let what = format!("{fill} {from}");
            each_once(&l, &["kutu", "bagli", "son"], &what);
            assert_eq!(find(&l, "kutu").0, find(&l, "sozcuk").0, "{what}");
        }
    }
}

/// Yeri sayfaya göre verilen nesne, paragrafı hangi sütunda olursa olsun aynı yerdedir ve değdiği
/// bütün sütunların yazısı yanından akar. İkinci sütundaki sütun genişliği kadar sağa kayıyordu.
#[test]
fn an_object_placed_from_the_page_ignores_its_column() {
    let square = r#"<wp:wrapSquare wrapText="bothSides"/>"#;
    let page = |fill: usize, from: &str, x: i32, wrap: &str| {
        let object = shape(false, (90, 60), 0, wrap, &p("", "kutu"))
            .replacen(
                "relativeFrom=\"column\"",
                &format!("relativeFrom=\"{from}\""),
                1,
            )
            .replacen(
                "<wp:posOffset>0</wp:posOffset></wp:positionH>",
                &format!("<wp:posOffset>{}</wp:posOffset></wp:positionH>", x * 12700),
                1,
            );
        let above: String = (0..fill).map(|i| p("", &format!("satir{i}."))).collect();
        let body = format!(
            r#"{above}<w:p>{}{}</w:p>{}<w:p><w:pPr><w:sectPr><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/><w:cols w:num="2" w:space="400"/></w:sectPr></w:pPr></w:p>"#,
            run(&object),
            word("capa"),
            p("", "son")
        );
        pieces(Parts {
            body: &body,
            ..Default::default()
        })
    };
    // Sütunlar 50'de ve 260'ta başlar, 190 punto geniştir.
    for (from, x, at) in [
        ("margin", 0, 50.0),
        ("page", 50, 50.0),
        ("margin", 155, 205.0),
    ] {
        for wrap in [square, "<wp:wrapNone/>"] {
            for fill in [3, 40] {
                let l = page(fill, from, x, wrap);
                let what = format!("{from} {x} {fill} {}", wrap.len());
                each_once(&l, &["kutu", "capa", "son"], &what);
                let (object, anchor) = (find(&l, "kutu"), find(&l, "capa"));
                assert!((object.1 - at).abs() < 0.1, "{what} {l:?}");
                assert_eq!(anchor.1 >= 260.0, fill == 40, "{what}");
                let beside = |start: f64| {
                    let column = l.iter().filter(|l| (start..start + 190.0).contains(&l.1));
                    let rows = column.filter(|l| l.2 > object.2 + 1.0 && l.2 < object.2 + 45.0);
                    rows.map(|l| l.1).fold(f64::MAX, f64::min)
                };
                if wrap == square && fill == 40 {
                    let left = if at < 60.0 { 140.0 } else { 50.0 };
                    assert!((beside(50.0) - left).abs() < 0.1, "{what} {l:?}");
                    let right = if at < 60.0 { 260.0 } else { 295.0 };
                    assert!((beside(260.0) - right).abs() < 0.1, "{what} {l:?}");
                }
            }
        }
    }
}

/// Kutusuna sığmayan satırlar üst üste binmez. "Yazıya göre boyutlandır" işaretliyse kutu büyür ve
/// altındaki yazı da aşağı iner (yazı tipi başkaysa Word'ün yazdığı boy yetmeyebilir).
#[test]
fn text_that_does_not_fit_into_its_box() {
    let texts: String = (0..8).map(|i| p("", &format!("kutu{i}."))).collect();
    let page = |fit: &str| {
        let object = shape(
            false,
            (390, 40),
            0,
            r#"<wp:wrapSquare wrapText="bothSides"/>"#,
            &texts,
        )
        .replacen("bIns=\"0\"/>", &format!("bIns=\"0\">{fit}</wps:bodyPr>"), 1);
        body(&format!(
            "<w:p>{}{}</w:p>{}",
            run(&object),
            word("capa"),
            p("", "son")
        ))
    };
    for (fit, below) in [
        ("<a:noAutofit/>", 50.0 + 40.0),
        ("<a:spAutoFit/>", 50.0 + 92.0),
    ] {
        let l = page(fit);
        for i in 0..8 {
            let line = find(&l, &format!("kutu{i}."));
            let y = 59.336 + 11.5 * f64::from(i);
            assert!((line.2 - y).abs() < 0.5, "{fit} {i} {l:?}");
        }
        let y = find(&l, "capa").2;
        assert!((below..below + 12.0).contains(&y), "{fit} {y} {l:?}");
    }
}

/// Sayfanın ya da yazı alanının yüzdesiyle yazılmış boyut, yanındaki kesin boyuttan önce gelir.
#[test]
fn a_size_given_as_a_share_of_the_page() {
    let page = |share: &str| {
        let text = r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t>kutu</w:t></w:r></w:p>"#;
        let object = shape(false, (468, 40), 0, "<wp:wrapNone/>", text).replacen(
            "</wp:anchor>",
            &format!("{share}</wp:anchor>"),
            1,
        );
        let l = body(&format!("<w:p>{}</w:p>{}", run(&object), p("", "son")));
        find(&l, "kutu").1 + FONTS.width("Liberation Serif", false, "kutu") * 10.0
    };
    let wide = |from: &str, part: &str| {
        page(&format!(
            r#"<wp14:sizeRelH xmlns:wp14="x" relativeFrom="{from}"><wp14:pctWidth>{part}</wp14:pctWidth></wp14:sizeRelH>"#
        ))
    };
    assert!((page("") - 518.0).abs() < 0.1);
    assert!((wide("margin", "100000") - 450.0).abs() < 0.1);
    assert!((wide("margin", "50000") - 250.0).abs() < 0.1);
    assert!((wide("rightMargin", "100000") - 100.0).abs() < 0.1);
    // Sıfır: boyut yüzdeyle verilmemiş.
    assert!((wide("page", "0") - 518.0).abs() < 0.1);
}

/// Sayfanın son satırı sığıyor ama dipnotu sığmıyorsa satır notuyla birlikte sonraki sayfaya geçer
/// (Word'ün kendi PDF'lerinde de öyle).
#[test]
fn a_row_goes_with_its_footnote_to_the_next_page() {
    let mark = r#"<w:r><w:footnoteReference w:id="1"/></w:r>"#;
    for marked in [32, 33] {
        let rows: String = (0..40)
            .map(|i| {
                let mark = if i == marked { mark } else { "" };
                let text = word(&format!("satir{i}."));
                format!("<w:tr><w:tc><w:p>{text}{mark}</w:p></w:tc></w:tr>")
            })
            .collect();
        let l = lines(Parts {
            body: &format!("<w:tbl>{rows}</w:tbl>{}", p("", "son")),
            footnotes: &format!(r#"<w:footnote w:id="1">{}</w:footnote>"#, p("", "altnot")),
            ..Default::default()
        });
        let page = |t: &str| find(&l, t).0;
        let before = page(&format!("satir{}.", marked - 1));
        assert_eq!(
            (before, page(&format!("satir{marked}."))),
            (1, 2),
            "{marked}"
        );
        assert_eq!(page("altnot"), 2, "{marked}");
    }
}

/// "Satırları bir arada tut" ve "satır sayfaya bölünmesin", sayfadan uzun yazıda uygulanmaz; yoksa
/// sayfaya sığmayanı kaybolurdu.
#[test]
fn text_longer_than_a_page_is_never_lost() {
    let long: String = (0..120)
        .map(|i| format!("{}<w:r><w:br/></w:r>", word(&format!("uzun{i}."))))
        .collect();
    let long = format!("<w:p><w:pPr><w:keepLines/></w:pPr>{long}</w:p>");
    let table =
        format!("<w:tbl><w:tr><w:trPr><w:cantSplit/></w:trPr><w:tc>{long}</w:tc></w:tr></w:tbl>");
    let note = format!(
        r#"<w:p>{}<w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#,
        word("bir")
    );
    for (xml, footnote) in [(&long, ""), (&table, ""), (&note, long.as_str())] {
        let l = lines(Parts {
            body: &format!("{}{xml}{}", p("", "ust"), p("", "alt")),
            footnotes: &format!(r#"<w:footnote w:id="1">{footnote}</w:footnote>"#),
            ..Default::default()
        });
        for i in 0..120 {
            // Sayfanın yazı alanı 450. puntoda biter.
            let at = find(&l, &format!("uzun{i}."));
            assert!(at.2 < 451.0, "{at:?} {}", xml.len());
        }
        assert!(find(&l, "alt").0 <= 5);
    }
}

/// Elimizde olmayan yazı tipi, onunla yazılmış bir şey görünüyorsa söylenir; madde iminden sonraki
/// sekme ve boşluk görünmez.
#[test]
fn a_font_that_shows_nothing_is_not_reported() {
    let told = |body: &str| {
        let numbering = r#"<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="&#xF0B7;"/><w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol"/></w:rPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>"#;
        made(Parts {
            body,
            numbering,
            ..Default::default()
        })
        .1
    };
    let aptos = |inner: &str| {
        format!(
            r#"<w:p>{}<w:r><w:rPr><w:rFonts w:ascii="Aptos" w:hAnsi="Aptos"/></w:rPr>{inner}</w:r></w:p>"#,
            word("bir")
        )
    };
    let bullet = r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#;
    assert_eq!(told(&p(bullet, "madde")), []);
    assert_eq!(told(&aptos("<w:tab/>")), []);
    assert_eq!(told(&aptos(r#"<w:t xml:space="preserve">  </w:t>"#)), []);
    let missing = [crate::Warning::FontSubstituted];
    assert_eq!(told(&aptos("<w:t>iki</w:t>")), missing);
    let both = aptos("<w:t>iki</w:t><w:tab/>") + &p(bullet, "madde");
    assert_eq!(told(&both), missing);
    // Hiç tanımadığımız yazı tipi türüne göre Calibri ya da Cambria sayılır; bu da söylenir.
    let unknown = |t: &str| aptos(t).replace("Aptos", "Kurumsal Yazı");
    assert_eq!(told(&unknown("<w:t>iki</w:t>")), missing);
    assert_eq!(told(&unknown("<w:t xml:space=\"preserve\"> </w:t>")), []);
    // Boş satır, satır sonu ve dipnot ayırıcısı görünmez harflerle dizilir; yazı tipleri görünmez.
    assert_eq!(told(&aptos("<w:br/>")), []);
    let empty =
        r#"<w:p><w:pPr><w:rPr><w:rFonts w:ascii="Aptos" w:hAnsi="Aptos"/></w:rPr></w:pPr></w:p>"#;
    assert_eq!(told(&(p("", "bir") + empty + &p("", "iki"))), []);
    let styles = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Aptos" w:hAnsi="Aptos"/></w:rPr></w:rPrDefault></w:docDefaults>"#;
    let shown = r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/></w:rPr><w:t>bir</w:t></w:r></w:p>"#;
    let (_, warnings) = made(Parts {
        body: shown,
        styles,
        ..Default::default()
    });
    assert_eq!(warnings, []);
}
