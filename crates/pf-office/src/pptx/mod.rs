//! PPTX → PDF. Her slayt, tam kendi boyunda bir sayfadır; gizli slaytlar ve konuşmacı notları
//! basılmaz. Şekiller ortak çizim kodundadır (`drawing::paint`); burada slaytların sırası, düzen ve
//! ana slayttan gelenler, renk eşlemesi ve sayfalar vardır.

mod eot;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::rc::Rc;

use roxmltree::{Document, Node};

use crate::drawing::budget::Budget;
use crate::drawing::color::{slot, Fill};
use crate::drawing::paint::{Layer, Painter, TextStyles};
use crate::drawing::slim::slim;
use crate::drawing::text::Levels;
use crate::drawing::{emu, Kit};
use crate::package::{Package, Rel};
use crate::typeset::{self, layout, lit, map_font, pt, Images, PagedDocument, OWN};
use crate::warning::{Warning, Warnings};
use crate::xlsx::styles::Palette;
use crate::xml::{kids_of, parse, NodeExt};
use crate::{Fonts, Locale, Moment, OfficeError, Rendered};

/// Bundan çok slayt okunmaz.
const MAX_SLIDES: usize = 5_000;
/// Sunumdan alınan en çok yazı tipi ailesi.
const MAX_FONTS: usize = 32;

const PRELUDE: &str = r##"#set par(leading: 0pt, spacing: 0pt, linebreaks: "simple")
#set block(above: 0pt, below: 0pt)
#set text(hyphenate: false, fallback: true, ligatures: false, cjk-latin-spacing: none)
#show heading: set text(size: 1em, weight: "regular")
#show heading: it => it.body
#let yok(..) = []
"##;

/// Ayrı dizilen slaytta öteki slaytların işareti yoktur; bağlantı sayfanın kendisine verilir.
const ALONE: &str = r##"#let link(to, body) = std.link(if type(to) == label { (page: int(str(to).slice(5)) + 1, x: 0pt, y: 0pt) } else { to }, body)
"##;

/// Paketten okunmuş bölüm.
struct Part {
    text: String,
    rels: HashMap<String, Rel>,
}

/// Bir slaydın çizimden önce bilinenleri.
struct Slide {
    part: Rc<Part>,
    layout: Option<String>,
    master: Option<String>,
    /// Kullandığı renk takımının sırası.
    colors: usize,
    number: i64,
}

/// Aynı tema, eşleme ve ana slaydı kullanan slaytların ortak bilgileri.
struct Colors {
    master: Option<String>,
    /// Slaydın ya da düzenin temadan ayrı yazdıkları (`themeOverride`).
    over: Option<String>,
    map: Vec<(String, String)>,
    palette: Palette,
}

/// `now`: kendiliğinden yenilenen tarihlere yazılacak an.
pub(crate) fn convert(
    data: &[u8],
    fonts: &Fonts,
    now: Option<Moment>,
) -> Result<Rendered, OfficeError> {
    let mut own = true;
    match catch_unwind(AssertUnwindSafe(|| render(data, fonts, now, &mut own))) {
        // Yazı tipleri tek tek denenir ama hangi harflerin yazılacağı tam bilinmez (grafikteki yazı).
        // Biri yine de sonucu düşürüyorsa sunum kendi yazı tipleri olmadan yazılır.
        Ok(Err(OfficeError::Encode)) | Err(_) if own => {
            let mut out = render(data, fonts, now, &mut false)?;
            if !out.warnings.contains(&Warning::FontSubstituted) {
                out.warnings.push(Warning::FontSubstituted);
                out.warnings.sort();
            }
            Ok(out)
        }
        Ok(r) => r,
        Err(panic) => resume_unwind(panic),
    }
}

/// `own`: sunumun taşıdığı yazı tipleri kullanılsın mı; kullanılmışsa öyle kalır.
fn render(
    data: &[u8],
    fonts: &Fonts,
    now: Option<Moment>,
    own: &mut bool,
) -> Result<Rendered, OfficeError> {
    let (doc, joined, warnings) = compose(data, fonts, now, own, Budget::default())?;
    Ok(Rendered {
        pdf: if joined {
            typeset::pdf_untagged(&doc)?
        } else {
            typeset::pdf(&doc)?
        },
        pages: doc.pages().len(),
        warnings,
    })
}

