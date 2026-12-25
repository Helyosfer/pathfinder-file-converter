//! DOCX → EPUB 3. Sayfa düzeni değil, okuma sırası aktarılır: bölümler, vurgular, listeler,
//! tablolar, resimler ve dipnotlar. Yazı tipi, renk ve kenar boşluğu okuyucuya bırakılır.
//!
//! Ayar verilmezse (tek tık) her şeyi belge belirler; çıkan kitap, ayar penceresine dokunmadan
//! oluşturulanın aynısıdır (`tests/ebook.rs`).

mod language;
mod options;
mod suggest;

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Cursor, Write as _};
use std::net::Ipv6Addr;

use roxmltree::{Node, NodeId};
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

pub use options::{Chapter, ChapterLayout, ChapterList, EbookOptions, EbookPreview};
pub(crate) use suggest::preview;

use super::body::{flatten, web_link};
use super::field::unclosed;
use super::style::{twips, Numbering, ParaProps, RunProps, Styles, ThemeFonts};
use super::symbol::{lost, symbols};
use super::table::{read_rows, Row};
use crate::drawing::{emu, load_image};
use crate::package::{Package, Rel};
use crate::typeset::{is_rtl, Images};
use crate::warning::{Warning, Warnings};
use crate::xml::{parse, NodeExt};
use crate::OfficeError;
use language::{fold, words};
use options::{blank, language_code, line, unseen};

const MAX_DEPTH: usize = 24;

/// Hücrenin iki yanındaki boşluk, punto (Word'ün hazır değeri).
const CELL_PADDING: f64 = 10.8;
/// Resimli tablonun sayfadaki en küçük payı, yüzde: yazısı telefonda sıkışmasın.
const NARROWEST: f64 = 60.0;
/// Telefon sayfasının genişliği, yazı boyunun katı.
const PHONE: f64 = 22.0;

/// Metinde ve bağlantıda geçmeyen işaret; yer imi adresleri sonradan yerine konur.
const MARK: char = '\u{1}';

/// Sayfadan uzun sözcük (web adresi) kenardan taşmaz, bölünür. `w`: bkz. [`too_wide`]; `word-break`,
/// `anywhere`i bilmeyen eski telefonlar içindir.
const CSS: &str = "body { margin: 0 4%; line-height: 1.5; overflow-wrap: break-word; }
h1, h2, h3, h4, h5, h6 { line-height: 1.25; text-align: center; margin: 1.6em 0 1em; page-break-after: avoid; break-after: avoid; }
p { margin: 0 0 0.6em; }
p.i { text-indent: 1.4em; margin-bottom: 0; }
p.gap { margin-top: 1.6em; }
.c { text-align: center; }
.r { text-align: right; }
.sc { font-variant: small-caps; }
p.l0 { margin-left: 1.4em; } p.l1 { margin-left: 2.8em; } p.l2 { margin-left: 4.2em; } p.l3 { margin-left: 5.6em; }
img { max-width: 100%; height: auto; }
table { border-collapse: collapse; margin: 1em auto; }
td, th { border: 1px solid; padding: 0.3em 0.5em; vertical-align: top; }
table.w { font-size: 0.8em; }
table.w td, table.w th { overflow-wrap: anywhere; word-break: break-word; }
aside { font-size: 0.85em; border-top: 1px solid; margin-top: 2em; padding-top: 0.5em; }
";

/// Sağdan sola yazısı olan kitabın ekleri: listenin girintisi sağdadır, Word'ün o yazıda "sağa yaslı"
/// dediği satır sola yaslanır.
const RTL_CSS: &str = ".e { text-align: left; }
p.m0 { margin-right: 1.4em; } p.m1 { margin-right: 2.8em; } p.m2 { margin-right: 4.2em; } p.m3 { margin-right: 5.6em; }
";

struct Heading {
    level: usize,
    text: String,
    file: usize,
    id: String,
}

/// İçindekiler satırı.
struct Entry {
    level: usize,
    text: String,
    link: String,
    /// Bölüm mü, bölümün alt başlığı mı?
    chapter: bool,
}

struct Field {
    code: String,
    result: bool,
}

/// Okunmuş belge. Önizleme aynı belgeyi her bölme biçimiyle ayrı gezer.
struct Source<'a> {
    pkg: &'a Package<'a>,
    styles: &'a Styles<'a>,
    rels: &'a HashMap<String, Rel>,
    numbering: Option<&'a str>,
    /// Gövdenin paragrafları ve tabloları.
    nodes: Vec<Node<'a, 'a>>,
    notes: [Option<Notes<'a>>; 2],
    /// Bağlantı verilen yer imleri.
    wanted: HashSet<String>,
    text_width: f64,
    /// Başlıkların en üst düzeyi; belgede başlık biçimi hiç yoksa `None`.
    top: Option<usize>,
    /// Biçim verilmemiş bölüm adlarının düzeyi: adı "Bölüm 3" gibi olan başlıklarınki.
    loose: usize,
    /// Bkz. [`extra_headings`].
    extra: HashSet<NodeId>,
    /// Ardından yeni sayfadan başlayan Word bölümü (section) gelen paragraflar.
    page_after: HashSet<NodeId>,
    /// Bkz. [`right_to_left`].
    rtl: bool,
}

/// Dipnotların kökü ve ilişkileri.
type Notes<'a> = (Node<'a, 'a>, &'a HashMap<String, Rel>);

/// Belgeden okunan resimler; geziler arasında taşınır, aynı resim iki kez çözülmez.
#[derive(Default)]
struct Pictures {
    images: Images,
    names: HashMap<String, Option<String>>,
    /// Bkz. [`Pictures::for_window`].
    peek: bool,
    /// Başlığı okunabilen resimler.
    seen: HashMap<String, bool>,
}

impl Pictures {
    /// Ayar penceresi için: kapak adayından sonraki resimlerin yalnız başlığına bakılır, fotoğraf dolu
    /// belgede pencere beklemez.
    fn for_window() -> Self {
        Pictures {
            peek: true,
            ..Pictures::default()
        }
    }

    fn opens(&mut self, pkg: &Package, target: &str) -> Result<bool, OfficeError> {
        if let Some(ok) = self.seen.get(target) {
            return Ok(*ok);
        }
        let ok = pkg.read(target)?.is_some_and(|b| {
            use image::ImageFormat::{Bmp, Gif, Jpeg, Png, Tiff, WebP};
            let head = image::ImageReader::new(Cursor::new(&b)).with_guessed_format();
            head.is_ok_and(|r| {
                matches!(r.format(), Some(Bmp | Gif | Jpeg | Png | Tiff | WebP))
                    && r.into_dimensions().is_ok()
            })
        });
        self.seen.insert(target.to_owned(), ok);
        Ok(ok)
    }
}

struct Aside {
    /// Yazıldığı andaki dosya.
    file: usize,
    id: usize,
    html: String,
}

struct Book<'b, 'a> {
    src: &'b Source<'a>,
    layout: ChapterLayout,
    /// Kitap sağdan sola akar.
    rtl: bool,
    /// Yazılmakta olan yerin (sayfa ya da tablo) yönü sağdan sola mı?
    flow: bool,
    /// [`RTL_CSS`] gerekiyor.
    mirrored: bool,
    /// Yazılmakta olan yerin (sayfa ya da hücre) Word'deki genişliği, punto.
    room: f64,
    numbering: Numbering,
    warn: Warnings,
    pictures: Pictures,
    used: Vec<String>,
    /// Bölüm dosyaları; sonuncusu yazılmakta olan.
    files: Vec<String>,
    /// Her dosyanın ilk yazısı: sayfa sonundan bölünen kitapta bölümün adı.
    starts: Vec<Option<String>>,
    /// Dosyaların sonuna gelecek dipnotlar.
    asides: Vec<Aside>,
    headings: Vec<Heading>,
    title: Option<String>,
    /// Yer imi adı → (dosya, kimlik).
    anchors: HashMap<String, (usize, String)>,
    note_count: usize,
    in_note: [bool; 2],
    fields: Vec<Field>,
    /// Sonu olmayan alanlar ardındaki yazıyı gizlemez.
    unclosed: HashSet<NodeId>,
    /// Bölüm adları yazıdan da tanınır.
    guess: bool,
    /// Bölümü başlatan başlık düzeyi.
    split: usize,
    gap: bool,
    wrote: bool,
    cover: Option<String>,
}

#[derive(Default)]
struct Paragraph {
    html: String,
    /// Biçimsiz düz yazı.
    text: String,
    /// Paragraftan sonra gelen bloklar (metin kutusu).
    after: String,
    /// Sayfa sonlarının yeri (`html` ve `text` içinde).
    breaks: Vec<(usize, usize)>,
    /// Buradan öncesine yazı birleştirilmez (açık bağlantının başı).
    fence: usize,
}

impl Paragraph {
    fn here(&self) -> (usize, usize) {
        (self.html.len(), self.text.len())
    }

    /// `from`dan sonraki sayfa sonlarını oraya alır: bağlantının ortasından bölünmez.
    fn hoist(&mut self, from: (usize, usize)) {
        for b in self.breaks.iter_mut().rev() {
            if b.0 <= from.0 {
                break;
            }
            *b = from;
        }
    }

    fn turns(&self) -> Turns {
        let mut t = Turns::default();
        // Görünür bir şey taşımayan parça (yer imi) sonrakine katılır.
        let mut held = String::new();
        let mut from = (0, 0);
        let ends = self.breaks.iter().copied().chain([self.here()]);
        for (i, to) in ends.enumerate() {
            let (h, text) = (&self.html[from.0..to.0], &self.text[from.1..to.1]);
            held += h;
            let blank = text.trim().is_empty() && !h.contains("<img");
            if !blank {
                t.pieces.push((std::mem::take(&mut held), text.to_owned()));
            }
            if !self.breaks.is_empty() {
                t.before |= blank && i == 0;
                t.after = blank;
            }
            from = to;
        }
        match t.pieces.last_mut() {
            Some(l) => l.0 += &held,
            None => t.pieces.push((held, String::new())),
        }
        t
    }
}

