//! OpenDocument uçtan uca. Belgeler burada üretilir.

use std::io::{Cursor, Read, Write};
use std::sync::LazyLock;

use pf_office::{
    ods_to_pdf, odt_to_docx, odt_to_epub, odt_to_pdf, EbookOptions, Fonts, Locale, OfficeError,
    Rendered, Warning,
};
use zip::write::SimpleFileOptions;

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink""#;

fn pack(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    for (n, b) in parts {
        z.start_file(*n, SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// `styles`: kendiliğinden biçemler; `body`: `office:text` içeriği.
fn odt_with(styles: &str, body: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let content = format!(
        "<office:document-content {NS}><office:automatic-styles>{styles}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"
    );
    let common = format!(
        r#"<office:document-styles {NS}><office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt" fo:language="tr" fo:country="TR"/></style:default-style>
        <style:style style:name="Heading_20_1" style:family="paragraph" style:default-outline-level="1"/><style:style style:name="Standard" style:family="paragraph"/></office:styles></office:document-styles>"#
    );
    let mut parts: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/vnd.oasis.opendocument.text"),
        ("content.xml", content.as_bytes()),
        ("styles.xml", common.as_bytes()),
    ];
    parts.extend(extra);
    pack(&parts)
}

fn odt(styles: &str, body: &str) -> Vec<u8> {
    odt_with(styles, body, &[])
}

/// Programla gelen yazı tipleri; bir kez okunur.
fn fonts() -> &'static Fonts {
    static FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::bundled);
    &FONTS
}

/// Çevrilen paketin bir bölümü.
fn part(data: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut out = String::new();
    z.by_name(name).unwrap().read_to_string(&mut out).unwrap();
    out
}

fn document(styles: &str, body: &str) -> String {
    part(
        &odt_to_docx(&odt(styles, body)).unwrap().data,
        "word/document.xml",
    )
}

/// Yalnız görünen yazı.
fn text(xml: &str) -> String {
    const OPEN: &str = "<w:t xml:space=\"preserve\">";
    xml.split(OPEN)
        .skip(1)
        .map(|t| &t[..t.find("</w:t>").unwrap()])
        .collect()
}

#[test]
fn spaces_tabs_and_breaks_follow_the_rules() {
    let d = document(
        "",
        "<text:p>  bir\n   iki <text:s text:c=\"2\"/>üç<text:span> dört</text:span><text:tab/>beş<text:line-break/>altı &amp; &lt;yedi&gt;</text:p>",
    );
    assert_eq!(text(&d), "bir iki   üç dörtbeşaltı &amp; &lt;yedi&gt;");
    assert!(d.contains("<w:tab/>") && d.contains("<w:br/>"));
}

#[test]
fn lists_and_numbered_headings_get_their_labels() {
    let styles = r#"<text:list-style style:name="L"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix=")"/><text:list-level-style-bullet text:level="2" text:bullet-char="•"/></text:list-style>"#;
    let body = r#"<text:list text:style-name="L"><text:list-item><text:p>a</text:p><text:p>a2</text:p><text:list><text:list-item><text:p>b</text:p></text:list-item></text:list></text:list-item>
        <text:list-item text:start-value="7"><text:p>c</text:p></text:list-item></text:list>"#;
    let out = odt_to_docx(&odt(styles, body)).unwrap().data;
    let n = part(&out, "word/numbering.xml");
    for want in ["\"1)\"", "\"•\"", "\"7)\""] {
        assert!(
            n.contains(&format!("<w:lvlText w:val={want}/>")),
            "{want}: {n}"
        );
    }
    // Maddenin ikinci paragrafı numarasızdır.
    assert_eq!(
        part(&out, "word/document.xml").matches("<w:numPr>").count(),
        3
    );
}

#[test]
fn a_flat_file_and_a_packed_file_give_the_same_document() {
    let body = "<text:h text:outline-level=\"1\">Baş</text:h><text:p>gövde</text:p>";
    let flat = format!(
        r#"<?xml version="1.0"?><office:document {NS} office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text>{body}</office:text></office:body></office:document>"#
    );
    let a = odt_to_docx(flat.as_bytes()).unwrap().data;
    assert_eq!(text(&part(&a, "word/document.xml")), "Başgövde");
    assert_eq!(text(&document("", body)), "Başgövde");
}

