//! DOCX → PDF.

mod autofit;
mod body;
pub(crate) mod epub;
mod field;
mod font;
#[cfg(test)]
mod layout_tests;
mod linked;
pub(crate) mod math;
mod picture;
#[cfg(test)]
mod smartart_tests;
mod style;
mod symbol;
mod table;

use std::collections::HashMap;
use std::fmt::Write;

use roxmltree::Node;

use crate::drawing::MAX_SIDE;
use crate::package::{Package, Rel};
use crate::typeset::{self, layout, pdf, pt, PagedDocument};
use crate::warning::{Warning, Warnings};
use crate::xlsx::styles::Palette;
use crate::xml::{parse, NodeExt};
use crate::{Fonts, Locale, OfficeError, Rendered};
pub(crate) use body::web_link;
use body::{Env, Gap, Writer};
pub(crate) use style::ordinal;
use style::{twips, Edges, Numbering, Styles, ThemeFonts};

const PRELUDE: &str = r##"#set text(hyphenate: false, fallback: true, ligatures: false)
#set par(leading: 0pt, spacing: 0pt, linebreaks: "simple")
#set block(above: 0pt, below: 0pt)
#set table(inset: 0pt, stroke: none)
#set super(typographic: false, size: 1em, baseline: 0pt)
#set footnote.entry(gap: 0pt, clearance: 0pt, indent: 0pt)
#show footnote.entry: it => it.note.body
#show heading: set text(weight: "regular")
#show heading: it => it.body
#show math.equation: set text(font: ("STIX Two Math", "Liberation Serif", "DejaVu Sans"), weight: "regular", style: "normal", stretch: 100%, tracking: 0pt)
"##;