/// Paragrafta yeni sayfaya geçilen yerler.
#[derive(Default)]
struct Turns {
    before: bool,
    after: bool,
    /// Sayfa sonlarının ayırdığı parçalar: `html` ve düz yazısı.
    pieces: Vec<(String, String)>,
}

/// Belgeyi okur ve `work`e verir.
fn read<T>(
    data: &[u8],
    work: impl FnOnce(&Source) -> Result<T, OfficeError>,
) -> Result<T, OfficeError> {
    let pkg = Package::open(data)?;
    let main = pkg.main_part()?;
    let rels = pkg.rels(&main)?;
    let part = |kind: &str| -> Result<Option<String>, OfficeError> {
        match rels.values().find(|r| r.kind == kind && !r.external) {
            Some(r) => pkg.text(&r.target),
            None => Ok(None),
        }
    };
    let theme = ThemeFonts::load(part("theme")?.as_deref())?;
    let style_text = part("styles")?;
    let style_doc = style_text.as_deref().map(parse).transpose()?;
    let styles = Styles::load(style_doc.as_ref().map(|d| d.root_element()), theme);
    let numbering = part("numbering")?;
    let text = pkg.text(&main)?.ok_or(OfficeError::Decode)?;
    let doc = parse(&text)?;
    let body = doc.root_element().kid("body").ok_or(OfficeError::Decode)?;
    let note_texts = [part("footnotes")?, part("endnotes")?];
    let note_docs = [
        note_texts[0].as_deref().map(parse).transpose()?,
        note_texts[1].as_deref().map(parse).transpose()?,
    ];
    let mut note_rels = [None, None];
    for (i, kind) in ["footnotes", "endnotes"].iter().enumerate() {
        let target = rels.values().find(|r| r.kind == *kind).map(|r| &r.target);
        if let (Some(_), Some(p)) = (&note_docs[i], target) {
            note_rels[i] = Some(pkg.rels(p)?);
        }
    }
    let notes = |i: usize| {
        let d: &roxmltree::Document = note_docs[i].as_ref()?;
        Some((d.root_element(), note_rels[i].as_ref()?))
    };

    let mut nodes = vec![];
    flatten(body, &mut nodes);
    // Bölümleri hangi başlık düzeyi ayırıyor?
    let found: Vec<(usize, String)> = nodes
        .iter()
        .filter(|n| n.local() == "p")
        .map(|n| (n, plain(*n)))
        .filter(|(_, t)| !blank(t))
        .filter_map(|(n, t)| Some((heading_level(&styles, *n)?, t)))
        .collect();
    let top = found.iter().map(|h| h.0).min();
    let mut named = [0usize; 6];
    for (l, t) in &found {
        named[*l] += usize::from(names_chapter(t));
    }
    let loose = (0..6)
        .rev()
        .max_by_key(|l| named[*l])
        .filter(|l| named[*l] > 0)
        .or(top)
        .unwrap_or(0);

    // Word bölümünün nereden başladığı bir sonraki bölümün özelliklerinde yazar.
    let mut page_after = HashSet::new();
    let mut next = body.kid("sectPr");
    for n in nodes.iter().rev() {
        let Some(own) = n.kid("pPr").and_then(|p| p.kid("sectPr")) else {
            continue;
        };
        let kind = next.and_then(|s| s.val("type"));
        if !matches!(kind, Some("continuous" | "nextColumn")) {
            page_after.insert(n.id());
        }
        next = Some(own);
    }

    let size = |k: &str| {
        let s = body.kid("sectPr")?;
        let p = s.kid(if k == "w" { "pgSz" } else { "pgMar" })?;
        twips(p.attr(k))
    };
    let width =
        size("w").unwrap_or(595.0) - size("left").unwrap_or(72.0) - size("right").unwrap_or(72.0);
    work(&Source {
        pkg: &pkg,
        styles: &styles,
        rels: &rels,
        numbering: numbering.as_deref(),
        notes: [notes(0), notes(1)],
        wanted: doc
            .descendants()
            .filter(|n| n.is_element() && n.local() == "hyperlink")
            .filter_map(|n| n.attr("anchor"))
            .map(str::to_owned)
            .collect(),
        text_width: if width > 36.0 { width } else { 451.0 },
        top,
        loose,
        extra: extra_headings(&nodes),
        rtl: right_to_left(&nodes),
        nodes,
        page_after,
    })
}

/// Belgeyi baştan sona gezer; bölümler `layout`a göre ayrılır.
fn walk<'b, 'a>(
    src: &'b Source<'a>,
    layout: ChapterLayout,
    pictures: Pictures,
) -> Result<Book<'b, 'a>, OfficeError> {
    let mut b = Book {
        src,
        layout,
        rtl: src.rtl,
        flow: src.rtl,
        mirrored: false,
        room: src.text_width,
        numbering: Numbering::load(src.numbering, src.styles)?,
        warn: Warnings::default(),
        pictures,
        used: vec![],
        files: vec![String::new()],
        starts: vec![None],
        asides: vec![],
        headings: vec![],
        title: None,
        anchors: HashMap::new(),
        note_count: 0,
        in_note: [false; 2],
        fields: vec![],
        unclosed: unclosed(&src.nodes),
        guess: src.top.is_none() || layout == ChapterLayout::EveryHeading,
        split: src.top.unwrap_or(0),
        gap: false,
        wrote: false,
        cover: None,
    };
    for n in &src.nodes {
        let html = b.block(*n, src.rels, 0)?;
        b.files.last_mut().expect("en az bir dosya").push_str(&html);
    }
    if !b.wrote {
        return Err(OfficeError::Empty);
    }
    Ok(b)
}

pub(crate) fn convert(
    data: &[u8],
    name: &str,
    opts: &EbookOptions,
) -> Result<crate::Ebook, OfficeError> {
    read(data, |src| {
        let mut b = walk(src, opts.chapters, Pictures::default())?;
        src.pkg.budget.report(&mut b.warn);
        let warnings = std::mem::take(&mut b.warn).into_vec();
        let chapters = b.contents().iter().filter(|e| e.chapter).count().max(1);
        Ok(crate::Ebook {
            epub: b.pack(data, name, opts)?,
            chapters,
            warnings,
        })
    })
}

/// Belgede yazan dil, kitaba yazılabilecek biçimde. Önce varsayılan paragraf biçemine bakılır: belge
/// geneli çoğu zaman şablonun dilidir. Word'ün "dil yok" yazışları (`x-none`, `zxx`) dil değildir;
/// `es-ES_tradnl` gibi eski kodların kuyruğu atılır.
fn language(styles: &Styles) -> Option<String> {
    styles
        .default_para
        .as_deref()
        .and_then(|s| styles.paragraph(s).1.lang)
        .or_else(|| styles.run.lang.clone())
        .and_then(|l| language_code(l.split('_').next()?))
        .filter(|l| !matches!(l.as_str(), "zxx" | "mul" | "mis"))
}

/// Yazının çoğu sağdan sola mı (Arapça, İbranice, Farsça …)? Dil etiketine bakılmaz: Word oraya çoğu
/// zaman şablonun dilini yazar.
fn right_to_left(nodes: &[Node]) -> bool {
    let balance: i64 = nodes
        .iter()
        .flat_map(|n| n.descendants())
        .filter(|n| n.is_element() && n.local() == "t")
        .filter_map(|n| n.text())
        .flat_map(str::chars)
        .filter(|c| c.is_alphabetic())
        .map(|c| if is_rtl(c) { 1 } else { -1 })
        .sum();
    balance > 0
}

/// Paragrafın görünen düz yazısı (alan kodları ve silinmiş yazı hariç).
fn plain(p: Node) -> String {
    p.descendants()
        .filter(|n| n.is_element() && n.local() == "t")
        .filter_map(|n| n.text())
        .collect()
}

/// Başlık düzeyi, 0'dan. "Title" biçemi kitabın adıdır, bölüm değildir.
fn heading_level(styles: &Styles, p: Node) -> Option<usize> {
    let ppr = p.kid("pPr")?;
    let own = ParaProps::read(Some(ppr)).outline;
    own.or_else(|| styles.paragraph(ppr.val("pStyle")?).0.outline)
        .filter(|l| *l < 6)
}

fn is_title(p: Node) -> bool {
    p.kid("pPr")
        .and_then(|p| p.val("pStyle"))
        .is_some_and(|s| matches!(s, "Title" | "KonuBal" | "KonuBasl"))
}

/// "Bölüm 3", "3. BÖLÜM: Kaçış", "Chapter One", "Önsöz".
fn looks_like_chapter(line: &str) -> bool {
    let t = bare_line(line);
    if t.is_empty() || t.chars().count() > 70 {
        return false;
    }
    // Türkçe büyük harfler: `I` → `ı`, `İ` → `i`.
    let low: String = t.replace('İ', "i").replace('I', "ı").to_lowercase();
    let low = low.replace('ı', "i");
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let number = |w: &str| {
        w.chars().all(|c| c.is_ascii_digit())
            || w.chars().all(|c| "ivxlc".contains(c))
            || matches!(
                w,
                "bir"
                    | "iki"
                    | "üç"
                    | "dört"
                    | "beş"
                    | "alti"
                    | "yedi"
                    | "sekiz"
                    | "dokuz"
                    | "on"
                    | "ilk"
                    | "birinci"
                    | "ikinci"
                    | "üçüncü"
                    | "dördüncü"
                    | "beşinci"
                    | "son"
                    | "final"
                    | "one"
                    | "two"
                    | "three"
                    | "four"
                    | "five"
                    | "six"
                    | "seven"
                    | "eight"
                    | "nine"
                    | "ten"
            )
    };
    let unit = |w: &str| matches!(w, "bölüm" | "kisim" | "chapter" | "part");
    // Nokta ya da ünlemle biten satır cümledir ("Bölüm 3 çok güzeldi.").
    let sentence = t.ends_with(['.', ',', '!', '?', ';', '…']) && words.len() > 3;
    match words.as_slice() {
        [a, b, ..] if (unit(a) && number(b) || number(a) && unit(b)) && !sentence => true,
        [a, ..]
            if matches!(
                *a,
                "prolog" | "prologue" | "epilog" | "epilogue" | "önsöz" | "sonsöz"
            ) =>
        {
            words.len() == 1 || t.contains([':', '-', '–', '—'])
        }
        [a] => matches!(*a, "giriş" | "final" | "tanitim"),
        _ => false,
    }
}

