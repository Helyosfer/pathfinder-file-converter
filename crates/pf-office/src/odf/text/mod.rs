//! ODT → DOCX (bellekte).

pub(crate) mod art;
mod frame;
mod inline;
#[cfg(test)]
mod layout_tests;
mod linked;
mod list;
mod page;
mod table;

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::rc::Rc;

use roxmltree::{Node, NodeId};

use super::pack::{Pack, Rels};
use super::style::{Bag, Scope, Script, Style, Styles};
use super::{esc, len, percent, Converted, Files, Source, MAX_DEPTH};
use crate::warning::{Warning, Warnings};
use crate::xml::{parse, NodeExt};
use crate::OfficeError;
use frame::Spot;
use inline::{Ctx, Inline};
use linked::Chains;
use list::{At, Follow, Lists};
use page::{page_number, Layout, Paper, Section};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" xmlns:wpg=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\" xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"";

/// Yazının bulunduğu yer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Place {
    Body,
    Banner,
    Note,
    Cell,
    Box,
}

#[derive(Clone)]
pub(crate) struct Env<'a> {
    scope: Scope,
    place: Place,
    /// Kullanılabilir genişlik, punto.
    width: f64,
    paper: Paper,
    list: Option<At<'a>>,
    /// Bölümün (`text:section`) yazıyı içeri itmesi: sol, sağ.
    shift: [f64; 2],
    /// Altındaki zemin; kendiliğinden renkli yazı buna göre siyah ya da beyaz olur.
    back: Option<String>,
    /// İçinde bulunulan şekil: yazının dayandığı biçem ve sırası ([`Writer::loose`]).
    shape: Option<(usize, Rc<Style<'a>>)>,
    /// Gövdenin bir bölümünün ya da dizininin içinde.
    inside: bool,
    /// Yönü yazılmamış paragraf ve tablo sağdan sola mı? Sayfanın, bölümün, tablonun yönü.
    rtl: bool,
}

impl Env<'_> {
    fn new(scope: Scope, place: Place) -> Self {
        Env {
            scope,
            place,
            width: 468.0,
            paper: Paper::default(),
            list: None,
            shift: [0.0; 2],
            back: None,
            shape: None,
            inside: false,
            rtl: false,
        }
    }
}

/// `style:writing-mode`; `page` ve yazılmamış yön dıştakinindir.
pub(super) fn from_right(own: Option<&str>, outer: bool) -> bool {
    match own {
        Some(m) if m.starts_with("rl") => true,
        Some(m) if m.starts_with("lr") => false,
        _ => outer,
    }
}

/// Yazılmayı bekleyen blok. Aralıklar komşusuna göre değişebildiği için paragraf açık tutulur.
enum Block<'a> {
    Par(Par<'a>),
    Table(String),
}

#[derive(Default)]
struct Par<'a> {
    style: String,
    props: String,
    before: f64,
    after: f64,
    named: Option<&'a str>,
    contextual: bool,
    body: String,
    section: Option<String>,
}

impl Par<'_> {
    /// Yalnız yer tutan paragraf; `h` punto.
    fn spacer(h: f64) -> Self {
        Par {
            props: format!(
                "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"{:.1}\" w:lineRule=\"exact\"/>",
                h.clamp(1.0, 1500.0) * 20.0
            ),
            before: -1.0,
            ..Default::default()
        }
    }

    fn write(&self, out: &mut String) {
        out.push_str("<w:p><w:pPr>");
        if !self.style.is_empty() {
            let _ = write!(out, "<w:pStyle w:val=\"{}\"/>", self.style);
        }
        out.push_str(&self.props);
        if self.before >= 0.0 {
            let _ = write!(
                out,
                "<w:spacing w:before=\"{:.1}\" w:after=\"{:.1}\"/>",
                self.before * 20.0,
                self.after * 20.0
            );
        }
        out.push_str(self.section.as_deref().unwrap_or(""));
        out.push_str("</w:pPr>");
        out.push_str(&self.body);
        out.push_str("</w:p>");
    }
}

fn join(blocks: Vec<Block>) -> String {
    let mut out = String::new();
    for b in blocks {
        match b {
            Block::Par(p) => p.write(&mut out),
            Block::Table(t) => out.push_str(&t),
        }
    }
    out
}

/// Son bloğun altına yer ekler; `add` değilse var olan aralıkla büyük olanı alınır.
fn space_after(blocks: &mut Vec<Block>, h: f64, add: bool) {
    match blocks.last_mut() {
        Some(Block::Par(p)) if p.before >= 0.0 => {
            p.after = if add { p.after + h } else { p.after.max(h) };
        }
        _ => blocks.push(Block::Par(Par::spacer(h))),
    }
}

/// İlk bloğun üstüne yer ekler.
fn space_before(blocks: &mut Vec<Block>, h: f64) {
    match blocks.first_mut() {
        Some(Block::Par(p)) if p.before >= 0.0 => p.before += h,
        _ => blocks.insert(0, Block::Par(Par::spacer(h))),
    }
}

/// LibreOffice'in belgeye yazdığı düzen ayarları. Blok hiç yoksa bugünkü varsayılanlar, varken
/// eksik olan ayar için eski davranış geçerlidir (ölçülmüş).
struct Settings {
    /// Paragraf aralıkları toplanır; değilse büyük olan alınır.
    add_spacing: bool,
    /// Sayfa, hücre ve kutu başında üst aralık korunur.
    top_space: bool,
    /// Hücrenin son paragrafının alt aralığı da yer tutar.
    cell_space: bool,
    tabs_from_indent: bool,
    /// %100'den dar satır aralığı ilk satırı da daraltır.
    shrink_first: bool,
    /// Paragrafın "sonrakiyle birlikte tut" ayarı tablo satırlarını da bağlar.
    keep_rows: bool,
    /// Satırın en az yüksekliği kenarlık ve iç boşluğu kapsamaz.
    bare_rows: bool,
    /// Yazı tipinin kendi satır arası boşluğu satıra eklenir.
    leading: bool,
    /// Son notlar metnin hemen ardından gelir.
    notes_follow: bool,
    /// Elle bölünen satır da iki yana yaslanır.
    stretch_breaks: bool,
    /// Sekme durağı paragrafın sağ girintisini aşabilir.
    tabs_over: bool,
}

impl Settings {
    fn read(root: Option<Node>) -> Self {
        let set = root.and_then(|r| {
            r.descendants().find(|n| {
                n.is_element()
                    && n.local() == "config-item-set"
                    && n.attr("name")
                        .is_some_and(|n| n.ends_with("configuration-settings"))
            })
        });
        let own = |k: &str| {
            set?.kids("config-item")
                .find(|i| i.attr("name") == Some(k))
                .and_then(|i| i.text())
                .map(|v| v.trim() == "true")
        };
        let get = |k: &str| own(k).unwrap_or(set.is_none());
        let on = |k: &str| own(k) == Some(true);
        Settings {
            add_spacing: get("AddParaTableSpacing"),
            top_space: get("AddParaTableSpacingAtStart"),
            cell_space: get("AddParaSpacingToTableCells"),
            tabs_from_indent: get("TabsRelativeToIndent"),
            shrink_first: get("PropLineSpacingShrinksFirstLine"),
            keep_rows: on("TableRowKeep"),
            bare_rows: on("MinRowHeightInclBorder"),
            leading: get("AddExternalLeading"),
            notes_follow: on("ContinuousEndnotes"),
            stretch_breaks: match own("DoNotJustifyLinesWithManualBreak") {
                Some(v) => !v,
                None => set.is_none(),
            },
            tabs_over: on("TabOverMargin"),
        }
    }
}

/// Bloğun yeni sayfada başlama biçimi.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Break {
    #[default]
    None,
    /// Word paragrafına "önce sayfa sonu" yazılır.
    Page,
    Column,
    /// Yeni bölüm (ya da belge) zaten yeni sayfada başlıyor.
    Section,
}

