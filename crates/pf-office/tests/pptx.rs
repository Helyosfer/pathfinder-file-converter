//! Sunumların uçtan uca denemeleri: bozuk, parolalı ve kötü niyetli dosyalar. Düzen kuralları
//! `src/pptx/tests.rs`tedir.

use std::io::{Cursor, Write};
use std::sync::LazyLock;

use pf_office::{pptx_to_pdf, Fonts, OfficeError, Rendered, Warning};

static FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::bundled);

const NS: &str = r#"xmlns:a="a" xmlns:r="r" xmlns:p="p" xmlns:c="c""#;

/// 1×1 PNG.
const DOT: &[u8] = &[
    0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0,
    0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 13, b'I', b'D', b'A', b'T', 0x78, 0x9c,
    0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0, 0, 0, b'I',
    b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
];

fn pack(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(t).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// Tek slaytlık sunum; `head`: slaydın başına (DOCTYPE), `rels`: slaydın ilişkileri.
fn deck(head: &str, shapes: &str, rels: &str, more: &[(&str, &[u8])]) -> Vec<u8> {
    let slide = format!("{head}<p:sld {NS}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>");
    let main = format!(
        r#"<p:presentation {NS}><p:sldIdLst><p:sldId id="1" r:id="s"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#
    );
    let rels = format!("<Relationships>{rels}</Relationships>");
    let mut parts: Vec<(&str, &[u8])> = vec![
        (
            "_rels/.rels",
            br#"<Relationships><Relationship Id="a" Type="x/officeDocument" Target="ppt/p.xml"/></Relationships>"#,
        ),
        ("ppt/p.xml", main.as_bytes()),
        (
            "ppt/_rels/p.xml.rels",
            br#"<Relationships><Relationship Id="s" Type="x/slide" Target="s.xml"/></Relationships>"#,
        ),
        ("ppt/s.xml", slide.as_bytes()),
        ("ppt/_rels/s.xml.rels", rels.as_bytes()),
    ];
    parts.extend(more);
    pack(&parts)
}

fn convert(shapes: &str) -> Rendered {
    pptx_to_pdf(&deck("", shapes, "", &[]), &FONTS).unwrap()
}

fn shape(props: &str, text: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="1" name="x"/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="3000000" cy="3000000"/></a:xfrm>{props}</p:spPr><p:txBody>{text}</p:txBody></p:sp>"#
    )
}

fn has(pdf: &[u8], what: &[u8]) -> bool {
    pdf.windows(what.len()).any(|w| w == what)
}

#[test]
fn encrypted_broken_and_foreign_files() {
    let ole = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0];
    let err = |d: &[u8]| pptx_to_pdf(d, &FONTS).unwrap_err();
    assert_eq!(err(&ole), OfficeError::Encrypted);
    for bad in [&b""[..], b"PK\x03\x04", b"merhaba"] {
        assert_eq!(err(bad), OfficeError::Decode);
    }
    // Adı sunum, içi Word belgesi.
    let word = pack(&[
        (
            "_rels/.rels",
            br#"<Relationships><Relationship Id="a" Type="x/officeDocument" Target="d.xml"/></Relationships>"#,
        ),
        ("d.xml", br#"<w:document xmlns:w="w"/>"#),
    ]);
    assert_eq!(err(&word), OfficeError::Decode);
}

#[test]
fn entity_bombs_are_refused() {
    let bomb = r#"<!DOCTYPE x [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]>"#;
    let text = shape("", "<a:p><a:r><a:t>&b;</a:t></a:r></a:p>");
    let data = deck(bomb, &text, "", &[]);
    assert_eq!(pptx_to_pdf(&data, &FONTS).unwrap_err(), OfficeError::Decode);
}