/// Başlık biçimi olmayan belgede (ör. siteden yapıştırılmış hikâye) bölüm adına benzeyen satır:
/// [`looks_like_chapter`] ve yazıyla sayılar ("Altıncı Bölüm", "Yirmi Üçüncü Bölüm", "Chapter
/// Twenty-One").
fn names_chapter(line: &str) -> bool {
    let t = bare_line(line);
    if t.chars().count() > 70 {
        return false;
    }
    let low = fold(t);
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let numbers = |w: &[&str]| w.iter().take_while(|w| counts(w)).count();
    let unit =
        |w: Option<&&str>| w.is_some_and(|w| matches!(*w, "bölüm" | "kisim" | "chapter" | "part"));
    let (before, after) = (numbers(&words), numbers(words.get(1..).unwrap_or_default()));
    let named = before > 0 && unit(words.get(before)) || unit(words.first()) && after > 0;
    let sentence = t.ends_with(['.', ',', '!', '?', ';', '…']) && words.len() > before + after + 2;
    named && !sentence || looks_like_chapter(line)
}

/// Yazıyla sayı ya da sıra sayısı mı ("yirmi", "altinci", "eleven", "third")?
fn counts(w: &str) -> bool {
    const TURKISH: &[&str] = &[
        "bir", "iki", "üç", "dört", "beş", "alti", "yedi", "sekiz", "dokuz", "on", "yirmi", "otuz",
        "kirk", "elli", "altmiş", "yetmiş", "seksen", "doksan", "yüz",
    ];
    const ENGLISH: &[&str] = &[
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
        "thirty",
        "forty",
        "fifty",
        "sixty",
        "seventy",
        "eighty",
        "ninety",
        "hundred",
        "first",
        "second",
        "third",
        "fifth",
        "eighth",
        "ninth",
        "twelfth",
        "twentieth",
        "thirtieth",
        "fortieth",
        "fiftieth",
    ];
    // birinci, ikinci, altıncı, dördüncü …
    let mut stems = ["inci", "nci", "uncu", "ncu", "üncü", "ncü"]
        .iter()
        .filter_map(|e| Some(w.strip_suffix(e)?.replace("dörd", "dört")));
    w.bytes().all(|b| b.is_ascii_digit())
        || TURKISH.contains(&w)
        || stems.any(|s| TURKISH.contains(&s.as_str()))
        || ENGLISH.contains(&w)
        || w.strip_suffix("th").is_some_and(|s| ENGLISH.contains(&s))
}

/// Süslerinden arınmış satır ("~ Bölüm 3 ~").
fn bare_line(line: &str) -> &str {
    line.trim()
        .trim_matches(['*', '~', '-', '–', '—', '=', '_', ' '])
}

/// Yalnız "bütün başlıklar" istenince bölüm sayılanlar: 1'den başlayıp sırayla giden, tek başına
/// duran numaralar ("1", "2." ya da "I", "II") ve bölüm adı için kullanılmış "Konu Başlığı" biçemi.
fn extra_headings(nodes: &[Node]) -> HashSet<NodeId> {
    let lines = || nodes.iter().filter(|n| n.local() == "p");
    let mut out = HashSet::new();
    for roman in [false, true] {
        let mut row = vec![];
        for n in lines() {
            let t = plain(*n).replace(unseen, "");
            let t = bare_line(&t).trim_end_matches(['.', ')']);
            let want = row.len() as i64 + 1;
            if t == super::style::ordinal(want, if roman { "upperRoman" } else { "decimal" }) {
                row.push(n.id());
            }
        }
        if row.len() > 1 {
            out.extend(row);
        }
    }
    // Tek "Konu Başlığı" kitabın adıdır.
    let titles: Vec<&Node> = lines()
        .filter(|n| is_title(**n) && !blank(&plain(**n)))
        .collect();
    let first = titles.len() < 3 && !titles.first().is_some_and(|n| names_chapter(&plain(**n)));
    out.extend(titles.iter().skip(usize::from(first)).map(|n| n.id()));
    out
}