impl Break {
    fn page(self) -> bool {
        matches!(self, Break::Page | Break::Section)
    }
}

type Media = Option<(String, Option<(f64, f64)>)>;

struct Writer<'a> {
    src: &'a (dyn Files + 'a),
    st: Styles<'a>,
    set: Settings,
    warn: Warnings,
    pack: Pack,
    /// Yazılmakta olan bölümün ilişkileri.
    rels: Rels,
    count: usize,
    lists: Lists<'a>,
    contexts: HashMap<String, Rc<Ctx<'a>>>,
    para_styles: HashSet<String>,
    style_xml: String,
    layouts: HashMap<String, Rc<Layout<'a>>>,
    banners: HashMap<String, String>,
    /// Önceki bölümlerde yazılmış üst (0) ve alt (1) bilgiler: "default", "even", "first".
    shown_banners: HashSet<(usize, &'static str)>,
    used_masters: Vec<&'a str>,
    section: Section<'a>,
    even: bool,
    /// Üst bilgideki sayfa numarasının biçimi (alanın kendisinden).
    page_format: Option<&'a str>,
    /// Belge kendi sayfa sonlarını yazmış.
    breaks_known: bool,
    /// Bölümde geçilen sayfa sonları ve harf sayısı.
    breaks: usize,
    letters: usize,
    all_breaks: usize,
    short: bool,
    /// Kapanan bölümler tek sayfa mı; ilk geçişten bilinenler.
    ends: Vec<bool>,
    known: Vec<bool>,
    /// Genişlikler, bölümün sonunda seçilen kâğıda uymuyor.
    misjudged: bool,
    /// Sıradaki blok yeni sayfada ya da sütunda başlar.
    break_next: Break,
    page: usize,
    /// Sayfaya tutturulmuş çizimler: sayfa ve kod.
    on_page: Vec<(usize, Node<'a, 'a>)>,
    notes: [String; 2],
    note_rels: [Rels; 2],
    note_count: [usize; 2],
    /// Kendiliğinden numaralanan notlar.
    note_auto: [i64; 2],
    in_note: bool,
    /// Bağlantı ya da başvurunun gösterdiği adlar.
    wanted: HashSet<String>,
    heads: Vec<String>,
    head_ids: HashMap<NodeId, usize>,
    /// Resim adresi → paketteki yeri ve asıl boyu.
    media: HashMap<String, Media>,
    /// Önceki tablonun alt boşluğu; sıradaki bloğun üstüne eklenir.
    gap: f64,
    /// Sıradaki paragraf bir bölümün ilk bloğudur.
    opens: bool,
    /// Alt bilgi yazılıyor.
    at_foot: bool,
    /// Üst ya da alt bilgi bölüm adını gösteriyor.
    chapters: bool,
    /// İç içe çizim derinliği.
    nest: usize,
    /// Yinelemeyle çoğaltılmış tablo hücreleri.
    copies: usize,
    hyphens: bool,
    tab_step: f64,
    /// Bütün sayfaların ortak zemin rengi.
    back: Option<String>,
    /// Şekillerdeki yazı, biçemini belgenin paragraf varsayılanından değil şekilden alır (Calc).
    loose: bool,
    linked: Chains<'a>,
}

/// Metin belgesinin gövdesi. LibreOffice gibi, öğenin adı tanınmıyorsa da içindekiler alınır.
fn text_body<'a>(body: Node<'a, 'a>) -> Option<Node<'a, 'a>> {
    const OTHER: [&str; 6] = [
        "spreadsheet",
        "drawing",
        "presentation",
        "chart",
        "image",
        "database",
    ];
    body.kid("text").or_else(|| {
        body.children()
            .find(|n| n.is_element() && !OTHER.contains(&n.local()))
    })
}

pub(crate) fn to_docx(data: &[u8]) -> Result<Converted, OfficeError> {
    let src = Source::open(data)?;
    let content = parse(&src.content)?;
    let styles = src.styles.as_deref().map(parse).transpose()?;
    let settings = src.settings.as_deref().map(parse).transpose()?;
    let meta = src.meta.as_deref().map(parse).transpose()?;
    let root = content.root_element();
    let body = root
        .kid("body")
        .and_then(text_body)
        .ok_or(OfficeError::Decode)?;
    let settings = settings
        .as_ref()
        .map(|d| d.root_element())
        .or_else(|| root.kid("settings"));
    let start = || {
        let st = Styles::load(root, styles.as_ref().map(|d| d.root_element()));
        let mut w = Writer::new(&src, st, Settings::read(settings));
        w.scan(body);
        w
    };
    let mut w = start();
    w.body(body)?;
    if w.misjudged {
        // Bölümün tek sayfa olduğu sonunda anlaşıldı; genişlikler o sayfanın kâğıdına göre yazılır.
        let known = std::mem::take(&mut w.ends);
        w = start();
        w.known = known;
        w.body(body)?;
    }
    let meta = meta.as_ref().map(|d| d.root_element()).unwrap_or(root);
    w.finish(meta.kid("meta"))
}