/// Sayı biçimleri; bölümün sayfa sayısı; her sayfada yeniden başlayan not numarası.
const NUMBERS: &str = "#let pf-letters(base, n) = if n < 1 { str(n) } else { str.from-unicode(base + calc.rem(n - 1, 26)) * (calc.quo(n - 1, 26) + 1) }
#let pf-digits(least, n) = { let t = str(n); \"0\" * calc.max(0, least - t.len()) + t }
#let pf-ordinal(n) = str(n) + if calc.rem(n, 100) in (11, 12, 13) { \"th\" } else { (\"th\", \"st\", \"nd\", \"rd\").at(calc.rem(n, 10), default: \"th\") }
#let pf-page(run, start) = {
  let own = query(label(\"sec\" + str(run)))
  if own.len() > 0 and own.first().location().page() == here().page() { start } else { counter(page).get().first() }
}
#let pf-section-pages(run) = {
  let at(i) = query(label(\"sec\" + str(i)))
  let (own, next) = (at(run), at(run + 1))
  if own.len() == 0 { return 1 }
  let end = if next.len() > 0 { next.first().location().page() } else { locate(<end>).page() + 1 }
  end - own.first().location().page()
}
#let pf-note(i, start, form) = context {
  let page(i) = { let at = query(label(\"pfn\" + str(i))); if at.len() > 0 { at.first().location().page() } }
  let (own, first) = (page(i), i)
  while first > 0 and page(first - 1) == own { first -= 1 }
  form(start + i - first)
}
";

/// Yüksekliği kesin hücre: `room` puntodan uzun içerik hücrenin kenarında (`around`: hücre
/// boşlukları) kesilir. İşaret, kesilen yazıyı bulmak içindir ([`typeset::cut_text`]).
const CUT: &str = "#let cut(room, around, body) = layout(size => {
  if measure(width: size.width, body).height <= room + 0.5pt { return body }
  block(width: 100%, height: room, clip: true, outset: around)[#metadata(\"pf-cut\")#body]
})
";

/// Sayfada geçerli olan son değişikliğin üst ya da alt bilgisi; yoksa `base`.
const TURNED: &str = "#let turned(list, base) = {
  for (mark, y, draw) in list.rev() {
    let at = locate(mark).position()
    if at.page < here().page() or at.page == here().page() and at.y < y { return draw(at) }
  }
  base
}
";

/// Kâğıdın en kısa kenarı, punto (küçük etiketler).
const MIN_PAPER: f64 = 14.0;

#[derive(Debug, Clone, Default)]
struct Section<'a> {
    size: (f64, f64),
    /// Üst, sağ, alt, sol, üst bilgi, alt bilgi.
    margins: [f64; 6],
    columns: usize,
    column_gap: f64,
    /// Sütunların genişlikleri birbirinden farklı.
    uneven: bool,
    /// Yazı alanının sağ kenar boşluğuna taşması: tek sütunun kendi genişliği yazılıysa.
    over: f64,
    continuous: bool,
    /// Tek ya da çift numaralı sayfada başlar ("odd", "even").
    parity: Option<&'static str>,
    title_page: bool,
    /// Çift sayfada sol ve sağ boşluk yer değiştirir (ODT'den çevrilen belgede).
    mirrored: bool,
    /// Doğu Asya satır ızgarası: satırlar bunun katı yükseklikte olur.
    grid: Option<f64>,
    page_start: Option<i64>,
    page_format: Option<String>,
    /// "default", "first", "even" → ilişki numarası.
    headers: HashMap<String, String>,
    footers: HashMap<String, String>,
    frame: PageFrame,
    /// Bölümün kendi dipnot ve son not ayarları.
    notes: [Option<Node<'a, 'a>>; 2],
}

/// Sayfa kenarlığı.
#[derive(Debug, Clone, Default)]
struct PageFrame {
    edges: Edges,
    /// Aralık sayfanın kenarından değil yazıdan ölçülür.
    from_text: bool,
    /// Yalnız bölümün ilk sayfasında ya da yalnız ötekilerde.
    first: Option<bool>,
    behind: bool,
    /// Resimli kenarlık (yaprak, yıldız…); yerine düz çizgi çizilir.
    art: bool,
}

impl PageFrame {
    fn read(n: Node) -> Self {
        let plain = [
            "single", "thick", "thin", "double", "triple", "dot", "dash", "wave", "threeD",
            "outset", "inset", "nil", "none",
        ];
        let art = |s: Node| {
            let style = s.attr("val").unwrap_or("nil");
            !plain.iter().any(|p| style.starts_with(p))
        };
        PageFrame {
            art: n.children().filter(Node::is_element).any(art),
            edges: Edges::read(Some(n)),
            from_text: n.attr("offsetFrom") != Some("page"),
            first: match n.attr("display") {
                Some("firstPage") => Some(true),
                Some("notFirstPage") => Some(false),
                _ => None,
            },
            behind: n.attr("zOrder") == Some("back"),
        }
    }
}

impl<'a> Section<'a> {
    /// Sayfa kenarlığının `page` ayarı. `around`: üst ve alt bilgi de çerçevenin içindedir.
    fn frame(&self, run: usize, around: [bool; 2]) -> String {
        let f = &self.frame;
        let m = |k: usize| self.margins[k].abs();
        let top = if around[0] { m(4) } else { m(0) };
        let bottom = if around[1] { m(5) } else { m(2) };
        // Çizginin dış yüzünün sayfanın kenarına uzaklığı.
        let sides = [
            (&f.edges.top, top),
            (&f.edges.right, m(1)),
            (&f.edges.bottom, bottom),
            (&f.edges.left, m(3)),
        ]
        .map(|(side, margin)| {
            let edge = side.as_ref().and_then(Option::as_ref);
            let at = match edge {
                Some(e) if f.from_text => margin - e.space - e.width,
                Some(e) => e.space,
                None => margin,
            };
            (edge, at)
        });
        let (w, h) = self.size;
        let (x, y) = ([sides[3].1, w - sides[1].1], [sides[0].1, h - sides[2].1]);
        let mut code = String::new();
        for (k, (edge, _)) in sides.iter().enumerate() {
            let Some(e) = edge else { continue };
            let half = e.width / 2.0;
            let (from, to) = match k {
                0 => ((x[0], y[0] + half), (x[1], y[0] + half)),
                1 => ((x[1] - half, y[0]), (x[1] - half, y[1])),
                2 => ((x[0], y[1] - half), (x[1], y[1] - half)),
                _ => ((x[0] + half, y[0]), (x[0] + half, y[1])),
            };
            let _ = write!(
                code,
                "place(top + left, line(start: ({}, {}), end: ({}, {}), stroke: {})); ",
                pt(from.0),
                pt(from.1),
                pt(to.0),
                pt(to.1),
                body::edge(e)
            );
        }
        if code.is_empty() {
            return code;
        }
        let layer = if f.behind { "background" } else { "foreground" };
        let sign = match f.first {
            Some(true) => "==",
            Some(false) => "!=",
            None => return format!(", {layer}: {{ {code}}}"),
        };
        format!(", {layer}: context {{ if locate(<sec{run}>).page() {sign} here().page() {{ {code}}} }}")
    }

    fn read(n: Option<Node<'a, 'a>>) -> Self {
        let mut s = Section {
            size: (612.0, 792.0),
            margins: [72.0, 72.0, 72.0, 72.0, 36.0, 36.0],
            columns: 1,
            column_gap: 36.0,
            ..Default::default()
        };
        let Some(n) = n else { return s };
        if let Some(p) = n.kid("pgSz") {
            if let (Some(w), Some(h)) = (twips(p.attr("w")), twips(p.attr("h"))) {
                s.size = (w.clamp(MIN_PAPER, MAX_SIDE), h.clamp(MIN_PAPER, MAX_SIDE));
            }
        }
        if let Some(m) = n.kid("pgMar") {
            for (i, k) in ["top", "right", "bottom", "left", "header", "footer"]
                .iter()
                .enumerate()
            {
                if let Some(v) = twips(m.attr(k)) {
                    s.margins[i] = v;
                }
            }
            s.margins[3] += twips(m.attr("gutter")).unwrap_or(0.0);
            s.mirrored = m.attr("pfMirror") == Some("1");
        }
        // Yazıya en az bir şerit kalsın.
        for (a, b, full) in [(3, 1, s.size.0), (0, 2, s.size.1)] {
            let strip = (full / 2.0).min(36.0);
            if s.margins[a].abs() + s.margins[b].abs() > full - strip {
                let side = ((full - strip) / 2.0).min(36.0);
                (s.margins[a], s.margins[b]) = (side, side);
            }
        }
        if let Some(c) = n.kid("cols") {
            s.columns = c
                .attr("num")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1)
                .clamp(1, 12);
            s.column_gap = twips(c.attr("space")).unwrap_or(36.0).max(0.0);
            // Sütunların kendi genişlikleri. Motor hepsini eşit dizer; toplam ve ortalama aralık tutar.
            let read = |k: Node, name: &str| twips(k.attr(name)).unwrap_or(0.0).max(0.0);
            let own: Vec<(f64, f64)> = c
                .kids("col")
                .map(|k| (read(k, "w"), read(k, "space")))
                .collect();
            let equal = !matches!(c.attr("equalWidth"), Some("0" | "false" | "off"));
            if own.len() == s.columns && (own.len() == 1 || !equal) {
                let n = own.len() as f64;
                let widths: f64 = own.iter().map(|k| k.0).sum();
                let gaps: f64 = own[..own.len() - 1].iter().map(|k| k.1).sum();
                if own.len() > 1 {
                    s.column_gap = gaps / (n - 1.0);
                    let mean = widths / n;
                    s.uneven = own.iter().any(|k| (k.0 - mean).abs() > mean * 0.02);
                }
                let room = s.size.0 - s.margins[1].abs() - s.margins[3].abs();
                let over = widths + gaps - room;
                // Yüzde birden küçük fark yuvarlamadır.
                if over.abs() > room * 0.01 && over > -room / 2.0 {
                    s.over = over.min(s.margins[1].abs());
                }
            }
        }
        s.continuous = n.val("type") == Some("continuous");
        s.parity = match n.val("type") {
            Some("oddPage") => Some("odd"),
            Some("evenPage") => Some("even"),
            _ => None,
        };
        s.grid = n
            .kid("docGrid")
            .filter(|g| {
                matches!(
                    g.attr("type"),
                    Some("lines" | "linesAndChars" | "snapToChars")
                )
            })
            .and_then(|g| twips(g.attr("linePitch")))
            .filter(|v| (6.0..200.0).contains(v));
        s.title_page = n.flag("titlePg").unwrap_or(false);
        s.notes = ["footnotePr", "endnotePr"].map(|k| n.kid(k));
        if let Some(b) = n.kid("pgBorders") {
            s.frame = PageFrame::read(b);
        }
        if let Some(p) = n.kid("pgNumType") {
            s.page_start = p
                .attr("start")
                .and_then(|v| v.parse().ok())
                .filter(|v| (0..1_000_000).contains(v));
            s.page_format = p.attr("fmt").map(str::to_owned);
        }
        for (name, map) in [
            ("headerReference", &mut s.headers),
            ("footerReference", &mut s.footers),
        ] {
            for r in n.children().filter(|c| c.is_element() && c.local() == name) {
                if let (Some(t), Some(id)) = (r.attr("type"), r.attr("id")) {
                    map.insert(t.to_owned(), id.to_owned());
                }
            }
        }
        s
    }

    fn paper(&self, env: &mut Env) {
        env.page = self.size;
        env.margins = [0, 1, 2, 3].map(|i| self.margins[i].abs());
    }

    /// Üst ve alt bilginin genişliği.
    fn banner_width(&self) -> f64 {
        self.size.0 - self.margins[1].abs() - self.margins[3].abs()
    }

    fn text_width(&self) -> f64 {
        let w = self.banner_width() + self.over;
        let n = self.columns as f64;
        ((w - self.column_gap * (n - 1.0)) / n).max(36.0)
    }
}