/// Slaytları sayfalara dizer. İkinci değer: sayfalar ayrı ayrı dizilip birleştirildi mi.
fn compose(
    data: &[u8],
    fonts: &Fonts,
    now: Option<Moment>,
    own: &mut bool,
    budget: Budget,
) -> Result<(PagedDocument, bool, Vec<Warning>), OfficeError> {
    let mut pkg = Package::open(data)?;
    pkg.budget = budget;
    let main = pkg.main_part()?;
    let rels = pkg.rels(&main)?;
    let text = pkg.text(&main)?.ok_or(OfficeError::Decode)?;
    let deck = parse(&text)?;
    let root = deck.root_element();
    if root.local() != "presentation" {
        return Err(OfficeError::Decode);
    }
    let size = root.kid("sldSz").map_or((720.0, 540.0), |s| {
        let get = |k: &str, d: f64| emu(s.attr(k)).unwrap_or(d).clamp(36.0, 5000.0);
        (get("cx", 720.0), get("cy", 540.0))
    });
    let mut warn = Warnings::default();
    let mut read = Reader {
        pkg: &pkg,
        parts: HashMap::new(),
    };
    let mut slides: Vec<Slide> = vec![];
    let mut colors: Vec<Colors> = vec![];
    // Slayt dosyası → sayfa sırası; bağlantılar bunu arar.
    let mut places: HashMap<String, usize> = HashMap::new();
    // Listede yinelenen slayt bellekte bir kez durur.
    let mut known: HashMap<&str, Rc<Part>> = HashMap::new();
    let start = root
        .attr("firstSlideNum")
        .and_then(|n| n.parse::<i64>().ok())
        .unwrap_or(1)
        .clamp(-9999, 99_999);
    let mut any = false;
    let list = || kids_of(root.kid("sldIdLst"), "sldId");
    if list().nth(MAX_SLIDES).is_some() {
        warn.add(Warning::Slides);
    }
    for (i, s) in list().take(MAX_SLIDES).enumerate() {
        let rel = s
            .attributes()
            .filter(|a| a.name() == "id" && a.namespace().is_some())
            .find_map(|a| rels.get(a.value()))
            .filter(|r| !r.external);
        let part = match rel.map(|r| (r, known.get(r.target.as_str()))) {
            Some((_, Some(p))) => Some(p.clone()),
            Some((r, None)) => match pkg.text(&r.target)? {
                Some(text) => Some(Rc::new(Part {
                    text,
                    rels: pkg.rels(&r.target)?,
                })),
                None => None,
            },
            None => None,
        };
        let (Some(rel), Some(part)) = (rel, part) else {
            warn.add(Warning::Slides);
            continue;
        };
        known.insert(&rel.target, part.clone());
        any = true;
        let doc = parse(&part.text)?;
        let top = doc.root_element();
        if matches!(top.attr("show"), Some("0" | "false")) {
            warn.add(Warning::HiddenContent);
            continue;
        }
        report(&pkg, &part.rels, &mut warn)?;
        let layout = read.next(&part.rels, "slideLayout")?;
        let master = match &layout {
            Some(l) => {
                let rels = read.parts[l].rels.clone();
                read.next(&rels, "slideMaster")?
            }
            None => None,
        };
        let map = color_map(
            top,
            layout.as_ref().map(|l| &read.parts[l]),
            master.as_ref().map(|m| &read.parts[m]),
        )?;
        let over = match read.next(&part.rels, "themeOverride")? {
            None if layout.is_some() => {
                let rels = layout.as_ref().map(|l| read.parts[l].rels.clone());
                read.next(&rels.unwrap_or_default(), "themeOverride")?
            }
            o => o,
        };
        let same = colors
            .iter()
            .position(|c| c.master == master && c.map == map && c.over == over);
        let index = match same {
            Some(i) => i,
            None => {
                let theme = match &master {
                    Some(m) => {
                        let rels = read.parts[m].rels.clone();
                        read.next(&rels, "theme")?
                    }
                    // Ana slaydı olmayan dosyada sunumun kendi teması.
                    None => read.next(&rels, "theme")?,
                };
                let xml = theme.as_ref().map(|t| read.parts[t].text.as_str());
                let mut palette = Palette::with_theme(xml).unwrap_or_default();
                if let Some(t) = &theme {
                    palette.art.rels = read.parts[t].rels.clone();
                }
                if let Some(o) = &over {
                    let text = read.parts[o].text.as_str();
                    let own = Palette::with_theme(Some(text)).unwrap_or_default();
                    // Yazmadığı takım temadan gelir.
                    if text.contains("clrScheme") {
                        palette.theme = own.theme;
                    }
                    if text.contains("fontScheme") {
                        (palette.art.major, palette.art.minor) = (own.art.major, own.art.minor);
                    }
                }
                for (from, to) in &map {
                    if let (Some(a), Some(b)) = (slot(from), slot(to)) {
                        palette.map[a] = b;
                    }
                }
                colors.push(Colors {
                    master: master.clone(),
                    over,
                    map,
                    palette,
                });
                colors.len() - 1
            }
        };
        places.insert(rel.target.to_lowercase(), slides.len());
        slides.push(Slide {
            part,
            layout,
            master,
            colors: index,
            number: start + i as i64,
        });
    }
    if slides.is_empty() {
        return Err(
            if any
                || root.kid("sldIdLst").is_none()
                || root.kid("sldIdLst").is_some_and(|l| !l.has_children())
            {
                OfficeError::Empty
            } else {
                OfficeError::Decode
            },
        );
    }

    let parts = read.parts;
    let mut docs: HashMap<&str, Document> = HashMap::new();
    for s in &slides {
        for name in [&s.layout, &s.master].into_iter().flatten() {
            if !docs.contains_key(name.as_str()) {
                docs.insert(name, parse(&parts[name].text)?);
            }
        }
    }
    let table_text = match rels
        .values()
        .find(|r| r.kind == "tableStyles" && !r.external)
    {
        Some(r) => pkg.text(&r.target)?,
        None => None,
    };
    let table_doc = table_text.as_deref().and_then(|t| parse(t).ok());

    // Bulunmayan yazı tiplerinin yerine harf genişlikleri aynı olan benzerleri konur.
    let mut shared: Vec<(&String, &Part)> = parts.iter().collect();
    shared.sort_by_key(|p| p.0);
    let xml: Vec<&str> = slides
        .iter()
        .map(|s| s.part.text.as_str())
        .chain(shared.iter().map(|p| p.1.text.as_str()))
        .collect();
    let every: Vec<Face> = xml.iter().flat_map(|t| typefaces(t)).collect();
    let spelled: Vec<String> = every
        .iter()
        .filter_map(|f| Some(crate::lookalike::spelled(f.name)?.0))
        .collect();
    let carried = if *own {
        embedded(&pkg, root, &rels)?
    } else {
        vec![]
    };
    *own = !carried.is_empty();
    // Yalnız taşınan yazı tipi varsa gerekir.
    let letters: BTreeSet<char> = xml
        .iter()
        .filter(|_| *own)
        .flat_map(|t| t.chars())
        .collect();
    let (fonts, broken) = fonts.with_own(carried, &String::from_iter(letters));
    if broken {
        warn.add(Warning::FontSubstituted);
    }
    let mut fonts = fonts.with_lookalikes(
        every
            .iter()
            .map(|f| f.name)
            .chain(spelled.iter().map(String::as_str)),
    );
    for f in &every {
        // Adından da ne olduğu anlaşılmayan yazı tipi ("… Mono", "… Serif" anlaşılır).
        let unknown = map_font(f.name, &fonts) == ("Carlito".to_owned(), false);
        if let Some(family) = f.replacement().filter(|_| unknown) {
            fonts.stand_in(f.name, family);
        }
    }
    // Hiçbirinde olmayan harfler (Çince, Japonca…) bilgisayarın yazı tipleriyle çizilir.
    let asian = xml.iter().flat_map(|t| values(t, "ea typeface=\"", '"'));
    let words = xml.iter().flat_map(|t| values(t, ":t>", '<'));
    let drawn = ["ppt/diagrams/drawing", "ppt/charts/chart"].map(|p| pkg.texts(p));
    let words = words
        .map(Cow::Borrowed)
        .chain(drawn.into_iter().flatten().map(Cow::Owned));
    let fonts = &fonts.completed(words, asian).unwrap_or(fonts);

    let mut images = Images::new();
    let mut names = HashMap::new();
    let mut styles: Vec<Option<TextStyles>> = vec![None; colors.len()];
    let mut metrics = HashMap::new();
    // Düzen ve ana slaydın kendi şekilleri bir kez yazılır, slaytlar çağırır.
    let mut backs: HashMap<(String, usize, String), Option<usize>> = HashMap::new();
    let mut shared = String::new();
    let mut pages: Vec<String> = vec![];
    let blank = HashMap::new();
    for (i, s) in slides.iter().enumerate() {
        let doc = parse(&s.part.text)?;
        let top = doc.root_element();
        let palette = &colors[s.colors].palette;
        let kit = Kit {
            palette,
            fonts,
            locale: language(top),
            cells: None,
        };
        let layer = |name: &Option<String>, master: bool| {
            let name = name.as_deref()?;
            Some(Layer {
                master,
                tree: docs[name].root_element().kid("cSld")?.kid("spTree")?,
                rels: &parts[name].rels,
            })
        };
        let mut p = Painter::new(kit, &pkg, &s.part.rels, &mut images, &mut names, &mut warn);
        p.metrics = std::mem::take(&mut metrics);
        p.tables = table_doc.as_ref().map(|d| d.root_element());
        p.slides = Some(&places);
        p.page = Some(size);
        p.now = now;
        p.layers = [layer(&s.layout, false), layer(&s.master, true)]
            .into_iter()
            .flatten()
            .collect();
        if styles[s.colors].is_none() {
            let own = s.master.as_deref();
            p.rels = own.map_or(&blank, |m| &parts[m].rels);
            let list = own.and_then(|m| docs[m].root_element().kid("txStyles"));
            let mut get = |k: &str| p.levels(list.and_then(|n| n.kid(k)));
            let (title, body) = (get("titleStyle"), get("bodyStyle"));
            // Yer tutucu olmayan yazıda sunumun varsayılanı, ana slaydın "öteki" stilinden üstündür;
            // başlık ve gövde sunumun varsayılanına hiç bakmaz.
            let master = get("otherStyle");
            let default = p.levels(root.kid("defaultTextStyle"));
            let mut other = master.clone();
            other.over(&default);
            // Tabloda sıra terstir: önce ana slaydınki gelir.
            let mut table = default;
            table.over(&master);
            let ink = palette.theme.get(palette.map[1]);
            let ink = ink.and_then(|c| typeset::rgb(c)).map(Fill::Paint);
            let plain = |l| Rc::new(plain(l, ink.as_ref()));
            styles[s.colors] = Some(TextStyles {
                title: plain(title),
                body: plain(body),
                other: plain(other),
                table: plain(table),
            });
        }
        p.styles = styles[s.colors].clone().unwrap_or_default();

        let mut code = format!("#metadata(none) <slayt{i}>\n");
        let chain = [&s.layout, &s.master];
        // Zemin: en yakın katmanda yazılı olan.
        let own = top.kid("cSld").and_then(|c| c.kid("bg"));
        p.rels = &s.part.rels;
        let mut back = own.map(|b| p.background(b, size));
        let mut source = format!("{i}");
        for name in chain.into_iter().flatten() {
            if back.is_none() {
                let bg = docs[name.as_str()]
                    .root_element()
                    .kid("cSld")
                    .and_then(|c| c.kid("bg"));
                p.rels = &parts[name].rels;
                back = bg.map(|b| p.background(b, size));
                source.clone_from(name);
            }
        }
        p.back = back.flatten();
        code += p.back.as_ref().map_or("", |b| &b.code);
        // Ana slaydın ve düzenin şekilleri; slayt ya da düzen istemezse çizilmez.
        let shows = |n: Node| !matches!(n.attr("showMasterSp"), Some("0" | "false"));
        if shows(top) {
            let on = s
                .layout
                .as_deref()
                .is_none_or(|l| shows(docs[l].root_element()));
            for (name, wanted) in [(&s.master, on), (&s.layout, true)] {
                let Some(name) = name.as_ref().filter(|_| wanted) else {
                    continue;
                };
                // Zeminle dolan şekli olan katman, her zemin için ayrı yazılır.
                let window = parts[name].text.contains("useBgFill=\"");
                let by = if window {
                    source.clone()
                } else {
                    String::new()
                };
                let key = (name.clone(), s.colors, by);
                if !backs.contains_key(&key) {
                    let made = layer(&Some(name.clone()), false).map_or(String::new(), |l| {
                        let layers = std::mem::take(&mut p.layers);
                        p.rels = l.rels;
                        p.backdrop = true;
                        p.number = "sn".into();
                        let c = p.tree(l.tree, 0);
                        p.backdrop = false;
                        p.layers = layers;
                        c
                    });
                    let n = backs.len();
                    if !made.is_empty() {
                        let _ = writeln!(shared, "#let z{n}(sn) = [{made}]");
                    }
                    backs.insert(key.clone(), (!made.is_empty()).then_some(n));
                }
                if let Some(Some(n)) = backs.get(&key) {
                    let _ = write!(code, "#z{n}(\"{}\")", s.number);
                }
            }
        }
        p.rels = &s.part.rels;
        p.number = format!("\"{}\"", s.number);
        if let Some(t) = top.kid("cSld").and_then(|c| c.kid("spTree")) {
            code += &p.tree(t, 0);
        }
        if let Some(c) = top.kid("cSld").and_then(|c| c.kid("controls")) {
            code += &p.controls(c);
        }
        metrics = std::mem::take(&mut p.metrics);
        if let Some(e) = p.failed {
            return Err(e);
        }
        pages.push(code);
    }

    slim(&mut images);
    pkg.budget.report(&mut warn);
    let (doc, joined) = arrange(
        size,
        shared,
        pages,
        fonts,
        &images,
        &mut warn,
        pkg.budget.parts,
    )?;
    Ok((doc, joined, warn.into_vec()))
}