#[test]
fn text_in_the_file_is_never_code() {
    // Kaynağa sızarsa dizgi ya hata verir ya da `panic` çalışır.
    for t in [
        r#"")#panic("x")"#,
        r"\",
        r#"\")"#,
        "#panic()",
        "]#panic()[",
        "$ x",
        "*/ /*",
        "<slayt0>",
    ] {
        let t = t
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;");
        let body = format!(
            r#"<a:bodyPr anchor="{t}" vert="{t}"/><a:p><a:pPr algn="{t}"><a:buFont typeface="{t}"/><a:buChar char="{t}"/></a:pPr><a:r><a:rPr lang="{t}" u="{t}" cap="{t}"><a:solidFill><a:srgbClr val="{t}"/></a:solidFill><a:latin typeface="{t}"/></a:rPr><a:t>{t}</a:t></a:r><a:fld type="{t}"><a:t>{t}</a:t></a:fld></a:p>"#
        );
        let props = format!(
            r#"<a:prstGeom prst="{t}"><a:avLst><a:gd name="{t}" fmla="{t}"/></a:avLst></a:prstGeom><a:solidFill><a:schemeClr val="{t}"/></a:solidFill><a:ln w="{t}"><a:prstDash val="{t}"/></a:ln>"#
        );
        let xml =
            shape(&props, &body).replace(r#"name="x""#, &format!(r#"name="{t}" descr="{t}""#));
        let r = convert(&xml);
        // Kaynağa sızan yazı tek seferde dizilemez; o zaman slaydın yeri boş kalır.
        assert_eq!(r.pages, 1);
        assert!(has(&r.pdf, b"/StructTreeRoot"), "{t}: kaynak bozuldu");
    }
}

#[test]
fn numbers_that_are_not_numbers_do_not_panic() {
    for v in [
        "NaN",
        "inf",
        "-inf",
        "1e308",
        "-1e308",
        "-1",
        "99999999999999999999",
        "",
        "infcm",
        "%",
    ] {
        let props = format!(
            r#"<a:prstGeom prst="roundRect"><a:avLst><a:gd name="adj" fmla="val {v}"/></a:avLst></a:prstGeom><a:gradFill><a:gsLst><a:gs pos="{v}"><a:srgbClr val="FF0000"><a:lumMod val="{v}"/><a:alpha val="{v}"/></a:srgbClr></a:gs><a:gs pos="100000"><a:srgbClr val="00FF00"/></a:gs></a:gsLst><a:lin ang="{v}"/></a:gradFill><a:ln w="{v}"><a:solidFill><a:srgbClr val="000000"/></a:solidFill><a:tailEnd type="triangle"/></a:ln>"#
        );
        let body = format!(
            r#"<a:bodyPr lIns="{v}" tIns="{v}" rot="{v}" numCol="{v}" spcCol="{v}"><a:normAutofit fontScale="{v}" lnSpcReduction="{v}"/></a:bodyPr><a:p><a:pPr marL="{v}" indent="{v}" lvl="{v}" defTabSz="{v}"><a:lnSpc><a:spcPct val="{v}"/></a:lnSpc><a:spcBef><a:spcPts val="{v}"/></a:spcBef><a:buSzPct val="{v}"/><a:buAutoNum type="arabicPeriod" startAt="{v}"/><a:tabLst><a:tab pos="{v}"/></a:tabLst></a:pPr><a:r><a:rPr sz="{v}" spc="{v}" baseline="{v}" kern="{v}"/><a:t>yazı&#9;yazı</a:t></a:r></a:p>"#
        );
        let one = shape(&props, &body)
            .replace(
                r#"cx="3000000" cy="3000000""#,
                &format!(r#"cx="{v}" cy="{v}""#),
            )
            .replace("<a:xfrm>", &format!(r#"<a:xfrm rot="{v}">"#));
        let table = format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr/><p:xfrm><a:off x="{v}" y="{v}"/><a:ext cx="{v}" cy="{v}"/></p:xfrm><a:graphic><a:graphicData><a:tbl><a:tblGrid><a:gridCol w="{v}"/><a:gridCol w="9"/></a:tblGrid><a:tr h="{v}"><a:tc gridSpan="{v}" rowSpan="{v}"><a:txBody><a:p><a:r><a:t>a</a:t></a:r></a:p></a:txBody><a:tcPr marL="{v}"/></a:tc><a:tc/></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#
        );
        let path = format!(
            r#"<a:custGeom><a:gdLst><a:gd name="g" fmla="*/ {v} {v} 0"/></a:gdLst><a:pathLst><a:path w="{v}" h="{v}"><a:moveTo><a:pt x="g" y="{v}"/></a:moveTo><a:arcTo wR="{v}" hR="g" stAng="{v}" swAng="{v}"/><a:lnTo><a:pt x="9" y="9"/></a:lnTo></a:path></a:pathLst></a:custGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#
        );
        for xml in [&one, &table, &shape(&path, "")] {
            let r = pptx_to_pdf(&deck("", xml, "", &[]), &FONTS)
                .unwrap_or_else(|e| panic!("{v:?}: {e}"));
            assert_eq!(r.pages, 1, "{v:?}");
            assert!(has(&r.pdf, b"/StructTreeRoot"), "{v:?}: kaynak bozuldu");
        }
    }
}

#[test]
fn deep_nesting_ends() {
    let group = r#"<p:grpSp><p:nvGrpSpPr/><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="99" cy="99"/><a:chOff x="0" y="0"/><a:chExt cx="99" cy="99"/></a:xfrm></p:grpSpPr>"#;
    let one = shape(r#"<a:prstGeom prst="rect"/>"#, "");
    let xml = format!("{}{one}{}", group.repeat(80), "</p:grpSp>".repeat(80));
    assert!(convert(&xml).warnings.contains(&Warning::Shape));
    // Ayrıştırıcının derinlik sınırı aşılırsa dosya bozuk sayılır, yığın taşmaz.
    let deep = format!("{}{}", "<a:r>".repeat(20_000), "</a:r>".repeat(20_000));
    let r = pptx_to_pdf(&deck("", &deep, "", &[]), &FONTS);
    assert!(r.is_ok() || r.unwrap_err() == OfficeError::Decode);
}

#[test]
fn nothing_outside_the_file_is_opened() {
    let rels = r#"<Relationship Id="i" Type="x/image" Target="http://127.0.0.1:9/a.png" TargetMode="External"/><Relationship Id="o" Type="x/image" Target="../../../../etc/passwd"/><Relationship Id="l" Type="x/hyperlink" Target="file:///etc/shadow" TargetMode="External"/>"#;
    let pic = |id: &str| {
        format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="r"><a:hlinkClick r:id="l"/></p:cNvPr></p:nvPicPr><p:blipFill><a:blip r:embed="{id}"/><a:stretch/></p:blipFill><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="999999" cy="999999"/></a:xfrm></p:spPr></p:pic>"#
        )
    };
    let data = deck("", &(pic("i") + &pic("o")), rels, &[]);
    let r = pptx_to_pdf(&data, &FONTS).unwrap();
    assert!(r.warnings.contains(&Warning::ExternalImage));
    assert!(r.warnings.contains(&Warning::UnsupportedImage));
    for secret in [&b"passwd"[..], b"shadow", b"127.0.0.1"] {
        assert!(!has(&r.pdf, secret));
    }
}

#[test]
fn pictures_are_cropped_stretched_and_tiled() {
    let rels = r#"<Relationship Id="i" Type="x/image" Target="i.png"/>"#;
    let at = r#"<a:xfrm><a:off x="0" y="0"/><a:ext cx="999999" cy="999999"/></a:xfrm>"#;
    let pic = |fill: &str, geom: &str| {
        format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="r" descr="kırmızı nokta"/></p:nvPicPr><p:blipFill><a:blip r:embed="i"/>{fill}</p:blipFill><p:spPr>{at}{geom}</p:spPr></p:pic>"#
        )
    };
    for (fill, geom) in [
        ("<a:stretch><a:fillRect/></a:stretch>", ""),
        (
            r#"<a:srcRect l="25000" r="-10000" t="99999" b="99999"/><a:stretch/>"#,
            "",
        ),
        (
            r#"<a:tile sx="1" sy="100000" algn="ctr" flip="xy"/>"#,
            r#"<a:prstGeom prst="ellipse"/>"#,
        ),
        (
            r#"<a:stretch><a:fillRect l="-50000" b="200000"/></a:stretch>"#,
            r#"<a:prstGeom prst="star5"/>"#,
        ),
    ] {
        let data = deck("", &pic(fill, geom), rels, &[("ppt/i.png", DOT)]);
        let r = pptx_to_pdf(&data, &FONTS).unwrap();
        assert_eq!(r.warnings, [], "{fill}");
        assert!(has(&r.pdf, b"/StructTreeRoot"), "{fill}");
    }
}

#[test]
fn parts_that_are_missing_do_not_stop_the_deck() {
    // Grafik, SmartArt, gömülü nesne ve film: yeri boş kalır, eksiklik söylenir.
    let frame = |data: &str| {
        format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr/><p:xfrm><a:off x="0" y="0"/><a:ext cx="999999" cy="999999"/></p:xfrm><a:graphic><a:graphicData uri="x">{data}</a:graphicData></a:graphic></p:graphicFrame>"#
        )
    };
    for (data, want) in [
        (r#"<c:chart r:id="yok"/>"#, Warning::Chart),
        (
            r#"<dgm:relIds xmlns:dgm="d" r:dm="yok"/>"#,
            Warning::Diagram,
        ),
        (r#"<p:oleObj r:id="yok"/>"#, Warning::EmbeddedObject),
    ] {
        assert_eq!(convert(&frame(data)).warnings, [want]);
    }
}

/// PowerPoint 2007, gömülü nesnenin önizleme resmini yalnız VML bölümünde tutar.
#[test]
fn old_embedded_objects_show_their_preview() {
    let frame = r#"<p:graphicFrame><p:nvGraphicFramePr/><p:xfrm><a:off x="0" y="0"/><a:ext cx="999999" cy="999999"/></p:xfrm><a:graphic><a:graphicData uri="ole"><p:oleObj spid="_x0000_s7" r:id="o" progId="Excel.Chart.8"/></a:graphicData></a:graphic></p:graphicFrame>"#;
    let rels = r#"<Relationship Id="v" Type="x/vmlDrawing" Target="v.vml"/>"#;
    let vml = |id: &str| {
        format!(
            r#"<xml xmlns:v="v" xmlns:o="o"><v:shape {id}><v:imagedata o:relid="i"/></v:shape></xml>"#
        )
    };
    let links =
        br#"<Relationships><Relationship Id="i" Type="x/image" Target="i.png"/></Relationships>"#;
    let draw = |id: &str| {
        let v = vml(id);
        let more: [(&str, &[u8]); 3] = [
            ("ppt/v.vml", v.as_bytes()),
            ("ppt/_rels/v.vml.rels", links),
            ("ppt/i.png", DOT),
        ];
        pptx_to_pdf(&deck("", frame, rels, &more), &FONTS).unwrap()
    };
    assert_eq!(draw(r#"id="_x0000_s7""#).warnings, []);
    // Nesneye ad verilmişse numarası ayrı niteliktedir.
    let named = r#"id="Object_x0020_2" o:spid="_x0000_s7""#;
    assert_eq!(draw(named).warnings, []);
    let other = r#"id="_x0000_s8""#;
    assert_eq!(draw(other).warnings, [Warning::EmbeddedObject]);
}

#[test]
fn a_giant_table_is_not_a_giant_problem() {
    let row = format!(
        r#"<a:tr h="99">{}</a:tr>"#,
        "<a:tc><a:txBody><a:p/></a:txBody></a:tc>".repeat(40)
    );
    let xml = format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr/><p:xfrm><a:off x="0" y="0"/><a:ext cx="999999" cy="999999"/></p:xfrm><a:graphic><a:graphicData><a:tbl><a:tblGrid>{}</a:tblGrid>{}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#,
        r#"<a:gridCol w="9999"/>"#.repeat(40),
        row.repeat(200)
    );
    let begun = std::time::Instant::now();
    assert_eq!(convert(&xml).pages, 1);
    assert!(begun.elapsed().as_secs() < 60);
}