fn escape(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(' '),
            // XML'de yeri olmayan karakterler.
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

impl Book<'_, '_> {
    fn block(
        &mut self,
        n: Node,
        rels: &HashMap<String, Rel>,
        depth: usize,
    ) -> Result<String, OfficeError> {
        if depth > MAX_DEPTH {
            return Err(OfficeError::Decode);
        }
        let top = depth == 0;
        if n.local() == "tbl" {
            let html = self.table(n, rels, depth)?;
            if top && !html.is_empty() {
                let first = n
                    .descendants()
                    .filter(|p| p.is_element() && p.local() == "p")
                    .map(plain)
                    .find(|t| !t.trim().is_empty());
                self.starts_with(&first.unwrap_or_default());
            }
            return Ok(html);
        }
        let styles = self.src.styles;
        let ppr = n.kid("pPr");
        let style_id = ppr
            .and_then(|p| p.val("pStyle"))
            .map(str::to_owned)
            .or_else(|| styles.default_para.clone());
        let style = style_id
            .as_deref()
            .map(|s| styles.paragraph(s))
            .unwrap_or_default();
        let direct = ParaProps::read(ppr);
        let mut pp = styles.para.clone();
        pp.over(&style.0);
        pp.over(&direct);
        let mut base = styles.run.clone();
        base.over(&style.1);

        let every = self.layout == ChapterLayout::EveryHeading;
        let extra = top && every && self.src.extra.contains(&n.id());
        let title = top && !extra && is_title(n) && self.title.is_none();
        let mut heading = heading_level(styles, n).filter(|_| top);
        let guess = top && self.guess && !title;
        if heading.is_none() && (extra || guess && names_chapter(&plain(n))) {
            heading = Some(self.src.loose);
        }
        // Başlığın kalınlığı biçeminden gelir; ayrıca işaretlenmez.
        let mut shown = base.clone();
        if heading.is_some() || title {
            shown.bold = Some(true);
        }
        let mut p = self.paragraph(n, &base, &shown, rels, depth)?;
        let auto = self.layout == ChapterLayout::Auto;
        let mut turn = if auto || !top {
            // Otomatik bölmede paragrafın içindeki sayfa sonu paragrafın sonuna sayılır.
            Turns {
                after: top && !p.breaks.is_empty(),
                ..Turns::default()
            }
        } else {
            p.turns()
        };
        turn.before |= top && pp.break_before == Some(true);
        turn.after |= top && !auto && self.src.page_after.contains(&n.id());

        let number = direct
            .num_id
            .clone()
            .or(style.0.num_id)
            .filter(|i| i != "0");
        let level = direct.level.or(style.0.level).unwrap_or(0).min(8);
        // Madde imi bölümün adına girmez, numara girer.
        let mut bullet = false;
        let label = number
            .and_then(|i| {
                let text = self.numbering.next(&i, level)?;
                let own = self.numbering.level(&i, level)?;
                bullet = own.format == "bullet";
                // Word madde imini Symbol ya da Wingdings yazı tipinin özel koduyla saklar; telefonda o
                // yazı tipi yoktur, imin yerinde boş kutu görünür.
                Some(symbols(&text, &own.run).0)
            })
            .unwrap_or_default();
        let bidi = pp.bidi == Some(true);
        let dir = self.direction(bidi, &p.text);

        let empty = p.html.trim().is_empty();
        let mut out = String::new();
        if empty {
            // Boş satır sahne arasıdır: sonraki paragrafın üstü açılır.
            self.gap |= p.after.is_empty();
            turn.after |= turn.before && !auto;
        } else if let Some(l) = heading.filter(|_| !blank(&p.text)) {
            let own = p.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let words = if label.is_empty() || bullet {
                own
            } else {
                format!("{} {own}", label.trim())
            };
            let opens = match self.layout {
                ChapterLayout::Auto => l <= self.split || turn.before,
                ChapterLayout::TopHeading => l <= self.split,
                ChapterLayout::EveryHeading => true,
                ChapterLayout::PageBreaks => turn.before,
                ChapterLayout::Single => false,
            };
            if opens {
                self.next_file();
            }
            self.starts_with(&words);
            let id = format!("h{}", self.headings.len());
            let mark = if label.is_empty() {
                String::new()
            } else {
                escape(label.trim()) + " "
            };
            let _ = writeln!(
                out,
                "<h{0} id=\"{id}\"{dir}>{mark}{1}</h{0}>",
                l + 1,
                p.html.trim()
            );
            self.headings.push(Heading {
                level: l,
                text: words,
                file: self.files.len() - 1,
                id,
            });
            self.gap = false;
            self.wrote = true;
        } else {
            if turn.before {
                self.turn_page(&mut out);
            }
            self.wrote = true;
            if title {
                self.title = Some(p.text.split_whitespace().collect::<Vec<_>>().join(" "))
                    .filter(|t| !blank(t));
            }
            // Satır sağdan mı başlıyor?
            let right = bidi || self.flow && dir.is_empty();
            let kind = match pp.align.as_deref() {
                Some("center") => "c".to_owned(),
                Some("right" | "end") if bidi && right => "e".to_owned(),
                Some("right" | "end") => "r".to_owned(),
                _ if !label.is_empty() && right => format!("m{}", level.min(3)),
                _ if !label.is_empty() => format!("l{}", level.min(3)),
                _ if pp.first.is_some_and(|f| f > 1.0) => "i".to_owned(),
                _ => String::new(),
            };
            self.mirrored |= kind == "e" || kind.starts_with('m');
            let class = |gap: bool| match (kind.as_str(), gap) {
                ("", false) => String::new(),
                ("", true) => " class=\"gap\"".to_owned(),
                (k, false) => format!(" class=\"{k}\""),
                (k, true) => format!(" class=\"{k} gap\""),
            };
            let mark = if label.is_empty() {
                String::new()
            } else {
                escape(&label) + "\u{a0}"
            };
            let gap = std::mem::take(&mut self.gap);
            if title {
                self.starts_with(&p.text);
                let _ = writeln!(out, "<h1 class=\"t\"{dir}>{}</h1>", p.html.trim());
            } else {
                let whole = (std::mem::take(&mut p.html), std::mem::take(&mut p.text));
                let mut pieces = std::mem::take(&mut turn.pieces).into_iter();
                let first = pieces.next().unwrap_or(whole);
                let number = label.trim();
                if number.contains(char::is_alphanumeric) && !bullet {
                    self.starts_with(&format!("{number} {}", first.1));
                } else {
                    self.starts_with(&first.1);
                }
                let _ = writeln!(out, "<p{}{dir}>{mark}{}</p>", class(gap), first.0);
                for (html, text) in pieces {
                    self.turn_page(&mut out);
                    self.starts_with(&text);
                    let gap = std::mem::take(&mut self.gap);
                    let _ = writeln!(out, "<p{}{dir}>{html}</p>", class(gap));
                }
            }
        }
        out += &std::mem::take(&mut p.after);
        if turn.after {
            self.turn_page(&mut out);
        }
        Ok(out)
    }

    /// Paragrafın yönü. Sağdan sola akan yerde öyle işaretlenmemiş, içinde o yazıdan harf de olmayan
    /// satır (İngilizce bir söz) soldan sağa kalır.
    fn direction(&self, bidi: bool, text: &str) -> &'static str {
        if bidi {
            " dir=\"rtl\""
        } else if self.flow && text.contains(char::is_alphabetic) && !text.contains(is_rtl) {
            " dir=\"ltr\""
        } else {
            ""
        }
    }

    /// Word'de yeni sayfaya geçilen yer: yeni dosya, yalnız başlıklardan bölünen kitapta boşluk.
    fn turn_page(&mut self, out: &mut String) {
        if matches!(self.layout, ChapterLayout::Auto | ChapterLayout::PageBreaks) {
            self.files
                .last_mut()
                .expect("en az bir dosya")
                .push_str(out);
            out.clear();
            self.next_file();
        } else {
            self.gap = true;
        }
    }

    /// Yeni bölüm dosyası; şimdiki hâlâ boşsa açılmaz.
    fn next_file(&mut self) {
        self.gap = false;
        if self.files.last().is_some_and(|f| !f.is_empty()) && self.files.len() < 5000 {
            self.files.push(String::new());
            self.starts.push(None);
        }
    }

    /// Dosyanın ilk yazısını tutar; süs satırı ("***") ad olmaz.
    fn starts_with(&mut self, text: &str) {
        let first = self.starts.last_mut().expect("dosyayla birlikte açılır");
        if first.is_none() && text.contains(char::is_alphanumeric) {
            *first = Some(shorten(text));
        }
    }

    /// İçindekiler. Boşsa kitap tek parçadır.
    fn contents(&self) -> Vec<Entry> {
        let deepest = match self.layout {
            // Bölümler ve bir alt düzey.
            ChapterLayout::Auto => self.split + 1,
            ChapterLayout::TopHeading => self.split,
            ChapterLayout::EveryHeading => usize::MAX,
            ChapterLayout::Single => return vec![],
            ChapterLayout::PageBreaks => {
                let list: Vec<Entry> = (0..)
                    .zip(&self.starts)
                    .filter_map(|(i, t)| {
                        Some(Entry {
                            level: 0,
                            text: t.clone()?,
                            link: file(i),
                            chapter: true,
                        })
                    })
                    .collect();
                return if list.len() < 2 { vec![] } else { list };
            }
        };
        self.headings
            .iter()
            .filter(|h| h.level <= deepest)
            .map(|h| Entry {
                // Yalnız simgeden oluşan başlık `split`ten üstte kalabilir.
                level: h.level.max(self.split),
                text: h.text.clone(),
                link: format!("{}#{}", file(h.file), h.id),
                chapter: h.level <= self.split || self.layout == ChapterLayout::EveryHeading,
            })
            .collect()
    }

    fn paragraph(
        &mut self,
        n: Node,
        base: &RunProps,
        shown: &RunProps,
        rels: &HashMap<String, Rel>,
        depth: usize,
    ) -> Result<Paragraph, OfficeError> {
        let mut p = Paragraph::default();
        self.inline(n, base, shown, rels, depth, &mut p)?;
        Ok(p)
    }

    fn inline(
        &mut self,
        n: Node,
        base: &RunProps,
        shown: &RunProps,
        rels: &HashMap<String, Rel>,
        depth: usize,
        out: &mut Paragraph,
    ) -> Result<(), OfficeError> {
        if depth > MAX_DEPTH {
            return Err(OfficeError::Decode);
        }
        for c in n.children().filter(Node::is_element) {
            match c.local() {
                "r" => self.run(c, base, shown, rels, depth, out)?,
                "ins" | "smartTag" | "customXml" | "moveTo" | "dir" | "bdo" | "sdtContent"
                | "fldSimple" => {
                    self.inline(c, base, shown, rels, depth + 1, out)?;
                }
                "sdt" => {
                    if let Some(x) = c.kid("sdtContent") {
                        self.inline(x, base, shown, rels, depth + 1, out)?;
                    }
                }
                "del" | "moveFrom" => self.warn.add(Warning::TrackedChanges),
                "hyperlink" => {
                    let to = c
                        .attr("id")
                        .and_then(|i| rels.get(i))
                        .filter(|r| r.external)
                        .and_then(|r| web_link(&r.target))
                        .and_then(|u| {
                            // Word adresin `#` sonrasını ayrı saklar.
                            address(&match c.attr("anchor") {
                                Some(a) if !u.contains('#') => format!("{u}#{a}"),
                                _ => u,
                            })
                        })
                        .map(|u| escape(&u))
                        .or_else(|| {
                            let a = c.attr("anchor")?;
                            Some(format!("{MARK}{}{MARK}", hex(a)))
                        });
                    let from = out.here();
                    out.fence = from.0;
                    self.inline(c, base, shown, rels, depth + 1, out)?;
                    if let Some(u) = to.filter(|_| out.html.len() > from.0) {
                        let inner = out.html.split_off(from.0);
                        link(&mut out.html, &u, &inner);
                        out.hoist(from);
                    }
                    out.fence = out.html.len();
                }
                "oMath" | "oMathPara" => {
                    self.warn.add(Warning::Equation);
                    let t: String = plain(c);
                    out.html += &escape(&t);
                    out.text += &t;
                }
                "bookmarkStart" => {
                    if let Some(name) = c.attr("name").filter(|n| self.src.wanted.contains(*n)) {
                        if !self.anchors.contains_key(name) {
                            let id = format!("b{}", self.anchors.len());
                            let _ = write!(out.html, "<span id=\"{id}\"></span>");
                            // Dosya numarası, paragraf yazıldıktan sonra kimlikten bulunur.
                            self.anchors.insert(name.to_owned(), (usize::MAX, id));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn run(
        &mut self,
        n: Node,
        base: &RunProps,
        shown: &RunProps,
        rels: &HashMap<String, Rel>,
        depth: usize,
        out: &mut Paragraph,
    ) -> Result<(), OfficeError> {
        if depth > MAX_DEPTH {
            return Err(OfficeError::Decode);
        }
        let rpr = n.kid("rPr");
        let mut r = base.clone();
        if let Some(id) = rpr.and_then(|p| p.val("rStyle")) {
            r.over(&self.src.styles.character(id));
        }
        r.over(&RunProps::read(rpr, &self.src.styles.theme));
        let mut buf = String::new();
        for c in n.children().filter(Node::is_element) {
            match c.local() {
                "fldChar" => {
                    self.put(&mut buf, &r, shown, out);
                    match c.attr("fldCharType") {
                        Some("begin") if self.fields.len() < 64 => {
                            self.fields.push(Field {
                                code: String::new(),
                                result: self.unclosed.contains(&c.id()),
                            });
                        }
                        Some("separate") => {
                            if let Some(f) = self.fields.last_mut() {
                                f.result = true;
                            }
                        }
                        Some("end") => {
                            self.fields.pop();
                        }
                        _ => {}
                    }
                    continue;
                }
                "instrText" => {
                    if let Some(f) = self.fields.last_mut().filter(|f| !f.result) {
                        f.code += c.text().unwrap_or("");
                    }
                    continue;
                }
                _ => {}
            }
            // Sayfa numaraları ve Word'ün içindekiler tablosu e-kitapta anlamsızdır; içindekiler
            // yeniden kurulur.
            let skip = self.fields.iter().any(|f| {
                let word = f
                    .code
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_uppercase();
                !f.result
                    || matches!(
                        word.as_str(),
                        "TOC" | "PAGE" | "PAGEREF" | "NUMPAGES" | "SECTIONPAGES"
                    )
            });
            if skip {
                continue;
            }
            if r.vanish == Some(true) {
                if matches!(c.local(), "t" | "drawing" | "pict") {
                    self.warn.add(Warning::HiddenContent);
                }
                continue;
            }
            match c.local() {
                "t" => {
                    let t = c.text().unwrap_or("");
                    let keep = c.attr("space") == Some("preserve");
                    buf += if keep {
                        t
                    } else {
                        t.trim_matches([' ', '\n', '\r', '\t'])
                    };
                }
                "tab" | "ptab" => buf.push('\t'),
                "noBreakHyphen" => buf.push('\u{2011}'),
                "softHyphen" => buf.push('\u{ad}'),
                "br" if matches!(c.attr("type"), Some("page")) => {
                    if self.layout != ChapterLayout::Auto {
                        // Paragraf tam burada bölünebilsin.
                        self.put(&mut buf, &r, shown, out);
                        out.fence = out.html.len();
                    }
                    out.breaks.push(out.here());
                }
                "br" | "cr" => {
                    self.put(&mut buf, &r, shown, out);
                    if !out.html.trim().is_empty() {
                        out.html += "<br/>";
                        out.text.push(' ');
                    }
                }
                "sym" => {
                    let ch = c
                        .attr("char")
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .and_then(char::from_u32);
                    if let Some(ch) = ch {
                        // Ayrı yazılır: bir kez çevrilen simge, çevresindeki yazıyla yine çevrilmesin.
                        self.put(&mut buf, &r, shown, out);
                        let mut s = r.clone();
                        s.font = c.attr("font").map(str::to_owned).or(s.font);
                        buf.push(ch);
                        self.put(&mut buf, &s, shown, out);
                    }
                }
                "ruby" => {
                    self.put(&mut buf, &r, shown, out);
                    // Yazı ve üstündeki okunuşu.
                    let from = out.here();
                    out.fence = from.0;
                    if let Some(b) = c.kid("rubyBase") {
                        self.inline(b, base, shown, rels, depth + 1, out)?;
                    }
                    let read = c.kid("rt").map(plain).unwrap_or_default();
                    let inner = out.html.split_off(from.0);
                    let _ = write!(out.html, "<ruby>{inner}<rt>{}</rt></ruby>", escape(&read));
                    out.hoist(from);
                    out.fence = out.html.len();
                }
                "drawing" | "pict" | "object" => {
                    self.put(&mut buf, &r, shown, out);
                    if c.local() == "object" {
                        self.warn.add(Warning::EmbeddedObject);
                    }
                    self.drawing(c, rels, depth, out)?;
                }
                "AlternateContent" => {
                    self.put(&mut buf, &r, shown, out);
                    if let Some(x) = c.kid("Choice").or_else(|| c.kid("Fallback")) {
                        for d in x.children().filter(Node::is_element) {
                            self.drawing(d, rels, depth, out)?;
                        }
                    }
                }
                "footnoteReference" | "endnoteReference" => {
                    self.put(&mut buf, &r, shown, out);
                    if let Some(id) = c.attr("id") {
                        self.note(usize::from(c.local() == "endnoteReference"), id, depth, out)?;
                    }
                }
                "commentReference" => self.warn.add(Warning::Comments),
                "delText" => self.warn.add(Warning::TrackedChanges),
                _ => {}
            }
        }
        self.put(&mut buf, &r, shown, out);
        Ok(())
    }

    /// Biriken yazıyı vurgularıyla ekler. Yalnız paragrafın genelinden farklı olan vurgulanır.
    fn put(&mut self, buf: &mut String, r: &RunProps, shown: &RunProps, out: &mut Paragraph) {
        if buf.is_empty() {
            return;
        }
        if lost(buf, r) {
            self.warn.add(Warning::MissingLetters);
        }
        let (mut t, r) = symbols(&std::mem::take(buf), r);
        if r.caps == Some(true) {
            let turkish = r.lang.as_deref().is_some_and(|l| l.starts_with("tr"));
            t = if turkish { t.replace('i', "İ") } else { t }.to_uppercase();
        }
        out.text += &t;
        let blank = t.trim().is_empty();
        let mut h = escape(&t);
        let on = |a: Option<bool>| a == Some(true);
        if !blank {
            if r.small_caps == Some(true) {
                h = format!("<span class=\"sc\">{h}</span>");
            }
            if on(r.strike) {
                h = format!("<s>{h}</s>");
            }
            if on(r.underline) {
                h = format!("<u>{h}</u>");
            }
            match r.vert.as_deref() {
                Some("superscript") => h = format!("<sup>{h}</sup>"),
                Some("subscript") => h = format!("<sub>{h}</sub>"),
                _ => {}
            }
            if on(r.italic) {
                h = format!("<em>{h}</em>");
            }
            if on(r.bold) && !on(shown.bold) {
                h = format!("<strong>{h}</strong>");
            }
        }
        // Aynı vurgu parça parça yazılmışsa birleştirilir.
        for tag in ["strong", "em", "u"] {
            let (close, open) = (format!("</{tag}>"), format!("<{tag}>"));
            if h.starts_with(&open)
                && out.html.ends_with(&close)
                && out.html.len() - close.len() > out.fence
            {
                out.html.truncate(out.html.len() - close.len());
                h = h[open.len()..].to_owned();
                break;
            }
        }
        out.html += &h;
    }

    /// Resimler satır içine, metin kutularının yazısı paragraftan sonraya.
    fn drawing(
        &mut self,
        n: Node,
        rels: &HashMap<String, Rel>,
        depth: usize,
        out: &mut Paragraph,
    ) -> Result<(), OfficeError> {
        let mut boxes = vec![];
        let mut stack = vec![n];
        let mut width = n.find("extent").and_then(|e| emu(e.attr("cx")));
        let alt = n
            .find("docPr")
            .and_then(|d| d.attr("descr"))
            // Word açıklama yerine dosya yolu da yazar; o geçmez.
            .filter(|d| !d.contains(['\\', '/']) && d.chars().count() < 1000)
            .unwrap_or("")
            .to_owned();
        while let Some(x) = stack.pop() {
            match x.local() {
                "txbxContent" => {
                    boxes.push(x);
                    continue;
                }
                "chart" => self.warn.add(Warning::Chart),
                "relIds" => self.warn.add(Warning::Diagram),
                "blip" | "imagedata" => {
                    let id = x.attr("embed").or_else(|| {
                        if x.local() == "imagedata" {
                            x.attr("id")
                        } else {
                            None
                        }
                    });
                    let rel = id.and_then(|i| rels.get(i));
                    match rel {
                        Some(r) if !r.external => {
                            let target = r.target.clone();
                            self.image(&target, width.take(), &alt, out)?;
                        }
                        _ => self.warn.add(Warning::ExternalImage),
                    }
                }
                _ => {}
            }
            // Yedek (Fallback) içerik aynı şeyin eski biçimidir; iki kez yazılmaz.
            let kids: Vec<Node> = x
                .children()
                .filter(|c| {
                    c.is_element() && !(c.local() == "Fallback" && x.kid("Choice").is_some())
                })
                .collect();
            stack.extend(kids.into_iter().rev());
        }
        for b in boxes {
            self.warn.add(Warning::TextBox);
            let mut nodes = vec![];
            flatten(b, &mut nodes);
            let own = std::mem::replace(&mut self.unclosed, unclosed(&nodes));
            let fields = std::mem::take(&mut self.fields);
            for p in nodes {
                let h = self.block(p, rels, depth + 1)?;
                out.after += &h;
            }
            (self.fields, self.unclosed) = (fields, own);
        }
        Ok(())
    }

    fn image(
        &mut self,
        target: &str,
        width: Option<f64>,
        alt: &str,
        out: &mut Paragraph,
    ) -> Result<(), OfficeError> {
        let first = !self.wrote && out.text.trim().is_empty() && self.cover.is_none();
        if self.pictures.peek && !first && self.pictures.opens(self.src.pkg, target)? {
            out.html += "<img/>";
            return Ok(());
        }
        let Pictures { images, names, .. } = &mut self.pictures;
        let Some(mut name) = load_image(self.src.pkg, target, images, names)? else {
            self.warn.add(Warning::UnsupportedImage);
            return Ok(());
        };
        // Her okuyucunun açtığı biçimler; WebP PNG'ye çevrilir.
        if name.ends_with(".webp") {
            let to = name.replace(".webp", ".png");
            if !images.contains_key(&to) {
                let png = images.get(&name).and_then(|b| {
                    let mut o = Cursor::new(vec![]);
                    image::load_from_memory(b.as_slice())
                        .ok()?
                        .write_to(&mut o, image::ImageFormat::Png)
                        .ok()?;
                    Some(o.into_inner())
                });
                let Some(png) = png else { return Ok(()) };
                images.insert(to.clone(), typst::foundations::Bytes::new(png));
            }
            name = to;
        }
        if !self.used.contains(&name) {
            self.used.push(name.clone());
        }
        if first {
            self.cover = Some(name.clone());
        }
        // Sayfadaki (tabloda hücresindeki) payı kadar yer tutar; küçük simge dev gibi görünmez.
        let pct = width.map_or(100.0, |w| (w / self.room * 100.0).clamp(1.0, 100.0));
        let _ = write!(
            out.html,
            "<img src=\"img/{name}\" alt=\"{}\" style=\"width:{pct:.0}%\"/>",
            escape(alt)
        );
        Ok(())
    }

    fn note(
        &mut self,
        kind: usize,
        id: &str,
        depth: usize,
        out: &mut Paragraph,
    ) -> Result<(), OfficeError> {
        // Kendini gösteren not sonsuza kadar açılmaz.
        let Some((root, rels)) = self.src.notes[kind].filter(|_| !self.in_note[kind]) else {
            return Ok(());
        };
        self.in_note[kind] = true;
        // Not, içinde geçtiği tabloya değil sayfanın sonuna yazılır.
        let flow = std::mem::replace(&mut self.flow, self.rtl);
        let room = std::mem::replace(&mut self.room, self.src.text_width);
        let found = root
            .children()
            .find(|n| n.is_element() && n.attr("id") == Some(id));
        let mut body = String::new();
        let mut result = Ok(());
        if let Some(n) = found {
            let mut nodes = vec![];
            flatten(n, &mut nodes);
            let own = std::mem::replace(&mut self.unclosed, unclosed(&nodes));
            let fields = std::mem::take(&mut self.fields);
            for p in nodes {
                match self.block(p, rels, depth + 1) {
                    Ok(h) => body += &h,
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            (self.fields, self.unclosed) = (fields, own);
        }
        self.in_note[kind] = false;
        (self.flow, self.room) = (flow, room);
        result?;
        if found.is_some() {
            self.note_count += 1;
            let k = self.note_count;
            let _ = write!(out.html, "<a epub:type=\"noteref\" role=\"doc-noteref\" id=\"r{k}\" href=\"#n{k}\"><sup>{k}</sup></a>");
            let back = format!("<a role=\"doc-backlink\" href=\"#r{k}\">{k}.</a> ");
            // Numara ilk paragrafın başına yazılır; tabloyla başlayan notta tablonun önüne.
            let body = if body.starts_with("<p") || body.starts_with("<h") {
                let at = body.find('>').map_or(0, |i| i + 1);
                format!("{}{back}{}", &body[..at], &body[at..])
            } else {
                format!("<p>{back}</p>{body}")
            };
            self.asides.push(Aside {
                file: self.files.len() - 1,
                id: k,
                html: format!(
                    "<aside epub:type=\"footnote\" role=\"doc-footnote\" id=\"n{k}\">{body}</aside>\n"
                ),
            });
        }
        Ok(())
    }

    fn table(
        &mut self,
        t: Node,
        rels: &HashMap<String, Rel>,
        depth: usize,
    ) -> Result<String, OfficeError> {
        let rows = read_rows(t);
        // Sütunları sağdan başlayan tablo.
        let mirrored = t
            .kid("tblPr")
            .is_some_and(|p| p.flag("bidiVisual") == Some(true));
        let flow = std::mem::replace(&mut self.flow, mirrored);
        let dir = match (flow, mirrored) {
            (_, true) => " dir=\"rtl\"",
            (true, false) => " dir=\"ltr\"",
            _ => "",
        };
        let room = self.room;
        let columns = columns(t, &rows);
        let mut body = String::new();
        let mut any = false;
        for (y, r) in rows.iter().enumerate() {
            let mut line = String::new();
            for c in &r.cells {
                if c.merge == Some(false) {
                    continue;
                }
                let tall = if c.merge == Some(true) {
                    1 + rows[y + 1..]
                        .iter()
                        .take_while(|r| {
                            r.cells.iter().any(|d| d.x == c.x && d.merge == Some(false))
                        })
                        .count()
                } else {
                    1
                };
                let mut nodes = vec![];
                flatten(c.node, &mut nodes);
                let mut html = String::new();
                if let Some(own) = columns.get(c.x..c.x + c.span) {
                    self.room = (own.iter().sum::<f64>() - CELL_PADDING).max(1.0);
                }
                for n in nodes {
                    html += &self.block(n, rels, depth + 1)?;
                }
                self.room = room;
                self.gap = false;
                let tag = if r.header { "th" } else { "td" };
                let _ = write!(line, "<{tag}");
                if c.span > 1 {
                    let _ = write!(line, " colspan=\"{}\"", c.span);
                }
                if tall > 1 {
                    let _ = write!(line, " rowspan=\"{tall}\"");
                }
                let _ = write!(line, ">{html}</{tag}>");
            }
            if !line.is_empty() {
                any = true;
                let _ = writeln!(body, "<tr>{line}</tr>");
            }
        }
        self.flow = flow;
        if !any {
            return Ok(String::new());
        }
        let mut out = format!("<table{dir}");
        if too_wide(&rows) {
            out += " class=\"w\"";
        }
        if columns.is_empty() || !body.contains("<img") {
            out += ">\n";
        } else {
            // Resmin payı hücresinindir; hücre de Word'deki genişliğini almalı, yoksa resim pul kadar
            // kalır. Tablonun genişliği yazılmazsa MuPDF sütunları yok sayar.
            let total: f64 = columns.iter().sum();
            let share = (total / room * 100.0).clamp(NARROWEST, 100.0);
            let _ = write!(out, " style=\"width:{share:.0}%\">\n<colgroup>");
            for w in &columns {
                let share = (w / total * 100.0).max(1.0);
                let _ = write!(out, "<col style=\"width:{share:.0}%\"/>");
            }
            out += "</colgroup>\n";
        }
        out += &body;
        out += "</table>\n";
        Ok(out)
    }

    fn pack(
        mut self,
        data: &[u8],
        name: &str,
        opts: &EbookOptions,
    ) -> Result<Vec<u8>, OfficeError> {
        let asked = opts.language.as_deref().and_then(language_code);
        let lang = asked.unwrap_or_else(|| suggest::language(self.src));
        let [contents, cover_word, start] = words(&lang);
        let dir = if self.rtl { " dir=\"rtl\"" } else { "" };
        let author = opts.author.as_deref().and_then(|a| line(a, 300));
        let jacket = opts.cover.as_deref().map(Jacket::read).transpose()?;

        // Boş kalan son dosya atılır.
        while self.files.len() > 1 && self.files.last().is_some_and(String::is_empty) {
            self.files.pop();
            self.starts.pop();
        }
        // Dipnot, gösterildiği dosyanın sonuna gider. Bölüm adındaki not, bölümün dosyası açılmadan
        // okunur; dosyası bu yüzden göstergesinden aranır. Not içindeki notun göstergesi, kendisinden
        // sonra biten öteki nottadır.
        let mut places = vec![0; self.asides.len()];
        for (i, a) in self.asides.iter().enumerate().rev() {
            let mark = format!("id=\"r{}\"", a.id);
            places[i] = (a.file..self.files.len())
                .find(|f| self.files[*f].contains(&mark))
                .or_else(|| {
                    let outer = (i + 1..self.asides.len())
                        .find(|j| self.asides[*j].html.contains(&mark))?;
                    Some(places[outer])
                })
                .unwrap_or(a.file);
        }
        for (a, place) in self.asides.iter().zip(places) {
            if let Some(f) = self.files.get_mut(place) {
                f.push_str(&a.html);
            }
        }
        for at in self.anchors.values_mut() {
            let id = format!("id=\"{}\"", at.1);
            at.0 = self
                .files
                .iter()
                .position(|f| f.contains(&id))
                .unwrap_or(usize::MAX);
        }
        let links: HashMap<String, String> = self
            .anchors
            .iter()
            .filter(|(_, a)| a.0 != usize::MAX)
            .map(|(n, a)| (hex(n), format!("{}#{}", file(a.0), a.1)))
            .collect();
        let title = opts
            .title
            .as_deref()
            .and_then(|t| line(t, 500))
            .unwrap_or_else(|| suggest::title(self.src, self.title.take(), name));
        let id = identity(data, &title, author.as_deref(), &lang, opts);
        let title = escape(&title);

        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut add =
            |name: &str, body: &[u8], how: SimpleFileOptions| -> Result<(), OfficeError> {
                z.start_file(name, how).map_err(|_| OfficeError::Encode)?;
                z.write_all(body).map_err(|_| OfficeError::Encode)
            };
        // İlk ve sıkıştırılmamış olmak zorundadır.
        add("mimetype", b"application/epub+zip", stored)?;
        add(
            "META-INF/container.xml",
            br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>
"#,
            packed,
        )?;
        let mut css = CSS.to_owned();
        if self.mirrored {
            css += RTL_CSS;
        }
        add("OEBPS/style.css", css.as_bytes(), packed)?;

        let page = |title: &str, body: &str| {
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\"{dir}><head><title>{title}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head>\n<body>\n{body}</body></html>\n"
            )
        };
        let mut manifest = String::new();
        let mut spine = String::new();
        // `(meta, guide, landmarks)`: kapağı EPUB 2 okuyucularına ve gezinme listesine bildirenler.
        let mut cover = (String::new(), String::new(), String::new());
        if let Some(j) = &jacket {
            let page = j.page(
                &format!("lang=\"{lang}\" xml:lang=\"{lang}\"{dir}"),
                cover_word,
            );
            add("OEBPS/kapak.xhtml", page.as_bytes(), packed)?;
            add(&format!("OEBPS/img/{}", j.name), j.bytes, stored)?;
            let _ = writeln!(
                manifest,
                "<item id=\"cover\" href=\"kapak.xhtml\" media-type=\"application/xhtml+xml\"/>\n<item id=\"cover-image\" href=\"img/{}\" media-type=\"{}\" properties=\"cover-image\"/>",
                j.name, j.kind
            );
            spine += "<itemref idref=\"cover\"/>\n";
            cover.0 = "<meta name=\"cover\" content=\"cover-image\"/>".into();
            cover.1 = format!("\n<guide><reference type=\"cover\" title=\"{cover_word}\" href=\"kapak.xhtml\"/></guide>");
            cover.2 = format!("<nav epub:type=\"landmarks\" id=\"landmarks\" hidden=\"hidden\"><ol><li><a epub:type=\"cover\" href=\"kapak.xhtml\">{cover_word}</a></li><li><a epub:type=\"bodymatter\" href=\"{}\">{start}</a></li></ol></nav>\n", file(0));
        }
        for (i, f) in self.files.iter().enumerate() {
            let own = self
                .headings
                .iter()
                .find(|h| h.file == i)
                .map(|h| &h.text)
                .or(self.starts[i]
                    .as_ref()
                    .filter(|_| self.layout == ChapterLayout::PageBreaks))
                .map_or(title.clone(), |t| escape(t));
            let body = resolve(f, &links);
            // Yalnız SVG resim gösteren sayfa ayrıca işaretlenmez: resim `img` ile çağrılır.
            add(
                &format!("OEBPS/{}", file(i)),
                page(&own, &body).as_bytes(),
                packed,
            )?;
            let _ = writeln!(
                manifest,
                "<item id=\"c{i}\" href=\"{}\" media-type=\"application/xhtml+xml\"/>",
                file(i)
            );
            let _ = writeln!(spine, "<itemref idref=\"c{i}\"/>");
        }
        for (i, n) in self.used.iter().enumerate() {
            let Some(b) = self.pictures.images.get(n) else {
                continue;
            };
            let kind = match n.rsplit('.').next() {
                Some("jpg") => "image/jpeg",
                Some("gif") => "image/gif",
                Some("svg") => "image/svg+xml",
                _ => "image/png",
            };
            add(
                &format!("OEBPS/img/{n}"),
                b.as_slice(),
                if kind == "image/svg+xml" {
                    packed
                } else {
                    stored
                },
            )?;
            let first = jacket.is_none() && self.cover.as_ref() == Some(n);
            if first {
                cover.0 = format!("<meta name=\"cover\" content=\"i{i}\"/>");
            }
            let mark = if first {
                " properties=\"cover-image\""
            } else {
                ""
            };
            let _ = writeln!(
                manifest,
                "<item id=\"i{i}\" href=\"img/{n}\" media-type=\"{kind}\"{mark}/>"
            );
        }

        let list = self.contents();
        let mut nav = nest(&list, true);
        let mut ncx = String::new();
        let point = |k: usize, text: &str, src: &str| {
            format!("<navPoint id=\"p{k}\" playOrder=\"{k}\"><navLabel><text>{text}</text></navLabel><content src=\"{src}\"/></navPoint>\n")
        };
        if list.is_empty() {
            let _ = write!(nav, "<li><a href=\"{}\">{title}</a></li>", file(0));
            ncx += &point(1, &title, &file(0));
        }
        for (k, e) in list.iter().enumerate() {
            ncx += &point(k + 1, &escape(&e.text), &e.link);
        }
        let nav = format!("<nav epub:type=\"toc\" id=\"toc\" role=\"doc-toc\"><h1>{contents}</h1><ol>{nav}</ol></nav>\n{}", cover.2);
        add("OEBPS/nav.xhtml", page(contents, &nav).as_bytes(), packed)?;
        // Yazar yalnız kullanıcı söylediyse yazılır: Word onu bilgisayarın kullanıcı adından alır.
        let (creator, by) = author.map_or_else(Default::default, |a| {
            let a = escape(&a);
            (
                format!("<dc:creator>{a}</dc:creator>"),
                format!("<docAuthor><text>{a}</text></docAuthor>"),
            )
        });
        add(
            "OEBPS/toc.ncx",
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\"><head><meta name=\"dtb:uid\" content=\"{id}\"/></head><docTitle><text>{title}</text></docTitle>{by}<navMap>\n{ncx}</navMap></ncx>\n").as_bytes(),
            packed,
        )?;
        let turn = if self.rtl {
            " page-progression-direction=\"rtl\""
        } else {
            ""
        };
        add(
            "OEBPS/content.opf",
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\" xml:lang=\"{lang}\"{dir}><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"id\">{id}</dc:identifier><dc:title>{title}</dc:title>{creator}<dc:language>{lang}</dc:language><meta property=\"dcterms:modified\">{}</meta>{}</metadata>\n<manifest>\n<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>\n<item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n{manifest}</manifest>\n<spine toc=\"ncx\"{turn}>\n{spine}</spine>{}</package>\n", now(), cover.0, cover.1).as_bytes(),
            packed,
        )?;
        Ok(z.finish().map_err(|_| OfficeError::Encode)?.into_inner())
    }
}

/// Tablo telefona sığmayacak kadar geniş mi? Sütun en uzun sözcüğünden dar olamaz; harf ortalama yarım
/// yazı boyu, kenar boşlukları bir yazı boyudur.
fn too_wide(rows: &[Row]) -> bool {
    let mut longest: Vec<f64> = vec![];
    for c in rows.iter().flat_map(|r| &r.cells) {
        let lines = c.node.descendants().filter(|n| n.local() == "p").map(plain);
        let word = |t: String| {
            let words = t.split(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | '/'));
            words.map(|w| w.chars().count()).max()
        };
        let own = lines.filter_map(word).max().unwrap_or(0) as f64 / c.span as f64;
        if longest.len() < c.x + c.span {
            longest.resize(c.x + c.span, 0.0);
        }
        for l in &mut longest[c.x..c.x + c.span] {
            *l = l.max(own);
        }
    }
    longest.iter().map(|l| l * 0.5 + 1.0).sum::<f64>() > PHONE
}

/// Sütunların Word'deki genişlikleri, punto. Belgede eksikse boş.
fn columns(t: Node, rows: &[Row]) -> Vec<f64> {
    let cells = rows.iter().flat_map(|r| &r.cells);
    let count = cells.map(|c| c.x + c.span).max().unwrap_or(0);
    let grid = t.kid("tblGrid").into_iter().flat_map(|g| g.children());
    let grid: Vec<f64> = grid
        .filter(|c| c.local() == "gridCol")
        .map_while(|c| twips(c.attr("w")).filter(|w| (1.0..5000.0).contains(w)))
        .take(count)
        .collect();
    if grid.len() < count {
        return vec![];
    }
    grid
}

/// Kullanıcının seçtiği kapak: ilk sayfada bütün, hiç kırpılmadan durur.
struct Jacket<'b> {
    name: &'static str,
    kind: &'static str,
    bytes: &'b [u8],
}

impl<'b> Jacket<'b> {
    fn read(bytes: &'b [u8]) -> Result<Self, OfficeError> {
        let (name, kind) = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            ("kapak.jpg", "image/jpeg")
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            ("kapak.png", "image/png")
        } else {
            return Err(OfficeError::Decode);
        };
        Ok(Jacket { name, kind, bytes })
    }

    /// Kapak sayfası. Yalın motorlar (ör. MuPDF) `vh`i sayı sanır ve kapağı pul kadar yapar: onlar için
    /// resim enine sığar, sayfanın boyuna sığdırmayı ancak `@supports` bilenler uygular.
    /// `root`: `html` öğesinin dil ve yön öznitelikleri.
    fn page(&self, root: &str, word: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" {root}><head><title>{word}</title><style>\nbody {{ margin: 0; text-align: center; }}\n@supports (height: 1vh) {{ img {{ width: auto !important; max-width: 100%; height: 90vh; object-fit: contain; }} }}\n</style></head>\n<body epub:type=\"cover\">\n<div><img src=\"img/{}\" alt=\"{word}\" style=\"width:100%\"/></div>\n</body></html>\n",
            self.name
        )
    }
}

/// İç içe liste: her satırın altına kendinden derin olanlar.
fn nest(list: &[Entry], top: bool) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < list.len() {
        let deeper = list[i + 1..]
            .iter()
            .take_while(|e| e.level > list[i].level)
            .count();
        let mut sub = nest(&list[i + 1..i + 1 + deeper], false);
        if !sub.is_empty() {
            sub = format!("<ol>{sub}</ol>");
        }
        let _ = write!(
            out,
            "<li><a href=\"{}\">{}</a>{sub}</li>",
            list[i].link,
            escape(&list[i].text)
        );
        if top {
            out.push('\n');
        }
        i += 1 + deeper;
    }
    out
}