#[test]
fn encrypted_and_broken_files() {
    let manifest = br#"<manifest:manifest><manifest:file-entry manifest:full-path="content.xml"><manifest:encryption-data/></manifest:file-entry></manifest:manifest>"#;
    let locked = odt_with(
        "",
        "<text:p>x</text:p>",
        &[("META-INF/manifest.xml", manifest)],
    );
    assert_eq!(
        odt_to_pdf(&locked, fonts()).unwrap_err(),
        OfficeError::Encrypted
    );
    assert!(pf_office::odf_encrypted(&locked));
    // ODF 1.4: bütün paket tek şifreli bölüm.
    let whole = pack(&[
        ("mimetype", b"application/vnd.oasis.opendocument.text"),
        ("encrypted-package", b"xx"),
    ]);
    assert_eq!(
        odt_to_pdf(&whole, fonts()).unwrap_err(),
        OfficeError::Encrypted
    );
    assert!(!pf_office::odf_encrypted(&odt("", "")));
    // Parolalı makro kitaplığı belgeyi kilitlemez.
    let macros = br#"<manifest:manifest><manifest:file-entry manifest:full-path="content.xml"/><manifest:file-entry manifest:full-path="Basic/A/B.xml"><manifest:encryption-data/></manifest:file-entry></manifest:manifest>"#;
    let open = odt_with(
        "",
        "<text:p>x</text:p>",
        &[("META-INF/manifest.xml", macros)],
    );
    assert!(!pf_office::odf_encrypted(&open));
    odt_to_pdf(&open, fonts()).unwrap();
    for bad in [&b""[..], b"PK\x03\x04", b"hello", b"<office:document/>"] {
        assert_eq!(odt_to_pdf(bad, fonts()).unwrap_err(), OfficeError::Decode);
    }
    let bomb = format!(
        r#"<!DOCTYPE x [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]><office:document {NS}><office:body><office:text><text:p>&b;</text:p></office:text></office:body></office:document>"#
    );
    assert_eq!(
        odt_to_pdf(bomb.as_bytes(), fonts()).unwrap_err(),
        OfficeError::Decode
    );
}

