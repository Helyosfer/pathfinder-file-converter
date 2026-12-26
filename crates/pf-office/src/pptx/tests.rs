//! PowerPoint'in düzen kuralları. Beklenen sayılar, PowerPoint'in yazdığı PDF'lerden ölçülen
//! kurallardan elle hesaplanmıştır.

use std::io::{Cursor, Read, Write};
use std::sync::LazyLock;

use typst::layout::{Frame, FrameItem, Point, Transform};
use typst::model::Destination;
use typst::visualize::{ImageKind, Paint};

use super::{compose, convert};
use crate::drawing::budget::Budget;
use crate::typeset::PagedDocument;
use crate::{Fonts, OfficeError, Warning};

static FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::bundled);

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

/// Arial'in taban çizgisinin satırdaki yeri: usWinAscent / (usWinAscent + usWinDescent).
const ARIAL: f64 = 1854.0 / (1854.0 + 434.0);

/// 720 × 540 puntoluk sunum. Bölümler verilmezse boş olanı yazılır.
#[derive(Default)]
struct Deck {
    slides: Vec<String>,
    /// Slaydın kök öğesine eklenen nitelikler, sırayla.
    marks: Vec<&'static str>,
    layout: String,
    master: String,
    /// `txStyles`in içi.
    styles: String,
    /// `defaultTextStyle`ın içi.
    default: String,
    map: String,
    /// Slaytların ilişkileri: kimlik, tür, hedef, dışarıda mı.
    rels: Vec<(&'static str, &'static str, &'static str, bool)>,
    more: Vec<(&'static str, String)>,
}

const MAP: &str = r#"bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink""#;

impl Deck {
    fn of(shapes: &str) -> Self {
        Deck {
            slides: vec![shapes.into()],
            ..Default::default()
        }
    }

    fn bytes(&self) -> Vec<u8> {
        self.patched("", "")
    }

    /// Her bölümde `from` yerine `to` yazılmış sunum.
    fn patched(&self, from: &str, to: &str) -> Vec<u8> {
        let rel = |id: &str, kind: &str, to: &str, out: bool| {
            let mode = if out { " TargetMode=\"External\"" } else { "" };
            format!(r#"<Relationship Id="{id}" Type="http://x/{kind}" Target="{to}"{mode}/>"#)
        };
        let wrap = |list: &str| format!("<Relationships>{list}</Relationships>");
        let tree = |inner: &str| format!("<p:cSld><p:spTree>{inner}</p:spTree></p:cSld>");
        let map = if self.map.is_empty() { MAP } else { &self.map };
        let mut parts: Vec<(String, String)> = vec![
            (
                "_rels/.rels".into(),
                wrap(&rel("a", "officeDocument", "ppt/presentation.xml", false)),
            ),
            (
                "ppt/slideLayouts/l.xml".into(),
                format!("<p:sldLayout {NS}>{}</p:sldLayout>", tree(&self.layout)),
            ),
            (
                "ppt/slideLayouts/_rels/l.xml.rels".into(),
                wrap(&rel("m", "slideMaster", "../slideMasters/m.xml", false)),
            ),
            (
                "ppt/slideMasters/m.xml".into(),
                format!(
                    "<p:sldMaster {NS}>{}<p:clrMap {map}/><p:txStyles>{}</p:txStyles></p:sldMaster>",
                    tree(&self.master),
                    self.styles
                ),
            ),
            (
                "ppt/slideMasters/_rels/m.xml.rels".into(),
                wrap(&rel("t", "theme", "../theme/t.xml", false)),
            ),
            ("ppt/theme/t.xml".into(), THEME.into()),
        ];
        let (mut ids, mut list) = (String::new(), String::new());
        for (i, s) in self.slides.iter().enumerate() {
            let mark = self.marks.get(i).copied().unwrap_or("");
            ids += &format!(r#"<p:sldId id="{}" r:id="s{i}"/>"#, 256 + i);
            list += &rel(
                &format!("s{i}"),
                "slide",
                &format!("slides/s{i}.xml"),
                false,
            );
            parts.push((
                format!("ppt/slides/s{i}.xml"),
                format!("<p:sld {NS} {mark}>{}</p:sld>", tree(s)),
            ));
            let own: String = self.rels.iter().map(|r| rel(r.0, r.1, r.2, r.3)).collect();
            parts.push((
                format!("ppt/slides/_rels/s{i}.xml.rels"),
                wrap(&(rel("l", "slideLayout", "../slideLayouts/l.xml", false) + &own)),
            ));
        }
        parts.push(("ppt/_rels/presentation.xml.rels".into(), wrap(&list)));
        parts.push((
            "ppt/presentation.xml".into(),
            format!(
                r#"<p:presentation {NS}><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/><p:defaultTextStyle>{}</p:defaultTextStyle></p:presentation>"#,
                self.default
            ),
        ));
        parts.extend(self.more.iter().map(|(n, t)| ((*n).to_owned(), t.clone())));
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (n, mut t) in parts {
            if !from.is_empty() {
                t = t.replace(from, to);
            }
            z.start_file(n, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    /// Parçalar satırlara birleştirilmeden.
    fn raw(&self) -> Drawn {
        read(&self.bytes())
    }

    fn draw(&self) -> Drawn {
        self.draw_with(&FONTS)
    }

    fn draw_with(&self, fonts: &Fonts) -> Drawn {
        let mut d = read_with(&self.bytes(), fonts);
        let mut lines: Vec<Line> = vec![];
        for l in std::mem::take(&mut d.lines) {
            match lines.last_mut() {
                Some(o) if o.page == l.page && (o.y - l.y).abs() < 0.05 && l.x + 0.1 >= o.end => {
                    o.end = l.end;
                    o.text += &l.text;
                }
                _ => lines.push(l),
            }
        }
        lines.retain(|l| !l.text.trim().is_empty());
        d.lines = lines;
        d
    }
}

/// Bir bölümü değiştirilmiş sunum.
fn patch(data: &[u8], name: &str, text: &str) -> Vec<u8> {
    patch_with(data, |n, _| (n == name).then(|| text.to_owned()))
}

/// Yeni bölüm eklenmiş sunum.
fn add(data: &[u8], name: &str, body: &[u8]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new_append(Cursor::new(data.to_vec())).unwrap();
    z.start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    z.write_all(body).unwrap();
    z.finish().unwrap().into_inner()
}

fn patch_with(data: &[u8], change: impl Fn(&str, &str) -> Option<String>) -> Vec<u8> {
    let mut old = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    for i in 0..old.len() {
        let mut f = old.by_index(i).unwrap();
        let mut body = vec![];
        f.read_to_end(&mut body).unwrap();
        let own = f.name().unwrap().into_owned();
        if let Some(text) = change(&own, &String::from_utf8_lossy(&body)) {
            body = text.into();
        }
        z.start_file(own, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(&body).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn read(data: &[u8]) -> Drawn {
    read_with(data, &FONTS)
}

fn read_with(data: &[u8], fonts: &Fonts) -> Drawn {
    read_within(data, fonts, Budget::default())
}

fn read_within(data: &[u8], fonts: &Fonts, budget: Budget) -> Drawn {
    let (doc, joined, warnings) = compose(data, fonts, None, &mut true, budget).unwrap();
    assert!(!joined, "slaytlar tek seferde dizilemedi");
    let mut d = Drawn {
        pages: doc.pages().len(),
        warnings,
        ..Default::default()
    };
    for (i, p) in doc.pages().iter().enumerate() {
        d.size = (p.frame.width().to_pt(), p.frame.height().to_pt());
        walk(&p.frame, Transform::identity(), i + 1, &mut d);
    }
    d
}

const THEME: &str = r#"<a:theme xmlns:a="a"><a:themeElements>
  <a:clrScheme><a:dk1><a:srgbClr val="101010"/></a:dk1><a:lt1><a:srgbClr val="F0F0F0"/></a:lt1><a:dk2><a:srgbClr val="202040"/></a:dk2><a:lt2><a:srgbClr val="E0E0C0"/></a:lt2>
  <a:accent1><a:srgbClr val="C00000"/></a:accent1><a:accent2><a:srgbClr val="00C000"/></a:accent2><a:accent3><a:srgbClr val="0000C0"/></a:accent3><a:accent4><a:srgbClr val="C0C000"/></a:accent4>
  <a:accent5><a:srgbClr val="C000C0"/></a:accent5><a:accent6><a:srgbClr val="00C0C0"/></a:accent6><a:hlink><a:srgbClr val="0066CC"/></a:hlink><a:folHlink><a:srgbClr val="660066"/></a:folHlink></a:clrScheme>
  <a:fontScheme><a:majorFont><a:latin typeface="Times New Roman"/></a:majorFont><a:minorFont><a:latin typeface="Arial"/></a:minorFont></a:fontScheme>
  <a:fmtScheme><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst></a:fmtScheme>
</a:themeElements></a:theme>"#;

#[derive(Debug, Clone)]
struct Line {
    page: usize,
    x: f64,
    end: f64,
    y: f64,
    size: f64,
    color: String,
    /// Yazının yönü, derece.
    turn: f64,
    /// Harflerin çevresindeki çizginin kalınlığı.
    edge: f64,
    text: String,
}

/// Dolgulu şekil: sayfa; sol, üst, sağ, alt; renk.
type Block = (usize, [f64; 4], String);

#[derive(Default)]
struct Drawn {
    pages: usize,
    size: (f64, f64),
    lines: Vec<Line>,
    blocks: Vec<Block>,
    /// Çizgisi olan şekillerin çizgi rengi.
    strokes: Vec<String>,
    /// Resimlerin eni ve boyu.
    pictures: Vec<(f64, f64)>,
    /// Resimlerin sol üst köşesi.
    corners: Vec<(f64, f64)>,
    /// Nokta resimlerinin kendisi.
    rasters: Vec<image::RgbaImage>,
    links: usize,
    warnings: Vec<Warning>,
}

impl Drawn {
    fn line(&self, text: &str) -> &Line {
        self.lines
            .iter()
            .find(|l| l.text.trim() == text)
            .unwrap_or_else(|| panic!("{text:?} yok: {:?}", self.texts()))
    }

    fn texts(&self) -> Vec<&str> {
        self.lines.iter().map(|l| l.text.trim_end()).collect()
    }

    fn colors(&self) -> Vec<&str> {
        self.blocks.iter().map(|b| b.2.as_str()).collect()
    }
}

fn walk(f: &Frame, at: Transform, page: usize, out: &mut Drawn) {
    let hex = |p: &Paint| match p {
        Paint::Solid(c) => c.to_hex().to_uppercase().to_string(),
        Paint::Gradient(_) => "geçiş".into(),
        Paint::Tiling(_) => "desen".into(),
    };
    for (pos, item) in f.items() {
        let here = at.pre_concat(Transform::translate(pos.x, pos.y));
        match item {
            FrameItem::Group(g) => walk(&g.frame, here.pre_concat(g.transform), page, out),
            FrameItem::Text(t) => {
                let (a, b) = (
                    Point::zero().transform(here),
                    Point::with_x(t.width()).transform(here),
                );
                out.lines.push(Line {
                    page,
                    x: a.x.to_pt(),
                    end: b.x.to_pt(),
                    y: a.y.to_pt(),
                    size: t.size.to_pt(),
                    color: hex(&t.fill),
                    turn: (b.y - a.y).to_pt().atan2((b.x - a.x).to_pt()).to_degrees(),
                    edge: t.stroke.as_ref().map_or(0.0, |s| s.thickness.to_pt()),
                    text: t.text.as_str().replace(['\u{200b}', '\u{a0}'], ""),
                });
            }
            FrameItem::Shape(s, _) => {
                out.strokes.extend(s.stroke.iter().map(|s| hex(&s.paint)));
                let Some(p) = &s.fill else { continue };
                let b = s.geometry.bbox(None);
                let c = [
                    b.min,
                    Point::new(b.max.x, b.min.y),
                    b.max,
                    Point::new(b.min.x, b.max.y),
                ]
                .map(|p| p.transform(here));
                let x = c.map(|p| (p.x.to_pt() * 10.0).round() / 10.0);
                let y = c.map(|p| (p.y.to_pt() * 10.0).round() / 10.0);
                let low = |v: [f64; 4]| v.into_iter().fold(f64::MAX, f64::min);
                let high = |v: [f64; 4]| v.into_iter().fold(f64::MIN, f64::max);
                out.blocks
                    .push((page, [low(x), low(y), high(x), high(y)], hex(p)));
            }
            FrameItem::Image(i, size, _) => {
                out.pictures.push((size.x.to_pt(), size.y.to_pt()));
                let corner = Point::zero().transform(here);
                out.corners.push((corner.x.to_pt(), corner.y.to_pt()));
                if let ImageKind::Raster(r) = i.kind() {
                    out.rasters.push(r.dynamic().to_rgba8());
                }
            }
            FrameItem::Link(..) => out.links += 1,
            _ => {}
        }
    }
}

/// Punto → EMU.
/// Belge içi bağlantıların gösterdiği sayfalar.
fn targets(f: &Frame, doc: &PagedDocument, out: &mut Vec<usize>) {
    for (_, item) in f.items() {
        match item {
            FrameItem::Group(g) => targets(&g.frame, doc, out),
            FrameItem::Link(Destination::Position(p), _) => out.push(p.page.get()),
            FrameItem::Link(Destination::Location(l), _) => {
                out.extend(doc.introspector().position(*l).map(|p| p.page.get()));
            }
            _ => {}
        }
    }
}

fn emu(v: f64) -> i64 {
    (v * 12_700.0).round() as i64
}

/// Çerçeve, punto: sol, üst, en, boy.
fn xfrm([x, y, w, h]: [f64; 4], attrs: &str) -> String {
    format!(
        r#"<a:xfrm {attrs}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm>"#,
        emu(x),
        emu(y),
        emu(w),
        emu(h)
    )
}

const RECT: &str = r#"<a:prstGeom prst="rect"/>"#;

fn fill(hex: &str) -> String {
    format!(r#"<a:solidFill><a:srgbClr val="{hex}"/></a:solidFill>"#)
}

/// Metin kutusu: çerçeve, `bodyPr`, paragraflar.
fn text_box(at: [f64; 4], body: &str, paragraphs: &str) -> String {
    sp("", &format!("{}{RECT}", xfrm(at, "")), body, paragraphs)
}

/// `ph`: yer tutucu öğesi.
fn sp(ph: &str, props: &str, body: &str, paragraphs: &str) -> String {
    let text = if paragraphs.is_empty() {
        String::new()
    } else {
        format!("<p:txBody>{body}{paragraphs}</p:txBody>")
    };
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="n"/><p:cNvSpPr/><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr>{props}</p:spPr>{text}</p:sp>"#
    )
}

/// Paragraf: `pPr`, boy, yazı.
fn para(props: &str, size: u32, text: &str) -> String {
    format!(
        r#"<a:p>{props}<a:r><a:rPr sz="{}"/><a:t>{text}</a:t></a:r></a:p>"#,
        size * 100
    )
}

const AT: [f64; 4] = [100.0, 100.0, 300.0, 200.0];
/// `AT`teki yazının solu ve üstü.
const LEFT: f64 = 107.2;
const TOP: f64 = 103.6;
const BODY: &str = "<a:bodyPr/>";

/// `AT`te duran yazı.
fn write(body: &str, paragraphs: &str) -> Drawn {
    Deck::of(&text_box(AT, body, paragraphs)).draw()
}

#[track_caller]
fn close(got: f64, want: f64) {
    assert!((got - want).abs() < 0.03, "{got} yerine {want} olmalı");
}

#[test]
fn a_line_is_a_fifth_taller_than_its_letters() {
    let d = write(
        BODY,
        &(para("", 20, "bir") + &para("", 20, "iki") + &para("", 10, "üç")),
    );
    assert_eq!(d.size, (720.0, 540.0));
    close(d.lines[0].x, LEFT);
    close(d.lines[0].y, TOP + 24.0 * ARIAL);
    close(d.lines[1].y - d.lines[0].y, 24.0);
    // Küçük satırın taban çizgisi kendi yüksekliğinden bulunur.
    close(d.lines[2].y, TOP + 48.0 + 12.0 * ARIAL);
}

#[test]
fn line_spacing_changes_the_top_of_the_line() {
    let line = |pct: u32| {
        let p = format!(r#"<a:pPr><a:lnSpc><a:spcPct val="{pct}"/></a:lnSpc></a:pPr>"#);
        let d = write(BODY, &(para(&p, 20, "bir") + &para(&p, 20, "iki")));
        (d.lines[0].y - TOP, d.lines[1].y - d.lines[0].y)
    };
    let (first, step) = line(80_000);
    close(first, 24.0 * (ARIAL - 0.2));
    close(step, 19.2);
    // Çok sıkı aralıkta taban çizgisinin altında satırın en çok dörtte biri kalır.
    let (first, step) = line(60_000);
    close(first, 14.4 * 0.75);
    close(step, 14.4);
    // Geniş aralıkta taban çizgisi satırın dörtte üçündedir.
    let (first, step) = line(150_000);
    close(first, 27.0);
    close(step, 36.0);
}

#[test]
fn exact_line_height_and_paragraph_gaps() {
    let p = r#"<a:pPr><a:lnSpc><a:spcPts val="3000"/></a:lnSpc><a:spcBef><a:spcPct val="50000"/></a:spcBef><a:spcAft><a:spcPts val="700"/></a:spcAft></a:pPr>"#;
    let d = write(BODY, &(para(p, 20, "bir") + &para(p, 20, "iki")));
    // İlk paragrafın üst aralığı yok sayılır; yüzde, yazı boyunun 1,2 katına göredir.
    close(d.lines[0].y, TOP + 22.5);
    close(d.lines[1].y - d.lines[0].y, 30.0 + 7.0 + 12.0);
}

#[test]
fn shrunk_text_gets_whole_sizes_and_keeps_its_point_gaps() {
    let p = r#"<a:pPr><a:spcBef><a:spcPts val="1000"/></a:spcBef></a:pPr>"#;
    let body = r#"<a:bodyPr><a:normAutofit fontScale="77500" lnSpcReduction="20000"/></a:bodyPr>"#;
    let d = write(body, &(para(p, 20, "bir") + &para(p, 20, "iki")));
    // 20 × 0,775 = 15,5 → 16 punto; satır aralığı %80'e iner, 10 punto kalır.
    close(d.lines[0].size, 16.0);
    close(d.lines[1].y - d.lines[0].y, 16.0 * 1.2 * 0.8 + 10.0);
}

#[test]
fn letter_widths_are_whole_eighths_of_a_point() {
    // Arial 18'de "a" 10,01 puntodur; PowerPoint 10,0 sayar.
    let d = write(BODY, &para("", 18, "aaaaaaaaaaaaaaaa"));
    let l = &d.lines[0];
    assert!((l.end - l.x - 160.0).abs() < 1e-6, "{}", l.end - l.x);
}

#[test]
fn blank_paragraphs_keep_their_height() {
    let ps = [
        para("", 20, "bir").as_str(),
        r#"<a:p><a:endParaRPr sz="3000"/></a:p>"#,
        &para("", 20, "iki"),
    ]
    .concat();
    for body in [BODY, r#"<a:bodyPr wrap="none"/>"#] {
        let d = write(body, &ps);
        // Taban çizgileri arası: 24 + 36.
        close(d.line("iki").y - d.line("bir").y, 60.0);
    }
}

#[test]
fn a_line_end_inside_the_text_starts_a_new_line() {
    let ps = r#"<a:p><a:r><a:rPr sz="2000"/><a:t>bir&#10;iki</a:t></a:r><a:br><a:rPr sz="2000"/></a:br><a:r><a:rPr sz="2000"/><a:t>üç</a:t></a:r></a:p>"#;
    let d = write(BODY, ps);
    assert_eq!(d.texts(), ["bir", "iki", "üç"]);
    close(d.lines[2].y - d.lines[0].y, 48.0);
}

#[test]
fn text_stands_where_it_is_anchored() {
    let y = |anchor: &str| {
        let body = format!(r#"<a:bodyPr anchor="{anchor}" tIns="0" bIns="0"/>"#);
        write(&body, &para("", 20, "a")).lines[0].y
    };
    let top = 100.0 + 24.0 * ARIAL;
    close(y("t"), top);
    close(y("ctr"), top + 88.0);
    close(y("b"), top + 176.0);
    // Boşluklar (200 ve 300) kutudan büyükse fazlası iki yandan eşit düşülür.
    let body = r#"<a:bodyPr tIns="2540000" bIns="3810000"/>"#;
    close(write(body, &para("", 20, "a")).lines[0].y, top + 50.0);
}

#[test]
fn lines_never_pile_up_in_a_box_smaller_than_a_line() {
    let ps: String = (0..5).map(|i| para("", 20, &format!("s{i}"))).collect();
    for tall in [0.0, 5.0, 12.0, 30.0] {
        for wrap in ["none", "square"] {
            for anchor in ["t", "ctr", "b"] {
                let body = format!(r#"<a:bodyPr wrap="{wrap}" anchor="{anchor}"/>"#);
                let d = Deck::of(&text_box([100.0, 200.0, 300.0, tall], &body, &ps)).draw();
                assert_eq!(d.lines.len(), 5, "{tall} {wrap} {anchor}");
                for w in d.lines.windows(2) {
                    close(w[1].y - w[0].y, 24.0);
                }
            }
        }
    }
}

#[test]
fn unwrapped_text_grows_away_from_its_side() {
    let long = "uzun bir yazı uzun bir yazı uzun bir yazı uzun bir yazı uzun";
    let x = |side: &str| {
        let p = format!(r#"<a:pPr algn="{side}"/>"#);
        let d = write(r#"<a:bodyPr wrap="none"/>"#, &para(&p, 20, long));
        assert_eq!(d.lines.len(), 1);
        (d.lines[0].x, d.lines[0].end)
    };
    close(x("l").0, LEFT);
    close(x("r").1, 392.8);
    let (a, b) = x("ctr");
    close((a + b) / 2.0, 250.0);
}

#[test]
fn placeholders_take_place_and_style_from_above() {
    let ph = r#"<p:ph type="body" idx="7"/>"#;
    let levels = |s: &str| format!("{BODY}<a:lstStyle><a:lvl1pPr>{s}</a:lvl1pPr></a:lstStyle>");
    let hint = "<a:p><a:r><a:t>istem</a:t></a:r></a:p>";
    let deck = Deck {
        slides: vec![sp(ph, "", BODY, "<a:p><a:r><a:t>gövde</a:t></a:r></a:p>")],
        layout: sp(ph, &xfrm(AT, ""), &levels(r#"<a:defRPr sz="2400"/>"#), hint),
        master: sp(
            r#"<p:ph type="body" idx="1"/>"#,
            &xfrm([0.0, 0.0, 50.0, 50.0], ""),
            &levels(r#"<a:defRPr sz="3000" b="1"/>"#),
            hint,
        ),
        styles: r#"<p:bodyStyle><a:lvl1pPr marL="254000" indent="-254000"><a:buChar char="•"/><a:defRPr sz="4000"><a:solidFill><a:schemeClr val="accent2"/></a:solidFill></a:defRPr></a:lvl1pPr></p:bodyStyle>"#.into(),
        ..Default::default()
    };
    let d = deck.draw();
    // Yer ve boy düzenden, renk ve madde imi ana slayttan; istem yazısı basılmaz.
    assert_eq!(d.texts(), ["•gövde"]);
    let l = &d.lines[0];
    close(l.x, LEFT);
    close(l.y, TOP + 28.8 * ARIAL);
    assert_eq!((l.size.round(), l.color.as_str()), (24.0, "#00C000"));
}

/// Numarası yazılmamış yer tutucu sıfır numaradır; türü başka da olsa o numaradaki ilk kutuya, burada
/// başlığa bağlanır.
#[test]
fn a_placeholder_without_a_number_is_number_zero() {
    let size = |n: u32| {
        format!(r#"{BODY}<a:lstStyle><a:lvl1pPr><a:defRPr sz="{n}00"/></a:lvl1pPr></a:lstStyle>"#)
    };
    let title = sp(
        r#"<p:ph type="title"/>"#,
        &xfrm(AT, ""),
        &size(40),
        "<a:p/>",
    );
    let body = |idx: &str| {
        let ph = format!(r#"<p:ph type="body" {idx}/>"#);
        sp(&ph, &xfrm([0.0, 0.0, 99.0, 40.0], ""), &size(16), "<a:p/>")
    };
    let drawn = |ph: &str, layout: String| {
        let text = "<a:p><a:r><a:t>yazı</a:t></a:r></a:p>";
        let deck = Deck {
            slides: vec![sp(ph, "", BODY, text)],
            layout,
            styles: r#"<p:bodyStyle><a:lvl1pPr><a:buChar char="•"/></a:lvl1pPr></p:bodyStyle>"#
                .into(),
            ..Default::default()
        };
        let d = deck.draw();
        (d.lines[0].text.clone(), d.lines[0].size.round())
    };
    for ph in ["<p:ph/>", r#"<p:ph type="body"/>"#] {
        assert_eq!(drawn(ph, title.clone() + &body("")), ("yazı".into(), 40.0));
        assert_eq!(drawn(ph, body("") + &title), ("•yazı".into(), 16.0));
        // Sıfır numara başlığındır; gövdenin numarası varsa tür bağlamaz.
        assert_eq!(drawn(ph, title.clone() + &body(r#"idx="1""#)).1, 40.0);
    }
    assert_eq!(
        drawn(r#"<p:ph idx="1"/>"#, title + &body(r#"idx="1""#)).1,
        16.0
    );
}

#[test]
fn an_empty_placeholder_shows_its_fill_but_not_its_prompt() {
    let ph = r#"<p:ph type="body" idx="7"/>"#;
    let deck = Deck {
        slides: vec![sp(ph, "", BODY, "<a:p><a:endParaRPr/></a:p>")],
        layout: sp(
            ph,
            &format!("{}{RECT}{}", xfrm(AT, ""), fill("123456")),
            BODY,
            "<a:p><a:r><a:t>Metin eklemek için tıklayın</a:t></a:r></a:p>",
        ),
        ..Default::default()
    };
    let d = deck.draw();
    assert_eq!(
        d.blocks,
        [(1, [100.0, 100.0, 400.0, 300.0], "#123456".into())]
    );
    assert!(d.lines.is_empty(), "{:?}", d.texts());
}

/// Ana slayt "dolgusuz" dese de slayttaki başlığa verilen hazır biçem çizilir; yoksa beyaz yazısı beyaz
/// kâğıtta kaybolur (PowerPoint'in kendi küçük resimleriyle karşılaştırıldı).
#[test]
fn a_quick_style_wins_over_the_master() {
    let ph = r#"<p:ph type="title"/>"#;
    let master = |own: &str| sp(ph, &format!("{}{RECT}{own}", xfrm(AT, "")), BODY, "<a:p/>");
    let draw = |idx: u32, props: &str, own: &str| {
        let style = format!(
            r#"</p:spPr><p:style><a:lnRef idx="0"/><a:fillRef idx="{idx}"><a:schemeClr val="accent2"/></a:fillRef><a:effectRef idx="0"/><a:fontRef idx="minor"/></p:style>"#
        );
        let title = sp(ph, props, BODY, &para("", 20, "başlık"));
        let deck = Deck {
            slides: vec![title.replace("</p:spPr>", &style)],
            master: master(own),
            ..Default::default()
        };
        deck.draw().blocks
    };
    let none = "<a:noFill/><a:ln><a:noFill/></a:ln>";
    let at = [100.0, 100.0, 400.0, 300.0];
    assert_eq!(draw(1, "", none), [(1, at, "#00C000".into())]);
    // Slaydın kendi yazdığı ikisinden de üstündür; numarası sıfır olan biçem bir şey söylemez.
    assert_eq!(draw(1, &fill("123456"), none), [(1, at, "#123456".into())]);
    assert_eq!(draw(0, "", none), []);
    assert_eq!(draw(0, "", &fill("654321")), [(1, at, "#654321".into())]);
}

#[test]
fn plain_boxes_follow_the_presentation_and_titles_the_master() {
    let run = |t: &str| format!("<a:p><a:r><a:t>{t}</a:t></a:r></a:p>");
    let title = sp(
        r#"<p:ph type="title"/>"#,
        &format!("{}{RECT}", xfrm([0.0, 0.0, 400.0, 60.0], "")),
        BODY,
        &run("başlık"),
    );
    let deck = Deck {
        slides: vec![text_box(AT, BODY, &run("kutu")) + &title],
        styles: r#"<p:titleStyle><a:lvl1pPr><a:defRPr sz="2800"/></a:lvl1pPr></p:titleStyle><p:otherStyle><a:lvl1pPr><a:defRPr sz="1200"/></a:lvl1pPr></p:otherStyle>"#.into(),
        default: r#"<a:lvl1pPr><a:defRPr sz="1400"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:defRPr></a:lvl1pPr>"#.into(),
        ..Default::default()
    };
    let d = deck.draw();
    let (own, title) = (d.line("kutu"), d.line("başlık"));
    assert_eq!((own.size.round(), own.color.as_str()), (14.0, "#FF0000"));
    assert_eq!(title.size.round(), 28.0);
    assert_ne!(title.color, "#FF0000");
}

#[test]
fn scheme_colours_go_through_the_colour_map() {
    let paint = r#"<a:solidFill><a:schemeClr val="bg1"/></a:solidFill>"#;
    let mut deck = Deck::of(&sp("", &format!("{}{RECT}{paint}", xfrm(AT, "")), "", ""));
    assert_eq!(deck.draw().colors(), ["#F0F0F0"]);
    deck.map = r#"bg1="dk2" tx1="lt1""#.into();
    assert_eq!(deck.draw().colors(), ["#202040"]);
    // Slayt kendi eşlemesini yazmışsa o geçerlidir.
    let own = r#"<p:clrMapOvr><a:overrideClrMapping bg1="accent6"/></p:clrMapOvr></p:sld>"#;
    let d = read(&deck.patched("</p:sld>", own));
    assert_eq!(d.colors(), ["#00C0C0"]);
}

/// Rengi hiçbir yerde yazmayan yazı temanın yazı rengindedir; koyu eşlemede siyah üstüne siyah olmaz.
#[test]
fn text_without_a_colour_takes_the_themes() {
    let mut deck = Deck::of(&text_box(AT, BODY, &para("", 20, "a")));
    assert_eq!(deck.draw().line("a").color, "#101010");
    deck.map = r#"bg1="dk1" tx1="lt1""#.into();
    assert_eq!(deck.draw().line("a").color, "#F0F0F0");
}

/// Slayt kendi renk takımını yazabilir; yazı tipleri yine temadan gelir.
#[test]
fn a_slide_can_override_the_theme() {
    let paint = r#"<a:solidFill><a:schemeClr val="accent1"/></a:solidFill>"#;
    let mut deck = Deck::of(
        &(sp("", &format!("{}{RECT}{paint}", xfrm(AT, "")), "", "")
            + &text_box(AT, BODY, &para("", 20, "aaaa"))),
    );
    let before = deck.draw();
    deck.rels = vec![("o", "themeOverride", "../theme/o.xml", false)];
    let scheme = THEME.find("<a:clrScheme>").unwrap()..THEME.find("<a:fontScheme>").unwrap();
    let own = THEME[scheme].replace("C00000", "12AB34");
    deck.more = vec![(
        "ppt/theme/o.xml",
        format!(r#"<a:themeOverride xmlns:a="a">{own}</a:themeOverride>"#),
    )];
    let after = deck.draw();
    assert_eq!(before.colors(), ["#C00000"]);
    assert_eq!(after.colors(), ["#12AB34"]);
    close(after.lines[0].end, before.lines[0].end);
}

#[test]
fn bullets_hang_and_numbers_count() {
    let p = |level: u32, bullet: &str| {
        format!(r#"<a:pPr marL="342900" indent="-342900" lvl="{level}">{bullet}</a:pPr>"#)
    };
    let num = r#"<a:buAutoNum type="arabicPeriod"/>"#;
    let sub = r#"<a:buAutoNum type="alphaLcParenR"/>"#;
    let roman = r#"<a:buAutoNum type="romanUcPeriod" startAt="4"/>"#;
    let ps = [
        para(&p(0, num), 20, "a"),
        para(&p(1, sub), 20, "b"),
        para(&p(1, sub), 20, "c"),
        para(&p(0, num), 20, "d"),
        para("", 20, "ara"),
        para(&p(0, num), 20, "e"),
        para(&p(0, roman), 20, "f"),
        para(&p(0, "<a:buNone/>"), 20, "g"),
    ]
    .concat();
    assert_eq!(
        write(BODY, &ps).texts(),
        ["1.a", "a)b", "b)c", "2.d", "ara", "1.e", "IV.f", "g"]
    );
    // Tema yazı tipi istenen numara da yazının kendi yazı tipiyle çizilir.
    let own = |font: &str| {
        let bullet = format!(r#"<a:buFont typeface="{font}"/>{num}"#);
        let text =
            r#"<a:r><a:rPr sz="2000"><a:latin typeface="Courier New"/></a:rPr><a:t>a</a:t></a:r>"#;
        let ps = format!("<a:p>{}{text}</a:p>", p(0, &bullet));
        let d = Deck::of(&text_box(AT, BODY, &ps)).raw();
        let n = d.line("1.");
        n.end - n.x
    };
    close(own("+mj-lt"), 2.0 * 12.0);
    close(own("Arial"), 11.125 + 5.5);
    // İm solda, yazı 27 punto içeride.
    let d = Deck::of(&text_box(AT, BODY, &para(&p(0, num), 20, "a"))).raw();
    close(d.line("1.").x, LEFT);
    close(d.line("a").x, LEFT + 27.0);
}

/// Simge yazı tipinin imi asıl kutusunda durur, satırın yerini değiştirmez.
#[test]
fn signs_sit_where_the_original_does() {
    for line in ["", r#"<a:lnSpc><a:spcPct val="150000"/></a:lnSpc>"#] {
        let bullet = |char: &str| {
            let p = format!(
                r#"<a:pPr marL="342900" indent="-342900">{line}<a:buFont typeface="Wingdings"/><a:buChar char="{char}"/></a:pPr>"#
            );
            let mut d = Deck::of(&text_box(AT, BODY, &para(&p, 20, "yazı"))).raw();
            d.lines.retain(|l| !l.text.trim().is_empty());
            d
        };
        // "K"nin ölçülmüş kutusu yoktur; satırın olması gereken yeri ondan bulunur.
        let (plain, square) = (bullet("K"), bullet("§"));
        assert_eq!(square.texts(), ["▪", "yazı"]);
        close(square.lines[1].y, plain.lines[1].y);
        close(square.lines[1].x, plain.lines[1].x);
        // Yazının içindeki simge komşusundan ayrılmaz ve satırı bölmez.
        let arrow = |t: &str| {
            let run = format!(
                r#"<a:p><a:r><a:rPr sz="2000"/><a:t>a</a:t></a:r><a:r><a:rPr sz="2000"><a:sym typeface="Wingdings"/></a:rPr><a:t>{t}</a:t></a:r><a:r><a:rPr sz="2000"/><a:t>b</a:t></a:r></a:p>"#
            );
            let d = Deck::of(&text_box(AT, BODY, &run)).raw();
            (
                d.line("a").end,
                d.line("b").x,
                d.line("a").y - d.line("b").y,
            )
        };
        let (end, next, drop) = arrow("\u{f0e0}");
        // Wingdings'in oku 0,979 em yer tutar.
        close(next - end, 20.0 * 0.979);
        close(drop, 0.0);
        // Kare 0,582 boydadır, taban çizgisinin 0,21 em üstünden başlar.
        close(square.lines[0].size, 20.0 * 0.582);
        close(plain.lines[1].y - square.lines[0].y, 20.0 * 0.21);
    }
}

/// Sol boşluğu olmayan asılı girintide im kutunun kenarında kalır, yazı girinti kadar sonra başlar.
#[test]
fn a_hanging_indent_without_a_margin_keeps_its_width() {
    let p = r#"<a:pPr marL="0" indent="-342900"><a:buChar char="•"/></a:pPr>"#;
    let d = Deck::of(&text_box(AT, BODY, &para(p, 20, "yazı"))).raw();
    close(d.line("•").x, LEFT);
    close(d.line("yazı").x, LEFT + 27.0);
}

/// Girintiler yazıya yer bırakmıyorsa sağdaki yok sayılır; yoksa her harf ayrı satıra düşerdi.
#[test]
fn indents_never_take_all_the_room() {
    let props = |right: f64| format!(r#"<a:pPr marL="{}" marR="{}"/>"#, emu(100.0), emu(right));
    // Kutuda yazıya 285,6 punto vardır.
    let d = write(BODY, &para(&props(100.0), 20, "aaaa aaaa"));
    assert_eq!(d.texts(), ["aaaa", "aaaa"]);
    let d = write(BODY, &para(&props(190.0), 20, "aaaa aaaa"));
    assert_eq!(d.texts(), ["aaaa aaaa"]);
    close(d.lines[0].x, LEFT + 100.0);
}

#[test]
fn a_long_word_starts_beside_its_bullet() {
    let p = r#"<a:pPr marL="342900" indent="-342900"><a:buChar char="•"/></a:pPr>"#;
    let d = write(BODY, &para(p, 20, &"A".repeat(40)));
    // 285,6 − 27 punto; Arial 20'de "A" 13,375 punto: satıra 19 harf.
    assert_eq!(
        d.texts(),
        [
            format!("•{}", "A".repeat(19)),
            "A".repeat(19),
            "A".repeat(2)
        ]
    );
}

/// python-pptx ve benzerleri paragrafın yazı biçimini `pPr/defRPr`ye yazar; PowerPoint uygular.
#[test]
fn a_paragraph_can_carry_the_defaults_of_its_runs() {
    let p = r#"<a:pPr><a:defRPr sz="4000"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:defRPr></a:pPr>"#;
    let ps = format!(
        r#"<a:p>{p}<a:r><a:t>bir</a:t></a:r></a:p><a:p>{p}<a:r><a:rPr sz="1000"/><a:t>iki</a:t></a:r></a:p>"#
    );
    let d = write(BODY, &ps);
    let of = |t: &str| (d.line(t).size.round(), d.line(t).color.as_str());
    assert_eq!(of("bir"), (40.0, "#FF0000"));
    assert_eq!(of("iki"), (10.0, "#FF0000"));
}

#[test]
fn wingdings_letters_become_signs() {
    let p = r#"<a:pPr><a:buFont typeface="Wingdings"/><a:buChar char="§"/></a:pPr>"#;
    let d = write(BODY, &para(p, 20, "a"));
    assert_eq!(d.texts(), ["▪", "a"]);
    assert_eq!(d.warnings, []);
    // SmartArt imi iki kez yazar; biri çizilir.
    let p = r#"<a:pPr marL="254000" indent="-254000"><a:buChar char="••"/></a:pPr>"#;
    assert_eq!(write(BODY, &para(p, 20, "a")).texts(), ["•a"]);
}

#[test]
fn tabs_stop_where_they_are_told() {
    let p = r#"<a:pPr><a:tabLst><a:tab pos="1270000" algn="l"/><a:tab pos="2540000" algn="r"/></a:tabLst></a:pPr>"#;
    let d = Deck::of(&text_box(AT, BODY, &para(p, 20, "a&#9;b&#9;c"))).raw();
    close(d.line("b").x, LEFT + 100.0);
    close(d.line("c").end, LEFT + 200.0);
}

/// Sekmeden önceki boşluk da yer tutar; sığan sütun alt satıra inmez.
#[test]
fn a_space_before_a_tab_counts() {
    let places = |step: f64, text: &str| {
        let ps = para(&format!(r#"<a:pPr defTabSz="{}"/>"#, emu(step)), 18, text);
        let all = Deck::of(&text_box([129.4, 100.0, 644.0, 200.0], BODY, &ps)).raw();
        let of = |l: &Line| (l.text.trim().to_owned(), l.x - 136.6, l.y);
        all.lines.iter().map(of).collect::<Vec<_>>()
    };
    // İkincide altıncı durak kutunun dışındadır: yazısı alt satırın başına iner.
    for (step, text) in [(36.0, "0\t1\t2 \t3\t4"), (144.0, "0\t1\t2\t3\t4\t5")] {
        let got = places(step, text);
        for (i, (t, x, y)) in got.iter().enumerate() {
            assert_eq!(*t, i.to_string());
            let (column, row) = (i % 5, i / 5);
            close(*x, step * column as f64);
            close(*y, got[0].2 + 21.6 * row as f64);
        }
    }
}

#[test]
fn columns_fill_one_after_the_other() {
    let ps: String = (0..6).map(|i| para("", 20, &format!("s{i}"))).collect();
    let body = r#"<a:bodyPr numCol="2" spcCol="127000" tIns="0" bIns="0"/>"#;
    let d = Deck::of(&text_box([100.0, 100.0, 300.0, 75.0], body, &ps)).draw();
    close(d.line("s2").x, LEFT);
    close(d.line("s3").x, LEFT + (285.6 - 10.0) / 2.0 + 10.0);
    close(d.line("s3").y, d.line("s0").y);
}

#[test]
fn vertical_text_and_turned_shapes() {
    let d = write(r#"<a:bodyPr vert="vert270"/>"#, &para("", 20, "yan"));
    close(d.lines[0].turn, -90.0);
    close(d.lines[0].x, 100.0 + 7.2 + 24.0 * ARIAL);

    let props = format!("{}{RECT}", xfrm(AT, r#"rot="5400000""#));
    let turn = |body: &str| {
        let d = Deck::of(&sp("", &props, body, &para("", 20, "yan"))).draw();
        d.lines[0].turn
    };
    close(turn(BODY), 90.0);
    close(turn(r#"<a:bodyPr upright="1"/>"#), 0.0);
}

/// Harfleri alt alta duran yazıda her satır ayrı sütundur; alanlar (slayt numarası, tarih) da yazılır.
#[test]
fn stacked_letters_stand_under_each_other() {
    let field = |kind: &str, t: &str| {
        format!(r#"<a:fld type="{kind}"><a:rPr sz="2000"/><a:t>{t}</a:t></a:fld>"#)
    };
    let run = |t: &str| format!(r#"<a:r><a:rPr sz="2000"/><a:t>{t}</a:t></a:r>"#);
    let p = format!(
        "<a:p>{}{}<a:br/>{}{}</a:p>",
        run("ab"),
        field("slidenum", "?"),
        run("e\u{301}"),
        field("datetime1", "5.")
    );
    let draw = |vert: &str| {
        let body = format!(r#"<a:bodyPr vert="{vert}"/>"#);
        Deck::of(&text_box(AT, &body, &p)).draw()
    };
    let d = draw("wordArtVert");
    let at = |t: &str| (d.line(t).x, d.line(t).y);
    for (upper, lower) in [("a", "b"), ("b", "1"), ("5", ".")] {
        close(at(lower).1 - at(upper).1, 24.0);
    }
    assert!(at("5").0 > at("a").0 + 10.0 && at("b").0 < at("5").0);
    // Aksanlı harf tek harftir: ikinci sütunun ilk satırındadır, rakam altında.
    close(at("5").1 - at("a").1, 24.0);
    let d = draw("wordArtVertRtl");
    assert!(d.line("5").x < d.line("a").x);
}

#[test]
fn groups_scale_turn_and_mirror() {
    let kid = sp(
        "",
        &format!(
            "{}{RECT}{}",
            xfrm([0.0, 0.0, 20.0, 10.0], ""),
            fill("ABCDEF")
        ),
        "",
        "",
    );
    let at = |attrs: &str| {
        let frame = xfrm([100.0, 100.0, 200.0, 100.0], attrs).replace(
            "</a:xfrm>",
            r#"<a:chOff x="0" y="0"/><a:chExt cx="1270000" cy="1270000"/></a:xfrm>"#,
        );
        let group = format!(
            r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="3" name="g"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr>{frame}</p:grpSpPr>{kid}</p:grpSp>"#
        );
        Deck::of(&group).draw().blocks[0].1
    };
    assert_eq!(at(""), [100.0, 100.0, 140.0, 110.0]);
    assert_eq!(at(r#"flipH="1""#), [260.0, 100.0, 300.0, 110.0]);
    // Yarım dönüşte sol üst köşe sağ alta gider.
    assert_eq!(at(r#"rot="10800000""#), [260.0, 190.0, 300.0, 200.0]);
}

/// Çerçevesi yazılmamış grubun içindekiler, grubun durduğu yerin ölçüsündedir.
#[test]
fn a_group_without_a_frame_keeps_what_is_inside() {
    let group = |props: &str, inner: &str| {
        format!(
            r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="3" name="g"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr>{props}</p:grpSpPr>{inner}</p:grpSp>"#
        )
    };
    let kid = sp(
        "",
        &format!("{}{RECT}<a:grpFill/>", xfrm([10.0, 20.0, 30.0, 40.0], "")),
        "",
        "",
    );
    let own = group(&fill("ABCDEF"), &kid);
    let d = Deck::of(&own).draw();
    let paint = || "#ABCDEF".to_owned();
    assert_eq!(d.blocks, [(1, [10.0, 20.0, 40.0, 60.0], paint())]);
    // İki kat büyüyen bir grubun içindeyse o da büyür.
    let frame = xfrm([100.0, 100.0, 200.0, 200.0], "").replace(
        "</a:xfrm>",
        r#"<a:chOff x="0" y="0"/><a:chExt cx="1270000" cy="1270000"/></a:xfrm>"#,
    );
    let d = Deck::of(&group(&frame, &own)).draw();
    assert_eq!(d.blocks, [(1, [120.0, 140.0, 180.0, 220.0], paint())]);
    // Gizli olan yine çizilmez, ama söylenir.
    let d = Deck::of(&own.replacen(r#"name="g""#, r#"name="g" hidden="1""#, 1)).draw();
    assert_eq!(
        (d.blocks.len(), d.warnings),
        (0, vec![Warning::HiddenContent])
    );
}

/// Yeri hiçbir yerde yazmayan şekil çizilemez; içinde bir şey varsa bu söylenir.
#[test]
fn a_shape_without_a_place_is_reported() {
    let warnings = |shape: &str| Deck::of(shape).draw().warnings;
    let text = para("", 20, "yersiz");
    assert_eq!(warnings(&sp("", "", BODY, &text)), [Warning::Shape]);
    assert_eq!(warnings(&sp("", "", BODY, "<a:p/>")), []);
}

/// Sunum slaydı adıyla sayar ama dosyası yoktur.
#[test]
fn a_slide_that_is_not_in_the_file_is_reported() {
    let slide = |t: &str| text_box(AT, BODY, &para("", 20, t));
    let deck = Deck {
        slides: vec![slide("bir"), slide("iki")],
        ..Default::default()
    };
    assert_eq!(deck.draw().warnings, []);
    let d = read(&deck.patched("slides/s1.xml", "slides/yok.xml"));
    assert_eq!((d.pages, d.warnings), (1, vec![Warning::Slides]));
}

/// Dizilemeyen bir resim ya da slayt ötekileri götürmez.
#[test]
fn one_bad_part_does_not_take_the_deck_with_it() {
    let bad = typst::foundations::Bytes::new(b"resim degil".to_vec());
    let images = crate::typeset::Images::from([("i0.png".to_owned(), bad)]);
    let run = |pages: [&str; 3]| {
        let mut warn = Default::default();
        let pages = pages.iter().enumerate();
        let pages = pages.map(|(i, c)| format!("#metadata(none) <slayt{i}>\n{c}"));
        let own = pages.collect();
        let size = (300.0, 200.0);
        let parts = Budget::default().parts;
        let (doc, joined) =
            super::arrange(size, String::new(), own, &FONTS, &images, &mut warn, parts).unwrap();
        let mut d = Drawn::default();
        for (i, p) in doc.pages().iter().enumerate() {
            walk(&p.frame, Transform::identity(), i + 1, &mut d);
        }
        (d, joined, warn.into_vec())
    };
    let link = r#"#link(<slayt2>)[#text("bir")]"#;
    // Açılamayan resmin slaydında yazı kalır; bağlantılar da.
    let (d, joined, warnings) = run([link, r#"#image("i0.png", width: 9pt)#text("iki")"#, "üç"]);
    assert_eq!(d.texts(), ["bir", "iki", "üç"]);
    assert_eq!((joined, d.links), (false, 1));
    assert_eq!(warnings, [Warning::UnsupportedImage]);
    // Dizilemeyen slaydın yeri boş kalır; ayrı dizilen sayfada da bağlantı yerini bulur.
    let (d, joined, warnings) = run([link, "#panic()", "üç"]);
    assert_eq!(d.texts(), ["bir", "üç"]);
    assert_eq!(d.lines[1].page, 3);
    assert_eq!((joined, d.links), (true, 1));
    assert!(warnings.contains(&Warning::Slides));
}

/// Filmin yalnız resmi basılır.
#[test]
fn films_and_sounds_are_reported() {
    let pic = |more: &str| {
        let at = xfrm(AT, "");
        let deck = Deck::of(&format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="f"/><p:cNvPicPr/><p:nvPr>{more}</p:nvPr></p:nvPicPr><p:blipFill/><p:spPr>{at}{RECT}</p:spPr></p:pic>"#
        ));
        deck.draw().warnings
    };
    assert_eq!(pic(r#"<a:videoFile r:link="v"/>"#), [Warning::Media]);
    assert_eq!(pic(r#"<a:audioFile r:link="v"/>"#), [Warning::Media]);
    assert_eq!(pic(""), []);
}

#[test]
fn hidden_slides_and_shapes_are_left_out() {
    let page = |t: &str| {
        let p = format!(
            r#"<a:p><a:r><a:t>{t} </a:t></a:r><a:fld type="slidenum"><a:t>?</a:t></a:fld></a:p>"#
        );
        text_box(AT, BODY, &p)
    };
    let deck = Deck {
        slides: vec![page("bir"), page("iki"), page("üç")],
        marks: vec!["", r#"show="0""#, ""],
        ..Default::default()
    };
    let d = deck.draw();
    // Gizli slayt numarada yerini korur.
    assert_eq!((d.pages, d.texts()), (2, vec!["bir 1", "üç 3"]));
    assert_eq!(d.warnings, [Warning::HiddenContent]);

    let gone = text_box(AT, BODY, &para("", 20, "gizli"));
    let gone = gone.replace(r#"name="n""#, r#"name="n" hidden="1""#);
    let d = Deck::of(&(gone + &text_box(AT, BODY, &para("", 20, "açık")))).draw();
    assert_eq!(d.texts(), ["açık"]);
    assert_eq!(d.warnings, [Warning::HiddenContent]);
}

#[test]
fn master_shapes_are_under_every_slide() {
    let foot = r#"<a:p><a:r><a:rPr sz="1000"/><a:t>kurum </a:t></a:r><a:fld type="slidenum"><a:rPr sz="1000"/><a:t>‹#›</a:t></a:fld></a:p>"#;
    let deck = Deck {
        slides: vec![
            text_box(AT, BODY, &para("", 20, "bir")),
            text_box(AT, BODY, &para("", 20, "iki")),
        ],
        marks: vec!["", r#"showMasterSp="0""#],
        master: text_box([0.0, 500.0, 300.0, 30.0], BODY, foot)
            + &sp(
                r#"<p:ph type="title"/>"#,
                &xfrm(AT, ""),
                BODY,
                &para("", 20, "Asıl başlık stili"),
            ),
        ..Default::default()
    };
    assert_eq!(deck.draw().texts(), ["kurum 1", "bir", "iki"]);
}

#[test]
fn the_nearest_background_wins() {
    let bg = |hex: &str| {
        let own = fill(hex);
        format!("</p:spTree><p:bg><p:bgPr>{own}</p:bgPr></p:bg><p:spTree>")
    };
    let mut deck = Deck {
        slides: vec![String::new()],
        master: bg("111111"),
        ..Default::default()
    };
    let whole = [0.0, 0.0, 720.0, 540.0];
    assert_eq!(deck.draw().blocks, [(1, whole, "#111111".into())]);
    deck.layout = bg("222222");
    assert_eq!(deck.draw().blocks, [(1, whole, "#222222".into())]);
    deck.slides = vec![bg("333333")];
    assert_eq!(deck.draw().blocks, [(1, whole, "#333333".into())]);
}

/// Google Slaytlar'ın dosyaları: ilk paragrafın üst, son paragrafın alt aralığı da sayılır.
#[test]
fn outer_gaps_count_when_the_box_says_so() {
    let p = r#"<a:pPr><a:spcBef><a:spcPts val="1000"/></a:spcBef><a:spcAft><a:spcPts val="600"/></a:spcAft></a:pPr>"#;
    let y = |attrs: &str| write(&format!("<a:bodyPr {attrs}/>"), &para(p, 20, "a")).lines[0].y;
    let on = r#"spcFirstLastPara="1""#;
    close(y(on) - y(""), 10.0);
    // Alta dayalı yazıda son paragrafın altındaki aralık da yer tutar.
    close(y(&format!(r#"anchor="b" {on}"#)) - y(r#"anchor="b""#), -6.0);
}

/// PowerPoint her boşlukta (soru iminden önce de) ve tireden sonra böler, web adresinin içinde bölmez.
#[test]
fn lines_break_at_every_space_and_after_hyphens_only() {
    // Kutunun içi 285,6 punto; soru işaretsiz satır 274,5, işaretlisi 291,2 punto tutar.
    let lines = |text: &str| {
        let d = write(BODY, &para("", 20, text));
        d.texts()
            .iter()
            .map(|t| (*t).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lines("Quelles sont mes exigences ici ? oui"),
        ["Quelles sont mes exigences ici", "? oui"]
    );
    let long = lines("https://ornek.com/uzun/adres/devam/ediyor");
    assert!(!long[0].ends_with('/') && long.len() == 2, "{long:?}");
    assert_eq!(
        lines("https://ornek.com/uzun-/adres-parca/devam"),
        ["https://ornek.com/uzun-/adres-", "parca/devam"]
    );
}

/// Satır sonundaki boşluklar sığmasa da taşar, boş satır doğurmaz.
#[test]
fn spaces_before_a_line_end_never_make_a_line() {
    let wide = " ".repeat(80);
    let ps = format!(
        r#"<a:p><a:r><a:rPr sz="2000"/><a:t>bir{wide}</a:t></a:r><a:br/><a:r><a:rPr sz="2000"/><a:t>iki</a:t></a:r></a:p>"#
    );
    let d = write(BODY, &ps);
    close(d.line("iki").y - d.line("bir").y, 24.0);
}

/// Boş paragrafın işareti vurgulu olsa da sayfada bir şey görünmez (PowerPoint'in PDF'inden).
#[test]
fn a_blank_line_is_not_highlighted() {
    let mark = r#"<a:highlight><a:srgbClr val="FFFF00"/></a:highlight>"#;
    let blank = format!(r#"<a:p><a:endParaRPr sz="2000" u="sng">{mark}</a:endParaRPr></a:p>"#);
    let text = format!(r#"<a:p><a:r><a:rPr sz="2000">{mark}</a:rPr><a:t>a</a:t></a:r></a:p>"#);
    let d = write(BODY, &(blank.clone() + &text + &blank));
    assert_eq!((d.colors().len(), d.strokes.len()), (1, 0));
}

/// Üst katmandan gelen Wingdings yalnız ime uygulanır; numara yazının kendi yazı tipindedir.
#[test]
fn a_number_is_never_set_in_a_symbol_font() {
    let p = |own: &str| {
        let props = format!(
            r#"<a:pPr marL="342900" indent="-342900">{own}<a:buAutoNum type="arabicPeriod"/></a:pPr>"#
        );
        write(BODY, &para(&props, 20, "a")).lines[0].text.clone()
    };
    assert_eq!(p(r#"<a:buFont typeface="Wingdings 2"/>"#), "1.a");
    assert_eq!(p(r#"<a:buFont typeface="Times New Roman"/>"#), "1.a");
}

/// PowerPoint kendiliğinden yenilenen tarihe yazdırıldığı günü basar; sabit yazılan tarih değişmez.
#[test]
fn a_date_that_renews_itself_shows_the_day_of_the_print() {
    let field = r#"<a:p><a:fld id="{1}" type="datetime4"><a:rPr lang="en-GB" sz="1200"/><a:t>10 November 2026</a:t></a:fld></a:p>"#;
    let data = Deck::of(&text_box(
        AT,
        BODY,
        &(field.to_owned() + &para("", 12, "1 May 2020")),
    ))
    .bytes();
    let now = crate::Moment {
        year: 2026,
        month: 9,
        day: 17,
        hour: 9,
        minute: 0,
        second: 0,
    };
    let words = |now| {
        let mut d = Drawn::default();
        let (doc, ..) = compose(&data, &FONTS, now, &mut true, Budget::default()).unwrap();
        walk(&doc.pages()[0].frame, Transform::identity(), 1, &mut d);
        d.lines.iter().map(|l| l.text.clone()).collect::<String>()
    };
    assert_eq!(words(Some(now)), "17 September 20261 May 2020");
    assert_eq!(words(None), "10 November 20261 May 2020");
}

/// Bir yere götüremediğimiz bağlantı da (dosya, "eylem yok") bağlantı gibi görünür; içi boşaltılmış
/// olan sıradan yazıdır.
#[test]
fn every_link_looks_like_one() {
    let look = |link: &str| {
        let ps = format!(
            r#"<a:p><a:r><a:rPr sz="2000"><a:hlinkClick {link}/></a:rPr><a:t>bağ</a:t></a:r></a:p>"#
        );
        let mut deck = Deck::of(&text_box(AT, BODY, &ps));
        deck.rels = vec![("f", "hyperlink", "C:\\gizli.xlsx", true)];
        let d = deck.draw();
        assert_eq!(d.links, 0);
        (d.lines[0].color == "#0066CC", d.strokes.len())
    };
    assert_eq!(look(r#"r:id="f""#), (true, 1));
    assert_eq!(look(r#"r:id="" action="ppaction://noaction""#), (true, 1));
    assert_eq!(look(r#"r:id="""#), (false, 0));
}

/// Bağlantının alt çizgisi `uFill` ile kapatılabilir.
#[test]
fn an_underline_without_paint_is_not_drawn() {
    let run = |inner: &str| {
        let ps = format!(
            r#"<a:p><a:r><a:rPr sz="2000" u="sng">{inner}</a:rPr><a:t>yazı</a:t></a:r></a:p>"#
        );
        crate::pptx_to_pdf(&Deck::of(&text_box(AT, BODY, &ps)).bytes(), &FONTS)
            .unwrap()
            .pdf
            .len()
    };
    let (shown, hidden) = (run(""), run("<a:uFill><a:noFill/></a:uFill>"));
    assert!(shown > hidden, "{shown} {hidden}");
}

/// Tema zemini resim olabilir (Ion, Damla, Devre…); resim temanın ilişkilerindedir.
#[test]
fn a_theme_picture_fills_the_page() {
    let mut d = Deck {
        slides: vec![String::new()],
        rels: vec![],
        more: vec![(
            "ppt/theme/_rels/t.xml.rels",
            r#"<Relationships><Relationship Id="p" Type="x/image" Target="../media/b.svg"/></Relationships>"#.into(),
        ), (
            "ppt/media/b.svg",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0h9v9z"/></svg>"#.into(),
        )],
        ..Default::default()
    };
    let theme = |body: &str| {
        THEME.replace(
            "</a:fmtScheme>",
            &format!("<a:bgFillStyleLst>{body}</a:bgFillStyleLst></a:fmtScheme>"),
        )
    };
    let back = r#"<p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="accent2"/></p:bgRef></p:bg>"#;
    let run = |d: &Deck, body: &str| {
        let data = d.patched("<p:cSld>", back);
        let data = patch(&data, "ppt/theme/t.xml", &theme(body));
        read(&data)
    };
    let picture = r#"<a:blipFill xmlns:r="r"><a:blip r:embed="p"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#;
    assert_eq!(run(&d, picture).pictures, [(720.0, 540.0)]);
    // Resim açılamıyorsa zemin, onu isteyenin rengindedir.
    d.more.pop();
    let plain = run(&d, picture);
    assert_eq!(plain.colors(), ["#00C000"]);
}

/// Kırpılmış resim kalan bölümü çerçeveyi dolduracak kadar büyür, kesilen yerler dışarıda kalır.
#[test]
fn a_cropped_picture_shows_the_right_part() {
    let draw = |crop: &str, fill: &str| {
        let place = xfrm([100.0, 50.0, 200.0, 100.0], "");
        let shape = format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="3" name="r"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="p"/>{crop}<a:stretch>{fill}</a:stretch></p:blipFill><p:spPr>{place}{RECT}</p:spPr></p:pic>"#
        );
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0h9v9z"/></svg>"#;
        let mut d = Deck::of(&shape);
        d.rels = vec![("p", "image", "../media/b.svg", false)];
        d.more = vec![("ppt/media/b.svg", svg.into())];
        let d = d.draw();
        let near = |p: (f64, f64)| (p.0.round(), p.1.round());
        (near(d.pictures[0]), near(d.corners[0]))
    };
    let whole = "<a:fillRect/>";
    assert_eq!(draw("", whole), ((200.0, 100.0), (100.0, 50.0)));
    // Soldan ve sağdan dörtte bir, üstten yarı kesik: resim iki kat büyüktür.
    let crop = r#"<a:srcRect l="25000" t="50000" r="25000"/>"#;
    assert_eq!(draw(crop, whole), ((400.0, 200.0), (0.0, -50.0)));
    // Eksi pay resmin çevresinde boşluk bırakır.
    let room = r#"<a:srcRect l="-50000" r="-50000"/>"#;
    assert_eq!(draw(room, whole), ((100.0, 100.0), (150.0, 50.0)));
    // Doldurulan yer şeklin sağ yarısıdır.
    let half = r#"<a:fillRect l="50000"/>"#;
    assert_eq!(draw("", half), ((100.0, 100.0), (200.0, 50.0)));
}

/// PowerPoint Tasarımcısı'nın şekilleri slaydın zeminiyle doludur.
#[test]
fn a_shape_can_be_filled_with_the_background() {
    let on = xfrm([10.0, 20.0, 300.0, 100.0], "") + RECT + &fill("FF0000");
    let shape = sp("", &on, "", "").replace("<p:sp>", r#"<p:sp useBgFill="1">"#);
    let d = Deck::of(&shape);
    let back = |bg: &str| {
        let to = format!("<p:cSld><p:bg><p:bgPr>{bg}</p:bgPr></p:bg>");
        read(&d.patched("<p:cSld>", &to))
    };
    assert_eq!(back(&fill("00FF00")).colors(), ["#00FF00", "#00FF00"]);
    let gradient = r#"<a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="000000"/></a:gs><a:gs pos="100000"><a:srgbClr val="FFFFFF"/></a:gs></a:gsLst><a:lin ang="0"/></a:gradFill>"#;
    // Geçişli zeminde şekil, zeminin kendi yerindeki parçasını gösterir.
    assert_eq!(back(gradient).colors(), ["geçiş", "desen"]);
    // Zemini olmayan slayt beyazdır.
    assert_eq!(d.draw().colors(), ["#FFFFFF"]);
}

/// Desenin zemini şekle ayrıca sürülür; yoksa karoların arasından beyaz çizgiler görünür. Şeklin kenar
/// çizgisi bir kez çizilir.
#[test]
fn a_pattern_lies_on_its_ground() {
    let paint = r#"<a:pattFill prst="ltDnDiag"><a:fgClr><a:srgbClr val="FF0000"/></a:fgClr><a:bgClr><a:srgbClr val="92D050"/></a:bgClr></a:pattFill>"#;
    for shape in ["rect", "star5"] {
        let own = xfrm(AT, "") + &format!(r#"<a:prstGeom prst="{shape}"/>"#) + paint;
        assert_eq!(
            Deck::of(&sp("", &own, "", "")).draw().colors(),
            ["#92D050", "desen"],
            "{shape}"
        );
    }
}

#[test]
fn shadows_lie_under_their_shape_and_turn_back() {
    let shadow = |more: &str| {
        format!(
            r#"<a:effectLst><a:outerShdw blurRad="0" dist="{}" dir="5400000" {more}><a:srgbClr val="000000"><a:alpha val="50000"/></a:srgbClr></a:outerShdw></a:effectLst>"#,
            emu(10.0)
        )
    };
    let draw = |attrs: &str, props: &str| {
        let own = format!("{}{RECT}{props}", xfrm(AT, attrs));
        Deck::of(&sp("", &own, "", "")).draw().blocks
    };
    let red = fill("FF0000");
    let b = draw("", &format!("{red}{}", shadow("")));
    assert_eq!(b[0].1, [100.0, 110.0, 400.0, 310.0]);
    assert_eq!((b[0].2.as_str(), b[1].2.as_str()), ("#00000080", "#FF0000"));
    // Şekille dönen gölge sola, dönmeyen yine aşağı düşer.
    let turned = r#"rot="5400000""#;
    let b = draw(turned, &format!("{red}{}", shadow("")));
    assert_eq!(b[0].1[0], b[1].1[0] - 10.0);
    let b = draw(turned, &format!("{red}{}", shadow(r#"rotWithShape="0""#)));
    assert_eq!(b[0].1[1], b[1].1[1] + 10.0);
    // Boyası olmayan kutunun gölgesi de yoktur.
    assert!(draw("", &shadow("")).is_empty());
}

/// Gölge on katmandır; beş yüzden çok şekli olan slaytta üç.
#[test]
fn shadows_get_coarser_on_a_crowded_slide() {
    let shadow = format!(
        r#"<a:effectLst><a:outerShdw blurRad="{}"><a:srgbClr val="000000"/></a:outerShdw></a:effectLst>"#,
        emu(4.0)
    );
    let own = format!("{}{RECT}{}{shadow}", xfrm(AT, ""), fill("FF0000"));
    let one = sp("", &own, "", "");
    let count = |n: usize| Deck::of(&one.repeat(n)).draw().blocks.len();
    assert_eq!(count(1), 11);
    assert_eq!(count(510), 500 * 11 + 10 * 4);
}

/// Yumuşak kenar: yarıçapın 0,93'ü içeride yarı saydam, sapması üçte biri (PowerPoint'in PDF'leri).
#[test]
fn soft_edges_melt_pictures_and_shapes() {
    let mut png = Cursor::new(vec![]);
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 0, 0]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let soft = format!(
        r#"<a:effectLst><a:softEdge rad="{}"/></a:effectLst>"#,
        emu(18.0)
    );
    let picture = |geometry: &str| {
        let pic = format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="r"/></p:nvPicPr><p:blipFill><a:blip r:embed="p"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}{geometry}{soft}</p:spPr></p:pic>"#,
            xfrm(AT, "")
        );
        let deck = Deck {
            slides: vec![pic],
            rels: vec![("p", "image", "../media/b.png", false)],
            ..Default::default()
        };
        read(&add(&deck.bytes(), "ppt/media/b.png", png.get_ref()))
    };
    let d = picture(RECT);
    assert_eq!(d.pictures, [(300.0, 200.0)]);
    let r = &d.rasters[0];
    // 200 dpi: punto başına 2,78 nokta.
    assert_eq!(r.dimensions(), (833, 556));
    let at = |x: f64, y: f64| {
        let p = r.get_pixel((x * 200.0 / 72.0) as u32, (y * 200.0 / 72.0) as u32);
        assert_eq!(&p.0[..3], [200, 0, 0]);
        f64::from(p.0[3]) / 255.0
    };
    assert!(at(1.0, 100.0) < 0.02 && at(150.0, 100.0) > 0.99);
    for (deep, want) in [
        (0.93, 0.5),
        (0.93 - 1.0 / 3.0, 0.16),
        (0.93 + 1.0 / 3.0, 0.84),
    ] {
        let got = at(deep * 18.0, 100.0);
        assert!((got - want).abs() < 0.05, "{deep}: {got}");
        assert!((at(150.0, deep * 18.0) - got).abs() < 0.03);
    }
    // Köşede iki kenarın payı çarpılır.
    assert!((at(0.93 * 18.0, 0.93 * 18.0) - 0.25).abs() < 0.05);
    // Elipste köşe zaten boştur.
    let d = picture(r#"<a:prstGeom prst="ellipse"/>"#);
    assert_eq!(d.rasters[0].get_pixel(60, 40).0[3], 0);

    // Kenarı kabartılmış resim erimez, olduğu gibi konur.
    let raised = format!(r#"{RECT}<a:sp3d><a:bevelT w="25400"/></a:sp3d>"#);
    assert_eq!(picture(&raised).rasters[0].dimensions(), (8, 8));

    // Şekil iç içe katmanlarla erir; en içtekinin üstünde istenen renk tamdır.
    let own = format!("{}{RECT}{}{soft}", xfrm(AT, ""), fill("0000FF"));
    let b = Deck::of(&sp("", &own, "", "")).draw().blocks;
    assert_eq!(b.len(), 10);
    assert!(b.windows(2).all(|w| w[0].1[0] < w[1].1[0]) && b[0].1[0] > 100.0);
    assert!(b[0].2.starts_with("#0000FF") && b[9].2 == "#0000FF");
}

#[test]
fn glow_and_inner_shadow_are_drawn() {
    let draw = |effect: &str| {
        let own = format!(
            "{}{RECT}{}<a:effectLst>{effect}</a:effectLst>",
            xfrm(AT, ""),
            fill("0000FF")
        );
        Deck::of(&sp("", &own, "", "")).draw().blocks
    };
    let color = r#"<a:srgbClr val="FF0000"><a:alpha val="40000"/></a:srgbClr>"#;
    // Parıltı şeklin arkasında, yarıçapı kadar dışarı taşar.
    let b = draw(&format!(r#"<a:glow rad="{}">{color}</a:glow>"#, emu(12.0)));
    assert_eq!(b.len(), 11);
    assert!(
        (b[0].1[0] - (100.0 - 6.0 - 1.96 * 2.0)).abs() < 0.2,
        "{:?}",
        b[0]
    );
    assert_eq!(b[10].2, "#0000FF");
    // İç gölge şeklin üstüne aynı yerde sürülür.
    let b = draw(&format!(
        r#"<a:innerShdw blurRad="{0}" dist="{0}" dir="2700000">{color}</a:innerShdw>"#,
        emu(10.0)
    ));
    let seen: Vec<_> = b.iter().map(|b| (b.1, b.2.as_str())).collect();
    let place = [100.0, 100.0, 400.0, 300.0];
    assert_eq!(seen, [(place, "#0000FF"), (place, "desen")]);
}

#[test]
fn word_art_fills_its_shape_and_stays_searchable() {
    let art = |name: &str, text: &str| {
        let body = format!(
            r#"<a:bodyPr><a:prstTxWarp prst="{name}"><a:avLst/></a:prstTxWarp></a:bodyPr>"#
        );
        write(&body, &para("", 20, text))
    };
    let d = art("textPlain", "HHH");
    let [x0, y0, x1, y1] = d.blocks[0].1;
    // Harfler kutunun enini doldurur; "H"nin üstünde ve altında satırın payı kalır.
    assert!((100.0..115.0).contains(&x0), "{x0}");
    assert!((x0 - 100.0 - (400.0 - x1)).abs() < 1.0, "{x0} {x1}");
    let h = 200.0 / 1.2;
    assert!((y1 - 100.0 - 200.0 * ARIAL).abs() < 0.2, "{y1}");
    assert!((y1 - y0 - h * 1409.0 / 2048.0).abs() < 0.2, "{y0} {y1}");
    // Yazının kendisi saydam olarak durur.
    let l = d.line("HHH");
    assert_eq!((l.size.round(), l.color.as_str()), (20.0, "#00000000"));
    assert_eq!(d.warnings, []);

    // Yay boyunca: yazı kutunun üst yarısındadır, ortası yayın tepesindedir.
    let ctr = r#"<a:pPr algn="ctr"/>"#;
    let body = r#"<a:bodyPr><a:prstTxWarp prst="textArchUp"><a:avLst/></a:prstTxWarp></a:bodyPr>"#;
    let d = write(body, &para(ctr, 20, "OOOOO"));
    let [x0, y0, x1, y1] = d.blocks[0].1;
    assert!((x0 + x1 - 500.0).abs() < 0.5, "{x0} {x1}");
    assert!(y0 > 100.0 - 24.0 && y1 < 200.0, "{y0} {y1}");

    // Tanınmayan biçimde yazı düz yazılır, eksiklik söylenir.
    let d = art("textYok", "düz");
    assert_eq!(d.line("düz").color, "#101010");
    assert_eq!(d.warnings, [Warning::Shape]);
}

/// Çok büyük sunum parça parça dizilir: sayfalar aynıdır, slayttan slayda bağlantı da yerini bulur.
#[test]
fn a_huge_deck_is_laid_out_in_parts() {
    let jump = |n: usize| {
        let link = r#"<a:hlinkClick r:id="git" action="ppaction://hlinksldjump"/>"#;
        let text =
            format!(r#"<a:p><a:r><a:rPr sz="2000">{link}</a:rPr><a:t>s{n}</a:t></a:r></a:p>"#);
        text_box(AT, BODY, &text)
    };
    let deck = Deck {
        slides: (0..5).map(jump).collect(),
        rels: vec![("git", "slide", "s3.xml", false)],
        ..Default::default()
    };
    let draw = |parts: [usize; 2]| {
        let mut budget = Budget::default();
        budget.parts = parts;
        let (doc, joined, warnings) =
            compose(&deck.bytes(), &FONTS, None, &mut true, budget).unwrap();
        assert_eq!(warnings, []);
        let mut d = Drawn::default();
        let mut to = vec![];
        for (i, p) in doc.pages().iter().enumerate() {
            walk(&p.frame, Transform::identity(), i + 1, &mut d);
            targets(&p.frame, &doc, &mut to);
        }
        let lines: Vec<_> = d
            .lines
            .into_iter()
            .map(|l| (l.page, l.x, l.y, l.text))
            .collect();
        (joined, lines, to)
    };
    let whole = draw([usize::MAX, 1]);
    assert_eq!(
        (whole.0, whole.1.len(), whole.2.as_slice()),
        (false, 5, &[4; 5][..])
    );
    // Her slayt ayrı, sonra ikişer ikişer.
    for part in [1, whole.1.len() * 200] {
        let some = draw([0, part]);
        assert_eq!(some, (true, whole.1.clone(), whole.2.clone()), "{part}");
    }
}

/// Şekil sayısı sınırı (slayt başına 200.000) belleğin çok üstündeydi: artık yazılan koda bakılır.
#[test]
fn a_deck_too_large_to_hold_is_refused() {
    let try_with = |shapes: &str, code: usize| {
        let deck = Deck::of(shapes).bytes();
        compose(&deck, &FONTS, None, &mut true, Budget::terse(code)).err()
    };
    let boxes = text_box(AT, BODY, &para("", 20, "a")).repeat(50);
    assert_eq!(try_with(&boxes, 100_000), None);
    assert_eq!(try_with(&boxes, 10_000), Some(OfficeError::TooLarge));
    let cells = row(&(cell("", &para("", 20, "a"), "") + &cell("", &para("", 20, "b"), "")));
    let rows = table(&cells.repeat(50), "");
    assert_eq!(try_with(&rows, 100_000), None);
    assert_eq!(try_with(&rows, 10_000), Some(OfficeError::TooLarge));
}

/// Sınır bütün sunum içindir: bükülecek yer kalmayınca yazı düz yazılır ve bildirilir.
#[test]
fn word_art_beyond_the_limit_is_written_plainly() {
    let body = r#"<a:bodyPr><a:prstTxWarp prst="textWave1"/></a:bodyPr>"#;
    let deck = Deck::of(&text_box(AT, body, &para("", 20, "HHH")).repeat(4));
    // Bir "H" 12 kenardır, her biri dörde bölünür: üç harf 150 parça dolayında.
    let d = read_within(&deck.bytes(), &FONTS, Budget::stiff(400));
    let plain = d.lines.iter().filter(|l| l.color == "#101010").count();
    assert_eq!((d.lines.len(), plain, d.blocks.len()), (4, 2, 2));
    assert_eq!(d.warnings, [Warning::Shape]);
    assert_eq!(deck.draw().warnings, []);
}

/// `graphicFrame`: çerçeve ve içindeki grafik öğesi.
fn graphic(at: [f64; 4], data: &str) -> String {
    let frame = xfrm(at, "").replace("a:xfrm", "p:xfrm");
    format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="4" name="t"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>{frame}<a:graphic><a:graphicData uri="u">{data}</a:graphicData></a:graphic></p:graphicFrame>"#
    )
}

fn table(rows: &str, style: &str) -> String {
    let col = format!(r#"<a:gridCol w="{}"/>"#, emu(100.0));
    let data = format!(
        r#"<a:tbl><a:tblPr firstRow="1">{style}</a:tblPr><a:tblGrid>{col}{col}</a:tblGrid>{rows}</a:tbl>"#
    );
    graphic([100.0, 100.0, 200.0, 60.0], &data)
}

fn row(cells: &str) -> String {
    format!(r#"<a:tr h="{}">{cells}</a:tr>"#, emu(30.0))
}

fn cell(attrs: &str, text: &str, props: &str) -> String {
    format!("<a:tc {attrs}><a:txBody>{BODY}{text}</a:txBody><a:tcPr>{props}</a:tcPr></a:tc>")
}

#[test]
fn table_rows_grow_and_cells_merge() {
    let two = para("", 20, "a") + &para("", 20, "b");
    let rows = row(&(cell("", &two, &fill("AA0000")) + &cell("", &para("", 20, "c"), "")))
        + &row(
            &(cell(r#"gridSpan="2""#, &para("", 20, "geniş"), &fill("00AA00"))
                + &cell(r#"hMerge="1""#, "<a:p/>", "")),
        );
    let d = Deck::of(&table(&rows, "")).draw();
    // İki satırlık hücre 48 + 7,2 punto; ikinci satır 24 + 7,2.
    assert_eq!(
        d.blocks,
        [
            (1, [100.0, 100.0, 200.0, 155.2], "#AA0000".into()),
            (1, [100.0, 155.2, 300.0, 186.4], "#00AA00".into()),
        ]
    );
    close(d.line("geniş").y, 155.2 + 3.6 + 24.0 * ARIAL);
}

/// Stili hiç söylenmemiş tablo çizgilidir; "stil yok" denmişse ya da hücre çizgisini kapatmışsa değildir.
#[test]
fn a_table_that_names_no_style_has_a_grid() {
    let c = |props: &str| cell("", &para("", 12, "a"), props);
    let draw = |cells: &str, style: &str| Deck::of(&table(&row(cells), style)).draw().strokes;
    let plain = c("") + &c("");
    let lines = draw(&plain, "");
    assert!(
        lines.len() >= 5 && lines.iter().all(|l| l == "#101010"),
        "{lines:?}"
    );
    let none = "<a:tableStyleId>{2D5ABB26-0587-4C30-8999-92F81FD0307C}</a:tableStyleId>";
    assert!(draw(&plain, none).is_empty());
    let off: String = ["L", "R", "T", "B"]
        .iter()
        .map(|k| format!("<a:ln{k}><a:noFill/></a:ln{k}>"))
        .collect();
    assert!(draw(&(c(&off) + &c(&off)), "").is_empty());
}

/// Izgarada sütunu olmayan hücrelerin yazısı kaybolmaz.
#[test]
fn cells_without_a_column_are_drawn_too() {
    let c = |t: &str| cell("", &para("", 12, t), "");
    let rows = row(&(c("a") + &c("b") + &c("f"))) + &row(&c("c"));
    let d = Deck::of(&table(&rows, "")).raw();
    close(d.line("f").x, 300.0 + 7.2);
    let bare = table(&row(&(c("a") + &c("b"))), "");
    let grid = bare.find("<a:tblGrid>").unwrap()..bare.find("</a:tblGrid>").unwrap() + 12;
    let mut none = bare.clone();
    none.replace_range(grid, "");
    let d = Deck::of(&none).raw();
    // 200 puntoluk çerçeve iki hücreye bölünür.
    close(d.line("b").x, 200.0 + 7.2);
}

/// Tablonun yazısı önce ana slaydın "öteki" stiline bakar, metin kutusununki sunumun varsayılanına.
#[test]
fn table_text_follows_the_master() {
    let text = "<a:p><a:r><a:t>hücre</a:t></a:r></a:p>";
    let shapes = table(&row(&cell("", text, "")), "")
        + &text_box(
            [10.0, 300.0, 200.0, 50.0],
            BODY,
            "<a:p><a:r><a:t>kutu</a:t></a:r></a:p>",
        );
    let d = Deck {
        slides: vec![shapes],
        styles: r#"<p:otherStyle><a:lvl1pPr><a:defRPr sz="1300"/></a:lvl1pPr></p:otherStyle>"#
            .into(),
        default: r#"<a:lvl1pPr><a:defRPr sz="2200"/></a:lvl1pPr>"#.into(),
        ..Default::default()
    }
    .draw();
    let size = |t: &str| d.line(t).size.round();
    assert_eq!((size("hücre"), size("kutu")), (13.0, 22.0));
}

/// Sunumun içindeki tablo stili, aynı kimlikli hazır stilden önce gelir.
#[test]
fn a_table_style_of_the_deck_is_used() {
    const ID: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";
    let paint = |k: &str| {
        format!(
            r#"<a:tcStyle><a:tcBdr/><a:fill><a:solidFill><a:schemeClr val="{k}"/></a:solidFill></a:fill></a:tcStyle>"#
        )
    };
    let styles = format!(
        r#"<a:tblStyleLst xmlns:a="a"><a:tblStyle styleId="{{0}}"><a:wholeTbl>{}</a:wholeTbl></a:tblStyle><a:tblStyle styleId="{ID}"><a:wholeTbl><a:tcTxStyle b="on"><a:schemeClr val="accent3"/></a:tcTxStyle>{}</a:wholeTbl><a:firstRow>{}</a:firstRow></a:tblStyle></a:tblStyleLst>"#,
        paint("accent6"),
        paint("accent4"),
        paint("accent5")
    );
    let one = |t: &str| row(&cell("", &para("", 12, t), ""));
    let style = format!("<a:tableStyleId>{ID}</a:tableStyleId>");
    let data = Deck::of(&table(&(one("baş") + &one("gövde")), &style)).bytes();
    let link =
        r#"<Relationship Id="ts" Type="x/tableStyles" Target="tableStyles.xml"/></Relationships>"#;
    let data = patch_with(&data, |n, t| {
        (n == "ppt/_rels/presentation.xml.rels").then(|| t.replace("</Relationships>", link))
    });
    let d = read(&add(&data, "ppt/tableStyles.xml", styles.as_bytes()));
    assert_eq!(d.colors(), ["#C000C0", "#C0C000"]);
    assert!(d.lines.iter().all(|l| l.color == "#0000C0"));
}

#[test]
fn built_in_table_styles_are_known() {
    let pair =
        |a: &str, b: &str| row(&(cell("", &para("", 12, a), "") + &cell("", &para("", 12, b), "")));
    // Orta Stil 2 – Vurgu 1: ilk satır vurgu renginde, yazısı açık.
    let style = "<a:tableStyleId>{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}</a:tableStyleId>";
    let d = Deck::of(&table(&(pair("a", "b") + &pair("c", "d")), style)).raw();
    let heads = d.blocks.iter().filter(|b| b.1[1] == 100.0);
    assert!(heads.clone().count() == 2 && heads.clone().all(|b| b.2 == "#C00000"));
    assert!(d.blocks.iter().all(|b| b.1[1] == 100.0 || b.2 != "#C00000"));
    let color = |t: &str| d.line(t).color.as_str();
    assert_eq!((color("a"), color("c")), ("#F0F0F0", "#101010"));
}

#[test]
fn links_open_the_web_or_another_slide_and_nothing_else() {
    let link = |id: &str, action: &str, t: &str| {
        format!(
            r#"<a:p><a:r><a:rPr sz="2000"><a:hlinkClick r:id="{id}" action="{action}"/></a:rPr><a:t>{t}</a:t></a:r></a:p>"#
        )
    };
    let ps = [
        link("web", "", "ağ"),
        link("jump", "ppaction://hlinksldjump", "slayt"),
        link("file", "ppaction://hlinkfile", "dosya"),
        link("", "ppaction://hlinkshowjump?jump=nextslide", "ileri"),
    ]
    .concat();
    let deck = Deck {
        slides: vec![text_box(AT, BODY, &ps), String::new()],
        rels: vec![
            ("web", "hyperlink", "https://example.org/a", true),
            ("file", "hyperlink", "file:///etc/passwd", true),
            ("jump", "slide", "s1.xml", false),
        ],
        ..Default::default()
    };
    let d = deck.draw();
    let blue = |t: &str| d.line(t).color == "#0066CC";
    // Dosyaya ve sonraki slayda götüren yalnız görünüştedir (PowerPoint'in PDF'inde de mavidir).
    assert!(["ağ", "slayt", "dosya", "ileri"].iter().all(|t| blue(t)));
    assert_eq!(d.links, 2);
}

/// SmartArt; `shapes`: kayıtlı çizimin şekilleri.
fn smart_art(shapes: &str) -> Deck {
    let model = r#"<dgm:dataModel xmlns:dgm="d" xmlns:a="a"><dgm:ptLst><dgm:pt><dgm:t><a:p><a:r><a:t>madde</a:t></a:r></a:p></dgm:t></dgm:pt><dgm:pt type="pres"><dgm:t><a:p><a:r><a:t>iç bilgi</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst></dgm:dataModel>"#;
    let mut deck = Deck::of(&graphic(AT, r#"<dgm:relIds xmlns:dgm="d" r:dm="dm"/>"#));
    deck.rels = vec![("dm", "diagramData", "../diagrams/data1.xml", false)];
    deck.more = vec![("ppt/diagrams/data1.xml", model.into())];
    if !shapes.is_empty() {
        let to = "../diagrams/drawing1.xml";
        deck.rels.push(("dr", "diagramDrawing", to, false));
        let drawing = format!(
            r#"<dsp:drawing xmlns:dsp="s" xmlns:a="a"><dsp:spTree>{shapes}</dsp:spTree></dsp:drawing>"#
        );
        deck.more.push(("ppt/diagrams/drawing1.xml", drawing));
    }
    deck
}

#[test]
fn smart_art_is_drawn_from_its_stored_picture() {
    // Yarım dönmüş şeklin yazısı düz durur; yeri çizimdeki son yeridir.
    let half = r#"rot="10800000""#;
    let shape = [
        "<dsp:sp><dsp:nvSpPr><dsp:cNvPr id=\"0\" name=\"\"/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr>",
        &xfrm([10.0, 10.0, 200.0, 100.0], half),
        RECT,
        &fill("445566"),
        r#"</dsp:spPr><dsp:txBody><a:bodyPr lIns="0" tIns="0" rIns="0" bIns="0"/>"#,
        &para("", 20, "kutu"),
        "</dsp:txBody>",
        r#"<dsp:style><a:fontRef idx="minor"><a:srgbClr val="445566"/></a:fontRef></dsp:style>"#,
        &xfrm([10.0, 20.0, 200.0, 40.0], half).replace("a:xfrm", "dsp:txXfrm"),
        "</dsp:sp>",
    ]
    .concat();
    let d = smart_art(&shape).draw();
    assert_eq!(
        d.blocks,
        [(1, [110.0, 110.0, 310.0, 210.0], "#445566".into())]
    );
    let l = d.line("kutu");
    close(l.turn, 0.0);
    close(l.x, 110.0);
    // SmartArt'ta satır, yazı tipinin kendi yüksekliğindedir (aralık payı üstte).
    close(l.y, 120.0 + 20.0 * (1854.0 + 67.0) / 2048.0);
    // Dolguyla aynı renkteki yazı temanın ona en karşıt rengine döner.
    assert_eq!(l.color, "#F0F0F0");
    assert_eq!(d.warnings, []);

    // Dolgusuz şekilde de yazı zeminden seçilir: beyaz üstüne beyaz siyaha döner.
    let bare = shape
        .replace(&fill("445566"), "<a:noFill/>")
        .replace("445566", "FFFFFF");
    assert_eq!(smart_art(&bare).draw().line("kutu").color, "#101010");

    // Kayıtlı çizim yoksa yazılar kaybolmaz, eksiklik söylenir.
    let d = smart_art("").draw();
    assert_eq!(d.texts(), ["madde"]);
    assert_eq!(d.warnings, [Warning::Diagram]);
}

/// İbranice harfler `cs` yazı tipindendir; tema onu boş bırakmışsa bu yazı için adını ayrıca söyler.
#[test]
fn hebrew_letters_have_their_own_font() {
    let word = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e9}\u{5dc}\u{5d5}\u{5dd}";
    let wide = |cs: &str, theme: &str| {
        let ps = format!(r#"<a:p><a:r><a:rPr sz="2000">{cs}</a:rPr><a:t>{word}</a:t></a:r></a:p>"#);
        let data = Deck::of(&text_box(AT, BODY, &ps)).bytes();
        let data = patch(
            &data,
            "ppt/theme/t.xml",
            &THEME.replace("</a:minorFont>", theme),
        );
        let d = read(&data);
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        let ends = d.lines.iter().map(|l| l.end).fold(0.0, f64::max);
        ends - d.lines.iter().map(|l| l.x).fold(f64::MAX, f64::min)
    };
    let end = "</a:minorFont>";
    let cs = |name: &str| format!(r#"<a:cs typeface="{name}"/>"#);
    let (serif, sans) = (wide(&cs("David"), end), wide(&cs("Arial"), end));
    assert!(serif < sans - 1.0, "{serif} {sans}");
    close(wide("", end), sans);
    let own = format!(r#"<a:font script="Hebr" typeface="Times New Roman"/>{end}"#);
    close(wide("", &own), serif);
    close(wide(&cs("Arial"), &own), sans);
}

/// Çizimi olmayan SmartArt'ın yazıları ağaç sırasıyla alt altadır; beyaz yazı beyaz kâğıtta okunur
/// renge döner, liste sayfanın ve çerçevenin dışına taşmaz.
#[test]
fn words_of_an_undrawn_smart_art_are_legible_and_in_order() {
    let point = |id: &str, kind: &str, text: &str| {
        format!(
            r#"<dgm:pt modelId="{id}" type="{kind}"><dgm:t><a:p><a:r><a:rPr sz="1400"><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></a:rPr><a:t>{text}</a:t></a:r></a:p></dgm:t></dgm:pt>"#
        )
    };
    let link = |from: &str, to: &str, order: u32| {
        format!(r#"<dgm:cxn srcId="{from}" destId="{to}" srcOrd="{order}"/>"#)
    };
    let model = |points: &str, links: &str| {
        let text = format!(
            r#"<dgm:dataModel xmlns:dgm="d" xmlns:a="a"><dgm:ptLst><dgm:pt modelId="0" type="doc"/>{points}</dgm:ptLst><dgm:cxnLst>{links}</dgm:cxnLst></dgm:dataModel>"#
        );
        let mut deck = smart_art("");
        deck.more = vec![("ppt/diagrams/data1.xml", text)];
        deck.draw()
    };
    // Dosyadaki sıra karışıktır; iki numara kendine dönen bir halka da kurar.
    let points = point("3", "node", "alt")
        + &point("2", "node", "ikinci")
        + &point("1", "node", "birinci")
        + &point("9", "node", "bağsız");
    let links = link("0", "2", 1) + &link("0", "1", 0) + &link("1", "3", 0) + &link("3", "1", 0);
    let d = model(&points, &links);
    assert_eq!(d.texts(), ["birinci", "alt", "ikinci", "bağsız"]);
    assert!(d.lines[1].x > d.lines[0].x && d.lines[2].x == d.lines[0].x);
    assert!(
        d.lines.iter().all(|l| l.color == "#101010"),
        "{:?}",
        d.lines
    );
    // 200 puntoluk çerçeveye sığmayan liste küçülür, satırlar üst üste binmez.
    let points: String = (0..40)
        .map(|i| point(&format!("p{i}"), "node", &format!("satır {i}")))
        .collect();
    let d = model(&points, "");
    assert_eq!(d.lines.len(), 40);
    assert!(d.lines.iter().all(|l| l.y < 300.0));
    assert!(d.lines.windows(2).all(|w| w[1].y - w[0].y > 2.0));
    // Çerçevesi sayfanın altından taşan SmartArt'ın listesi sayfada kalır.
    let text = format!(
        r#"<dgm:dataModel xmlns:dgm="d" xmlns:a="a"><dgm:ptLst>{points}</dgm:ptLst></dgm:dataModel>"#
    );
    let low = [100.0, 440.0, 300.0, 5000.0];
    let mut deck = Deck::of(&graphic(low, r#"<dgm:relIds xmlns:dgm="d" r:dm="dm"/>"#));
    deck.rels = vec![("dm", "diagramData", "../diagrams/data1.xml", false)];
    deck.more = vec![("ppt/diagrams/data1.xml", text)];
    let d = deck.draw();
    assert_eq!(d.lines.len(), 40);
    assert!(d.lines.iter().all(|l| (440.0..540.0).contains(&l.y)));
}

#[test]
fn missing_fonts_keep_their_line_breaks() {
    let run = r#"<a:p><a:r><a:rPr sz="2000"><a:latin typeface="Aptos"/></a:rPr><a:t>aaaaaaaaaa</a:t></a:r></a:p>"#;
    let d = write(BODY, run);
    // Aptos'ta "a" em'in binde 531'i: 10,62 → 10,625 punto.
    close(d.lines[0].end - d.lines[0].x, 106.25);
    assert_eq!(d.warnings, [Warning::FontSubstituted]);
    // Boşluk hangi yazı tipiyle yazılırsa yazılsın aynı görünür.
    let blank = run.replace("<a:p>", "<a:p><a:r><a:t>bir</a:t></a:r>");
    let blank = blank.replace("aaaaaaaaaa", " ");
    assert_eq!(write(BODY, &blank).warnings, []);
}

/// Bilinmeyen yazı tipinin yerine, harf takımı yazılıysa Windows'un üç temel yazı tipinden biri,
/// yazılı değilse Calibri konur.
#[test]
fn unknown_fonts_are_replaced_as_windows_does() {
    let wide = |font: &str| {
        let ps = format!(
            r#"<a:p><a:r><a:rPr sz="2000"><a:latin typeface={font}/></a:rPr><a:t>Hamburgefonstiv</a:t></a:r></a:p>"#
        );
        let d = write(BODY, &ps);
        d.lines[0].end - d.lines[0].x
    };
    let same = |font: &str, as_font: &str| close(wide(font), wide(as_font));
    same(r#""Yok Sans" pitchFamily="34" charset="0""#, r#""Arial""#);
    same(
        r#""Yok 2" pitchFamily="18" charset="-94""#,
        r#""Times New Roman""#,
    );
    same(
        r#""Yok 3" pitchFamily="49" charset="0""#,
        r#""Courier New""#,
    );
    same(r#""Yok 4""#, r#""Calibri""#);
    same(r#""Yok 5" pitchFamily="2" charset="77""#, r#""Calibri""#);
    // Adı ne olduğunu söyleyen yazı tipi türüne bakılmadan seçilir.
    same(r#""Yok Mono" charset="0""#, r#""Courier New""#);
    same(r#""Courant" charset="0""#, r#""Courier New""#);
    // "Unicode"un içindeki "code" daktilo yazısı demek değildir.
    same(r#""Lucida Sans Unicode""#, r#""Arial""#);
    same(r#""Arial Unicode MS""#, r#""Arial""#);
}

/// Kalını olmayan ailede ("Calibri Light") kalın yazı aynı genişliktedir; harflerin çevresine boyun
/// 1/35'i kalınlığında çizgi çekilir.
#[test]
fn a_family_without_a_bold_is_outlined() {
    let draw = |font: &str, bold: u8| {
        let ps = format!(
            r#"<a:p><a:r><a:rPr sz="3500" b="{bold}"><a:latin typeface="{font}"/></a:rPr><a:t>Hamburg</a:t></a:r></a:p>"#
        );
        let l = write(BODY, &ps).lines[0].clone();
        (l.end - l.x, l.edge)
    };
    let (thin, thick) = (draw("Calibri Light", 0), draw("Calibri Light", 1));
    close(thin.0, thick.0);
    assert_eq!((thin.1, thick.1), (0.0, 1.0));
    let own = draw("Calibri", 1);
    assert!(own.1 == 0.0 && own.0 > draw("Calibri", 0).0);
}

/// Caladea'yı "Kendi" adıyla taşıyan sunum. `change` yazı tipi dosyasını bozabilir.
fn carrying(paragraphs: &str, change: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/Caladea-Bold.ttf");
    let mut font = std::fs::read(path).unwrap();
    change(&mut font);
    let font = super::eot::tests::wrap(&font, 0, 0);
    let deck = Deck::of(&text_box(AT, BODY, paragraphs));
    let list = r#"<p:embeddedFontLst><p:embeddedFont><p:font typeface="Kendi"/><p:regular r:id="f1"/></p:embeddedFont></p:embeddedFontLst><p:sldSz "#;
    let link = r#"<Relationship Id="f1" Type="http://x/font" Target="fonts/f1.fntdata"/><Relationship Id="s0" "#;
    let data = deck.patched("<p:sldSz ", list);
    let data = patch_with(&data, |name, text| {
        (name == "ppt/_rels/presentation.xml.rels")
            .then(|| text.replace("<Relationship Id=\"s0\" ", link))
    });
    add(&data, "ppt/fonts/f1.fntdata", &font)
}

/// Sunumun taşıdığı yazı tipi kendisi olarak kullanılır, uyarı verilmez.
#[test]
fn embedded_fonts_are_used_as_they_are() {
    let run = |face: &str, b: u8| {
        format!(
            r#"<a:p><a:r><a:rPr sz="3500" b="{b}"><a:latin typeface="{face}"/></a:rPr><a:t>Hamburg</a:t></a:r></a:p>"#
        )
    };
    let data = carrying(&(run("Kendi", 0) + &run("Kendi", 1)), |_| {});
    let d = read(&data);
    assert_eq!(d.warnings, []);
    let wide = |l: &Line| l.end - l.x;
    let bold = write(BODY, &run("Cambria", 1));
    close(wide(&d.lines[0]), wide(&bold.lines[0]));
    // Kalını dosyada olmayan ailede harflerin çevresi çizilir.
    close(wide(&d.lines[1]), wide(&bold.lines[0]));
    assert_eq!((d.lines[0].edge, d.lines[1].edge), (0.0, 1.0));
}

/// Bozuk yazı tipi bütün sunumu düşürüyordu: yerine benzeri konur ve bildirilir.
#[test]
fn a_broken_embedded_font_is_replaced() {
    let place = |font: &[u8], tag: &[u8; 4]| {
        let own = crate::glyph::table(font, tag).unwrap();
        own.as_ptr() as usize - font.as_ptr() as usize
    };
    // Motor PDF'e koyduğu yazı tipini `head`deki sağlama sayısıyla hatırlar; her biri ayrı tanınsın.
    let mark = |font: &mut Vec<u8>, n: u8| {
        let at = place(font, b"head") + 8;
        font[at] = n;
    };
    // Harf genişliği tablosunda hiç harf yok.
    let widths = |font: &mut Vec<u8>| {
        mark(font, 1);
        let at = place(font, b"hhea") + 34;
        font[at..at + 2].fill(0);
    };
    // Yalnız Ğ'nin çizimi yok. Sunumda ğ yazar; büyük harfle basılacağı önceden bilinmez.
    let one = |font: &mut Vec<u8>| {
        mark(font, 2);
        let g = ttf_parser::Face::parse(font, 0).unwrap().glyph_index('Ğ');
        let long = font[place(font, b"head") + 51] == 1;
        let wide = if long { 4 } else { 2 };
        let at = place(font, b"loca") + usize::from(g.unwrap().0) * wide;
        font[at..at + wide].fill(0xFF);
    };
    let text = r#"<a:p><a:r><a:rPr sz="3500" cap="all"><a:latin typeface="Kendi"/></a:rPr><a:t>dağ</a:t></a:r></a:p>"#;
    let whole = carrying(text, |_| {});
    assert_eq!(convert(&whole, &FONTS, None).unwrap().warnings, []);
    for data in [carrying(text, widths), carrying(text, one)] {
        let made = convert(&data, &FONTS, None).unwrap();
        assert_eq!(made.warnings, [Warning::FontSubstituted]);
        assert_eq!(made.pages, 1);
    }
    // İlki daha dizilmeden ayıklanır, ikincisi ancak PDF yazılırken anlaşılır.
    assert_eq!(read(&carrying(text, widths)).lines[0].text, "DAĞ");
    assert_eq!(read(&carrying(text, one)).warnings, []);
}

#[test]
fn letters_we_cannot_draw_are_reported() {
    let warned = |t: &str| write(BODY, &para("", 20, t)).warnings;
    assert_eq!(warned("東京"), [Warning::MissingLetters]);
    assert_eq!(warned("İğnışöç ✔ → Ωж"), []);
}

/// Bizde olmayan harfleri bilgisayarın yazı tipi çizer. Çince satırda PowerPoint'in kuralları:
/// noktalama hep tam genişliktedir, Latin harfin yanında boşluk açılmaz, virgül ve nokta kenardan
/// taşar; tırnak Çince yazıda Çince yazı tipinden gelir.
#[test]
fn east_asian_letters_come_from_the_computer() {
    use crate::computer::tests::{font, having};
    let han = font("Deneme Han", "中文，。（）“”", |_, _| {});
    let fonts = Fonts::bundled().beside(having(vec![han]));
    let draw = |attrs: &str, text: &str| {
        let ps = format!(r#"<a:p><a:r><a:rPr sz="2000" {attrs}/><a:t>{text}</a:t></a:r></a:p>"#);
        Deck::of(&text_box(AT, BODY, &ps)).draw_with(&fonts)
    };
    let wide = |attrs: &str, text: &str| {
        let d = draw(attrs, text);
        d.lines[0].end - d.lines[0].x
    };
    close(wide("", "（中），（文）"), 7.0 * 20.0);
    close(wide("", "中A中"), 2.0 * 20.0 + wide("", "A"));
    close(wide(r#"lang="zh-CN""#, "“中”"), 3.0 * 20.0);
    close(wide(r#"lang="en-US""#, "“中”"), 20.0 + 2.0 * wide("", "“"));
    // Kutuya 14 harf sığar; virgül on beşinci olarak kenardan taşar.
    let full = "中".repeat(14);
    let d = draw("", &format!("{full}，文文"));
    assert_eq!(d.texts(), [format!("{full}，"), "文文".into()]);
    assert_eq!(d.warnings, []);
    // Kalını olmayan yazı tipinde harflerin çevresi çizilir; Latin harflerinki çizilmez.
    let d = draw(r#"b="1""#, "中A");
    let edges = |t: &str| d.lines.iter().find(|l| l.text.contains(t)).unwrap().edge;
    close(edges("中"), 20.0 / 35.0);
    assert_eq!(draw("", "漢").warnings, [Warning::MissingLetters]);
}

/// Formüllü kutu iki kez yazılıdır: gerçek yazısıyla (`a14`) ve bütününün resmiyle.
fn with_formula(math: &str) -> Drawn {
    const M: &str = r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;
    let words = format!(
        r#"<a:p><a:r><a:rPr sz="2000"/><a:t>Alan </a:t></a:r><a14:m>{math}</a14:m></a:p>{}"#,
        para("", 20, "son")
    );
    let picture = xfrm(AT, "")
        + RECT
        + r#"<a:blipFill><a:blip r:embed="p"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#;
    let shape = format!(
        r#"<mc:AlternateContent {M}><mc:Choice Requires="a14">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>"#,
        text_box(AT, BODY, &words),
        sp("", &picture, BODY, &para("", 20, " "))
    );
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0h9v9z"/></svg>"#;
    let mut d = Deck::of(&shape);
    d.rels = vec![("p", "image", "../media/b.svg", false)];
    d.more = vec![("ppt/media/b.svg", svg.into())];
    d.draw()
}

/// Formülün `sz` boyunda bir harfi.
fn letter(c: &str, look: &str) -> String {
    format!(
        r#"<m:r><a:rPr sz="2000" i="1">{look}<a:latin typeface="Cambria Math"/></a:rPr><m:t>{c}</m:t></m:r>"#
    )
}

#[test]
fn a_formula_is_text_and_not_the_picture_of_its_box() {
    let half = format!(
        "<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>",
        letter("a", &fill("FF0000")),
        letter("b", "")
    );
    let d = with_formula(&format!("<m:oMath>{}{half}</m:oMath>", letter("x", "")));
    assert_eq!((d.colors(), d.warnings.as_slice()), (vec![], &[][..]));
    let at = |c: &str| d.lines.iter().find(|l| l.text.contains(c)).unwrap();
    // Pay ve payda küçük harflerle taban çizgisinin iki yanında durur; satır onlar kadar uzar.
    let (x, a, b) = (at("𝑥"), at("𝑎"), at("𝑏"));
    close(x.y, at("Alan").y);
    close(x.size, 20.0);
    assert!(a.y < x.y - 8.0 && b.y > x.y + 8.0 && a.size < 15.0, "{a:?}");
    assert_eq!((a.color.as_str(), b.color.as_str()), ("#FF0000", "#101010"));
    assert!(at("son").y - x.y > 28.0, "{:?}", at("son"));

    // Dizemediğimiz formülde Office'in çizdiği resim kalır.
    let d = with_formula("<m:oMath><m:bilinmeyen/></m:oMath>");
    assert_eq!((d.colors(), d.texts().len()), (vec!["desen"], 0));
}

#[test]
fn a_formula_alone_in_its_paragraph_is_centred_and_larger() {
    let draw = |math: String| {
        let ps =
            format!(r#"<a:p><a14:m xmlns:a14="a" xmlns:m="http://x/math">{math}</a14:m></a:p>"#);
        write(BODY, &ps)
    };
    let half = format!(
        "<m:oMath><m:f><m:num>{0}</m:num><m:den>{0}</m:den></m:f></m:oMath>",
        letter("a", "")
    );
    let middle = |d: &Drawn| (d.lines[0].x + d.lines[0].end) / 2.0;
    let shown = draw(format!("<m:oMathPara>{half}</m:oMathPara>"));
    close(shown.lines[0].size, 20.0);
    assert!((middle(&shown) - 250.0).abs() < 1.0, "{:?}", shown.lines);
    let left = r#"<m:oMathParaPr><m:jc m:val="left"/></m:oMathParaPr>"#;
    let left = draw(format!("<m:oMathPara>{left}{half}</m:oMathPara>"));
    assert!(left.lines[0].x < LEFT + 5.0, "{:?}", left.lines);
    let inline = draw(half);
    assert!(inline.lines[0].size < 15.0 && inline.lines[0].x < LEFT + 5.0);
}

/// Doğu Asya yazılı satırda taban çizgisi, satırdaki yazı tiplerinin en büyük çıkışıyla en büyük
/// inişinden bulunur; ikisinin toplamı 1,2 em'e ölçeklenir. Ölçü: 720 × 540'lık gerçek bir sunumda
/// Calibri + SimSun satırı 0,0194 em, yalnız SimSun satırı 0,0994 em aşağıdadır.
#[test]
fn east_asian_lines_sit_where_their_fonts_put_them() {
    use crate::computer::tests::{font, having};
    let han = font("Deneme Han", "中", |_, _| {});
    let fonts = Fonts::bundled().beside(having(vec![han]));
    let first = |text: &str| {
        let ps = format!(
            r#"<a:p><a:r><a:rPr lang="zh-CN" sz="2000"><a:ea typeface="SimSun"/></a:rPr><a:t>{text}</a:t></a:r></a:p>"#
        );
        let d = Deck::of(&text_box(AT, BODY, &ps)).draw_with(&fonts);
        (d.lines[0].y - TOP) / 24.0
    };
    let sun = 220.0 / 256.0;
    let both = sun / (sun + 1.0 - ARIAL);
    // Tek satırda paragraf işareti (Arial) de sayılır; uzun paragrafın ilk satırında sayılmaz.
    close(24.0 * first("中中"), 24.0 * both);
    close(24.0 * first(&"中".repeat(30)), 24.0 * sun);
    close(24.0 * first(&("中A".repeat(20))), 24.0 * both);
}

/// Grafiğin altındaki sayı tablosu çizilir: satırları yazı boyunun 1,4 katı yükseklikte, üst üste
/// duran serilerin üstteki önce. Çubukları yatay grafikte çizilmez, bildirilir.
#[test]
fn a_chart_shows_its_numbers_below() {
    let draw = |table: &str, side: &str| {
        let ser = |i: usize, name: &str, v: &str| {
            format!(
                r#"<c:ser><c:idx val="{i}"/><c:tx><c:v>{name}</c:v></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>Ocak</c:v></c:pt><c:pt idx="1"><c:v>Mart</c:v></c:pt></c:strCache></c:strRef></c:cat>
                <c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>{v}</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>"#
            )
        };
        let chart = format!(
            r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart><c:plotArea><c:barChart><c:barDir val="{side}"/><c:grouping val="stacked"/>{}{}</c:barChart>{table}</c:plotArea></c:chart></c:chartSpace>"#,
            ser(0, "Bir", "123"),
            ser(1, "Son", "456")
        );
        let mut deck = Deck::of(&graphic(AT, r#"<c:chart xmlns:c="c" r:id="c1"/>"#));
        deck.rels = vec![("c1", "chart", "../charts/chart1.xml", false)];
        deck.more = vec![("ppt/charts/chart1.xml", chart)];
        let d = deck.raw();
        assert!(d.texts().contains(&"Ocak"), "{:?}", d.texts());
        d
    };
    let table = r#"<c:dTable><c:showKeys val="1"/><c:txPr><a:p><a:pPr><a:defRPr sz="1000"/></a:pPr></a:p></c:txPr></c:dTable>"#;
    let d = draw(table, "col");
    assert_eq!(d.warnings, []);
    let (head, one, two) = (d.line("Ocak"), d.line("123"), d.line("456"));
    close(two.y - head.y, 14.0);
    close(one.y - two.y, 14.0);
    close(d.line("Son").y, two.y);
    let middle = |l: &Line| (l.x + l.end) / 2.0;
    close(middle(one), middle(head));
    assert!(d.line("Bir").x < one.x - 20.0);
    assert!(!draw("", "col").texts().contains(&"123"));
    assert_eq!(draw(table, "bar").warnings, [Warning::Chart]);
}

/// Grafikteki sayılar slaydın dilinin ayırıcılarıyla yazılır.
#[test]
fn a_chart_writes_its_numbers_in_the_language_of_the_slide() {
    let ser = r#"<c:ser><c:idx val="0"/><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>Ocak</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:formatCode>#,##0.0</c:formatCode><c:pt idx="0"><c:v>1234.5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>"#;
    let chart = format!(
        r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/>{ser}<c:dLbls><c:showVal val="1"/></c:dLbls></c:barChart></c:plotArea></c:chart></c:chartSpace>"#
    );
    for (langs, number) in [
        (&[][..], "1,234.5"),
        (&["en-GB"], "1,234.5"),
        (&["tr-TR"], "1.234,5"),
        (&["en-US", "de-DE"], "1.234,5"),
        (&["de-CH"], "1’234.5"),
    ] {
        let words = |l: &&str| {
            let run = format!(r#"<a:p><a:r><a:rPr lang="{l}"/><a:t>x</a:t></a:r></a:p>"#);
            text_box(AT, "", &run)
        };
        let words: String = langs.iter().map(words).collect();
        let frame = graphic(AT, r#"<c:chart xmlns:c="c" r:id="c1"/>"#);
        let mut deck = Deck::of(&(words + &frame));
        deck.rels = vec![("c1", "chart", "../charts/chart1.xml", false)];
        deck.more = vec![("ppt/charts/chart1.xml", chart.clone())];
        let d = deck.raw();
        assert!(d.texts().contains(&number), "{langs:?}: {:?}", d.texts());
    }
}

/// Grafik kendi renk eşlemesiyle, resimli zeminiyle ve üstüne çizilmiş şekillerle görünür.
#[test]
fn a_chart_brings_its_colours_ground_and_shapes() {
    let draw = |head: &str, tail: &str| {
        let chart = format!(
            r#"<c:chartSpace xmlns:c="c" xmlns:a="a" xmlns:r="r">{head}<c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:idx val="0"/>
            <c:spPr><a:solidFill><a:schemeClr val="bg1"/></a:solidFill></c:spPr>
            <c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart>{tail}</c:chartSpace>"#
        );
        let link = |id: &str, kind: &str, to: &str| {
            format!(r#"<Relationship Id="{id}" Type="x/{kind}" Target="{to}"/>"#)
        };
        let links = link("p", "image", "../media/z.svg")
            + &link("u", "chartUserShapes", "../drawings/d.xml");
        let look = xfrm(AT, "") + RECT + &fill("123456");
        let shape = sp("", &look, BODY, &para("", 12, "not"));
        let mut deck = Deck::of(&graphic(AT, r#"<c:chart xmlns:c="c" r:id="c1"/>"#));
        deck.rels = vec![("c1", "chart", "../charts/chart1.xml", false)];
        deck.more = vec![
            ("ppt/charts/chart1.xml", chart),
            (
                "ppt/charts/_rels/chart1.xml.rels",
                format!("<Relationships>{links}</Relationships>"),
            ),
            (
                "ppt/media/z.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0h9v9z"/></svg>"#.into(),
            ),
            (
                "ppt/drawings/d.xml",
                format!(
                    r#"<c:userShapes xmlns:c="c" {NS}><d:relSizeAnchor xmlns:d="d"><d:from><d:x>0.5</d:x><d:y>0.25</d:y></d:from><d:to><d:x>1</d:x><d:y>0.5</d:y></d:to>{shape}</d:relSizeAnchor></c:userShapes>"#
                ),
            ),
        ];
        let d = deck.draw();
        assert_eq!(d.warnings, []);
        d
    };
    // Sütun zemin rengindedir: slaydın eşlemesinde açık, grafiğin kendi eşlemesinde koyu.
    assert!(draw("", "").colors().contains(&"#F0F0F0"));
    let own = r#"<c:clrMapOvr bg1="dk1" tx1="lt1"/>"#;
    assert!(draw(own, "").colors().contains(&"#101010"));
    let ground = r#"<c:spPr><a:blipFill><a:blip r:embed="p"/><a:stretch><a:fillRect/></a:stretch></a:blipFill></c:spPr>"#;
    assert_eq!(draw("", ground).pictures, [(300.0, 200.0)]);
    // Çerçevenin yarısından başlar: 100 + 150 + 7,2; yarısına kadar iner.
    let d = draw("", r#"<c:userShapes r:id="u"/>"#);
    let own = (1, [250.0, 150.0, 400.0, 200.0], "#123456".to_owned());
    assert!(d.blocks.contains(&own), "{:?}", d.blocks);
    let l = d.line("not");
    close(l.x, 257.2);
    close(l.y, 150.0 + 3.6 + 14.4 * ARIAL);
}

#[test]
fn notes_and_comments_are_reported() {
    let deck = |t: &str| {
        let body = sp(r#"<p:ph type="body" idx="1"/>"#, "", BODY, &para("", 12, t));
        let note = format!("<p:notes {NS}><p:cSld><p:spTree>{body}</p:spTree></p:cSld></p:notes>");
        Deck {
            slides: vec![String::new()],
            rels: vec![
                ("n", "notesSlide", "../notesSlides/n.xml", false),
                ("c", "comments", "../comments/c.xml", false),
            ],
            more: vec![("ppt/notesSlides/n.xml", note)],
            ..Default::default()
        }
    };
    assert_eq!(
        deck("unutma").draw().warnings,
        [Warning::Comments, Warning::SpeakerNotes]
    );
    assert_eq!(deck(" ").draw().warnings, [Warning::Comments]);
}

#[test]
fn a_deck_without_slides_is_empty() {
    let data = Deck::default().bytes();
    assert_eq!(
        compose(&data, &FONTS, None, &mut true, Budget::default()).err(),
        Some(OfficeError::Empty)
    );
}

#[test]
fn a_slide_size_that_makes_no_sense_still_gives_a_page() {
    let deck = Deck::of(&text_box(AT, BODY, &para("", 20, "a")));
    for v in ["0", "-5", "99999999999999", "NaN", "x"] {
        let size = format!(r#"cx="{v}" cy="{v}""#);
        let d = read(&deck.patched(r#"cx="9144000" cy="6858000""#, &size));
        let ok = |v: f64| (36.0..=5000.0).contains(&v);
        assert!(ok(d.size.0) && ok(d.size.1), "{v}: {:?}", d.size);
    }
}

/// Denemelerdeki sunum gerçekten okunabilir bir ZIP'tir.
#[test]
fn the_test_deck_is_a_real_package() {
    let mut z = zip::ZipArchive::new(Cursor::new(Deck::of("").bytes())).unwrap();
    let mut t = String::new();
    z.by_name("ppt/slides/s0.xml")
        .unwrap()
        .read_to_string(&mut t)
        .unwrap();
    assert!(t.starts_with("<p:sld "));
}