/// Bölüm adı olacak ilk satır; uzunsa sözcük arasından kesilir.
fn shorten(t: &str) -> String {
    const MOST: usize = 60;
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some((end, _)) = t.char_indices().nth(MOST) else {
        return t;
    };
    let cut = t[..end].rfind(' ').filter(|i| *i > MOST / 2).unwrap_or(end);
    format!("{}…", t[..cut].trim_end_matches([',', ';', ':', '.', ' ']))
}

fn file(i: usize) -> String {
    format!("bolum-{:03}.xhtml", i + 1)
}

fn hex(s: &str) -> String {
    s.bytes().fold(String::new(), |mut o, b| {
        let _ = write!(o, "{b:02x}");
        o
    })
}

/// Bağlantıyı yazar. HTML'de bağlantının içinde bağlantı olmaz (dipnot işareti de bağlantıdır): dıştaki,
/// içtekinin iki yanında ayrı ayrı yazılır.
fn link(out: &mut String, url: &str, inner: &str) {
    const END: &str = "</a>";
    // Bölünemeyen yer: içteki, üstünde okunuşu olan yazının içindedir.
    if inner.contains("<a ") && inner.contains("<ruby>") {
        out.push_str(inner);
        return;
    }
    let mut rest = inner;
    while !rest.is_empty() {
        let (own, next) = rest.split_at(rest.find("<a ").unwrap_or(rest.len()));
        if !own.is_empty() {
            let _ = write!(out, "<a href=\"{url}\">{own}{END}");
        }
        let (other, tail) = next.split_at(next.find(END).map_or(next.len(), |i| i + END.len()));
        out.push_str(other);
        rest = tail;
    }
}