/// Slaytların kodunu sayfalara dizer. `shared`: slaytların çağırdığı ortak katmanlar. İkinci değer:
/// sayfalar ayrı ayrı dizilip birleştirildi mi.
fn arrange(
    size: (f64, f64),
    shared: String,
    pages: Vec<String>,
    fonts: &Fonts,
    images: &Images,
    warn: &mut Warnings,
    [whole, part]: [usize; 2],
) -> Result<(PagedDocument, bool), OfficeError> {
    let count = pages.len();
    // Tek seferde dizilemeyecek kadar büyük slaytlar.
    let mut lost = 0;
    let long = shared.len() + pages.iter().map(String::len).sum::<usize>() > whole;
    let done = if long && count > 1 {
        let mut all = vec![];
        let mut rest = pages.into_iter().peekable();
        while rest.peek().is_some() {
            let (mut some, mut size_of) = (vec![], 0);
            while let Some(p) = rest.next_if(|p| some.is_empty() || size_of + p.len() <= part) {
                size_of += p.len();
                some.push(p);
            }
            let used = typeset::used(images, some.iter().chain([&shared]).map(String::as_str));
            let (doc, _) = set(
                size,
                shared.clone(),
                some,
                fonts,
                &used,
                warn,
                true,
                &mut lost,
            )?;
            all.extend(doc.pages().iter().map(typeset::compact));
            // Yalnız bu parçada kullanılmış olan (yinelenen zemin resmi gibi) saklanır.
            typst::comemo::evict(1);
        }
        (typeset::join(all, None), true)
    } else {
        set(size, shared, pages, fonts, images, warn, false, &mut lost)?
    };
    if lost == count {
        return Err(OfficeError::TooLarge);
    }
    Ok(done)
}