impl<'a> Writer<'a> {
    fn new(src: &'a (dyn Files + 'a), st: Styles<'a>, set: Settings) -> Self {
        let lists = Lists::new(&st);
        let base = st.resolve("paragraph", "", Scope::Body);
        Writer {
            src,
            set,
            warn: Warnings::default(),
            pack: Pack::new(),
            rels: Rels::default(),
            count: 0,
            lists,
            contexts: HashMap::new(),
            para_styles: HashSet::new(),
            style_xml: String::new(),
            layouts: HashMap::new(),
            banners: HashMap::new(),
            shown_banners: HashSet::new(),
            used_masters: vec![],
            section: Section::default(),
            even: false,
            page_format: None,
            breaks_known: false,
            breaks: 0,
            letters: 0,
            all_breaks: 0,
            short: false,
            ends: vec![],
            known: vec![],
            misjudged: false,
            break_next: Break::None,
            page: 1,
            on_page: vec![],
            notes: Default::default(),
            note_rels: Default::default(),
            note_count: [0; 2],
            note_auto: [0; 2],
            in_note: false,
            wanted: HashSet::new(),
            heads: vec![],
            head_ids: HashMap::new(),
            media: HashMap::new(),
            gap: 0.0,
            opens: false,
            at_foot: false,
            chapters: false,
            nest: 0,
            copies: 0,
            hyphens: false,
            tab_step: base
                .para
                .len("tab-stop-distance")
                .filter(|v| *v >= 3.0)
                .unwrap_or(35.4),
            back: None,
            loose: false,
            linked: Chains::default(),
            st,
        }
    }

    /// Bağlantı hedefleri ve başlıklar önceden bilinmelidir.
    fn scan(&mut self, body: Node<'a, 'a>) {
        self.breaks_known = body.attr("use-soft-page-breaks") == Some("true");
        self.linked.add(body, Scope::Body);
        for m in self.st.masters.clone() {
            self.linked.add(m, Scope::Master);
        }
        for n in body.descendants().filter(Node::is_element) {
            match n.local() {
                "a" => {
                    if let Some(h) = n.attr("href").and_then(|h| h.strip_prefix('#')) {
                        self.wanted.insert(unescape(h));
                    }
                }
                "bookmark-ref" | "reference-ref" => {
                    if let Some(r) = n.attr("ref-name") {
                        self.wanted.insert(r.to_owned());
                    }
                }
                "h" => {
                    self.head_ids.insert(n.id(), self.heads.len());
                    self.heads.push(words(&plain(n)));
                }
                "soft-page-break" => {
                    self.breaks_known = true;
                    self.all_breaks += 1;
                }
                _ => {}
            }
        }
    }

    fn body(&mut self, body: Node<'a, 'a>) -> Result<(), OfficeError> {
        self.even = self.even_pages();
        self.section.master = self.first_master();
        self.back = self.page_color();
        // Sayfa numarasının biçimi alanda ayrıca yazılı olabilir.
        self.page_format = self.st.masters.iter().find_map(|m| {
            m.descendants()
                .find(|n| n.is_element() && n.local() == "page-number")
                .and_then(|n| n.attr("num-format"))
        });
        let mut env = Env::new(Scope::Body, Place::Body);
        let mut out = vec![];
        self.paper(&mut env);
        self.blocks(body, &env, &mut out, 0)?;
        // Sayfası gelmeyen çizimler son paragrafa tutturulur.
        let left = std::mem::take(&mut self.on_page);
        for (_, n) in left {
            let code = self.drawing(n, &env, None)?;
            match out.last_mut() {
                Some(Block::Par(p)) if p.before >= 0.0 => p.body += &code,
                _ => out.push(Block::Par(Par {
                    body: code,
                    ..Default::default()
                })),
            }
        }
        if !self.notes[1].is_empty() && !self.set.notes_follow {
            self.endnote_page(&mut out)?;
        }
        let last = self.close()?;
        let back = self.back.clone();
        let mut xml = format!("<w:document {NS}>");
        if let Some(c) = &back {
            let _ = write!(xml, "<w:background w:color=\"{c}\"/>");
        }
        xml.push_str("<w:body>");
        xml += &join(out);
        xml += &last;
        xml.push_str("</w:body></w:document>");
        self.pack.xml("word/document.xml", &xml)?;
        let set = self.settings();
        self.pack.xml("word/settings.xml", &set)
    }

    /// LibreOffice son notları kendi sayfalarında toplar.
    fn endnote_page(&mut self, out: &mut Vec<Block<'a>>) -> Result<(), OfficeError> {
        let own = self
            .st
            .notes
            .iter()
            .rev()
            .find(|c| c.attr("note-class") == Some("endnote"))
            .and_then(|c| c.attr("master-page-name"))
            .filter(|m| self.master(m).is_some());
        let master = own.unwrap_or(self.section.master);
        self.cut(
            Section {
                master,
                ..Default::default()
            },
            out,
        )?;
        out.push(Block::Par(Par::spacer(1.0)));
        Ok(())
    }

    /// `word/settings.xml`.
    fn settings(&self) -> String {
        let mut set = String::from(
            "<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
        );
        if self.back.is_some() {
            set.push_str("<w:displayBackgroundShape/>");
        }
        if self.even {
            set.push_str("<w:evenAndOddHeaders/>");
        }
        if self.hyphens {
            set.push_str("<w:autoHyphenation/>");
        }
        let _ = write!(
            set,
            "<w:defaultTabStop w:val=\"{:.1}\"/><w:compat>{}<w:compatSetting w:name=\"compatibilityMode\" w:val=\"15\"/><w:compatSetting w:name=\"pfOpenDocument\" w:val=\"1\"/>{}</w:compat></w:settings>",
            self.tab_step * 20.0,
            if self.set.add_spacing {
                "<w:doNotUseHTMLParagraphAutoSpacing/>"
            } else {
                ""
            },
            [
                (!self.set.leading, "pfNoLeading"),
                (self.chapters, "pfChapters"),
            ]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, k)| format!("<w:compatSetting w:name=\"{k}\" w:val=\"1\"/>"))
            .collect::<String>()
        );
        set
    }

    /// Yürüyen sayfaların biçemi: ilk sayfası farklıysa sonrakilerinki.
    fn running(&mut self) -> Rc<Layout<'a>> {
        // Tek sayfalık belgede ilk sayfanın biçemi geçerli kalır.
        let single = match self.known.get(self.ends.len()) {
            Some(s) => *s,
            None => self.breaks_known && self.all_breaks == 0,
        };
        self.settled(single)
    }

    /// Yürüyen bölümün kâğıdını veren biçem; `single`: bölüm tek sayfa.
    fn settled(&mut self, single: bool) -> Rc<Layout<'a>> {
        let (first, main, _) = self.chain(self.section.master);
        self.layout_of(first.filter(|_| single).unwrap_or(main))
    }

    /// Yazının kaç sütunda aktığı ve sütunların arası: bölümünki, yoksa sayfanınki.
    fn columns(&mut self) -> Option<(usize, f64)> {
        let l = self.running();
        self.section
            .columns
            .or_else(|| page::columns(l.style.columns))
    }

    /// Dizilmekte olan sayfanın kâğıdı, üst ve alt bilgi alanlarının yüksekliği. Bölümün ilk sayfası
    /// başka biçemde olabilir; sayfa sonları yazılmamış belgede yazının azlığına bakılır.
    fn here(&mut self, env: &Env<'a>) -> (Paper, [f64; 2]) {
        if env.scope != Scope::Body {
            return (env.paper, [0.0; 2]);
        }
        let (first, main, _) = self.chain(self.section.master);
        let early = self.breaks == 0 && (self.breaks_known || self.letters < 1800);
        let master = first.filter(|_| early).unwrap_or(main);
        let bands = self.bands(master);
        (self.layout_of(master).paper, bands)
    }

    /// Yürüyen sayfa biçeminin ölçüleri.
    fn paper(&mut self, env: &mut Env<'a>) {
        let l = self.running();
        (env.paper, env.rtl) = (l.paper, l.rtl);
        let (n, gap) = self.columns().unwrap_or((1, 0.0));
        env.width = ((l.paper.width() - gap * (n as f64 - 1.0)) / n as f64).max(36.0);
    }

    fn blocks(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        out: &mut Vec<Block<'a>>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        let mut env = env.clone();
        for c in n.children().filter(Node::is_element) {
            self.block(c, &mut env, out, depth)?;
        }
        Ok(())
    }

    /// Blok düzeyindeki bir öğe. `env.list` içindeki etiket ilk paragrafta kullanılır.
    fn block(
        &mut self,
        n: Node<'a, 'a>,
        env: &mut Env<'a>,
        out: &mut Vec<Block<'a>>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        if depth > MAX_DEPTH {
            return Err(OfficeError::Decode);
        }
        match n.local() {
            "p" | "h" => self.paragraph(n, env, out),
            "list" => self.list(n, env, out, depth),
            "table" => self.table(n, env, out, depth),
            "section" => self.text_section(n, env, out, depth),
            "table-of-content" | "illustration-index" | "table-index" | "object-index"
            | "user-index" | "alphabetical-index" | "bibliography" => {
                self.index(n, env, out, depth)
            }
            "index-title" => self.blocks(n, env, out, depth + 1),
            "soft-page-break" => {
                self.page_break();
                Ok(())
            }
            "tracked-changes" => {
                if n.descendants().any(|d| d.local() == "deletion") {
                    self.warn.add(Warning::TrackedChanges);
                }
                Ok(())
            }
            "numbered-paragraph" => {
                let mut at = self.lists.open(n, None);
                at.pending = true;
                at.level = n
                    .attr("level")
                    .and_then(|l| l.parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 10)
                    - 1;
                let mut inner = env.clone();
                inner.list = Some(at);
                self.blocks_mut(n, &mut inner, out, depth + 1)
            }
            // Gövdenin başındaki çizimler sayfaya tutturulmuştur.
            "frame" | "g" | "rect" | "line" | "ellipse" | "circle" | "path" | "polygon"
            | "polyline" | "custom-shape" | "connector" | "regular-polygon" | "control"
            | "caption" | "measure" | "scene" => {
                let page = n
                    .attr("anchor-page-number")
                    .and_then(|p| p.parse().ok())
                    .unwrap_or(1);
                self.on_page.push((page, n));
                Ok(())
            }
            // Sayfaya tutturulmuş, bağlantılı çizim.
            "a" => self.blocks_mut(n, env, out, depth + 1),
            _ => Ok(()),
        }
    }

    fn blocks_mut(
        &mut self,
        n: Node<'a, 'a>,
        env: &mut Env<'a>,
        out: &mut Vec<Block<'a>>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        for c in n.children().filter(Node::is_element) {
            self.block(c, env, out, depth)?;
        }
        Ok(())
    }

    /// Yürüyen sayfaya tutturulmuş, sırası gelen çizimler.
    fn page_drawings(&mut self, env: &Env<'a>) -> Vec<Node<'a, 'a>> {
        if env.place != Place::Body {
            return vec![];
        }
        let page = self.page;
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.on_page)
            .into_iter()
            .partition(|(p, _)| *p <= page);
        self.on_page = later;
        now.into_iter().map(|(_, d)| d).collect()
    }

    fn page_break(&mut self) {
        self.breaks += 1;
        self.page += 1;
    }

    fn list(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        out: &mut Vec<Block<'a>>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        let at = self.lists.open(n, env.list.as_ref());
        for item in n.children().filter(Node::is_element) {
            let mut inner = env.clone();
            let mut at = at.clone();
            match item.local() {
                "list-item" => {
                    at.pending = true;
                    at.start = item.attr("start-value").and_then(|v| v.parse().ok());
                    if let Some(s) = item.attr("style-override").filter(|s| !s.is_empty()) {
                        at.style = Some(s);
                    }
                }
                "list-header" => {}
                "soft-page-break" => {
                    self.page_break();
                    continue;
                }
                _ => continue,
            }
            inner.list = Some(at);
            self.blocks_mut(item, &mut inner, out, depth + 1)?;
        }
        Ok(())
    }

    fn text_section(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        out: &mut Vec<Block<'a>>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        let hidden = match n.attr("display") {
            Some("none") => true,
            Some("condition") => n.attr("is-hidden") == Some("true"),
            _ => false,
        };
        if hidden {
            self.warn.add(Warning::HiddenContent);
            return Ok(());
        }
        let s = self
            .st
            .resolve("section", n.attr("style-name").unwrap_or(""), env.scope);
        self.lost_picture(&s);
        let mut inner = env.clone();
        inner.inside = true;
        inner.rtl = from_right(s.own.get("writing-mode"), env.rtl);
        self.opens = true;
        // Eksi boşluk bölümü sayfa kenarının dışına taşırır.
        let side = |k: &str| s.own.len(k).unwrap_or(0.0).clamp(-500.0, 2000.0);
        inner.shift[0] += side("margin-left");
        inner.shift[1] += side("margin-right");
        if let Some(c) = s.own.color("background-color") {
            inner.back = Some(c);
        }
        let columns = page::columns(s.columns);
        if let Some(c) = columns.filter(|_| env.place != Place::Body) {
            if let Some(t) = self.side_by_side(n, &inner, c, depth)? {
                out.push(Block::Table(t));
                return Ok(());
            }
        }
        let columns =
            columns.filter(|_| env.place == Place::Body && env.list.is_none() && depth < 4);
        let Some(c) = columns else {
            return self.blocks(n, &inner, out, depth + 1);
        };
        // Yanyana sütunlar: aynı sayfada süren bir Word bölümü.
        let outer = self.section.clone();
        if out.is_empty() {
            self.section.columns = Some(c);
        } else {
            self.cut(
                Section {
                    master: outer.master,
                    continuous: true,
                    page: None,
                    columns: Some(c),
                },
                out,
            )?;
        }
        self.paper(&mut inner);
        self.blocks(n, &inner, out, depth + 1)?;
        // Kesimden önce sayfa biçemi değişmiş olabilir.
        let master = self.section.master;
        self.cut(
            Section {
                master,
                continuous: true,
                page: None,
                columns: outer.columns,
            },
            out,
        )
    }

    /// Word'de sütun yalnız gövdede olur. Üst bilgide, kutuda ya da hücrede, sütunları elle ayrılmış
    /// bölüm çizgisiz bir tablo satırı olur; ötekilerin sütunları alt alta yazılır.
    fn side_by_side(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        (count, gap): (usize, f64),
        depth: usize,
    ) -> Result<Option<String>, OfficeError> {
        let mut parts: Vec<Vec<Node>> = vec![vec![]];
        for c in n.children().filter(Node::is_element) {
            let next = matches!(c.local(), "p" | "h") && {
                let name = c.attr("style-name").unwrap_or("");
                let s = self.st.resolve("paragraph", name, env.scope);
                s.para.is("break-before", "column")
            };
            if next {
                parts.push(vec![]);
            }
            parts.last_mut().expect("en az bir sütun").push(c);
        }
        if parts.len() < 2 || parts.len() > count {
            return Ok(None);
        }
        let room = env.width - env.shift[0] - env.shift[1];
        let wide = ((room - gap * (count as f64 - 1.0)) / count as f64).max(6.0);
        let mut cells = String::new();
        let last = parts.len() - 1;
        for (i, part) in parts.iter().enumerate() {
            let mut inner = env.clone();
            (inner.width, inner.shift) = (wide, [0.0; 2]);
            let mut blocks = vec![];
            for c in part {
                self.block(*c, &mut inner, &mut blocks, depth + 1)?;
            }
            if blocks.is_empty() {
                blocks.push(Block::Par(Par::spacer(1.0)));
            }
            let gap = if i < last { gap } else { 0.0 };
            let _ = write!(
                cells,
                "<w:tc><w:tcPr><w:tcW w:w=\"{:.1}\" w:type=\"dxa\"/><w:tcMar><w:right w:w=\"{:.1}\"/></w:tcMar></w:tcPr>{}</w:tc>",
                (wide + gap) * 20.0,
                gap * 20.0,
                join(blocks)
            );
        }
        let grid: String = (0..parts.len())
            .map(|i| if i < last { wide + gap } else { wide })
            .map(|w| format!("<w:gridCol w:w=\"{:.1}\"/>", w * 20.0))
            .collect();
        Ok(Some(format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"{:.1}\" w:type=\"dxa\"/><w:tblInd w:w=\"{:.1}\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:top w:w=\"0\"/><w:left w:w=\"0\"/><w:bottom w:w=\"0\"/><w:right w:w=\"0\"/></w:tblCellMar></w:tblPr><w:tblGrid>{grid}</w:tblGrid><w:tr>{cells}</w:tr></w:tbl>",
            (wide + gap) * 20.0 * parts.len() as f64 - gap * 20.0,
            env.shift[0] * 20.0
        )))
    }

    /// Yürüyen bölümü bitirir, yenisini başlatır.
    fn cut(&mut self, next: Section<'a>, out: &mut Vec<Block<'a>>) -> Result<(), OfficeError> {
        let props = self.close()?;
        match out.last_mut() {
            Some(Block::Par(p)) if p.section.is_none() => p.section = Some(props),
            _ => {
                let mut p = Par::spacer(1.0);
                p.section = Some(props);
                out.push(Block::Par(p));
            }
        }
        self.section = next;
        (self.breaks, self.letters) = (0, 0);
        Ok(())
    }

    /// Yürüyen bölümün özellikleri.
    fn close(&mut self) -> Result<String, OfficeError> {
        self.short = if self.breaks_known {
            self.breaks == 0
        } else {
            self.letters < 1800
        };
        let room = |l: Rc<Layout>| (l.paper.width(), page::columns(l.style.columns));
        self.misjudged |= room(self.running()) != room(self.settled(self.short));
        self.ends.push(self.short);
        let s = self.section.clone();
        if !self.used_masters.contains(&s.master) {
            self.used_masters.push(s.master);
        }
        self.section(&s)
    }

    /// Dizinler (içindekiler, şekil listesi …): kayıtlı son hâlleri gösterilir.
    fn index(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        out: &mut Vec<Block<'a>>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        let Some(body) = n.kid("index-body") else {
            return Ok(());
        };
        let from = out.len();
        let mut inner = env.clone();
        inner.inside = true;
        self.opens = true;
        self.blocks(body, &inner, out, depth + 1)?;
        // E-kitap, sayfa numaralı içindekiler tablosunu atıp kendisininkini kurar; bunun için
        // tablo bir Word alanı olarak işaretlenir.
        if matches!(n.local(), "alphabetical-index" | "bibliography") {
            return Ok(());
        }
        let mut pars = out[from..].iter_mut().filter_map(|b| match b {
            Block::Par(p) if p.before >= 0.0 => Some(p),
            _ => None,
        });
        let Some(first) = pars.next() else {
            return Ok(());
        };
        const OPEN: &str = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText>TOC</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>";
        const CLOSE: &str = "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";
        first.body.insert_str(0, OPEN);
        match pars.next_back() {
            Some(last) => last.body.push_str(CLOSE),
            None => first.body.push_str(CLOSE),
        }
        Ok(())
    }

    /// Paragrafın ya da tablonun yeni sayfada başlaması. `Some(true)`: Word paragrafına "önce
    /// sayfa sonu" yazılmalı.
    fn starts_page(
        &mut self,
        props: &Bag<'a>,
        master: Option<&'a str>,
        number: Option<i64>,
        env: &mut Env<'a>,
        out: &mut Vec<Block<'a>>,
    ) -> Result<Break, OfficeError> {
        let waiting = std::mem::take(&mut self.break_next);
        if env.place != Place::Body {
            return Ok(Break::None);
        }
        self.break_next = match props.get("break-after") {
            Some("page") => Break::Page,
            Some("column") => Break::Column,
            _ => Break::None,
        };
        let start = out.is_empty();
        let known = master.filter(|m| !m.is_empty() && self.master(m).is_some());
        if let Some(m) = known {
            // Sütunlu bölümün içindeki sayfa biçemi sütunları değiştirmez.
            let next = Section {
                master: m,
                page: number,
                columns: self.section.columns,
                ..Default::default()
            };
            if start {
                self.section = next;
            } else {
                self.cut(next, out)?;
                self.page_break();
                self.breaks = 0;
            }
            self.paper(env);
            return Ok(Break::Section);
        }
        if !props.is("break-before", "page") && waiting != Break::Page {
            // Sütun sonu tek sütunda ve belgenin başında yok sayılır (ölçülmüş).
            let column = props.is("break-before", "column") || waiting == Break::Column;
            return Ok(if column && !start && self.columns().is_some() {
                Break::Column
            } else {
                Break::None
            });
        }
        if start {
            return Ok(Break::Section);
        }
        // İlk sayfası farklı biçemdeyse sonraki sayfa artık öteki biçemdedir.
        let next = self
            .master(self.section.master)
            .and_then(|m| m.attr("next-style-name"))
            .filter(|n| *n != self.section.master && self.master(n).is_some());
        let first = self.breaks == 0 && self.chain(self.section.master).2.is_none();
        let next = next.filter(|_| first);
        if let Some(m) = next {
            let columns = self.section.columns;
            self.cut(
                Section {
                    master: m,
                    columns,
                    ..Default::default()
                },
                out,
            )?;
            self.page += 1;
            self.paper(env);
            return Ok(Break::Section);
        }
        self.page_break();
        Ok(Break::Page)
    }

    fn paragraph(
        &mut self,
        n: Node<'a, 'a>,
        env: &mut Env<'a>,
        out: &mut Vec<Block<'a>>,
    ) -> Result<(), OfficeError> {
        let hidden = n.descendants().any(|h| {
            h.is_element() && h.local() == "hidden-paragraph" && h.attr("is-hidden") == Some("true")
        });
        if hidden {
            self.warn.add(Warning::HiddenContent);
            return Ok(());
        }
        let name = n.attr("style-name").unwrap_or("");
        let (key, s) = match &env.shape {
            Some((i, base)) => (
                format!("{i}#{name}"),
                Rc::new(self.st.layered("paragraph", base, name, env.scope)),
            ),
            None => (
                name.to_owned(),
                self.st.resolve("paragraph", name, env.scope),
            ),
        };
        let hidden = s.text.is("display", "none");
        if s.master.is_none_or(str::is_empty) && !starts_new(&s.para) {
            let (seen, unseen) = self.visible(n, hidden, env.scope, 0);
            if !seen && (hidden || unseen) {
                self.warn.add(Warning::HiddenContent);
                return Ok(());
            }
        }
        let first_here = out.is_empty();
        let opens = std::mem::take(&mut self.opens);
        let brk = self.starts_page(
            &s.para,
            s.master,
            page_number(s.para.get("page-number")),
            env,
            out,
        )?;
        let size = s.text.len("font-size").unwrap_or(12.0);

        let mut left = s.para.len("margin-left").unwrap_or(0.0);
        let mut right = s.para.len("margin-right").unwrap_or(0.0).max(-500.0);
        let mut first = if s.para.is("auto-text-indent", "true") {
            size
        } else {
            s.para.len("text-indent").unwrap_or(0.0)
        };
        let mut props = String::new();
        let mut label_tab = None;
        let mut labelled = false;
        // Resimli madde işareti, yazının başına konan satır içi resimdir.
        let mut sign = String::new();
        let heading = (n.local() == "h").then(|| {
            n.attr("outline-level")
                .and_then(|l| l.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 10)
        });

        // Liste etiketi ve girintileri.
        let start = |k: &str| n.attr(k).and_then(|v| v.parse::<i64>().ok());
        let mut line = None;
        if let Some(at) = env.list.clone() {
            let numbered = at.pending && n.attr("is-list-header") != Some("true");
            if let (Some(style), Some(l)) = (
                at.style,
                at.style
                    .and_then(|s| self.lists.level(&self.st, s, at.level, env.scope)),
            ) {
                let label = if numbered {
                    self.lists.next(&self.st, &at, env.scope)
                } else {
                    None
                };
                line = Some((label, l, at.level, Some(style)));
            }
            if let Some(a) = &mut env.list {
                a.pending = false;
            }
        } else if let Some(level) = heading {
            // Numaralı başlık: yalnız biçemi başlık düzeyine bağlı olanlar.
            let own = self.st.outline_level(name, env.scope);
            let off = s.list == Some("") || n.attr("is-list-header") == Some("true");
            if own.is_some() && !off {
                let from = start("start-value")
                    .or_else(|| (n.attr("restart-numbering") == Some("true")).then_some(1));
                if let Some((label, l)) = self.lists.heading(level - 1, from) {
                    // Numarası boş başlık da düzeyinin girintilerini alır.
                    if !label.is_empty() || l.aligned && (l.left != 0.0 || l.first != 0.0) {
                        line = Some((Some(label), l, level - 1, None));
                    }
                }
            }
        }
        if let Some((label, mut l, level, list)) = line {
            let own = self.st.own_indent(name, env.scope, list);
            if l.aligned {
                if !own.0 {
                    left = l.left;
                }
                if !own.1 {
                    first = if label.is_some() { l.first } else { 0.0 };
                }
                label_tab = l.tab.filter(|_| label.is_some());
            } else {
                // Eski düzen: liste, paragrafın girintisine eklenir.
                left += l.left + l.width;
                if label.is_some() {
                    first -= l.width;
                    let wide = label
                        .as_deref()
                        .map_or(0.0, |t| t.chars().count() as f64 * size * 0.5);
                    if wide + l.distance > l.width {
                        l.follow = if l.distance > 0.0 || l.width == 0.0 {
                            Follow::Space
                        } else {
                            Follow::Nothing
                        };
                    }
                    label_tab = (l.follow == Follow::Tab).then_some(left + first + l.width);
                }
            }
            if let Some(t) = label.filter(|t| !t.is_empty()) {
                labelled = l.follow == Follow::Tab;
                let drawn = match l.image {
                    Some(i) => self.bullet(i, size)?,
                    None => None,
                };
                match drawn {
                    Some(code) => {
                        sign = code;
                        match l.follow {
                            Follow::Tab => sign.push_str("<w:r><w:tab/></w:r>"),
                            Follow::Space => {
                                sign.push_str("<w:r><w:t xml:space=\"preserve\"> </w:t></w:r>");
                            }
                            Follow::Nothing => {}
                        }
                    }
                    None => {
                        props += &self.lists.number(&t, &l, level, &self.st, env.scope, size);
                    }
                }
            }
        }

        // Kenarlık yazıyı içeri iter; Word'de ise dışarıda durur. İç boşluk çizgisiz kenarda da vardır.
        let lines = s.para.borders();
        let pad = s.para.sides("padding").map(|p| p.clamp(0.0, 30.0));
        let room = [0, 1, 2, 3].map(|i| pad[i] + lines[i].as_ref().map_or(0.0, |l| l.width));
        // Girinti yazının başladığı yandan, kenarlık ve bölüm boşluğu kâğıdın solundan sayılır.
        let rtl = from_right(s.para.get("writing-mode"), env.rtl);
        let sides = [room[3] + env.shift[0], room[1] + env.shift[1]];
        left += sides[usize::from(rtl)];
        right += sides[usize::from(!rtl)];

        let mut before = s.para.len("margin-top").unwrap_or(0.0).max(0.0);
        let after = s.para.len("margin-bottom").unwrap_or(0.0).max(0.0);
        let gap = std::mem::take(&mut self.gap);
        before = if self.set.add_spacing {
            before + gap
        } else {
            before.max(gap)
        };
        let top = match env.place {
            Place::Body => brk.page() || brk == Break::Column || first_here,
            _ => first_here,
        };
        if top && !self.set.top_space {
            before = 0.0;
        }
        if let Some(k) = s.para.get("line-height").and_then(percent) {
            // İlk satırı daraltmayan eski ayar: Word motoru onu da daraltır, farkı geri verilir.
            if k < 1.0 && !self.set.shrink_first {
                before += (1.0 - k) * size * 1.15;
            }
        }
        if s.para.is("contextual-spacing", "true") {
            if let Some(Block::Par(p)) = out.last_mut() {
                if p.named == s.named && p.before >= 0.0 {
                    before = 0.0;
                }
            }
        }
        if let Some(Block::Par(p)) = out.last_mut() {
            if p.contextual && p.named == s.named && p.before >= 0.0 {
                p.after = 0.0;
            }
        }

        self.lost_picture(&s);
        let id = self.para_style(&key, env.scope, &s, rtl);
        let base = self.context(&key, env.scope, &s, env.back.as_deref());
        let mut inl = Inline::default();
        // Harf, paragrafın satır sayısından yüksek olamaz; tek satırda büyümez.
        let cap = s.drop_cap.filter(|_| env.place != Place::Banner).map(|d| {
            let lines = d.attr("lines").and_then(|l| l.parse::<f64>().ok());
            let own = text_lines(n, (env.width - left - right).max(12.0), size);
            (d, lines.unwrap_or(1.0).clamp(1.0, 12.0).min(own))
        });
        let cap = cap.filter(|(_, lines)| *lines > 1.0);
        if let Some((d, _)) = cap {
            inl.cap = cap_letters(d);
        }
        let spot = Spot {
            left,
            right,
            before,
            width: env.width,
            size,
        };
        match brk {
            Break::Page => props.push_str("<w:pageBreakBefore/>"),
            Break::Column => inl.push("<w:r><w:br w:type=\"column\"/></w:r>"),
            _ => {}
        }
        if let Some(l) = heading.filter(|l| *l <= 9) {
            let _ = write!(props, "<w:outlineLvl w:val=\"{}\"/>", l - 1);
        }
        inl.push(&sign);
        if let Some(i) = self.head_ids.get(&n.id()) {
            inl.push(&format!(
                "<w:bookmarkStart w:id=\"{i}\" w:name=\"_pf{i}\"/>"
            ));
        }
        for d in self.page_drawings(env) {
            let code = self.drawing(d, env, Some(spot))?;
            inl.draw(d, code);
        }
        let mut inner = env.clone();
        inner.width = (env.width - left - right).max(12.0);
        self.inline(n, &inner, &base, &mut inl, Some(spot), 0)?;
        inl.flush(&self.st);
        inl.brace(&self.st, &base);
        props.extend(inl.mark(&self.st));
        self.letters += inl.letters;

        // Asılı ilk satır gömme baş harfin üstüne binmesin.
        let capped = !inl.caps.trim().is_empty();
        let indent = if capped { first.max(0.0) } else { first };
        let _ = write!(
            props,
            "<w:ind w:left=\"{:.1}\" w:right=\"{:.1}\" w:firstLine=\"{:.1}\"/>",
            left * 20.0,
            right * 20.0,
            indent * 20.0
        );
        if inl.tabs || labelled {
            // Asılı girinti de bir sekme durağıdır; listenin kendi durağı onun yerine geçer.
            let hang = label_tab.or((first < 0.0).then_some(left));
            props += &self.tabs(&s, left, hang, env.width - right);
        }
        if room.iter().any(|r| *r > 0.0) {
            let join = u8::from(!s.para.is("join-border", "false"));
            // LibreOffice, bir bölümün sayfadaki ilk paragrafında üst kenarlığı ve boşluğu iki kez
            // sayar: 1 yalnız sayfa başında, 2 bölümün başında da.
            let twice = match env.place {
                Place::Body if env.inside => 1 + u8::from(opens),
                _ => 0,
            };
            let _ = write!(props, "<w:pBdr pfJoin=\"{join}\" pfTwice=\"{twice}\">");
            for (i, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
                match &lines[i] {
                    Some(b) => props += &b.word(side, pad[i]),
                    None if pad[i] > 0.0 => {
                        let _ = write!(
                            props,
                            "<w:{side} w:val=\"pfSpace\" w:space=\"{:.2}\"/>",
                            pad[i]
                        );
                    }
                    None => {}
                }
            }
            props.push_str("</w:pBdr>");
        }
        if let Some((d, lines)) = cap.filter(|_| capped) {
            let caps = (inl.caps.as_str(), lines);
            let at = (left + first.min(0.0), before);
            let cap = self.drop_cap(d, &s, &id, env.scope, caps, at);
            out.push(Block::Par(cap));
            // Harf paragrafın üst aralığını taşır.
        }
        out.push(Block::Par(Par {
            style: id,
            props,
            before,
            after,
            named: s.named,
            contextual: s.para.is("contextual-spacing", "true"),
            body: inl.finish(),
            section: None,
        }));
        Ok(())
    }
}