/// Tarayıcının gidebileceği sunucu adı ve kapı mı?
fn reachable(host: &str) -> bool {
    let (user, host) = host.rsplit_once('@').unwrap_or(("", host));
    let (name, port) = match host.strip_prefix('[').map(|h| h.split_once(']')) {
        Some(Some((v6, port))) if v6.parse::<Ipv6Addr>().is_ok() => ("v6", port),
        Some(_) => return false,
        None => host.split_at(host.find(':').unwrap_or(host.len())),
    };
    let fits = |c: char| match c {
        '-' | '_' => true,
        c if c.is_ascii() => c.is_ascii_alphanumeric(),
        c => !c.is_whitespace() && !c.is_control() && !unseen(c),
    };
    let port = if port.is_empty() { ":" } else { port };
    let open = port.strip_prefix(':').is_some_and(|p| {
        p.bytes().all(|b| b.is_ascii_digit()) && (p.is_empty() || p.parse::<u16>().is_ok())
    });
    open && user.chars().all(|c| fits(c) || ".:".contains(c))
        && name
            .strip_suffix('.')
            .unwrap_or(name)
            .split('.')
            .all(|part| (1..64).contains(&part.chars().count()) && part.chars().all(fits))
}

/// Web adresinin kitaba yazılacak hâli: adreste yeri olmayan karakterler `%` ile yazılır. Hiçbir yere
/// götürmeyen adres (`http:///`, `mailto:`) bağlantı olmaz, yazısı kalır.
fn address(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once(':')?;
    // Android büyük harfli "HTTP:"yi açmaz.
    let scheme = scheme.to_lowercase();
    let (mut out, path) = if scheme == "mailto" {
        let who = rest.trim_start_matches('/');
        (!who.is_empty()).then(|| (format!("{scheme}:"), who))?
    } else {
        let rest = rest.strip_prefix("//")?;
        let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        reachable(host).then(|| (format!("{scheme}://{host}"), path))?
    };
    let odd = |c: char| c.is_whitespace() || c.is_control() || "\"<>\\^`{|}".contains(c);
    let mut section = false;
    for (i, c) in path.char_indices() {
        let fits = match c {
            '%' => path
                .as_bytes()
                .get(i + 1..i + 3)
                .is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)),
            '#' => !std::mem::replace(&mut section, true),
            c => !odd(c) && !matches!(c, '[' | ']' | '\u{fffe}' | '\u{ffff}'),
        };
        if fits {
            out.push(c);
        } else {
            for b in c.encode_utf8(&mut [0; 4]).bytes() {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    Some(out)
}

/// Yer imi işaretlerini adrese çevirir; karşılığı olmayanın bağlantısı kaldırılır.
fn resolve(f: &str, links: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(f.len());
    let mut rest = f;
    let open = format!(" href=\"{MARK}");
    while let Some(i) = rest.find(&open) {
        out += &rest[..i];
        let tail = &rest[i + open.len()..];
        let Some(end) = tail.find(MARK) else { break };
        if let Some(u) = links.get(&tail[..end]) {
            let _ = write!(out, " href=\"{u}\"");
        }
        // Kapanış işareti ve tırnak.
        rest = &tail[end + MARK.len_utf8() + 1..];
    }
    out + rest
}

/// Aynı belge aynı adla, yazarla, kapakla ve bölmeyle aynı kimliği alır; okuyucu kitabı iki kez
/// eklemez. Bunlardan biri değişince yeni bir kitaptır: okuyucu eskisini göstermeyi sürdürmesin.
fn identity(
    data: &[u8],
    title: &str,
    author: Option<&str>,
    lang: &str,
    opts: &EbookOptions,
) -> String {
    let h = |salt: u64| {
        let mut h = DefaultHasher::new();
        (salt, data, title, author, lang).hash(&mut h);
        (&opts.cover, opts.chapters).hash(&mut h);
        h.finish()
    };
    let v = u128::from(h(1)) << 64 | u128::from(h(2));
    // UUID sürüm 8 (özel içerik), değişke 10.
    let v = v & !(0xF << 76) & !(0x3 << 62) | 0x8 << 76 | 0x2 << 62;
    let s = format!("{v:032x}");
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    )
}