/// Birlikte dizilen slaytlar. `alone`: sunumun yalnız bir parçasıdır.
#[allow(clippy::too_many_arguments)]
fn set(
    size: (f64, f64),
    mut shared: String,
    mut pages: Vec<String>,
    fonts: &Fonts,
    images: &Images,
    warn: &mut Warnings,
    alone: bool,
    lost: &mut usize,
) -> Result<(PagedDocument, bool), OfficeError> {
    let page = |code: &str| {
        format!(
            "#page(width: {}, height: {}, margin: 0pt, fill: white)[{code}]\n",
            pt(size.0),
            pt(size.1)
        )
    };
    let whole = |shared: &str, pages: &[String]| {
        let mut source = format!("{PRELUDE}{}{shared}", if alone { ALONE } else { "" });
        pages.iter().for_each(|c| source += &page(c));
        layout(source, fonts, images)
    };
    let large = match whole(&shared, &pages) {
        Ok(d) => return Ok((d, false)),
        Err(e) => e == OfficeError::TooLarge,
    };
    // Motorun açamadığı bir resim bütün belgeyi durdurur; öyleleri çıkarılıp yeniden denenir.
    let broken: Vec<&String> = images
        .keys()
        .filter(|n| !large && !sound(images, n))
        .collect();
    if !broken.is_empty() {
        warn.add(Warning::UnsupportedImage);
        for text in pages.iter_mut().chain([&mut shared]) {
            for n in &broken {
                *text = text.replace(&format!("image(\"{n}\""), "yok(\"\"");
            }
        }
        if let Ok(d) = whole(&shared, &pages) {
            return Ok((d, false));
        }
    }
    // Tek bir slayt dizilemiyorsa ötekiler yine çıkar; dizilemeyenin sayfası boş kalır.
    let mut all = vec![];
    for code in &pages {
        let own = format!("{PRELUDE}{ALONE}{shared}{}", page(code));
        let one = layout(own, fonts, images).or_else(|e| {
            *lost += usize::from(e == OfficeError::TooLarge);
            warn.add(Warning::Slides);
            layout(format!("{PRELUDE}{}", page("")), fonts, images)
        })?;
        all.extend(one.pages().iter().take(1).cloned());
    }
    Ok((typeset::join(all, None), true))
}

