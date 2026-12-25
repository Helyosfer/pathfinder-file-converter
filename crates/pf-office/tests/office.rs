//! Uçtan uca denemeler; belgeler burada üretilir.

use std::io::{Cursor, Write};
use std::sync::LazyLock;

use pf_office::{docx_to_pdf, xlsx_to_csv, xlsx_to_pdf, Fonts, Locale, OfficeError, Warning};
use zip::write::SimpleFileOptions;

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

fn pack(parts: &[(&str, String)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    for (n, t) in parts {
        z.start_file(*n, SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn rels(list: &[(&str, &str, &str, bool)]) -> String {
    let body: String = list
        .iter()
        .map(|(id, kind, target, ext)| {
            let mode = if *ext {
                r#" TargetMode="External""#
            } else {
                ""
            };
            format!(r#"<Relationship Id="{id}" Type="http://x/{kind}" Target="{target}"{mode}/>"#)
        })
        .collect();
    format!("<Relationships>{body}</Relationships>")
}

fn docx_with(body: &str, extra: &[(&str, &str, &str, bool)]) -> Vec<u8> {
    pack(&[
        (
            "_rels/.rels",
            rels(&[("a", "officeDocument", "word/document.xml", false)]),
        ),
        ("word/_rels/document.xml.rels", rels(extra)),
        (
            "word/document.xml",
            format!("<w:document {NS}><w:body>{body}</w:body></w:document>"),
        ),
    ])
}

fn xlsx(sheets: &[(&str, &str, &str)], shared: &str, styles: &str) -> Vec<u8> {
    let mut parts = vec![(
        "_rels/.rels",
        rels(&[("a", "officeDocument", "xl/workbook.xml", false)]),
    )];
    let names: Vec<String> = (0..sheets.len()).map(|i| format!("xl/s{i}.xml")).collect();
    let ids: Vec<(String, String)> = (0..sheets.len())
        .map(|i| (format!("s{i}"), format!("s{i}.xml")))
        .collect();
    let mut r: Vec<(&str, &str, &str, bool)> = ids
        .iter()
        .map(|(a, b)| (a.as_str(), "worksheet", b.as_str(), false))
        .collect();
    r.push(("ss", "sharedStrings", "ss.xml", false));
    r.push(("st", "styles", "st.xml", false));
    parts.push(("xl/_rels/workbook.xml.rels", rels(&r)));
    parts.push(("xl/ss.xml", format!("<sst>{shared}</sst>")));
    parts.push(("xl/st.xml", format!("<styleSheet>{styles}</styleSheet>")));
    let list: String = sheets
        .iter()
        .enumerate()
        .map(|(i, (n, state, _))| format!(r#"<sheet name="{n}" state="{state}" r:id="s{i}"/>"#))
        .collect();
    parts.push((
        "xl/workbook.xml",
        format!("<workbook {NS}><sheets>{list}</sheets></workbook>"),
    ));
    for (n, (_, _, data)) in names.iter().zip(sheets) {
        parts.push((n, format!("<worksheet>{data}</worksheet>")));
    }
    pack(&parts)
}

/// Programla gelen yazı tipleri; bir kez okunur.
fn fonts() -> &'static Fonts {
    static FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::bundled);
    &FONTS
}

fn csv(data: &[u8], l: Locale) -> String {
    let out = xlsx_to_csv(data, l).unwrap();
    String::from_utf8(out.sheets[0].data.clone())
        .unwrap()
        .trim_start_matches('\u{feff}')
        .to_owned()
}

#[test]
fn csv_keeps_values_and_quotes() {
    let sheet = r#"<cols><col min="3" max="3" width="9" hidden="1"/></cols><sheetData>
      <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><v>3.14159</v></c><c r="C1"><v>777</v></c><c r="D1" t="b"><v>1</v></c></row>
      <row r="2" hidden="1"><c r="A2"><v>888</v></c></row>
      <row r="4"><c r="B4" s="1"><v>46379</v></c><c r="D4" t="inlineStr"><is><t>a;b "c"</t></is></c></row>
    </sheetData>"#;
    let styles = r#"<cellXfs><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs>"#;
    let data = xlsx(
        &[("A", "visible", sheet)],
        "<si><t>çğ &amp; &#305;</t></si>",
        styles,
    );
    assert_eq!(
        csv(&data, Locale::Tr),
        "çğ & ı;3,14159;DOĞRU\r\n\r\n;2026-12-23;\"a;b \"\"c\"\"\"\r\n"
    );
    assert_eq!(
        csv(&data, Locale::En),
        "çğ & ı,3.14159,TRUE\r\n\r\n,2026-12-23,\"a;b \"\"c\"\"\"\r\n"
    );
    let out = xlsx_to_csv(&data, Locale::En).unwrap();
    assert_eq!(out.warnings, [Warning::HiddenContent]);
}

#[test]
fn hidden_sheets_stay_hidden() {
    let cell =
        |v: &str| format!(r#"<sheetData><row r="1"><c r="A1"><v>{v}</v></c></row></sheetData>"#);
    let (a, b) = (cell("1"), cell("2"));
    let data = xlsx(
        &[("Gizli", "veryHidden", &a), ("Açık", "visible", &b)],
        "",
        "",
    );
    let out = xlsx_to_csv(&data, Locale::En).unwrap();
    assert_eq!(out.sheets.len(), 1);
    assert_eq!(out.sheets[0].name, "Açık");
    let only = xlsx(&[("Gizli", "hidden", &a)], "", "");
    assert_eq!(
        xlsx_to_csv(&only, Locale::En).unwrap_err(),
        OfficeError::Empty
    );
}

#[test]
fn formula_without_result_is_reported() {
    let s = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>A1+1</f></c></row></sheetData>"#;
    let out = xlsx_to_csv(&xlsx(&[("A", "", s)], "", ""), Locale::En).unwrap();
    assert_eq!(out.warnings, [Warning::FormulaWithoutValue]);
}

#[test]
fn far_away_formatting_does_not_explode() {
    // Bütün sayfası boyanmış belge: tek değer, 16 bin sütunluk biçim.
    let s = r#"<cols><col min="1" max="16384" width="9"/></cols><sheetData>
        <row r="1"><c r="A1"><v>1</v></c><c r="XFD1" s="1"/></row><row r="1048576"><c r="A1048576" s="1"/></row></sheetData>"#;
    let st = r#"<fills><fill/><fill><patternFill patternType="solid"><fgColor rgb="FFFF0000"/></patternFill></fill></fills><cellXfs><xf/><xf fillId="1"/></cellXfs>"#;
    let r = xlsx_to_pdf(&xlsx(&[("A", "", s)], "", st), Locale::Tr, fonts()).unwrap();
    // Biçimli alan değerin en çok 20 sütun, 50 satır ötesine uzanır.
    assert!(r.pages <= 8, "{}", r.pages);
}

#[test]
fn encrypted_and_broken_files() {
    let ole = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0];
    assert_eq!(
        docx_to_pdf(&ole, fonts()).unwrap_err(),
        OfficeError::Encrypted
    );
    for bad in [&b""[..], b"PK\x03\x04", b"hello"] {
        assert_eq!(docx_to_pdf(bad, fonts()).unwrap_err(), OfficeError::Decode);
        assert_eq!(
            xlsx_to_csv(bad, Locale::En).unwrap_err(),
            OfficeError::Decode
        );
    }
}

#[test]
fn entity_bombs_are_refused() {
    let bomb = r#"<!DOCTYPE x [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]>"#;
    let doc = pack(&[
        ("_rels/.rels", rels(&[("a", "officeDocument", "word/document.xml", false)])),
        ("word/document.xml", format!("{bomb}<w:document {NS}><w:body><w:p><w:r><w:t>&b;</w:t></w:r></w:p></w:body></w:document>")),
    ]);
    assert_eq!(docx_to_pdf(&doc, fonts()).unwrap_err(), OfficeError::Decode);
}

#[test]
fn document_text_is_never_code() {
    // Kaynağa sızarsa dizgi ya hata verir ya da `panic` çalışır.
    for t in [
        r#"")#panic("x")"#,
        r"\",
        r#"\")"#,
        "#panic()",
        "]#panic()[",
        "$ x",
        "*/ /*",
        "\u{1}T0\u{1}",
    ] {
        let t = t
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('\u{1}', "");
        let body = format!(
            r#"<w:p><w:pPr><w:pStyle w:val="{0}"/></w:pPr><w:bookmarkStart w:name="{0}"/><w:hyperlink w:anchor="{0}"><w:r><w:rPr><w:rFonts w:ascii="{0}"/><w:color w:val="{0}"/><w:lang w:val="{0}"/></w:rPr><w:t>{0}</w:t></w:r></w:hyperlink></w:p>"#,
            t.replace('"', "&quot;")
        );
        docx_to_pdf(&docx_with(&body, &[]), fonts()).unwrap_or_else(|e| panic!("{t:?}: {e}"));
    }
}

#[test]
fn removed_and_hidden_text_is_left_out() {
    let body = r#"<w:p><w:r><w:t>kalan</w:t></w:r><w:del><w:r><w:delText>silinen</w:delText></w:r></w:del>
        <w:r><w:rPr><w:vanish/></w:rPr><w:t>gizli</w:t></w:r></w:p>"#;
    let r = docx_to_pdf(&docx_with(body, &[]), fonts()).unwrap();
    assert!(r.warnings.contains(&Warning::HiddenContent));
    assert!(r.warnings.contains(&Warning::TrackedChanges));
}

#[test]
fn outside_resources_are_reported_not_opened() {
    let body = r#"<w:p><w:r><w:pict><v:shape xmlns:v="v" style="width:10pt"><v:imagedata r:id="u"/></v:shape></w:pict></w:r>
        <w:hyperlink r:id="f"><w:r><w:t>yerel</w:t></w:r></w:hyperlink></w:p>"#;
    let ext = [
        ("u", "image", "http://127.0.0.1:9/a.png", true),
        ("f", "hyperlink", "file:///etc/passwd", true),
    ];
    let r = docx_to_pdf(&docx_with(body, &ext), fonts()).unwrap();
    assert!(r.warnings.contains(&Warning::ExternalImage));
    let has = |n: &[u8]| r.pdf.windows(n.len()).any(|w| w == n);
    assert!(!has(b"passwd") && !has(b"127.0.0.1"));
}

/// Çok derin tablo belgeyi durdurmaz; paragraflara açılır.
#[test]
fn deep_nesting_ends() {
    for depth in [60, 2000] {
        let open = "<w:tbl><w:tr><w:tc>".repeat(depth);
        let close = "</w:tc></w:tr></w:tbl>".repeat(depth);
        let body = format!("{open}<w:p><w:r><w:t>dip</w:t></w:r></w:p>{close}");
        let r = docx_to_pdf(&docx_with(&body, &[]), fonts()).unwrap();
        assert!(r.warnings.contains(&Warning::Nesting));
        assert_eq!(r.pages, 1);
    }
}

#[test]
fn empty_document_is_one_page() {
    assert_eq!(docx_to_pdf(&docx_with("", &[]), fonts()).unwrap().pages, 1);
}

#[test]
fn numbers_that_are_not_numbers_do_not_panic() {
    // `"NaN"` ve `"inf"` geçerli birer f64 olarak okunur.
    let wp = r#"xmlns:wp="p" xmlns:a="a" xmlns:g="g""#;
    for v in [
        "NaN", "inf", "-inf", "1e308", "-1e308", "NaNpt", "infcm", "1e308in",
    ] {
        let body = format!(
            r#"<w:p><w:pPr><w:ind w:left="{v}" w:right="{v}" w:firstLine="{v}"/><w:spacing w:before="{v}" w:after="{v}" w:line="{v}"/></w:pPr>
              <w:r><w:rPr><w:sz w:val="{v}"/></w:rPr><w:t>yazı</w:t></w:r>
              <w:r><w:drawing><wp:inline {wp}><wp:extent cx="{v}" cy="{v}"/><a:graphic><a:graphicData/></a:graphic></wp:inline></w:drawing></w:r></w:p>
            <w:tbl><w:tblPr><w:tblW w:w="{v}" w:type="pct"/></w:tblPr><w:tblGrid><w:gridCol w:w="{v}"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="{v}" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <w:sectPr><w:headerReference w:type="default" r:id="h"/><w:pgSz w:w="{v}" w:h="{v}"/><w:pgMar w:left="{v}" w:right="{v}" w:top="{v}" w:gutter="{v}"/><w:cols w:num="2" w:space="{v}"/></w:sectPr>"#
        );
        let doc = pack(&[
            (
                "_rels/.rels",
                rels(&[("a", "officeDocument", "word/document.xml", false)]),
            ),
            (
                "word/_rels/document.xml.rels",
                rels(&[("h", "header", "h.xml", false)]),
            ),
            (
                "word/document.xml",
                format!("<w:document {NS}><w:body>{body}</w:body></w:document>"),
            ),
            (
                "word/h.xml",
                format!("<w:hdr {NS}><w:p><w:r><w:t>üst</w:t></w:r></w:p></w:hdr>"),
            ),
        ]);
        docx_to_pdf(&doc, fonts()).unwrap_or_else(|e| panic!("docx {v}: {e}"));

        let sheet = format!(
            r#"<sheetFormatPr defaultColWidth="{v}" defaultRowHeight="{v}"/><cols><col min="1" max="1" width="{v}"/></cols>
            <sheetData><row r="1" ht="{v}"><c r="A1" s="1"><v>5</v></c></row></sheetData><pageMargins left="{v}" right="{v}" top="{v}" bottom="{v}"/><pageSetup scale="{v}"/>"#
        );
        let st = format!(
            r#"<fonts><font/><font><sz val="{v}"/><color theme="4" tint="{v}"/></font></fonts><cellXfs><xf/><xf fontId="1"/></cellXfs>"#
        );
        xlsx_to_pdf(&xlsx(&[("A", "", &sheet)], "", &st), Locale::Tr, fonts())
            .unwrap_or_else(|e| panic!("xlsx {v}: {e}"));
    }
}

/// 1×1 PNG.
const DOT: &[u8] = &[
    0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0,
    0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 13, b'I', b'D', b'A', b'T', 0x78, 0x9c,
    0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0, 0, 0, b'I',
    b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
];

#[test]
fn pictures_smaller_than_a_point_do_not_panic() {
    // 0,5 puntoluk grup: iç resmin alt sınırı (1 punto) grubun boyunu geçiyordu.
    let body = r#"<w:p><w:r><w:drawing><wp:inline xmlns:wp="p"><wp:extent cx="1" cy="1"/><a:graphic xmlns:a="a"><a:graphicData>
        <g:wgp xmlns:g="g"><g:pic><g:blipFill><a:blip r:embed="i"/></g:blipFill><g:spPr><a:xfrm><a:ext cx="1" cy="1"/></a:xfrm></g:spPr></g:pic></g:wgp>
        </a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    let document = format!("<w:document {NS}><w:body>{body}</w:body></w:document>");
    for (n, t) in [
        (
            "_rels/.rels",
            rels(&[("a", "officeDocument", "word/document.xml", false)]).into_bytes(),
        ),
        (
            "word/_rels/document.xml.rels",
            rels(&[("i", "image", "i.png", false)]).into_bytes(),
        ),
        ("word/document.xml", document.into_bytes()),
        ("word/i.png", DOT.to_vec()),
    ] {
        z.start_file(n, SimpleFileOptions::default()).unwrap();
        z.write_all(&t).unwrap();
    }
    docx_to_pdf(&z.finish().unwrap().into_inner(), fonts()).unwrap();
}

/// Metni PDF'ten okumak yazı tipi ister; burada çıktının ayrıştırılabilir olduğu ve uyarılar
/// denetlenir. Görünüm karşılaştırması depo dışındaki puanlama takımındadır.
fn drawn_docx(
    graphic: &str,
    rels_extra: &[(&str, &str, &str, bool)],
    parts: &[(&str, String)],
) -> Vec<u8> {
    let anchor = format!(
        r#"<w:p><w:r><w:drawing><wp:anchor xmlns:wp="p" behindDoc="0"><wp:positionH relativeFrom="page"><wp:posOffset>914400</wp:posOffset></wp:positionH>
        <wp:positionV relativeFrom="margin"><wp:align>bottom</wp:align></wp:positionV><wp:extent cx="1828800" cy="914400"/><wp:wrapSquare/>
        <a:graphic xmlns:a="a"><a:graphicData>{graphic}</a:graphicData></a:graphic></wp:anchor></w:drawing></w:r><w:r><w:t>yanındaki yazı</w:t></w:r></w:p>"#
    );
    let mut all = vec![
        (
            "_rels/.rels",
            rels(&[("a", "officeDocument", "word/document.xml", false)]),
        ),
        ("word/_rels/document.xml.rels", rels(rels_extra)),
        (
            "word/document.xml",
            format!("<w:document {NS}><w:body>{anchor}</w:body></w:document>"),
        ),
    ];
    all.extend(parts.iter().map(|(n, t)| (*n, t.clone())));
    pack(&all)
}

const CHART: &str = r#"<c:chartSpace xmlns:c="c"><c:chart><c:title><c:tx><c:rich><a:p xmlns:a="a"><a:r><a:t>Satış</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea>
    <c:barChart><c:barDir val="col"/><c:ser><c:idx val="0"/><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>Ocak</c:v></c:pt></c:strCache></c:strRef></c:cat>
    <c:val><c:numRef><c:f>A!$A$1:$A$2</c:f></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart>
    <c:catAx><c:axId val="1"/></c:catAx><c:valAx><c:axId val="2"/></c:valAx></c:plotArea><c:legend/></c:chart></c:chartSpace>"#;

#[test]
fn shapes_and_charts_are_drawn_without_warnings() {
    let shape = r#"<s:wsp xmlns:s="s"><s:spPr><a:prstGeom prst="star5"/><a:solidFill><a:schemeClr val="accent1"><a:lumMod val="50000"/></a:schemeClr></a:solidFill></s:spPr>
        <s:txbx><w:txbxContent><w:p><w:r><w:t>kutu</w:t></w:r></w:p></w:txbxContent></s:txbx><s:bodyPr anchor="ctr"/></s:wsp>"#;
    let r = docx_to_pdf(&drawn_docx(shape, &[], &[]), fonts()).unwrap();
    assert!(!r.warnings.contains(&Warning::Shape) && r.pages == 1);

    let chart = r#"<c:chart xmlns:c="c" r:id="c"/>"#;
    let rel = [("c", "chart", "chart.xml", false)];
    let r = docx_to_pdf(
        &drawn_docx(chart, &rel, &[("word/chart.xml", CHART.into())]),
        fonts(),
    )
    .unwrap();
    assert!(!r.warnings.contains(&Warning::Chart));

    // Bilinmeyen şekil sessizce geçilmez.
    let odd = shape.replace("star5", "yokBoyleSekil");
    let r = docx_to_pdf(&drawn_docx(&odd, &[], &[]), fonts()).unwrap();
    assert!(r.warnings.contains(&Warning::Shape));
}

#[test]
fn a_sheet_with_only_a_header_is_printed() {
    let s = r#"<sheetData/><headerFooter><oddHeader>&amp;C&amp;"Arial,Bold"&amp;14Başlık &amp;P/&amp;N</oddHeader></headerFooter>"#;
    assert_eq!(
        xlsx_to_pdf(&xlsx(&[("A", "", s)], "", ""), Locale::Tr, fonts())
            .unwrap()
            .pages,
        1
    );
    let bare = xlsx(&[("A", "", "<sheetData/>")], "", "");
    assert_eq!(
        xlsx_to_pdf(&bare, Locale::Tr, fonts()).unwrap_err(),
        OfficeError::Empty
    );
}

#[test]
fn unclear_conditional_rules_are_reported() {
    let sheet = |f: &str| {
        format!(
            r#"<sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData><conditionalFormatting sqref="A1"><cfRule type="expression" dxfId="0" priority="1"><formula>{f}</formula></cfRule></conditionalFormatting>"#
        )
    };
    let st = r#"<dxfs><dxf><fill><patternFill><bgColor rgb="FFFF0000"/></patternFill></fill></dxf></dxfs>"#;
    let run = |f: &str| {
        let s = sheet(f);
        xlsx_to_pdf(&xlsx(&[("A", "", &s)], "", st), Locale::Tr, fonts())
            .unwrap()
            .warnings
    };
    assert_eq!(run("A1&gt;3"), []);
    assert_eq!(run("TODAY()&gt;3"), [Warning::ConditionalFormatting]);
}

#[test]
fn overlapping_merges_do_not_break_the_page() {
    let s = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="C1"><v>2</v></c></row></sheetData>
        <mergeCells><mergeCell ref="A1:C2"/><mergeCell ref="B1:D1"/><mergeCell ref="A1:B1"/></mergeCells>"#;
    xlsx_to_pdf(&xlsx(&[("A", "", s)], "", ""), Locale::Tr, fonts()).unwrap();
}

/// EPUB içindeki dosyalar, sırayla.
fn epub(
    body: &str,
    extra: &[(&str, &str, &str, bool)],
    parts: &[(&str, String)],
) -> Vec<(String, String)> {
    let mut all = vec![
        (
            "_rels/.rels",
            rels(&[("a", "officeDocument", "word/document.xml", false)]),
        ),
        ("word/_rels/document.xml.rels", rels(extra)),
        (
            "word/document.xml",
            format!("<w:document {NS}><w:body>{body}</w:body></w:document>"),
        ),
    ];
    all.extend(parts.iter().map(|(n, t)| (*n, t.clone())));
    let book = pf_office::docx_to_epub(&pack(&all), "Dosya & adı", &Default::default()).unwrap();
    let mut z = zip::ZipArchive::new(Cursor::new(book.epub)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            let mut b = vec![];
            std::io::Read::read_to_end(&mut f, &mut b).unwrap();
            let text = String::from_utf8_lossy(&b).into_owned();
            if name.ends_with(".xhtml") || name.ends_with(".opf") || name.ends_with(".ncx") {
                assert!(!text.contains('\u{1}'), "{name}: çözülmemiş işaret");
            }
            (name, text)
        })
        .collect()
}

fn para(style: &str, text: &str) -> String {
    let s = if style.is_empty() {
        String::new()
    } else {
        format!(r#"<w:pPr>{style}</w:pPr>"#)
    };
    format!(r#"<w:p>{s}<w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

fn chapters(files: &[(String, String)]) -> Vec<&str> {
    files
        .iter()
        .filter(|f| f.0.contains("bolum-"))
        .map(|f| f.1.as_str())
        .collect()
}

#[test]
fn a_pasted_story_becomes_chapters() {
    // Wattpad'den yapıştırılmış gibi: hiçbir başlık biçimi yok.
    let body = [
        para("", "Kapak yazısı"),
        para("", "BÖLÜM 1: Kaçış"),
        para("", "İlk &lt;gün&gt; &amp; gece"),
        "<w:p/>".into(),
        para("", "Sonra"),
        para("", "Bölüm 2"),
        para("", "Son"),
    ]
    .concat();
    let f = epub(&body, &[], &[]);
    assert_eq!(f[0], ("mimetype".into(), "application/epub+zip".into()));
    let c = chapters(&f);
    assert_eq!(c.len(), 3);
    assert!(
        c[1].contains("<h1 id=\"h0\">BÖLÜM 1: Kaçış</h1>"),
        "{}",
        c[1]
    );
    assert!(c[1].contains("İlk &lt;gün&gt; &amp; gece"));
    assert!(c[1].contains("<p class=\"gap\">Sonra</p>"));
    let nav = &f.iter().find(|x| x.0.ends_with("nav.xhtml")).unwrap().1;
    assert!(nav.contains("bolum-002.xhtml#h0") && nav.contains("bolum-003.xhtml#h1"));
    assert!(f
        .iter()
        .any(|x| x.0.ends_with(".opf") && x.1.contains("<dc:title>Dosya &amp; adı</dc:title>")));
}

#[test]
fn headings_links_and_notes_survive() {
    let body = format!(
        r#"{}<w:p><w:r><w:t xml:space="preserve">düz </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">kalın </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>yazı</w:t></w:r><w:r><w:footnoteReference w:id="7"/></w:r></w:p>
        <w:p><w:hyperlink w:anchor="son"><w:r><w:t>ileri</w:t></w:r></w:hyperlink><w:hyperlink w:anchor="yok"><w:r><w:t>kayıp</w:t></w:r></w:hyperlink></w:p>
        {}<w:p><w:bookmarkStart w:name="son"/><w:r><w:t>varış</w:t></w:r></w:p>"#,
        para(r#"<w:outlineLvl w:val="0"/>"#, "Bir"),
        para(r#"<w:outlineLvl w:val="0"/>"#, "İki"),
    );
    let notes = format!(
        r#"<w:footnotes {NS}><w:footnote w:id="7">{}</w:footnote></w:footnotes>"#,
        para("", "açıklama")
    );
    let f = epub(
        &body,
        &[("n", "footnotes", "n.xml", false)],
        &[("word/n.xml", notes)],
    );
    let c = chapters(&f);
    assert_eq!(c.len(), 2);
    assert!(c[0].contains("düz <strong>kalın yazı</strong>"), "{}", c[0]);
    assert!(
        c[0].contains("href=\"#n1\"") && c[0].contains("id=\"n1\"") && c[0].contains("açıklama")
    );
    assert!(
        c[0].contains("<a href=\"bolum-002.xhtml#b0\">ileri</a>") && c[0].contains("<a>kayıp</a>")
    );
    assert!(c[1].contains("<span id=\"b0\"></span>varış"));
}

#[test]
fn links_next_to_underlined_text_and_ruby_stay_whole() {
    let u = |t: &str| format!(r#"<w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t>{t}</w:t></w:r>"#);
    let body = format!(
        r#"<w:p>{}<w:hyperlink r:id="w">{}{}</w:hyperlink>{}</w:p>
        <w:p><w:r><w:ruby><w:rt><w:r><w:t>oku</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>yaz</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>"#,
        u("ön"),
        u("bağ"),
        u("lantı"),
        u("son")
    );
    let link = [("w", "hyperlink", "https://example.com/?a=1&amp;b=2", true)];
    let f = epub(&body, &link, &[]);
    let c = chapters(&f)[0];
    let want =
        r#"<u>ön</u><a href="https://example.com/?a=1&amp;b=2"><u>bağlantı</u></a><u>son</u>"#;
    assert!(c.contains(want), "{c}");
    assert!(c.contains("<ruby>yaz<rt>oku</rt></ruby>"), "{c}");
}

#[test]
fn hidden_text_and_page_numbers_stay_out_of_the_book() {
    let body = r#"<w:p><w:r><w:t>kalan</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>gizli</w:t></w:r><w:del><w:r><w:delText>silinen</w:delText></w:r></w:del>
        <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>987654</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
    let all: String = epub(body, &[], &[]).into_iter().map(|f| f.1).collect();
    assert!(all.contains("kalan"));
    for t in ["gizli", "silinen", "PAGE", "987654"] {
        assert!(!all.contains(t), "{t}");
    }
    let empty = docx_with("<w:p/>", &[]);
    assert_eq!(
        pf_office::docx_to_epub(&empty, "x", &Default::default()).unwrap_err(),
        OfficeError::Empty
    );
}

/// Motor sayfaya sığmayan dipnotların erişilebilirlik etiketlerini kuramıyor; belge yine de PDF
/// olmalı.
#[test]
fn notes_that_overflow_the_page_still_make_a_pdf() {
    let run = |t: &str| {
        format!(
            r#"<w:r><w:rPr><w:sz w:val="24"/></w:rPr><w:t xml:space="preserve">{t}</w:t></w:r>"#
        )
    };
    let lorem = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.";
    let process = "Pagination is the process of dividing a document into discrete pages, either electronic pages or printed pages.";
    let enim = " Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.";
    let body = format!(
        r#"<w:p>{}</w:p><w:p><w:pPr><w:spacing w:line="240"/></w:pPr>{}<w:r>{}</w:r>{}</w:p><w:sectPr><w:pgSz w:w="11907" w:h="16839"/></w:sectPr>"#,
        run(&format!(" The quick brown fox jumps over the lazy dog while the farmer watches from the gate. {lorem}")),
        run(&format!("{lorem} {process}")),
        r#"<w:footnoteReference w:id="2"/>"#.repeat(21),
        run(enim),
    );
    let note = format!(
        " A long footnote: {process}{enim} A typesetting engine must decide where each line ends and where each page ends; small differences accumulate. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur."
    );
    let data = pack(&[
        (
            "_rels/.rels",
            rels(&[("a", "officeDocument", "word/document.xml", false)]),
        ),
        (
            "word/_rels/document.xml.rels",
            rels(&[
                ("s", "styles", "styles.xml", false),
                ("f", "footnotes", "footnotes.xml", false),
            ]),
        ),
        (
            "word/document.xml",
            format!("<w:document {NS}><w:body>{body}</w:body></w:document>"),
        ),
        (
            "word/styles.xml",
            format!(
                r#"<w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:hAnsiTheme="minorHAnsi"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="200" w:line="276"/></w:pPr></w:pPrDefault></w:docDefaults></w:styles>"#
            ),
        ),
        (
            "word/footnotes.xml",
            format!(
                r#"<w:footnotes {NS}><w:footnote w:id="2"><w:p><w:r><w:t xml:space="preserve">{note}</w:t></w:r></w:p></w:footnote></w:footnotes>"#
            ),
        ),
    ]);
    assert!(docx_to_pdf(&data, &Fonts::bundled()).is_ok());
}