impl<'a> Writer<'a> {
    /// Paragrafın, hücrenin ya da bölümün zeminindeki resim çizilmez.
    fn lost_picture(&mut self, s: &Style<'a>) {
        let any = |i: Node| {
            i.attr("href").is_some_and(|h| !h.is_empty()) || i.kid("binary-data").is_some()
        };
        if s.image.is_some_and(any) {
            self.warn.add(Warning::UnsupportedImage);
        }
    }
}

/// Paragraf yeni sayfada ya da sütunda mı başlıyor?
fn starts_new(p: &Bag) -> bool {
    p.get("break-before").is_some_and(|b| b != "auto")
}

impl<'a> Writer<'a> {
    /// Paragrafta görünen ve gizlenmiş içerik var mı? Bütünüyle gizli paragraf satır da açmaz.
    fn visible(&self, n: Node<'a, 'a>, hidden: bool, scope: Scope, depth: usize) -> (bool, bool) {
        let (mut seen, mut unseen) = (false, false);
        for c in n.children() {
            if c.is_text() {
                if c.text().is_some_and(|t| !t.is_empty()) {
                    (seen, unseen) = (seen || !hidden, unseen || hidden);
                }
                continue;
            }
            if !c.is_element() {
                continue;
            }
            match c.local() {
                "span" | "a" | "meta" if depth < MAX_DEPTH => {
                    let own = c.attr("style-name").and_then(|s| {
                        let s = self.st.resolve("text", s, scope);
                        s.text.get("display").map(|d| d == "none")
                    });
                    let (a, b) = self.visible(c, own.unwrap_or(hidden), scope, depth + 1);
                    (seen, unseen) = (seen || a, unseen || b);
                }
                k if k.starts_with("bookmark")
                    || k.starts_with("change")
                    || k == "soft-page-break" => {}
                _ => (seen, unseen) = (seen || !hidden, unseen || hidden),
            }
            if seen {
                break;
            }
        }
        (seen, unseen)
    }