/// Motor bu resmi açıp PDF'e koyabiliyor mu.
fn sound(images: &Images, name: &str) -> bool {
    let Some(data) = images.get(name) else {
        return false;
    };
    let one = Images::from([(name.to_owned(), data.clone())]);
    let code = format!("#image({}, width: 9pt, height: 9pt)", lit(name));
    typeset::works(code, &Fonts::from_data([]), &one)
}

/// Sunumun taşıdığı yazı tipleri: adı ve dosyası. Google Slaytlar hep, PowerPoint yeni sürümlerinde
/// kendi bulut yazı tipleri için ekler.
fn embedded(
    pkg: &Package,
    root: Node,
    rels: &HashMap<String, Rel>,
) -> Result<Vec<(String, Vec<u8>)>, OfficeError> {
    let mut out = vec![];
    for f in kids_of(root.kid("embeddedFontLst"), "embeddedFont").take(MAX_FONTS) {
        let Some(name) = f.kid("font").and_then(|n| n.attr("typeface")) else {
            continue;
        };
        let family = format!("{name}{OWN}");
        for (kind, bold, slanted) in [
            ("regular", false, false),
            ("bold", true, false),
            ("italic", false, true),
            ("boldItalic", true, true),
        ] {
            let id = f.kid(kind).and_then(|k| k.attr("id"));
            let Some(rel) = id.and_then(|i| rels.get(i)).filter(|r| !r.external) else {
                continue;
            };
            if let Some(data) = pkg.read(&rel.target)? {
                let font = eot::open(&data, &family, bold, slanted);
                out.extend(font.map(|f| (name.to_owned(), f)));
            }
        }
    }
    Ok(out)
}