/// Şimdiki an, `2026-12-24T00:00:00Z` biçiminde.
fn now() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (days, t) = ((s / 86_400) as i64, s % 86_400);
    // Gün sayısından tarih (Howard Hinnant'ın yöntemi).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (
        doy - (153 * mp + 2) / 5 + 1,
        if mp < 10 { mp + 3 } else { mp - 9 },
    );
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        t / 3600,
        t / 60 % 60,
        t % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_lines_are_recognised() {
        for yes in [
            "Bölüm 1",
            "BÖLÜM 12: Kaçış",
            "3. Bölüm",
            "1.BÖLÜM",
            "Birinci Bölüm",
            "~ Bölüm IV ~",
            "Chapter One",
            "CHAPTER 7 - The End",
            "Prolog",
            "Epilog: Yıllar Sonra",
            "ÖNSÖZ",
            "Final",
            "Giriş",
            "KISIM 2",
            "Bölüm 5.",
        ] {
            assert!(looks_like_chapter(yes), "{yes}");
        }
        for no in [
            "",
            "Bölüm 3 bence çok güzeldi, devamını bekliyorum.",
            "Bu bölüm biraz kısa oldu",
            "Final sınavına girdi",
            "Giriş kapısında bekliyordu",
            "Prolog yazmayı hiç sevmedim",
            "12",
            "bir",
            "Parti başlıyordu",
        ] {
            assert!(!looks_like_chapter(no), "{no}");
            assert!(!names_chapter(no), "{no}");
        }
    }

    #[test]
    fn chapter_numbers_written_in_words_are_recognised() {
        for yes in [
            "Altıncı Bölüm",
            "YEDİNCİ BÖLÜM",
            "On Birinci Bölüm: Dönüş",
            "Yirmi Üçüncü Bölüm",
            "Kırk Dördüncü Bölüm.",
            "ONUNCU KISIM",
            "Bölüm Altmış Beş",
            "~ Yüzüncü Bölüm ~",
            "Chapter Twenty-One",
            "Eleventh Chapter",
            "Third Part",
            "Bölüm 1",
            "Epilog",
        ] {
            assert!(names_chapter(yes), "{yes}");
        }
        for no in [
            "On bölüm sonra her şey değişmişti, ama kimse bunu bilmiyordu.",
            "Altıncı kattaydı",
            "Bölüm sonu",
            "İkinci bir şans",
            "Part of me",
            "Yedi",
        ] {
            assert!(!names_chapter(no), "{no}");
        }
    }

    /// Fotoğraf dolu belgede ayar penceresi yalnız kapak adayını çözer; bulduğu bölümler aynıdır.
    #[test]
    fn the_settings_window_decodes_only_the_cover() {
        let picture = {
            let mut b = Cursor::new(vec![]);
            let img = image::RgbImage::from_pixel(3, 4, image::Rgb([9, 9, 9]));
            img.write_to(&mut b, image::ImageFormat::Png).unwrap();
            b.into_inner()
        };
        let shown = |id: &str| {
            format!(r#"<w:p><w:r><w:drawing><a:blip r:embed="{id}"/></w:drawing></w:r></w:p>"#)
        };
        let text = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
        let page = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";
        let body = [
            shown("bozuk"),
            shown("a"),
            text("Bölüm 1"),
            shown("b"),
            page.into(),
            shown("bozuk"),
            page.into(),
            text("Bölüm 2"),
            shown("a"),
            shown("c"),
        ]
        .concat();
        let links: String = ["a", "b", "c", "bozuk"]
            .iter()
            .map(|n| format!(r#"<Relationship Id="{n}" Type="x/image" Target="{n}.png"/>"#))
            .collect();
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (name, data) in [
            (
                "_rels/.rels",
                &br#"<R><Relationship Id="d" Type="x/officeDocument" Target="w/d.xml"/></R>"#[..],
            ),
            ("w/_rels/d.xml.rels", format!("<R>{links}</R>").as_bytes()),
            (
                "w/d.xml",
                format!(
                    r#"<w:d xmlns:w="w" xmlns:a="a" xmlns:r="r"><w:body>{body}</w:body></w:d>"#
                )
                .as_bytes(),
            ),
            ("w/a.png", &picture),
            ("w/b.png", &picture),
            ("w/c.png", &picture),
            // Başlığı sağlam, verisi kesik.
            ("w/bozuk.png", &picture[..45]),
        ] {
            z.start_file(name, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        let doc = z.finish().unwrap().into_inner();
        for layout in [ChapterLayout::Auto, ChapterLayout::PageBreaks] {
            let run = |pictures: Pictures| {
                read(&doc, |src| {
                    let b = walk(src, layout, pictures)?;
                    let names: Vec<_> = b.contents().into_iter().map(|e| e.text).collect();
                    Ok((b.pictures.images.len(), b.cover.is_some(), names))
                })
                .unwrap()
            };
            let (whole, light) = (run(Pictures::default()), run(Pictures::for_window()));
            assert_eq!((whole.0, light.0), (3, 1));
            assert_eq!((whole.1, whole.2), (light.1, light.2));
            assert!(light.1);
        }
        assert!(preview(&doc, "x").unwrap().cover.is_some());
    }

    #[test]
    fn identity_is_a_stable_uuid() {
        let id = |data: &[u8], title: &str, opts: &EbookOptions| {
            identity(data, title, opts.author.as_deref(), "tr", opts)
        };
        let none = EbookOptions::default();
        assert_eq!(id(b"a", "Ad", &none), id(b"a", "Ad", &none));
        assert_ne!(id(b"a", "Ad", &none), id(b"b", "Ad", &none));
        assert_ne!(id(b"a", "Ad", &none), id(b"a", "Başka", &none));
        for changed in [
            EbookOptions {
                author: Some("Ece".into()),
                ..EbookOptions::default()
            },
            EbookOptions {
                cover: Some(vec![1]),
                ..EbookOptions::default()
            },
            EbookOptions {
                chapters: ChapterLayout::Single,
                ..EbookOptions::default()
            },
        ] {
            assert_ne!(id(b"a", "Ad", &changed), id(b"a", "Ad", &none));
        }
        let id = id(b"a", "Ad", &none);
        assert_eq!(id.len(), 9 + 36);
        assert_eq!(&id[9 + 14..9 + 15], "8");
        assert!("89ab".contains(&id[9 + 19..9 + 20]));
    }
}