    /// Paragraf biçemini bir kez yazar; kimliğini verir. Girinti, aralık ve sekmeler paragrafın
    /// kendisinde yazılır.
    fn para_style(&mut self, name: &str, scope: Scope, s: &Rc<Style<'a>>, rtl: bool) -> String {
        let common = self.st.is_common("paragraph", name, scope);
        let mut id = match (common, scope) {
            (true, _) => name.to_owned(),
            (_, Scope::Body) => format!("a.{name}"),
            _ => format!("m.{name}"),
        };
        // Yönünü çevresinden alan biçem iki yönde de kullanılabilir.
        if rtl && !from_right(s.para.get("writing-mode"), false) {
            id.push_str(".rl");
        }
        let id = esc(&id).into_owned();
        if !self.para_styles.insert(id.clone()) {
            return id;
        }
        let p = &s.para;
        let mut o = String::new();
        if rtl {
            o.push_str("<w:bidi/>");
        }
        let align = match p.get("text-align") {
            Some("center") => "center",
            Some("justify") => "both",
            // Word'de sol ve sağ, yazının yönüne göredir.
            Some("end") => "right",
            Some("right") if !rtl => "right",
            Some("left") if rtl => "right",
            _ => "left",
        };
        let _ = write!(o, "<w:jc w:val=\"{align}\"/>");
        let count = |k: &str| {
            p.get(k)
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|n| n > 1)
        };
        let on = |o: &mut String, tag: &str, v: bool| {
            let _ = write!(o, "<w:{tag} w:val=\"{}\"/>", u8::from(v));
        };
        on(&mut o, "widowControl", count("widows") || count("orphans"));
        on(&mut o, "keepNext", p.is("keep-with-next", "always"));
        on(&mut o, "keepLines", p.is("keep-together", "always"));
        let size = s.text.len("font-size").unwrap_or(12.0);
        let line = if let Some(h) = p.get("line-height").filter(|h| *h != "normal") {
            match (percent(h), len(h)) {
                (Some(k), _) => Some((k.clamp(0.5, 20.0) * 240.0, "auto")),
                (_, Some(h)) if h > 0.0 => Some((h * 20.0, "exact")),
                _ => None,
            }
        } else if let Some(h) = p.len("line-height-at-least").filter(|h| *h > 0.0) {
            Some((h * 20.0, "atLeast"))
        } else {
            p.len("line-spacing")
                .filter(|h| *h > 0.0)
                .map(|h| ((1.0 + h / (size * 1.15)) * 240.0, "auto"))
        };
        if let Some((v, rule)) = line {
            let _ = write!(o, "<w:spacing w:line=\"{v:.2}\" w:lineRule=\"{rule}\"/>");
        }
        if let Some(c) = p.color("background-color") {
            let _ = write!(o, "<w:shd w:val=\"clear\" w:fill=\"{c}\"/>");
        }
        if s.text.is("hyphenate", "true") {
            self.hyphens = true;
        } else {
            o.push_str("<w:suppressAutoHyphens/>");
        }
        let _ = write!(
            self.style_xml,
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{id}\"/><w:pPr>{o}</w:pPr><w:rPr>{}</w:rPr></w:style>",
            self.st.run(&s.text, size, Script::Latin)
        );
        id
    }

    /// Sekme durakları, sütunun sol kenarından. ODF'te konum girintiden sayılır.
    fn tabs(&self, s: &Style<'a>, left: f64, label: Option<f64>, width: f64) -> String {
        let origin = if self.set.tabs_from_indent { left } else { 0.0 };
        let mut o = String::from("<w:tabs>");
        let mut put = |kind: &str, at: f64, lead: &str| {
            let _ = write!(
                o,
                "<w:tab w:val=\"{kind}\" w:pos=\"{:.1}\"{lead}/>",
                at * 20.0
            );
        };
        let mut last = origin;
        let stops: Vec<Node> = s
            .tabs
            .map(|t| t.kids("tab-stop").take(200).collect())
            .unwrap_or_default();
        if let Some(l) = label {
            put("left", l, "");
            // Girinti de duraktır; yalnız listenin ondan sonraki ilk durağı önüne geçer.
            let between = |t: &Node| {
                let at = t.attr("position").and_then(len).unwrap_or(0.0);
                (left..l).contains(&(origin + at))
            };
            if l < left - 0.5 || stops.iter().any(between) {
                put("left", left, "");
            }
        }
        for t in stops {
            let Some(at) = t.attr("position").and_then(len) else {
                continue;
            };
            let kind = match t.attr("type") {
                Some("right") => "right",
                Some("center") => "center",
                Some("char") => "decimal",
                _ => "left",
            };
            let text = t
                .attr("leader-text")
                .or_else(|| t.attr("leader-char"))
                .unwrap_or("");
            let lead = match (t.attr("leader-style").unwrap_or("none"), text.trim()) {
                ("none", "") => "",
                (_, ".") | ("dotted", "") => " w:leader=\"dot\"",
                (_, "-") => " w:leader=\"hyphen\"",
                (_, "·") => " w:leader=\"middleDot\"",
                ("none", _) => "",
                _ => " w:leader=\"underscore\"",
            };
            // Kenara dayalı durakta yuvarlama satırı taşırmasın.
            let to = if kind == "left" || self.set.tabs_over {
                origin + at
            } else {
                (origin + at).min(width - 0.1)
            };
            put(kind, to, lead);
            last = last.max(origin + at);
        }
        // Varsayılan duraklar da girintiden sayılır; Word'ünkiler kenardan.
        if origin.abs() > 0.5 {
            let step = self.tab_step;
            let mut k = ((last - origin) / step + 1e-6).floor() + 1.0;
            while origin + k * step < width - 1.0 && k < 80.0 {
                // Motor birbirine yarım puntodan yakın durakları tek sayar.
                if origin + k * step > last + 1.0 {
                    put("left", origin + k * step, "");
                }
                k += 1.0;
            }
        }
        o + "</w:tabs>"
    }

    /// Gömme baş harf: kendi çerçevesinde ayrı paragraf.
    fn drop_cap(
        &mut self,
        d: Node<'a, 'a>,
        s: &Style<'a>,
        style: &str,
        scope: Scope,
        (caps, lines): (&str, f64),
        (left, before): (f64, f64),
    ) -> Par<'a> {
        let size = s.text.len("font-size").unwrap_or(12.0);
        let pitch = size
            * 1.15
            * s.para
                .get("line-height")
                .and_then(percent)
                .unwrap_or(1.0)
                .clamp(0.5, 4.0);
        // Harfin tepesi ilk satırın büyük harf tepesine, tabanı son satırın tabanına oturur.
        let tall = (lines - 1.0) * pitch + size * 0.66;
        let big = tall / 0.66;
        let base = (lines - 1.0) * pitch + size * 0.92;
        let mut b = d
            .attr("style-name")
            .map(|n| self.st.resolve("text", n, scope).text.clone())
            .unwrap_or_default();
        b.set("font-size", format!("{big}pt"));
        let gap = d.attr("distance").and_then(len).unwrap_or(0.0);
        Par {
            style: style.to_owned(),
            props: format!(
                "<w:framePr w:dropCap=\"drop\" w:lines=\"{lines:.0}\" w:h=\"{:.1}\" w:hRule=\"exact\" w:hSpace=\"0\" w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"text\" w:x=\"{:.1}\" w:y=\"{:.1}\"/><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"{:.1}\" w:lineRule=\"exact\"/><w:ind w:left=\"0\" w:right=\"{:.1}\" w:firstLine=\"0\"/>",
                (lines * pitch - 1.0) * 20.0,
                left * 20.0,
                0.0,
                base / 0.8 * 20.0,
                gap * 20.0
            ),
            before: -1.0,
            after: before,
            body: format!(
                "<w:r><w:rPr>{}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                self.st.run(&b, big, Script::Latin),
                esc(caps.trim())
            ),
            ..Default::default()
        }
    }

    fn finish(mut self, meta: Option<Node>) -> Result<Converted, OfficeError> {
        let base = self.st.resolve("paragraph", "", Scope::Body);
        let mut run = self.st.run(&base.text, 12.0, Script::Latin);
        if base.text.get("font-size").is_none() {
            run.push_str("<w:sz w:val=\"24\"/>");
        }
        if self.st.font(&base.text, "").is_none() {
            run.push_str("<w:rFonts w:ascii=\"Liberation Serif\"/>");
        }
        // Belgenin genel biçemi: e-kitabın dili de buradan okunur.
        let normal = ["Standard", "Normal"]
            .into_iter()
            .find(|n| self.st.is_common("paragraph", n, Scope::Body));
        if let Some(n) = normal {
            let s = self.st.resolve("paragraph", n, Scope::Body);
            self.para_style(n, Scope::Body, &s, false);
        }
        let mut styles = format!(
            "<w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr>{run}</w:rPr></w:rPrDefault></w:docDefaults>{}</w:styles>",
            self.style_xml
        );
        if let Some(n) = normal {
            let from = format!("<w:style w:type=\"paragraph\" w:styleId=\"{n}\">");
            let to = format!("<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"{n}\">");
            styles = styles.replacen(&from, &to, 1);
        }
        self.pack.xml("word/styles.xml", &styles)?;
        self.rels.add("styles", "word/styles.xml", false);
        self.rels.add("settings", "word/settings.xml", false);
        if !self.lists.xml().is_empty() {
            let xml = format!("<w:numbering {NS}>{}</w:numbering>", self.lists.xml());
            self.pack.xml("word/numbering.xml", &xml)?;
            self.rels.add("numbering", "word/numbering.xml", false);
        }
        for (i, kind) in ["footnote", "endnote"].iter().enumerate() {
            let body = std::mem::take(&mut self.notes[i]);
            if body.is_empty() {
                continue;
            }
            let part = format!("word/{kind}s.xml");
            let line = self.note_line(kind);
            self.pack
                .xml(&part, &format!("<w:{kind}s {NS}>{line}{body}</w:{kind}s>"))?;
            let rels = std::mem::take(&mut self.note_rels[i]);
            self.pack.rels(&part, &rels)?;
            self.rels.add(&format!("{kind}s"), &part, false);
        }
        self.pack.rels("word/document.xml", &self.rels)?;
        let mut top = Rels::default();
        top.add("officeDocument", "word/document.xml", false);
        if let Some(m) = meta {
            let get = |k: &str| {
                m.kid(k)
                    .and_then(|n| n.text())
                    .map(|t| esc(t.trim()).into_owned())
                    .unwrap_or_default()
            };
            let by = match get("creator") {
                c if c.is_empty() => get("initial-creator"),
                c => c,
            };
            let core = format!(
                "<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:creator>{by}</dc:creator><dc:language>{}</dc:language></cp:coreProperties>",
                get("title"),
                get("language")
            );
            self.pack.xml("docProps/core.xml", &core)?;
            top.add("core-properties", "docProps/core.xml", false);
        }
        self.pack.rels("", &top)?;
        Ok(Converted {
            data: self.pack.finish()?,
            warnings: self.warn.into_vec(),
        })
    }

    /// Dipnotların üstündeki çizgi, sayfa biçeminde yazıldığı gibi.
    fn note_line(&mut self, kind: &str) -> String {
        let master = self.used_masters.first().copied().unwrap_or("");
        let l = self.layout_of(master);
        let node = self
            .master(master)
            .and_then(|m| m.attr("page-layout-name"))
            .and_then(|n| self.st.node("page-layout", n, Scope::Master))
            .and_then(|n| n.kid("page-layout-properties"))
            .and_then(|p| p.kid("footnote-sep"));
        let get = |k: &str, d: f64| {
            node.and_then(|n| n.attr(k))
                .and_then(len)
                .unwrap_or(d)
                .clamp(0.0, 200.0)
        };
        // Çizgi tanımlıysa yazılmamış uzaklık sıfırdır.
        let gap = if node.is_some() { 0.0 } else { 2.9 };
        let wide = l.paper.width();
        let share = node
            .and_then(|n| n.attr("rel-width"))
            .and_then(percent)
            .unwrap_or(0.25)
            .clamp(0.0, 1.0);
        // Kendi sayfasındaki son notların üstünde çizgi yoktur.
        let alone = kind == "endnote" && !self.set.notes_follow;
        let share = if alone { 0.0 } else { share };
        let gap = if alone { 0.0 } else { gap };
        let (above, below, thick) = (
            get("distance-before-sep", gap),
            get("distance-after-sep", gap),
            get("width", 0.5),
        );
        let color = node
            .and_then(|n| n.attr("color"))
            .and_then(super::color)
            .unwrap_or("000000".into());
        let line = if share > 0.0 && thick > 0.0 {
            format!("<w:pBdr><w:top w:val=\"single\" w:sz=\"{:.1}\" w:space=\"0\" w:color=\"{color}\"/></w:pBdr>", thick * 8.0)
        } else {
            String::new()
        };
        let room = wide * (1.0 - share);
        let (left, right) = match node.and_then(|n| n.attr("adjustment")) {
            Some("right") => (room, 0.0),
            Some("center") => (room / 2.0, room / 2.0),
            _ => (0.0, room),
        };
        format!(
            "<w:{kind} w:id=\"0\" w:type=\"separator\"><w:p><w:pPr>{line}<w:spacing w:before=\"{:.1}\" w:after=\"0\" w:line=\"{:.1}\" w:lineRule=\"exact\"/><w:ind w:left=\"{:.1}\" w:right=\"{:.1}\"/></w:pPr></w:p></w:{kind}>",
            above * 20.0,
            below.max(1.0) * 20.0,
            left * 20.0,
            right * 20.0
        )
    }
}

/// Yazının kaç satır tutacağı; harf genişliği ortalamadır, kuşkuda bir satır fazla.
fn text_lines(n: Node, width: f64, size: f64) -> f64 {
    let breaks = n
        .descendants()
        .filter(|d| d.local() == "line-break")
        .count();
    let letters = words(&plain(n)).chars().count();
    (letters as f64 * size * 0.52 / width).ceil() + breaks as f64
}

/// Gömme baş harfte ayrılacak harf sayısı.
fn cap_letters(d: Node) -> usize {
    match d.attr("length") {
        Some("word") => 64,
        Some(n) => n.parse().unwrap_or(1).min(64),
        None => 1,
    }
}

/// Öğenin düz yazısı.
fn plain(n: Node) -> String {
    n.descendants()
        .filter(|t| t.is_text())
        .filter_map(|t| t.text())
        .collect()
}

/// Boşlukları teke indirilmiş yazı.
fn words(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Bağlantı adresindeki `%20` gibi kaçışlar.
fn unescape(t: &str) -> String {
    let b = t.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: Option<&u8>| c.and_then(|c| char::from(*c).to_digit(16));
        match (b[i], hex(b.get(i + 1)), hex(b.get(i + 2))) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| t.to_owned())
}