/// Metinde adı geçen Latin yazı tipi ve Windows'a verilen tarifi.
struct Face<'x> {
    name: &'x str,
    charset: Option<&'x str>,
    family: Option<&'x str>,
}

/// `before` ile `end` arasındaki değerler.
fn values<'x>(xml: &'x str, before: &'x str, end: char) -> impl Iterator<Item = &'x str> {
    let parts = xml.split(before).skip(1);
    parts.filter_map(move |t| t.split(end).next())
}

fn typefaces(xml: &str) -> impl Iterator<Item = Face<'_>> {
    xml.split("latin typeface=\"").skip(1).filter_map(|t| {
        let tag = t.split('>').next()?;
        let get = |key: &str| tag.split_once(key)?.1.split('"').next();
        let name = tag.split('"').next().filter(|n| !n.starts_with('+'))?;
        Some(Face {
            name,
            charset: get("charset=\""),
            family: get("pitchFamily=\""),
        })
    })
}

impl Face<'_> {
    /// Bilgisayarda bulunmayan yazı tipinin yerine Windows'un koyduğunun karşılığı. Harf takımı
    /// yazılıysa türüne göre üç temel yazı tipinden biridir; yazılı değilse Calibri (`map_font`).
    fn replacement(&self) -> Option<&'static str> {
        // "Courant", "Courier Std"…
        if self.name.to_lowercase().starts_with("cour") {
            return Some("Liberation Mono");
        }
        // Latin, Yunan, Türk, Vietnam, İbranî, Arap, Baltık, Kiril, Tay ve Doğu Avrupa takımları.
        // "Söylenmemiş" (1) ve Mac (77) takımlarında Calibri konur.
        if !matches!(
            self.charset?.parse::<i32>().ok()?.rem_euclid(256),
            0 | 161..=163 | 177 | 178 | 186 | 204 | 222 | 238
        ) {
            return None;
        }
        let kind = self.family.and_then(|f| f.parse::<i32>().ok()).unwrap_or(0);
        Some(match kind & 0xF0 {
            0x10 => "Liberation Serif",
            0x30 => "Liberation Mono",
            _ => "Liberation Sans",
        })
    }
}