pub(crate) fn convert(data: &[u8], fonts: &Fonts) -> Result<Rendered, OfficeError> {
    let (doc, warnings) = compose(data, fonts)?;
    Ok(Rendered {
        pdf: pdf(&doc)?,
        pages: doc.pages().len(),
        warnings,
    })
}

/// Symbol, Wingdings … tipiyle yazılmış harflerin Unicode karşılığı.
pub(crate) fn symbol_text(font: &str, t: &str) -> String {
    let r = style::RunProps {
        font: Some(font.to_owned()),
        ..Default::default()
    };
    symbol::symbols(t, &r).0
}

/// Paragraflara açılmadan yazılacak en derin tablo. Motorun iç içelik sınırı tablonun yerine ve
/// kenarlıklarına bağlıdır: düz tabloda 14, en ağırında 5. Dizilemeyen belge bir sonrakiyle yeniden
/// denenir, en sonda hiçbir tablo kurulmaz; hiçbir belge bu yüzden bütünüyle kaybolmaz.
const DEEPEST_TABLES: [usize; 5] = [12, 8, 4, 1, 0];

/// Belgeyi sayfalara dizer.
pub(crate) fn compose(
    data: &[u8],
    fonts: &Fonts,
) -> Result<(PagedDocument, Vec<Warning>), OfficeError> {
    for deepest in DEEPEST_TABLES {
        match compose_with(data, fonts, deepest) {
            Err(OfficeError::Encode) => {}
            done => return done,
        }
    }
    Err(OfficeError::Encode)
}

