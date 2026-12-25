//! Denemeler için bellekte küçük çalışma kitabı.

use std::collections::HashMap;
use std::io::Write;
use std::sync::LazyLock;

use super::grid::Grid;
use super::pdf::Writer;
use super::plan::Plan;
use super::text::Env;
use super::Workbook;
use crate::typeset::Images;
use crate::warning::Warnings;
use crate::{Cells, Fonts, Locale, Printing};

/// Tek sayfalı kitap: sayfanın içi, `styles.xml`'in içi ve tanımlı adlar.
pub(crate) fn book(sheet: &str, styles: &str, names: &str) -> Vec<u8> {
    book_by("", sheet, styles, names)
}

/// Aynısı, kitabı kaydeden programın bıraktığı işaretlerle.
pub(crate) fn book_by(program: &str, sheet: &str, styles: &str, names: &str) -> Vec<u8> {
    let rel = |id: &str, kind: &str, t: &str| {
        format!(r#"<Relationship Id="{id}" Type="x/{kind}" Target="{t}"/>"#)
    };
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for (n, t) in [
        (
            "_rels/.rels",
            format!("<R>{}</R>", rel("a", "officeDocument", "xl/w.xml")),
        ),
        (
            "xl/_rels/w.xml.rels",
            format!(
                "<R>{}{}</R>",
                rel("s", "worksheet", "s.xml"),
                rel("t", "styles", "t.xml")
            ),
        ),
        (
            "xl/w.xml",
            format!(
                r#"<workbook xmlns:r="r">{program}<sheets><sheet name="V" r:id="s"/></sheets><definedNames>{names}</definedNames></workbook>"#
            ),
        ),
        ("xl/t.xml", format!("<styleSheet>{styles}</styleSheet>")),
        ("xl/s.xml", format!("<worksheet>{sheet}</worksheet>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// Kitaba paylaşılan yazılar ekler (`t="s"` hücreleri).
pub(crate) fn share(book: Vec<u8>, items: &str) -> Vec<u8> {
    let mut old = zip::ZipArchive::new(std::io::Cursor::new(book)).unwrap();
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let mut put = |n: &str, t: &str| {
        z.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(t.as_bytes()).unwrap();
    };
    let own = r#"<Relationship Id="o" Type="x/sharedStrings" Target="o.xml"/></R>"#;
    for i in 0..old.len() {
        let f = old.by_index(i).unwrap();
        let name = f.name().unwrap().into_owned();
        let t = std::io::read_to_string(f).unwrap();
        if name.ends_with("w.xml.rels") {
            put(&name, &t.replace("</R>", own));
        } else {
            put(&name, &t);
        }
    }
    put("xl/o.xml", &format!("<sst>{items}</sst>"));
    z.finish().unwrap().into_inner()
}

/// Kitabın sayfasına çizimler ekler.
pub(crate) fn draw(book: Vec<u8>, anchors: &str) -> Vec<u8> {
    let mut z = zip::ZipWriter::new_append(std::io::Cursor::new(book)).unwrap();
    let rels = r#"<R><Relationship Id="d" Type="x/drawing" Target="d.xml"/></R>"#;
    let drawing = format!("<wsDr>{anchors}</wsDr>");
    for (n, t) in [
        ("xl/_rels/s.xml.rels", rels),
        ("xl/d.xml", drawing.as_str()),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// Programla gelen yazı tipleri; bir kez okunur.
pub(crate) fn fonts() -> &'static Fonts {
    static FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::bundled);
    &FONTS
}

/// Kitabın ilk sayfasıyla ve yazıcısıyla çalışır.
pub(super) fn with_plan<T>(data: &[u8], f: impl FnOnce(&mut Writer, &Plan) -> T) -> T {
    let wb = Workbook::open(data).unwrap();
    let env = Env::new(fonts(), Locale::En, Cells::Excel);
    let base = wb.styles.font(0);
    let mut warn = Warnings::default();
    let mut w = Writer {
        grid: Grid::new(&env, base, Cells::Excel),
        line_of_font: Default::default(),
        env,
        wb: &wb,
        printing: Printing::default(),
        images: &mut Images::new(),
        names: &mut HashMap::new(),
        warn: &mut warn,
        careful: false,
        blank: 0,
    };
    let sheet = wb.sheet(&wb.sheets[0], w.warn).unwrap();
    let plan = w.plan(&wb.sheets[0], sheet, false).unwrap().unwrap();
    f(&mut w, &plan)
}

/// Yazıların başladığı yer: sayfa (1'den), x, taban çizgisi, yazı ve boyu. Dönüşümler uygulanmıştır;
/// kesme kutusunun dışında başlayan yazı verilmez.
pub(crate) fn starts(doc: &crate::typeset::PagedDocument) -> Vec<(usize, f64, f64, String, f64)> {
    use typst::layout::{Frame, FrameItem, Point, Transform};
    type Out = Vec<(usize, f64, f64, String, f64)>;
    fn walk(f: &Frame, ts: Transform, clips: &[[f64; 4]], page: usize, out: &mut Out) {
        let place = |p: Point| {
            let p = p.transform(ts);
            (p.x.to_pt(), p.y.to_pt())
        };
        for (pos, item) in f.items() {
            match item {
                FrameItem::Group(g) => {
                    let inner = ts.pre_concat(Transform::translate(pos.x, pos.y));
                    let inner = inner.pre_concat(g.transform);
                    let mut clips = clips.to_vec();
                    if let Some(c) = &g.clip {
                        let b = c.bbox(None);
                        let (a, b) = (b.min.transform(inner), b.max.transform(inner));
                        clips.push([a.x.to_pt(), a.y.to_pt(), b.x.to_pt(), b.y.to_pt()]);
                    }
                    walk(&g.frame, inner, &clips, page, out);
                }
                FrameItem::Text(t) => {
                    let (x, y) = place(*pos);
                    let inside = |c: &[f64; 4]| {
                        let near =
                            |v: f64, a: f64, b: f64| v > a.min(b) - 2.0 && v < a.max(b) + 2.0;
                        near(x, c[0], c[2]) && near(y, c[1], c[3])
                    };
                    if clips.iter().all(inside) {
                        out.push((page, x, y, t.text.to_string(), t.size.to_pt()));
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = vec![];
    for (i, p) in doc.pages().iter().enumerate() {
        walk(&p.frame, Transform::identity(), &[], i + 1, &mut out);
    }
    out
}