/// Boyu hiçbir yerde yazılmamış yazı 18 punto, rengi yazılmamış olan temanın yazı rengindedir.
fn plain(mut l: Levels, ink: Option<&Fill>) -> Levels {
    for x in &mut l.0 {
        x.1.size = x.1.size.or(Some(18.0));
        x.1.paint = x.1.paint.take().or(ink.cloned());
    }
    l
}

struct Reader<'a> {
    pkg: &'a Package<'a>,
    parts: HashMap<String, Part>,
}

impl Reader<'_> {
    /// `kind` türündeki ilişkinin bölümü; bir kez okunur.
    fn next(
        &mut self,
        rels: &HashMap<String, Rel>,
        kind: &str,
    ) -> Result<Option<String>, OfficeError> {
        let Some(r) = rels.values().find(|r| r.kind == kind && !r.external) else {
            return Ok(None);
        };
        if !self.parts.contains_key(&r.target) {
            let Some(text) = self.pkg.text(&r.target)? else {
                return Ok(None);
            };
            // Okunamayan düzen ya da tema slaydı düşürmez.
            if parse(&text).is_err() {
                return Ok(None);
            }
            let rels = self.pkg.rels(&r.target)?;
            self.parts.insert(r.target.clone(), Part { text, rels });
        }
        Ok(Some(r.target.clone()))
    }
}

/// Renk eşlemesi: ana slaytınki, düzen ya da slayt değiştirmişse onunki.
fn color_map(
    slide: Node,
    layout: Option<&Part>,
    master: Option<&Part>,
) -> Result<Vec<(String, String)>, OfficeError> {
    let read = |n: Option<Node>| -> Option<Vec<(String, String)>> {
        let mut v: Vec<_> = n?
            .attributes()
            .map(|a| (a.name().to_owned(), a.value().to_owned()))
            .collect();
        v.sort();
        Some(v)
    };
    let over = |n: Node| read(n.kid("clrMapOvr").and_then(|o| o.kid("overrideClrMapping")));
    if let Some(m) = over(slide) {
        return Ok(m);
    }
    if let Some(l) = layout {
        if let Some(m) = over(parse(&l.text)?.root_element()) {
            return Ok(m);
        }
    }
    Ok(match master {
        Some(m) => read(parse(&m.text)?.root_element().kid("clrMap")).unwrap_or_default(),
        None => vec![],
    })
}

/// Basılmayan notlar ve yorumlar bildirilir.
fn report(
    pkg: &Package,
    rels: &HashMap<String, Rel>,
    warn: &mut Warnings,
) -> Result<(), OfficeError> {
    for r in rels.values().filter(|r| !r.external) {
        match r.kind.as_str() {
            "comments" => warn.add(Warning::Comments),
            "notesSlide" => {
                let Some(text) = pkg.text(&r.target)? else {
                    continue;
                };
                let Ok(doc) = parse(&text) else { continue };
                let noted = doc.descendants().any(|n| {
                    n.is_element()
                        && n.local() == "sp"
                        && crate::drawing::paint::placeholder(n)
                            .is_some_and(|p| p.attr("type") == Some("body"))
                        && n.kid("txBody").is_some_and(crate::drawing::text::has_text)
                });
                if noted {
                    warn.add(Warning::SpeakerNotes);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Grafiklerdeki sayıların yazılışı slaydın dilindendir.
fn language(slide: Node) -> Locale {
    let turkish = slide
        .descendants()
        .filter_map(|n| n.attr("lang"))
        .take(20)
        .any(|l| l.starts_with("tr"));
    if turkish {
        Locale::Tr
    } else {
        Locale::En
    }
}