fn compose_with(
    data: &[u8],
    fonts: &Fonts,
    deepest: usize,
) -> Result<(PagedDocument, Vec<Warning>), OfficeError> {
    let pkg = Package::open(data)?;
    let main = pkg.main_part()?;
    let rels = pkg.rels(&main)?;
    let part = |kind: &str| -> Result<Option<String>, OfficeError> {
        match rels.values().find(|r| r.kind == kind && !r.external) {
            Some(r) => pkg.text(&r.target),
            None => Ok(None),
        }
    };
    let theme_text = part("theme")?;
    let palette = Palette::with_theme(theme_text.as_deref())?;
    let settings_text = part("settings")?;
    let settings = settings_text.as_deref().map(parse).transpose()?;
    let setting = |k: &str| settings.as_ref().and_then(|d| d.root_element().kid(k));
    let bidi = setting("themeFontLang").and_then(|n| n.attr("bidi"));
    let theme = ThemeFonts::with_bidi(theme_text.as_deref(), bidi)?;
    let style_text = part("styles")?;
    let style_doc = style_text.as_deref().map(parse).transpose()?;
    let styles = Styles::load(style_doc.as_ref().map(|d| d.root_element()), theme);
    let numbering = Numbering::load(part("numbering")?.as_deref(), &styles)?;
    let text = pkg.text(&main)?.ok_or(OfficeError::Decode)?;
    let doc = parse(&text)?;
    let body = doc.root_element().kid("body").ok_or(OfficeError::Decode)?;

    let mut warn = Warnings::default();
    if pkg.has_prefix("word/comments") {
        let t = pkg.text("word/comments.xml")?;
        if t.is_some_and(|t| t.contains("<w:comment ")) {
            warn.add(Warning::Comments);
        }
    }
    let mode = setting("compat")
        .and_then(|c| {
            c.kids("compatSetting")
                .find(|s| s.attr("name") == Some("compatibilityMode"))?
                .attr("val")?
                .parse::<u32>()
                .ok()
        })
        .unwrap_or(12);
    let notes = [part("footnotes")?, part("endnotes")?];
    let note_docs = [
        notes[0].as_deref().map(parse).transpose()?,
        notes[1].as_deref().map(parse).transpose()?,
    ];
    // Grafiklerdeki sayılar belgenin dilinde yazılır.
    let turkish = styles
        .run
        .lang
        .as_deref()
        .is_some_and(|l| l.starts_with("tr"));
    let locale = if turkish { Locale::Tr } else { Locale::En };
    let mut w = Writer::new(
        &pkg,
        fonts,
        &styles,
        numbering,
        &mut warn,
        twips(setting("defaultTabStop").and_then(|n| n.attr("val")))
            .unwrap_or(36.0)
            .max(3.0),
        mode < 15,
        &palette,
        locale,
    );
    w.deepest = deepest;
    // `odf::text` yazar; LibreOffice'in Word'den ayrılan kuralları.
    let private = |k: &str| {
        setting("compat")
            .is_some_and(|c| c.kids("compatSetting").any(|s| s.attr("name") == Some(k)))
    };
    w.open_document = private("pfOpenDocument");
    w.no_leading = private("pfNoLeading");
    w.track_chapters = private("pfChapters");
    let keeps = setting("compat").is_some_and(|c| {
        c.kids("compatSetting")
            .filter(|s| s.attr("name") == Some("overrideTableStyleFontSizeAndJustification"))
            .any(|s| matches!(s.attr("val"), Some("1" | "true" | "on")))
    });
    w.font_table = font::FontTable::load(part("fontTable")?.as_deref())?;
    w.weak_normal = mode < 15 && !keeps;
    // Yaslı satıra bir sözcük daha sığsın diye Word 2013'ten beri boşlukları en çok dörtte bir
    // sıkıştırır; eski kipteki belgelerde hiç.
    if w.open_document {
        // 150'den büyük üst sınır motora satırı LibreOffice gibi kırmasını söyler.
        w.word_space(100, 151);
    } else {
        w.word_space(if mode >= 15 { 75 } else { 100 }, 150);
    }
    let saved_by = pkg.text("docProps/app.xml").ok().flatten();
    w.from_word = saved_by.is_some_and(|t| t.contains("Microsoft"));
    let compat = |k: &str| setting("compat").and_then(|c| c.flag(k));
    w.add_spacing = compat("doNotUseHTMLParagraphAutoSpacing") == Some(true);
    w.space_after_break = compat("suppressSpBfAfterPgBrk") == Some(false);
    w.mark_moves = compat("splitPgBreakAndParaMark").unwrap_or(mode < 12);
    w.no_hanging_tab = compat("noTabHangInd") == Some(true);
    w.loose_breaks = compat("doNotExpandShiftReturn") == Some(true);
    if let Some(m) = setting("mathPr") {
        if let Some(jc) = m.val("defJc") {
            w.math_align = jc.to_owned();
        }
        w.math_limits = (
            m.val("intLim") == Some("undOvr"),
            m.val("naryLim") != Some("subSup"),
        );
    }
    w.hyphens =
        setting("autoHyphenation").is_some_and(|n| !matches!(n.attr("val"), Some("0" | "false")));
    for d in body
        .descendants()
        .filter(|n| n.is_element() && n.local() == "bookmarkStart")
    {
        if let Some(n) = d.attr("name") {
            w.known_bookmark(n);
        }
    }
    for (i, kind) in ["footnotes", "endnotes"].iter().enumerate() {
        let part = rels
            .values()
            .find(|r| r.kind == *kind)
            .map(|r| r.target.clone());
        if let (Some(d), Some(p)) = (&note_docs[i], part) {
            w.notes[i] = Some((d.root_element(), pkg.rels(&p)?));
        }
    }

    // Word sayfa rengini ancak belge "göster" diyorsa basar.
    let mut back = String::new();
    let shown = setting("displayBackgroundShape")
        .is_some_and(|n| !matches!(n.attr("val"), Some("0" | "false")));
    if let Some(b) = doc.root_element().kid("background").filter(|_| shown) {
        let env = Env::body(&w, &rels, 0.0);
        let image = b.find("fill").and_then(|f| f.attr("id"));
        let name = match image {
            Some(id) => w.image(id, &env)?,
            None => None,
        };
        if let Some((n, (iw, ih))) =
            name.and_then(|n| Some((n.clone(), crate::drawing::image_size(&w.images, &n)?)))
        {
            let (iw, ih) = (pt((iw * 0.75).max(4.0)), pt((ih * 0.75).max(4.0)));
            back = format!(
                ", fill: tiling(size: ({iw}, {ih}), image(\"{n}\", width: {iw}, height: {ih}))"
            );
        } else if let Some(c) = b.attr("color").and_then(crate::typeset::rgb) {
            back = format!(", fill: {c}");
        }
    }

    // Gövde bölümlere ayrılır; bölüm özellikleri son paragrafındadır.
    let mut nodes = vec![];
    body::flatten(body, &mut nodes);
    w.own_fields(&nodes);
    let mut sections: Vec<(Section, Vec<Node>)> = vec![];
    let mut run = vec![];
    for n in nodes {
        let own = (n.local() == "p")
            .then(|| n.kid("pPr")?.kid("sectPr"))
            .flatten();
        run.push(n);
        if let Some(s) = own {
            sections.push((Section::read(Some(s)), std::mem::take(&mut run)));
        }
    }
    if !run.is_empty() || sections.is_empty() {
        sections.push((Section::read(body.kid("sectPr")), run));
    }
    // Belirtilmeyen üst/alt bilgi önceki bölümden gelir.
    for i in 1..sections.len() {
        let (a, b) = sections.split_at_mut(i);
        let (prev, cur) = (&a[i - 1].0, &mut b[0].0);
        for (p, c) in [
            (&prev.headers, &mut cur.headers),
            (&prev.footers, &mut cur.footers),
        ] {
            for (k, v) in p {
                c.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
    }

    let even = setting("evenAndOddHeaders").is_some_and(|n| n.attr("val") != Some("0"));
    let set = |k: &str| setting(k).is_some_and(|n| !matches!(n.attr("val"), Some("0" | "false")));
    // Boyutu aynı olan sürekli bölüm, önceki bölümün sayfasında sürer.
    let mut joined = vec![false; sections.len()];
    for i in 1..sections.len() {
        joined[i] = sections[i].0.continuous && sections[i - 1].0.size == sections[i].0.size;
    }
    let usual_notes = ["footnotePr", "endnotePr"].map(setting);
    let usual_notes = [0, 1].map(|k| w.note_rules[k].over(usual_notes[k]));
    let mut pages = String::new();
    // Sayfaların üst ve alt bilgileri; yükseklikleri önce ayrı dizilip ölçülür.
    let mut banners: Vec<(f64, String)> = vec![];
    // Sürekli bölümle değişen kenar boşluğu ve üst bilgi, bölümün başladığı sayfadan sonra geçerlidir.
    let mut turns: Vec<Turn> = vec![];
    let mut runs: Vec<Banners> = vec![];
    let mut opened: Option<Section> = None;
    let mut gap = Gap::start();
    w.renumbered = sections.iter().any(|(s, _)| s.page_start.is_some());
    for i in 0..sections.len() {
        let (s, nodes) = &sections[i];
        let joins = joined[i];
        w.section = i + 1;
        if s.uneven {
            w.warn.add(Warning::Columns);
        }
        let rules = [0, 1].map(|k| usual_notes[k].over(s.notes[k]));
        w.number_notes(rules, i == 0);
        let alone = !joins && !joined.get(i + 1).copied().unwrap_or(false);
        if !joins {
            if opened.is_some() {
                pages.push_str("]]\n");
                if let Some(p) = s.parity {
                    let _ = writeln!(pages, "#pagebreak(to: \"{p}\", weak: true)");
                }
            }
            let run = runs.len();
            w.page_run = run;
            w.page_start = s.page_start;
            w.page_format = s.page_format.clone();
            let own = Banners::read(&pkg, &mut w, &rels, s, even, &mut banners)?;
            let mut head =
                [0, 1].map(|k| own.pick(k, &format!("locate(<sec{run}>).page() == here().page()")));
            // Bu sayfaların üst ve alt bilgisini sonradan değiştiren bölümler. İç içe değil bir listedir:
            // yüzlercesi motorun iç içelik sınırını aşardı.
            let mut later = [String::new(), String::new()];
            for j in i + 1..sections.len() {
                let (before, now) = (&sections[j - 1].0, &sections[j].0);
                if !joined[j] {
                    break;
                }
                let same = [0, 2, 4, 5]
                    .iter()
                    .all(|k| (before.margins[*k] - now.margins[*k]).abs() < 0.1)
                    && before.headers == now.headers
                    && before.footers == now.footers;
                if same {
                    continue;
                }
                let own = Banners::read(&pkg, &mut w, &rels, now, even, &mut banners)?;
                let n = turns.len();
                for (k, list) in later.iter_mut().enumerate() {
                    let code = own.pick(k, "at.page == here().page()");
                    let _ = write!(list, "(<turn{n}>, \u{1}Y{n}\u{1}, at => {code}), ");
                }
                turns.push(Turn {
                    section: j,
                    banners: own,
                });
            }
            runs.push(own);
            for (h, list) in head.iter_mut().zip(later) {
                if !list.is_empty() {
                    *h = format!("turned(({list}), {h})");
                }
            }
            let columns = if alone { s.columns } else { 1 };
            if s.frame.art {
                w.warn.add(Warning::Shape);
            }
            let frame = s.frame(
                run,
                [
                    !s.headers.is_empty() && !set("bordersDoNotSurroundHeader"),
                    !s.footers.is_empty() && !set("bordersDoNotSurroundFooter"),
                ],
            );
            let sides = if s.mirrored {
                ("inside", "outside")
            } else {
                ("left", "right")
            };
            // Motorda her `set`, ardından gelenlerin tümünü bir kat içeri alır: binlerce bölümde
            // (mektup birleştirme, çok çizimli tablo) yığın taşardı. Her bölümünki kendi içindedir.
            let _ = writeln!(
                pages,
                "#[#set columns(gutter: {})\n#page(width: {}, height: {}{back}{frame}, columns: {columns}, margin: ({}: {}, {}: {}, top: \u{1}T{run}\u{1}, bottom: \u{1}B{run}\u{1}), header-ascent: 0pt, footer-descent: 0pt, supplement: \u{1}V{run}\u{1}, header: context {}, footer: context {})[#metadata(none) <sec{run}>#metadata({run})",
                pt(s.column_gap), pt(s.size.0), pt(s.size.1), sides.0, pt(s.margins[3].abs()), sides.1, pt(s.margins[1].abs() - s.over),
                head[0], head[1],
            );
            if let Some(n) = s.page_start {
                let _ = writeln!(pages, "#counter(page).update({n})");
            }
            opened = Some(s.clone());
        }
        if let Some(n) = turns.iter().position(|t| t.section == i) {
            let _ = writeln!(pages, "#[#metadata(\"\u{1}S{n}\u{1}\") <turn{n}>]");
        }
        let mut env = Env::body(&w, &rels, s.text_width());
        env.left_margin = s.margins[3].abs();
        s.paper(&mut env);
        if !joins {
            gap = if i > 0 { gap.section() } else { Gap::start() };
        }
        w.wrapped &= joins;
        w.grid = s.grid;
        w.page_follows = sections.get(i + 1).is_some_and(|(n, _)| !n.continuous);
        let mut code = w.blocks(nodes, &env, &mut gap, true)?;
        // Bölümün sonundaki sayfa sonu ayrıca sayfa açmaz; belgenin sonundaki de ancak yazının
        // ardındaysa açar.
        let ends = match joined.get(i + 1) {
            Some(joins) => !joins,
            None => nodes.last().is_some_and(|p| !body::has_content(*p)),
        };
        if ends && body::drop_last_break(&mut code) {
            gap = Gap::start();
        }
        // Bölüm aynı sayfada sürüyorsa kenar boşluğu farkı içeriden verilir.
        let base = opened.as_ref().unwrap_or(s);
        let shift = [
            s.margins[3].abs() - base.margins[3].abs(),
            s.margins[1].abs() - s.over - (base.margins[1].abs() - base.over),
        ];
        let shifted = joins && shift.iter().any(|d| d.abs() > 0.1);
        let columns = !alone && s.columns > 1;
        let code = if columns {
            // Aynı sayfada tek ve çok sütun karışıyor. Word, ardından yine sürekli bölüm gelen
            // sütunları eşitler.
            let next = sections.get(i + 1).is_some_and(|(n, _)| n.continuous);
            format!(
                "#columns({}, gutter: {})[{code}]",
                s.columns,
                pt(s.column_gap + if next { 1e6 } else { 0.0 })
            )
        } else {
            code
        };
        if shifted {
            let _ = writeln!(
                pages,
                "#pad(left: {}, right: {})[{code}]",
                pt(shift[0]),
                pt(shift[1])
            );
        } else {
            pages.push_str(&code);
        }
    }
    if !w.open_document && w.unread(body) {
        w.warn.add(Warning::HiddenContent);
    }
    if body.descendants().any(|n| n.local() == "altChunk") {
        w.warn.add(Warning::EmbeddedObject);
    }
    w.grid = None;
    let width = sections.last().map_or(468.0, |(s, _)| s.text_width());
    if !w.endnotes.is_empty() {
        let _ = write!(pages, "#v({})", pt(gap.below()));
        pages += &w.note_line(1, width)?;
        pages += &std::mem::take(&mut w.endnotes);
    }
    let rule = w.note_line(0, width)?;
    // Sayfa sayısı bu işaretten okunur.
    pages.push_str(&w.missing_bookmarks(false));
    pages.push_str("#[#metadata(none) <end>]]]\n");
    w.define_linked();

    crate::drawing::slim::slim(&mut w.images);
    pkg.budget.report(w.warn);
    // Kenar boşluğundan uzun üst bilgi yazıyı aşağı iter.
    let mut heights = vec![];
    if !banners.is_empty() {
        let mut probe = format!(
            "{PRELUDE}{NUMBERS}{CUT}{}{}",
            w.definitions(),
            w.chapter_list(true)
        );
        for (width, code) in &banners {
            let _ = writeln!(
                probe,
                "#page(width: {}, height: auto, margin: 0pt)[{code}]",
                pt(*width)
            );
        }
        // Üst bilgideki sayfa sayısı bu işareti arar.
        probe.push_str(&w.missing_bookmarks(true));
        probe.push_str("#[#metadata(none) <end>]\n");
        let probe = layout(probe, fonts, &w.images)?;
        heights = probe
            .pages()
            .iter()
            .map(|p| p.frame.height().to_pt())
            .collect();
    }
    let mut marks = HashMap::new();
    for (n, tall) in heights.iter().enumerate() {
        marks.insert(format!("H{n}"), pt(*tall));
    }
    let tall = |n: Option<usize>| n.and_then(|n| heights.get(n)).copied().unwrap_or(0.0);
    // Sayfanın üst ve alt kenar boşluğu, o sayfanın antetinin ve altlığının yüksekliğine göredir.
    // Eksi kenar boşluğu "asla itme" demektir.
    let room = |s: &Section, margin: f64, dist: f64, tall: f64| {
        if margin < 0.0 || tall == 0.0 {
            margin.abs()
        } else {
            margin.max(dist + tall).min(s.size.1 * 0.45)
        }
    };
    let at = |s: &Section, b: &Banners, k: usize| {
        (
            room(s, s.margins[0], s.margins[4], tall(b.tall[0][k])),
            room(s, s.margins[2], s.margins[5], tall(b.tall[1][k])),
        )
    };
    for (n, t) in turns.iter().enumerate() {
        let s = &sections[t.section].0;
        let (top, bottom) = at(s, &t.banners, 0);
        let height = s.size.1 - top - bottom;
        marks.insert(format!("Y{n}"), pt(top + 1.0));
        marks.insert(
            format!("S{n}"),
            format!("pf-section {top:.3} {bottom:.3} {height:.3}"),
        );
    }
    let first = sections.iter().zip(&joined).filter(|(_, j)| !**j);
    let runs: Vec<Run> = first
        .zip(&runs)
        .map(|(((s, _), _), b)| {
            let odd = at(s, b, 0);
            Run {
                first: if s.title_page {
                    Some(at(s, b, 1))
                } else {
                    None
                },
                odd,
                even: if even { at(s, b, 2) } else { odd },
                start: s.page_start,
            }
        })
        .collect();

    let base = w.base_text();
    let head = format!(
        "{PRELUDE}{NUMBERS}{CUT}{TURNED}{}{}{base}#set footnote.entry(separator: [{rule}])\n",
        w.definitions(),
        w.chapter_list(false)
    );
    let images = std::mem::take(&mut w.images);
    let cuts = w.cuts;
    drop(w);
    // Tek ve çift sayfaların yüksekliği farklıysa bölümün hangisiyle başladığı ancak dizince belli
    // olur; tahmin tutmadıysa yeniden dizilir.
    let mut starts = vec![1i64; runs.len()];
    let mut doc = None;
    for _ in 0..3 {
        for (i, r) in runs.iter().enumerate() {
            r.fill(&mut marks, i, starts[i] % 2 == 0);
        }
        let done = layout(format!("{head}{}", marked(&pages, &marks)), fonts, &images)?;
        let found = numbers(&done, &runs);
        doc = Some(done);
        let turned = |i: usize| runs[i].odd != runs[i].even && (found[i] - starts[i]) % 2 != 0;
        let again = (0..runs.len()).any(turned);
        starts = found;
        if !again {
            break;
        }
    }
    let doc = doc.ok_or(OfficeError::Encode)?;
    if cuts && typeset::cut_text(&doc) {
        warn.add(Warning::HiddenContent);
    }
    Ok((doc, warn.into_vec()))
}

/// `\u{1}ad\u{1}` işaretlerinin yerine karşılıklarını tek geçişte koyar.
fn marked(text: &str, marks: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, part) in text.split('\u{1}').enumerate() {
        match marks.get(part).filter(|_| i % 2 == 1) {
            Some(m) => out.push_str(m),
            None => out.push_str(part),
        }
    }
    out
}

/// Bir bölümün üst ve alt bilgileri: olağan, ilk sayfanın, çift sayfaların.
struct Banners {
    code: [[Option<String>; 3]; 2],
    /// Ölçülecek üst bilgiler arasındaki yeri.
    tall: [[Option<usize>; 3]; 2],
    /// Üst ve alt bilgide sayfanın numarasını bulan kod.
    page: [String; 2],
}

/// Önceki bölümün sayfasında başlayıp sonraki sayfaları değiştiren bölüm.
struct Turn {
    section: usize,
    banners: Banners,
}

impl Banners {
    fn read(
        pkg: &Package,
        w: &mut Writer,
        rels: &HashMap<String, Rel>,
        s: &Section,
        even: bool,
        all: &mut Vec<(f64, String)>,
    ) -> Result<Self, OfficeError> {
        let mut out = Banners {
            code: Default::default(),
            tall: Default::default(),
            page: [true, false].map(|header| w.page_number(header)),
        };
        let kinds = [("default", true), ("first", s.title_page), ("even", even)];
        for (k, map) in [&s.headers, &s.footers].into_iter().enumerate() {
            for (i, (kind, on)) in kinds.iter().enumerate() {
                let rel = map.get(*kind).and_then(|id| rels.get(id));
                let Some(rel) = rel.filter(|_| *on) else {
                    continue;
                };
                let code = banner(pkg, w, rel, s, k == 0)?;
                let n = all.len();
                let edge = ["top", "bottom"][k];
                out.code[k][i] = Some(format!(
                    "place({edge} + left, pad({edge}: {}, block(width: {}, height: \u{1}H{n}\u{1}, breakable: false)[{code}]))",
                    pt(s.margins[4 + k].max(0.0)),
                    pt(s.banner_width())
                ));
                out.tall[k][i] = Some(n);
                all.push((s.banner_width(), code));
            }
        }
        // İlk ve çift sayfa istenmiş ama yazılmamışsa boştur.
        for c in &mut out.code {
            for (c, (_, on)) in c.iter_mut().zip(kinds).skip(1) {
                if on && c.is_none() {
                    *c = Some("none".into());
                }
            }
        }
        Ok(out)
    }

    /// Sayfaya göre seçilen üst (0) ya da alt (1) bilgi; `first`: ilk sayfa olma koşulu.
    fn pick(&self, k: usize, first: &str) -> String {
        let [normal, one, even] = &self.code[k];
        let mut code = String::from("{ ");
        if let Some(c) = one {
            let _ = write!(code, "if {first} {{ {c} }} else ");
        }
        if let Some(c) = even {
            let _ = write!(code, "if calc.even({}) {{ {c} }} else ", self.page[k]);
        }
        let normal = normal.as_deref().unwrap_or("none");
        let _ = write!(code, "{{ {normal} }} }}");
        code
    }
}

/// Ardışık sayfaların üst ve alt kenar boşlukları.
struct Run {
    /// İlk sayfanın anteti ayrıysa.
    first: Option<(f64, f64)>,
    odd: (f64, f64),
    even: (f64, f64),
    /// Sayfa numarasının yeniden başladığı değer.
    start: Option<i64>,
}

impl Run {
    /// `i` numaralı bölümün işaretlerinin karşılıkları.
    fn fill(&self, marks: &mut HashMap<String, String>, i: usize, starts_even: bool) {
        let usual = if starts_even { self.even } else { self.odd };
        let first = self.first.unwrap_or(usual);
        let same = first == self.odd && self.odd == self.even;
        let vary = if same {
            "none".to_owned()
        } else {
            let [a, b, c] = [first, self.odd, self.even].map(|(t, b)| format!("{t:.3} {b:.3}"));
            format!("\"pf-margins {} {a} {b} {c}\"", u8::from(starts_even))
        };
        marks.insert(format!("T{i}"), pt(self.odd.0));
        marks.insert(format!("B{i}"), pt(self.odd.1));
        marks.insert(format!("V{i}"), vary);
    }
}

/// Bölümlerin ilk sayfalarının numaraları.
fn numbers(doc: &PagedDocument, runs: &[Run]) -> Vec<i64> {
    let mut out = vec![1; runs.len()];
    let mut last = (0, 0);
    for (i, page, _) in crate::typeset::marks(doc) {
        let Some(r) = usize::try_from(i).ok().and_then(|i| runs.get(i)) else {
            continue;
        };
        let go_on = last.1 + (page - last.0) as i64;
        let n = r
            .start
            .unwrap_or(if i == 0 { page as i64 + 1 } else { go_on });
        out[i as usize] = n;
        last = (page, n);
    }
    out
}

fn banner(
    pkg: &Package,
    w: &mut Writer,
    rel: &Rel,
    s: &Section,
    header: bool,
) -> Result<String, OfficeError> {
    let Some(text) = pkg.text(&rel.target)? else {
        return Ok(String::new());
    };
    let rels = pkg.rels(&rel.target)?;
    let doc = parse(&text)?;
    let mut nodes = vec![];
    body::flatten(doc.root_element(), &mut nodes);
    let mut env = Env::body(w, &rels, s.banner_width());
    env.banner = true;
    env.solid = !w.open_document;
    env.banner_top = header.then(|| s.margins[4].max(0.0));
    env.left_margin = s.margins[3].abs();
    s.paper(&mut env);
    let mut gap = Gap::start();
    let mut code = w.story(&nodes, &env, &mut gap)?;
    if !w.open_document && w.unread(doc.root_element()) {
        w.warn.add(Warning::HiddenContent);
    }
    // Son paragrafın alt aralığı da yer tutar ve gövdeyi iter.
    if gap.below() > 0.0 {
        let _ = write!(code, "#v({})", pt(gap.below()));
    }
    // ODT'nin üst ve alt bilgi alanının en az yüksekliği vardır; içerik tepesinde durur.
    if let Some(min) = twips(doc.root_element().attr("pfMin")).filter(|m| *m > 0.0) {
        code = format!(
            "#grid(columns: (0pt, 100%), align: top, block(height: {}, breakable: false), [{code}])",
            pt(min)
        );
    }
    Ok(code)
}
