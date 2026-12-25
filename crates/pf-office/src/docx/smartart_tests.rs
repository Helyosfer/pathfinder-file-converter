//! Word'deki SmartArt'ın yazısı kaybolmaz: Office'in kaydettiği çizim çizilir (`drawing/diagram.rs`).

use std::io::{Cursor, Write};

use typst::layout::{Frame, FrameItem, Point};

use super::compose;
use crate::{Fonts, Warning};

/// Belgedeki yazılar ve sayfadaki yerleri. `drawing`: kayıtlı çizimin şekilleri.
fn texts(drawing: Option<&str>) -> (Vec<(String, f64, f64)>, Vec<Warning>) {
    let rel = |id: &str, kind: &str, to: &str| {
        format!(r#"<Relationship Id="{id}" Type="http://x/{kind}" Target="{to}"/>"#)
    };
    let body = r#"<w:p><w:r><w:drawing><wp:inline xmlns:wp="p"><wp:extent cx="2540000" cy="1270000"/><a:graphic xmlns:a="a"><a:graphicData uri="d"><dgm:relIds xmlns:dgm="d" r:dm="dm"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
    let mut links = rel("dm", "diagramData", "diagrams/data1.xml");
    let mut parts = vec![
        (
            "_rels/.rels",
            format!(
                "<Relationships>{}</Relationships>",
                rel("a", "officeDocument", "word/document.xml")
            ),
        ),
        (
            "word/document.xml",
            format!(
                r#"<w:document xmlns:w="w" xmlns:r="r"><w:body>{body}<w:sectPr><w:pgSz w:w="10000" w:h="10000"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/></w:sectPr></w:body></w:document>"#
            ),
        ),
        (
            "word/diagrams/data1.xml",
            r#"<dgm:dataModel xmlns:dgm="d" xmlns:a="a"><dgm:ptLst><dgm:pt><dgm:t><a:p><a:r><a:t>veri</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst></dgm:dataModel>"#.into(),
        ),
    ];
    if let Some(d) = drawing {
        links += &rel("dr", "diagramDrawing", "diagrams/drawing1.xml");
        parts.push((
            "word/diagrams/drawing1.xml",
            format!(
                r#"<dsp:drawing xmlns:dsp="s" xmlns:a="a"><dsp:spTree>{d}</dsp:spTree></dsp:drawing>"#
            ),
        ));
    }
    parts.push((
        "word/_rels/document.xml.rels",
        format!("<Relationships>{links}</Relationships>"),
    ));
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    for (n, t) in parts {
        z.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    let (doc, warnings) = compose(&z.finish().unwrap().into_inner(), &Fonts::bundled()).unwrap();

    fn walk(f: &Frame, at: Point, out: &mut Vec<(String, f64, f64)>) {
        for (pos, item) in f.items() {
            let pos = at + *pos;
            match item {
                FrameItem::Group(g) => walk(&g.frame, pos, out),
                FrameItem::Text(t) if !t.text.trim_matches(['\u{200b}', ' ']).is_empty() => {
                    out.push((t.text.to_string(), pos.x.to_pt(), pos.y.to_pt()));
                }
                _ => {}
            }
        }
    }
    let mut out = vec![];
    walk(&doc.pages()[0].frame, Point::zero(), &mut out);
    (out, warnings)
}

#[test]
fn the_stored_drawing_is_used() {
    let shape = r#"<dsp:sp><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="1270000" y="127000"/><a:ext cx="1270000" cy="635000"/></a:xfrm><a:prstGeom prst="ellipse"/></dsp:spPr>
        <dsp:txBody><a:bodyPr lIns="0" tIns="0"/><a:p><a:r><a:rPr sz="1000"/><a:t>çizim&#9;yazısı</a:t></a:r></a:p></dsp:txBody><dsp:txXfrm><a:off x="1270000" y="127000"/><a:ext cx="1270000" cy="635000"/></dsp:txXfrm></dsp:sp>"#;
    let (texts, warnings) = texts(Some(shape));
    assert_eq!(texts.len(), 2, "{texts:?}");
    let (text, x, y) = &texts[0];
    // Sayfanın 50 punto kenarı, çizimin içindeki yer; Carlito'nun çıkışı 0,952 em'dir.
    assert_eq!((text.as_str(), x.round()), ("çizim", 150.0));
    assert!((y - 50.0 - 10.0 - 9.52).abs() < 0.1, "{y}");
    assert_eq!(warnings, []);
}

#[test]
fn without_a_stored_drawing_the_words_are_listed() {
    let (texts, warnings) = texts(None);
    assert_eq!(texts[0].0, "veri");
    assert_eq!(warnings, [Warning::Diagram]);
}