#[test]
fn what_is_left_out_is_reported() {
    let warn = |body: &str| odt_to_pdf(&odt("", body), fonts()).unwrap().warnings;
    let p = |x: &str| warn(&format!("<text:p>a{x}</text:p>"));
    assert_eq!(warn("<text:p>a</text:p>"), []);
    assert_eq!(
        p("<office:annotation><text:p>not</text:p></office:annotation>"),
        [Warning::Comments]
    );
    assert_eq!(
        warn(
            r#"<text:tracked-changes><text:changed-region><text:deletion><text:p>silinen</text:p></text:deletion></text:changed-region></text:tracked-changes><text:p>a</text:p>"#
        ),
        [Warning::TrackedChanges]
    );
    assert_eq!(
        warn(
            r#"<text:section text:display="none"><text:p>gizli</text:p></text:section><text:p>a</text:p>"#
        ),
        [Warning::HiddenContent]
    );
    let frame = |inside: &str| {
        p(&format!(
            r#"<draw:frame text:anchor-type="as-char" svg:width="1cm" svg:height="1cm">{inside}</draw:frame>"#
        ))
    };
    assert_eq!(
        frame(r#"<draw:image xlink:href="http://127.0.0.1:9/a.png"/>"#),
        [Warning::ExternalImage]
    );
    assert_eq!(
        frame(r#"<draw:image xlink:href="Pictures/yok.png"/>"#),
        [Warning::ExternalImage]
    );
    assert_eq!(
        frame(r#"<draw:object-ole xlink:href="./Object 1"/>"#),
        [Warning::EmbeddedObject]
    );
    let scene = r#"<dr3d:scene xmlns:dr3d="d" svg:width="1cm" svg:height="1cm"/>"#;
    assert_eq!(p(scene), [Warning::Shape]);
    // Zemindeki resim de öyle.
    let back = r#"<style:style style:name="P" style:family="paragraph"><style:paragraph-properties><style:background-image xlink:href="Pictures/a.png"/></style:paragraph-properties></style:style>"#;
    let doc = odt(back, r#"<text:p text:style-name="P">a</text:p>"#);
    assert_eq!(
        odt_to_docx(&doc).unwrap().warnings,
        [Warning::UnsupportedImage]
    );
}

/// `İ`/`i` ve `I`/`ı` yalnız Türkçe yazıda böyle eşleşir.
#[test]
fn turkish_letters_change_case_the_turkish_way() {
    let styles = |lang: &str| {
        ["lowercase", "capitalize"].map(|k| {
            format!(r#"<style:style style:name="{k}" style:family="text"><style:text-properties fo:text-transform="{k}" {lang}/></style:style>"#)
        })
        .concat()
    };
    let body = r#"<text:p><text:span text:style-name="lowercase">İĞDE ILIK</text:span> <text:span text:style-name="capitalize">istanbul ılık iğde</text:span></text:p>"#;
    assert_eq!(
        text(&document(&styles(""), body)),
        "iğde ılık İstanbul Ilık İğde"
    );
    let english = r#"fo:language="en" fo:country="US""#;
    assert_eq!(
        text(&document(&styles(english), body)),
        "i\u{307}ğde ilik Istanbul Ilık Iğde"
    );
}

/// Bağlantı veren (`draw:a`), sayfaya tutturulmuş kutunun yazısı kaybolmaz.
#[test]
fn a_linked_box_on_the_page_is_kept() {
    let d = document(
        "",
        r#"<draw:a xlink:href="http://example.org/"><draw:frame text:anchor-type="page" text:anchor-page-number="1" svg:x="3cm" svg:y="9cm" svg:width="6cm" svg:height="2cm"><draw:text-box><text:p>kutu</text:p></draw:text-box></draw:frame></draw:a><text:p>gövde</text:p>"#,
    );
    assert_eq!(text(&d), "kutugövde");
    // Biçemi olmayan kutu düz çerçevedir; şekillerin mavi dolgusunu almaz.
    assert!(!d.contains("729FCF"), "{d}");
}

fn png(color: [u8; 3]) -> Vec<u8> {
    let mut out = Cursor::new(vec![]);
    image::RgbImage::from_pixel(40, 40, image::Rgb(color))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn shapes_filled_with_a_picture_show_it() {
    let doc = |repeat: &str, shape: &str| {
        let styles = format!(
            r#"<draw:fill-image draw:name="B" xlink:href="Pictures/a.png"/><style:style style:name="g" style:family="graphic"><style:graphic-properties draw:fill="bitmap" draw:fill-image-name="B" style:repeat="{repeat}"/></style:style>"#
        );
        let body = format!(
            r#"<text:p>a<{shape} draw:style-name="g" svg:width="100pt" svg:height="50pt" svg:x="0cm" svg:y="0cm"/></text:p>"#
        );
        let data = odt_with(&styles, &body, &[("Pictures/a.png", &png([200, 10, 20]))]);
        let out = odt_to_docx(&data).unwrap();
        odt_to_pdf(&data, fonts()).unwrap();
        (part(&out.data, "word/document.xml"), out.warnings)
    };
    let (d, w) = doc("stretch", "draw:rect");
    assert_eq!((d.matches("<pic:pic>").count(), w.as_slice()), (1, &[][..]));
    assert!(!d.contains("729FCF"), "{d}");
    // 40 piksel 30 puntodur: ortadaki parçanın iki yanında dörder parça sığar.
    assert_eq!(
        doc("repeat", "draw:rect").0.matches("<pic:pic>").count(),
        15
    );
    // Elips resmi keser; çerçevesini doldurmayan şekilde resmin ortalama rengi kalır.
    let pictures = |d: &str| d.matches("<pic:pic>").count();
    let (d, w) = doc("stretch", "draw:ellipse");
    assert_eq!((pictures(&d), w), (1, vec![]));
    let star =
        r#"draw:polygon svg:viewBox="0 0 10 10" draw:points="5,0 6,4 10,5 6,6 5,10 4,6 0,5 4,4""#;
    let (d, w) = doc("stretch", star);
    assert_eq!((pictures(&d), w), (0, vec![Warning::Shape]));
    assert!(d.contains("C80A14"), "{d}");
}

/// Zemini olmayan tarama, çizgilerinin seyrek rengiyle gösterilir ve bildirilir.
#[test]
fn a_hatched_shape_keeps_a_tint_of_its_lines() {
    let styles = r##"<draw:hatch draw:name="H" draw:color="#ff0000"/><style:style style:name="g" style:family="graphic"><style:graphic-properties draw:fill="hatch" draw:fill-hatch-name="H"/></style:style>"##;
    let body = r#"<text:p>a<draw:rect draw:style-name="g" svg:width="2cm" svg:height="1cm" svg:x="0cm" svg:y="0cm"/></text:p>"#;
    let out = odt_to_docx(&odt(styles, body)).unwrap();
    let d = part(&out.data, "word/document.xml");
    let tint = r#"<a:srgbClr val="FF0000"><a:alpha val="25000"/>"#;
    assert!(d.contains(tint), "{d}");
    assert_eq!(out.warnings, [Warning::Shape]);
}

/// Zeminin küçücük parçası önce büyütülür: sayfa on binlerce resimle dolmaz, zemin de kaybolmaz.
#[test]
fn a_small_tile_still_fills_the_page() {
    let mut tile = Cursor::new(vec![]);
    image::RgbImage::from_pixel(2, 2, image::Rgb([200, 10, 20]))
        .write_to(&mut tile, image::ImageFormat::Png)
        .unwrap();
    let content = format!(
        "<office:document-content {NS}><office:body><office:text><text:p>a</text:p></office:text></office:body></office:document-content>"
    );
    let styles = format!(
        r#"<office:document-styles {NS}><office:automatic-styles><style:page-layout style:name="pm"><style:page-layout-properties fo:page-width="10cm" fo:page-height="10cm" fo:margin="1cm"><style:background-image xlink:href="Pictures/a.png"/></style:page-layout-properties></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm"/></office:master-styles></office:document-styles>"#
    );
    let data = pack(&[
        ("mimetype", b"application/vnd.oasis.opendocument.text"),
        ("content.xml", content.as_bytes()),
        ("styles.xml", styles.as_bytes()),
        ("Pictures/a.png", &tile.into_inner()),
    ]);
    let head = part(&odt_to_docx(&data).unwrap().data, "word/header1.xml");
    let n = head.matches("<pic:pic>").count();
    assert!((9..2000).contains(&n), "{n}");
}

/// Boyu sabit çerçeveden taşan yazı görünmez; şekilden ve büyüyen çerçeveden taşar. Bağlandığı
/// çerçeve belgede yoksa çerçeve tek başınadır.
#[test]
fn only_a_frame_of_fixed_height_cuts_its_text() {
    let clip = |style: &str, frame: &str, inside: &str| {
        let styles = r#"<style:style style:name="f" style:family="graphic" style:parent-style-name="Frame"/><style:style style:name="s" style:family="graphic"/>"#;
        let body = format!(
            r#"<text:p><draw:frame draw:style-name="{style}" svg:width="3cm" {frame}><draw:text-box {inside}><text:p>a</text:p></draw:text-box></draw:frame></text:p>"#
        );
        document(styles, &body).contains("pfClip")
    };
    let tall = r#"svg:height="1cm""#;
    assert!(clip("f", tall, ""));
    assert!(!clip("s", tall, ""));
    assert!(!clip("f", "", r#"fo:min-height="1cm""#));
    assert!(clip("f", tall, r#"draw:chain-next-name="b""#));
}

/// 10×10 cm sayfa, 1 cm kenar. `first`: ilk sayfa başka biçemde (üst kenar 4 cm, üst bilgisiz);
/// olağan sayfanın 2 cm yüksek üst bilgisi vardır.
fn paged(first: bool, styles: &str, body: &str) -> String {
    let layout = |n: &str, top: &str, head: &str| {
        format!(
            r#"<style:page-layout style:name="{n}"><style:page-layout-properties fo:page-width="10cm" fo:page-height="10cm" fo:margin="1cm" fo:margin-top="{top}"/><style:header-style>{head}</style:header-style></style:page-layout>"#
        )
    };
    let start = if first { "Ilk" } else { "Standard" };
    let xml = format!(
        r#"<office:document {NS}><office:automatic-styles>{}{}<style:style style:name="P" style:family="paragraph" style:master-page-name="{start}"/>{styles}</office:automatic-styles>
        <office:master-styles><style:master-page style:name="Ilk" style:page-layout-name="i" style:next-style-name="Standard"/><style:master-page style:name="Standard" style:page-layout-name="s"><style:header><text:p>üst</text:p></style:header></style:master-page></office:master-styles>
        <office:body><office:text>{body}</office:text></office:body></office:document>"#,
        layout("i", "4cm", ""),
        layout(
            "s",
            "1cm",
            r#"<style:header-footer-properties fo:min-height="2cm"/>"#
        ),
    );
    part(
        &odt_to_docx(xml.as_bytes()).unwrap().data,
        "word/document.xml",
    )
}

/// `wp:posOffset` değerleri, santimetrenin onda biri.
fn offsets(d: &str) -> Vec<i64> {
    let mm = |p: &str| p.split('<').next().unwrap().parse::<f64>().unwrap() / 36_000.0;
    let all = d.split("<wp:posOffset>").skip(1);
    all.map(|p| mm(p).round() as i64).collect()
}

fn floating(name: &str, wrap: &str, rel: &str) -> String {
    format!(
        r#"<style:style style:name="{name}" style:family="graphic"><style:graphic-properties style:wrap="{wrap}" style:run-through="foreground" style:horizontal-pos="from-left" style:horizontal-rel="{rel}" style:vertical-pos="from-top" style:vertical-rel="{rel}"/></style:style>"#
    )
}

fn rect(style: &str, x: &str, y: &str, more: &str) -> String {
    format!(
        r#"<draw:rect draw:style-name="{style}" text:anchor-type="paragraph" svg:x="{x}" svg:y="{y}" svg:width="4cm" svg:height="2cm" {more}/>"#
    )
}

#[test]
fn objects_outside_the_paper_are_pulled_back() {
    let styles = floating("g", "run-through", "page") + &floating("p", "run-through", "paragraph");
    let at = |style: &str, x: &str, y: &str| {
        let body = format!(
            r#"<text:p text:style-name="P">a{}</text:p>"#,
            rect(style, x, y, "")
        );
        offsets(&paged(false, &styles, &body))
    };
    assert_eq!(at("g", "3cm", "2cm"), [30, 20]);
    assert_eq!(at("g", "20cm", "30cm"), [60, 80]);
    assert_eq!(at("g", "-9cm", "-9cm"), [0, 0]);
    // Paragrafa göre: sol kenar 1 cm içeridedir; düşey yeri motor bilir.
    assert_eq!(at("p", "20cm", "1cm"), [50, 10]);
    assert_eq!(at("p", "-9cm", "1cm"), [-10, 10]);
}

#[test]
fn objects_know_the_page_style_and_the_header_above_them() {
    let styles =
        floating("o", "run-through", "page-content") + &floating("w", "parallel", "page-content");
    let at = |first: bool, style: &str| {
        let body = format!(
            r#"<text:p text:style-name="P">a{}</text:p>"#,
            rect(style, "0cm", "1cm", "")
        );
        offsets(&paged(first, &styles, &body))
    };
    // Olağan sayfa: 1 cm kenar + 2 cm üst bilgi; ilk sayfa: 4 cm kenar.
    assert_eq!(
        (at(false, "o"), at(true, "o")),
        (vec![10, 40], vec![10, 50])
    );
    // Yazının sardığı nesneyi motor o sayfanın üst bilgisinin altından sayar; ilk sayfada yoktur.
    assert_eq!(
        (at(false, "w"), at(true, "w")),
        (vec![10, 20], vec![10, 50])
    );
}

#[test]
fn drawings_over_each_other_keep_their_order() {
    let styles = floating("g", "parallel", "page");
    let across = |d: &str| -> Vec<i64> { offsets(d).into_iter().step_by(2).collect() };
    let body = format!(
        r#"<text:p text:style-name="P">a{}b{}c{}</text:p>"#,
        rect("g", "1cm", "1cm", r#"draw:z-index="7""#),
        rect("g", "2cm", "1cm", r#"draw:z-index="3""#),
        rect("g", "3cm", "1cm", r#"draw:z-index="5""#)
    );
    let d = paged(false, &styles, &body);
    assert_eq!(across(&d), [20, 30, 10]);
    assert_eq!(text(&d), "abc");

    // Sayfaya bağlı olanlar da aynı sıraya girer.
    let page = r#"text:anchor-type="page" text:anchor-page-number="1""#;
    let body = [("1cm", 7), ("2cm", 3)]
        .map(|(x, z)| {
            rect("g", x, "1cm", &format!(r#"draw:z-index="{z}""#))
                .replace(r#"text:anchor-type="paragraph""#, page)
        })
        .concat()
        + &format!(
            r#"<text:p text:style-name="P">a{}</text:p>"#,
            rect("g", "3cm", "1cm", r#"draw:z-index="5""#)
        );
    let d = paged(false, &styles, &body);
    assert_eq!(across(&d), [20, 30, 10]);
}

#[test]
fn a_page_style_inside_a_section_keeps_its_columns() {
    let styles = r#"<style:style style:name="S" style:family="section"><style:section-properties><style:columns fo:column-count="2" fo:column-gap="1cm"/></style:section-properties></style:style>"#;
    let body = r#"<text:section text:style-name="S"><text:p text:style-name="P">a</text:p></text:section><text:p>b</text:p>"#;
    let d = paged(false, styles, body);
    let columns = r#"<w:cols w:num="2" w:space="567.0"/>"#;
    assert_eq!(d.matches(columns).count(), 1, "{d}");
}

#[test]
fn a_page_background_stays_inside_the_margins_unless_it_says_so() {
    let run = |page: &str, drawing: &str| {
        let xml = format!(
            r##"<office:document {NS}><office:automatic-styles><style:page-layout style:name="pm"><style:page-layout-properties fo:page-width="10cm" fo:page-height="10cm" fo:margin="1cm" {page}/></style:page-layout><style:style style:name="dp" style:family="drawing-page"><style:drawing-page-properties {drawing}/></style:style></office:automatic-styles>
            <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm" draw:style-name="dp"/></office:master-styles><office:body><office:text><text:p>a</text:p></office:text></office:body></office:document>"##
        );
        let data = odt_to_docx(xml.as_bytes()).unwrap().data;
        let whole =
            part(&data, "word/document.xml").contains(r#"<w:background w:color="99CCFF"/>"#);
        let mut z = zip::ZipArchive::new(Cursor::new(&data[..])).unwrap();
        // Kenar boşluğunun içindeki zemin, üst bilgiye bağlı bir dikdörtgendir: 1 cm = 360000 EMU.
        let inside = z.by_name("word/header1.xml").is_ok()
            && part(&data, "word/header1.xml").contains(r#"<a:off x="360"#);
        (whole, inside)
    };
    let color = r##"fo:background-color="#99ccff""##;
    assert_eq!(run(color, ""), (false, true));
    let full = r##"draw:fill="solid" draw:fill-color="#99ccff" draw:background-size="full""##;
    assert_eq!(run("", full), (true, false));
    assert_eq!(
        run(r##"fo:background-color="#ff0000""##, full),
        (true, false)
    );
}

#[test]
fn document_text_is_never_code() {
    for t in [
        r#"")#panic("x")"#,
        r"\",
        "#panic()",
        "]#panic()[",
        "$ x",
        "*/ /*",
    ] {
        let q = t.replace('"', "&quot;");
        let body = format!(
            r##"<text:h text:outline-level="1" text:style-name="{q}">{t}</text:h><text:p><text:a xlink:href="{q}">{t}</text:a><text:bookmark-start text:name="{q}"/><text:a xlink:href="#{q}">x</text:a><text:page-number>{t}</text:page-number></text:p>"##
        );
        let styles = format!(
            r#"<style:style style:name="{q}" style:family="paragraph"><style:text-properties fo:font-family="{q}" fo:color="{q}" fo:language="{q}"/></style:style>"#
        );
        odt_to_pdf(&odt(&styles, &body), fonts()).unwrap_or_else(|e| panic!("{t:?}: {e}"));
    }
}

#[test]
fn numbers_that_are_not_numbers_do_not_panic() {
    for v in [
        "NaNcm", "infpt", "-1e308cm", "1e308in", "-99999cm", "99999cm", "%", "-5%", "1e9%",
    ] {
        let styles = format!(
            r#"<style:style style:name="P" style:family="paragraph"><style:paragraph-properties fo:margin="{v}" fo:text-indent="{v}" fo:line-height="{v}" fo:border="{v} solid #000000" fo:padding="{v}"><style:tab-stops><style:tab-stop style:position="{v}"/></style:tab-stops><style:drop-cap style:lines="3" style:distance="{v}"/></style:paragraph-properties><style:text-properties fo:font-size="{v}" fo:letter-spacing="{v}" style:text-position="{v} {v}"/></style:style>
            <style:style style:name="T" style:family="table"><style:table-properties style:width="{v}" style:rel-width="{v}" fo:margin="{v}"/></style:style><style:style style:name="C" style:family="table-column"><style:table-column-properties style:column-width="{v}"/></style:style>
            <style:style style:name="G" style:family="graphic"><style:graphic-properties fo:margin="{v}" fo:padding="{v}" fo:border="{v} solid #000000" fo:clip="rect({v}, {v}, {v}, {v})"/></style:style>"#
        );
        let body = format!(
            r#"<text:p text:style-name="P">yazı<text:tab/>x<draw:frame draw:style-name="G" text:anchor-type="paragraph" svg:width="{v}" svg:height="{v}" svg:x="{v}" svg:y="{v}"><draw:text-box fo:min-height="{v}"><text:p>kutu</text:p></draw:text-box></draw:frame><draw:custom-shape svg:width="{v}" svg:height="{v}" draw:transform="rotate ({v}) translate ({v} {v})"><draw:enhanced-geometry svg:viewBox="0 0 {v} {v}" draw:enhanced-path="M 0 0 L {v} 5 U 1 1 {v} {v} 0 {v} Z"/></draw:custom-shape></text:p>
            <table:table table:style-name="T"><table:table-column table:style-name="C" table:number-columns-repeated="{v}"/><table:table-row><table:table-cell table:number-columns-spanned="{v}"><text:p>a</text:p></table:table-cell></table:table-row></table:table>"#
        );
        odt_to_pdf(&odt(&styles, &body), fonts()).unwrap_or_else(|e| panic!("{v}: {e}"));
    }
}

#[test]
fn huge_repeat_counts_and_deep_nesting_end() {
    let cell = r#"<table:table-cell table:number-columns-repeated="999999999" table:number-rows-spanned="999999999"><text:p>x</text:p></table:table-cell>"#;
    let body = |row: &str, cell: &str| {
        format!(
            r#"<text:p><text:s text:c="4000000000"/><text:s text:c="999999999"/>son</text:p><table:table><table:table-column table:number-columns-repeated="999999999"/><table:table-row {row}>{cell}</table:table-row></table:table>"#
        )
    };
    let rows = r#"table:number-rows-repeated="999999999""#;
    let bare = r#"<table:table-cell table:number-columns-repeated="30"/>"#;
    odt_to_docx(&odt("", &body(rows, bare))).unwrap();
    // Yazısı olan satır ve sütun sessizce kesilmez; küçük dosya milyonlarca hücre açmaz.
    let one = "<table:table-cell><text:p>x</text:p></table:table-cell>";
    for (row, cells) in [
        (rows, one.to_owned()),
        ("", cell.to_owned()),
        ("", one.repeat(129)),
        (r#"table:number-rows-repeated="2000""#, one.repeat(100)),
    ] {
        let r = odt_to_docx(&odt("", &body(row, &cells)));
        assert_eq!(r.err(), Some(OfficeError::TooLarge), "{row}");
    }
    for (open, close) in [
        (
            "<text:list><text:list-item>",
            "</text:list-item></text:list>",
        ),
        ("<text:section>", "</text:section>"),
        (
            "<table:table><table:table-row><table:table-cell>",
            "</table:table-cell></table:table-row></table:table>",
        ),
        (
            "<text:p><draw:frame><draw:text-box>",
            "</draw:text-box></draw:frame></text:p>",
        ),
        ("<text:p><draw:g>", "</draw:g></text:p>"),
    ] {
        let body = format!(
            "{}<text:p>x</text:p>{}",
            open.repeat(300),
            close.repeat(300)
        );
        let _ = odt_to_pdf(&odt("", &body), fonts());
    }
    let spans = format!(
        "<text:p>{}x{}</text:p>",
        "<text:span>".repeat(300),
        "</text:span>".repeat(300)
    );
    assert_eq!(
        odt_to_docx(&odt("", &spans)).err(),
        Some(OfficeError::Decode)
    );
}

#[test]
fn an_e_book_is_made_from_the_same_document() {
    let toc = r#"<text:table-of-content><text:table-of-content-source/><text:index-body><text:p>Bir<text:tab/>987654</text:p></text:index-body></text:table-of-content>"#;
    let head = |t: &str| {
        format!(r#"<text:h text:style-name="Heading_20_1" text:outline-level="1">{t}</text:h>"#)
    };
    let body = format!(
        r#"{toc}{}<text:p>düz <text:span text:style-name="B">kalın</text:span><text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>açıklama</text:p></text:note-body></text:note></text:p>{}<text:p>son</text:p>"#,
        head("Bir"),
        head("İki")
    );
    let bold = r#"<style:style style:name="B" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>"#;
    let book = odt_to_epub(&odt(bold, &body), "Ad", &EbookOptions::default()).unwrap();
    assert_eq!(book.chapters, 2);
    let mut z = zip::ZipArchive::new(Cursor::new(book.epub)).unwrap();
    let mut all = String::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        if f.name().unwrap().ends_with("xhtml") || f.name().unwrap().ends_with("opf") {
            f.read_to_string(&mut all).unwrap();
        }
    }
    assert!(all.contains("<strong>kalın</strong>") && all.contains("açıklama"));
    assert!(all.contains("<dc:language>tr-TR</dc:language>"));
    assert!(
        !all.contains("987654"),
        "eski sayfa numaraları kitaba girmez"
    );
}

/// Boyu içeriğine uyan kutudaki yer imi de bağlantının hedefidir.
#[test]
fn links_find_their_target_inside_a_text_box() {
    let body = r##"<text:p><text:a xlink:href="#hedef">git</text:a><draw:frame text:anchor-type="paragraph" svg:width="5cm"><draw:text-box fo:min-height="1cm"><text:p><text:bookmark text:name="hedef"/>kutu</text:p></draw:text-box></draw:frame></text:p>"##;
    odt_to_pdf(&odt("", body), fonts()).unwrap();
}

/// `styles`: kendiliğinden biçemler; `tables`: `office:spreadsheet` içeriği.
fn ods_with(styles: &str, tables: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let content = format!(
        "<office:document-content {NS}><office:automatic-styles>{styles}</office:automatic-styles><office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body></office:document-content>"
    );
    let mut parts: Vec<(&str, &[u8])> = vec![
        (
            "mimetype",
            b"application/vnd.oasis.opendocument.spreadsheet",
        ),
        ("content.xml", content.as_bytes()),
    ];
    parts.extend(extra);
    pack(&parts)
}

fn sheet(styles: &str, tables: &str) -> Result<Rendered, OfficeError> {
    ods_to_pdf(&ods_with(styles, tables, &[]), Locale::Tr, fonts())
}

fn cell(attrs: &str, inside: &str) -> String {
    format!(r#"<table:table-cell office:value-type="string" {attrs}>{inside}</table:table-cell>"#)
}

fn table(rows: &str) -> String {
    format!(r#"<table:table table:name="T">{rows}</table:table>"#)
}

fn row(cells: &str) -> String {
    format!("<table:table-row>{cells}</table:table-row>")
}

#[test]
fn encrypted_broken_and_empty_sheets() {
    let x = table(&row(&cell("", "<text:p>x</text:p>")));
    let manifest = br#"<manifest:manifest><manifest:file-entry manifest:full-path='content.xml'><manifest:encryption-data/></manifest:file-entry></manifest:manifest>"#;
    let locked = ods_with("", &x, &[("META-INF/manifest.xml", manifest)]);
    let run = |d: &[u8]| ods_to_pdf(d, Locale::En, fonts()).unwrap_err();
    assert_eq!(run(&locked), OfficeError::Encrypted);
    let good = ods_with("", &x, &[]);
    for bad in [&good[..good.len() / 2], b"PK\x03\x04", b"", b"a;b"] {
        assert_eq!(run(bad), OfficeError::Decode);
    }
    // İçinde metin belgesi olan dosya hesap tablosu değildir.
    assert!(ods_to_pdf(&odt("", "<text:p>x</text:p>"), Locale::En, fonts()).is_err());
    // Boş tablo LibreOffice'teki gibi tek sayfadır.
    assert_eq!(sheet("", &table("")).unwrap().pages, 1);
    let bomb = format!(
        r#"<!DOCTYPE x [<!ENTITY a "aaaa">]><office:document {NS}><office:body><office:spreadsheet>{}</office:spreadsheet></office:body></office:document>"#,
        table(&row(&cell("", "<text:p>&a;</text:p>")))
    );
    assert_eq!(run(bomb.as_bytes()), OfficeError::Decode);
}

#[test]
fn what_is_left_out_of_a_sheet_is_reported() {
    let warn = |inside: &str| {
        let t = table(&row(&cell("", &format!("{inside}<text:p>x</text:p>"))));
        sheet("", &t).unwrap().warnings
    };
    assert_eq!(warn(""), []);
    assert_eq!(
        warn("<office:annotation><text:p>not</text:p></office:annotation>"),
        [Warning::Comments]
    );
    let frame = |inside: &str| {
        warn(&format!(
            r#"<draw:frame svg:width="1cm" svg:height="1cm" svg:x="0cm" svg:y="0cm">{inside}</draw:frame>"#
        ))
    };
    assert_eq!(
        frame(r#"<draw:image xlink:href="http://127.0.0.1:9/a.png"/>"#),
        [Warning::ExternalImage]
    );
    assert_eq!(
        frame(r#"<draw:object-ole xlink:href="./Object 1"/>"#),
        [Warning::EmbeddedObject]
    );
    let shapes = |inside: &str| {
        let cells = row(&cell("", "<text:p>x</text:p>"));
        let t = table(&format!("<table:shapes>{inside}</table:shapes>{cells}"));
        sheet("", &t).unwrap().warnings
    };
    let scene = r#"<dr3d:scene xmlns:dr3d="d" svg:width="1cm" svg:height="1cm"/>"#;
    assert_eq!(shapes(scene), [Warning::Shape]);
    let rect = r#"<draw:rect svg:width="1cm" svg:height="1cm" svg:x="0cm" svg:y="0cm"/>"#;
    assert_eq!(shapes(rect), []);
    assert_eq!(shapes(&rect.repeat(5001)), [Warning::Shape]);
}

/// Uzun çizim bir yerde kesilmez; boyu kadar sayfaya yayılır.
#[test]
fn a_wide_drawing_reaches_over_all_its_pages() {
    let pages = |w: &str| {
        let shape =
            format!(r#"<draw:rect svg:width="{w}" svg:height="1cm" svg:x="0cm" svg:y="0cm"/>"#);
        let cells = row(&cell("", "<text:p>x</text:p>"));
        let t = table(&format!("<table:shapes>{shape}</table:shapes>{cells}"));
        sheet("", &t).unwrap().pages
    };
    assert_eq!((pages("150cm"), pages("300cm")), (10, 19));
}

#[test]
fn sheet_text_is_never_code() {
    for t in [r#"")#panic("x")"#, r"\", "#panic()", "]#panic()[", "$ x"] {
        let q = t.replace('"', "&quot;");
        let styles = format!(
            r##"<style:style style:name="{q}" style:family="table-cell"><style:table-cell-properties fo:background-color="{q}" fo:border="1pt solid {q}"/><style:text-properties fo:font-family="{q}" fo:color="{q}"/></style:style>"##
        );
        let inside = format!(r##"<text:p>{t}<text:a xlink:href="{q}">{t}</text:a></text:p>"##);
        let t = table(&row(&cell(&format!(r#"table:style-name="{q}""#), &inside)));
        sheet(&styles, &t).unwrap_or_else(|e| panic!("{q}: {e}"));
    }
}

#[test]
fn sheet_sizes_that_are_not_numbers_do_not_panic() {
    for v in [
        "NaNcm", "infpt", "-1e308cm", "1e308in", "-99999cm", "99999cm", "%", "1e9%", "-7",
    ] {
        let styles = format!(
            r##"<style:style style:name="C" style:family="table-column"><style:table-column-properties style:column-width="{v}"/></style:style><style:style style:name="R" style:family="table-row"><style:table-row-properties style:row-height="{v}"/></style:style>
            <style:style style:name="K" style:family="table-cell"><style:table-cell-properties fo:padding="{v}" fo:border="{v} solid #000000" style:rotation-angle="{v}"/><style:paragraph-properties fo:margin-left="{v}"/><style:text-properties fo:font-size="{v}" fo:letter-spacing="{v}"/></style:style>"##
        );
        let k = cell(
            &format!(
                r#"table:style-name="K" table:number-columns-spanned="{v}" table:number-rows-spanned="{v}" office:value="{v}""#
            ),
            &format!(
                r#"<text:p>yazı</text:p><draw:frame svg:width="{v}" svg:height="{v}" svg:x="{v}" svg:y="{v}" table:end-cell-address="T.B{v}"><draw:text-box><text:p>x</text:p></draw:text-box></draw:frame>"#
            ),
        );
        let t = format!(
            r#"<table:table table:name="T" table:print-ranges="T.A1:T.{v}"><table:table-column table:style-name="C" table:number-columns-repeated="{v}"/><table:table-row table:style-name="R" table:number-rows-repeated="{v}">{k}</table:table-row></table:table>"#
        );
        let _ = sheet(&styles, &t);
    }
}

#[test]
fn huge_sheets_end_quickly() {
    let many = r#"table:number-columns-repeated="999999999""#;
    let rows = r#"<table:table-row table:number-rows-repeated="999999999">"#;
    // Bir milyar boş hücre yer tutmaz; dolu olanlar sınırda durur.
    let t = table(&format!(
        "{}{rows}<table:table-cell {many}/></table:table-row>",
        row(&cell("", "<text:p>x</text:p>"))
    ));
    assert_eq!(sheet("", &t).unwrap().pages, 1);
    let t = table(&format!(
        "{rows}{}</table:table-row>",
        cell(many, "<text:p>x</text:p>")
    ));
    assert_eq!(sheet("", &t).unwrap_err(), OfficeError::TooLarge);
}

/// Yazdırma alanı küçük olsa da koşullu biçimin hesabı yinelenen hücreleri tek tek açıyordu: 2 KB'lık
/// dosya bütün belleği dolduruyordu.
#[test]
fn repeated_cells_do_not_fill_the_memory_of_conditional_formats() {
    let rules = r#"<calcext:conditional-formats xmlns:calcext="c"><calcext:conditional-format calcext:target-range-address="T.A1:T.B2"><calcext:condition calcext:apply-style-name="K" calcext:value="&gt;1" calcext:base-cell-address="T.A1"/></calcext:conditional-format></calcext:conditional-formats>"#;
    let run = |columns: u32, rows: u32| {
        let t = format!(
            r#"<table:table table:name="T" table:print-ranges="T.A1:T.B2"><table:table-row table:number-rows-repeated="{rows}"><table:table-cell table:number-columns-repeated="{columns}" office:value-type="float" office:value="5"><text:p>5</text:p></table:table-cell></table:table-row>{rules}</table:table>"#
        );
        let r = sheet("", &t).unwrap();
        (r.pages, r.warnings)
    };
    assert_eq!(run(2, 2), (1, vec![]));
    // Hesaba sığmayan hücreler bildirilir.
    let left_out = (1, vec![Warning::ConditionalFormatting]);
    assert_eq!(run(16_384, 1_048_576), left_out);
    assert_eq!(run(1, 1_048_576), left_out);
}

/// Yazısı binlerce sayfaya uzanan birleşik hücre.
#[test]
fn a_merged_cell_may_reach_over_many_pages() {
    let t = table(&format!(
        r#"<table:table-row><table:table-cell table:number-rows-spanned="1048576"><text:p>uzun</text:p></table:table-cell>{0}</table:table-row><table:table-row table:number-rows-repeated="100000"><table:covered-table-cell/>{0}</table:table-row>"#,
        cell("", "<text:p>x</text:p>")
    ));
    assert!(sheet("", &t).unwrap().pages > 1500);
}
