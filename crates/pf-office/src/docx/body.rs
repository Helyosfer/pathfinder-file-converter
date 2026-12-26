//! Paragraflar ve yazı parçaları.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::rc::Rc;

use roxmltree::{Node, NodeId};

use super::field::{computed, form, unclosed, Computed, Field, Form};
use super::math::{display_align, run_format};
use super::picture::{Drawn, From, Wrap};
use super::style::{ordinal, Counters, Edges, LineRule, Numbering, ParaProps, RunProps, Styles};
use super::symbol::{lost, symbols};
use crate::package::{Package, Rel};
use crate::typeset::{
    fit_font, invisible, is_rtl, lit, map_font, pt, rgb, Fonts, Images, LineMetrics, SYMBOLS,
};
use crate::warning::{Warning, Warnings};
use crate::xlsx::styles::Palette;
use crate::xml::NodeExt;
use crate::{faces, Locale, OfficeError};

/// Motorda "sonraki sayfaya geç" işareti (vendor/typst-layout, `wrap.rs`). Motorun kendi sayfa sonu
/// yeni bir sayfa dizisi başlatır: ilk sayfanın kenar boşlukları yeniden uygulanır, kaplarda yazılamaz.
pub(super) const NEXT_PAGE: &str = "#place(left, clearance: 7000000pt, [])\n";

/// Genişliği olmayan, yazısız satırın en az yüksekliğini tutan harf.
const FLOOR: &str = "\u{200c}";

/// Genişliği olmayan, satırda her zaman yazısı kadar yükseklik tutan harf.
const STRUT: &str = "\u{2060}";

/// İç içe tablo, kutu ve içerik denetimi sınırı.
const MAX_DEPTH: usize = 24;

/// Blok düzeyindeki öğeler: içerik denetimleri, düzeltme kapları ve seçenekli içerik açılır. Tek
/// başına duran formül bir paragraf sayılır.
pub(crate) fn flatten<'a>(n: Node<'a, 'a>, out: &mut Vec<Node<'a, 'a>>) {
    let mut open = vec![n.children()];
    while let Some(next) = open.last_mut().map(Iterator::next) {
        let Some(c) = next else {
            open.pop();
            continue;
        };
        let inner = match c.local() {
            "p" | "tbl" | "oMath" | "oMathPara" => {
                out.push(c);
                None
            }
            "sdt" => c.kid("sdtContent"),
            "customXml" | "ins" | "moveTo" | "smartTag" => Some(c),
            "AlternateContent" => choice(c),
            _ => None,
        };
        open.extend(inner.map(|x| x.children()));
    }
}

/// `mc:AlternateContent` içinden okunacak olan: yeni biçim, o yoksa eskisi.
pub(super) fn choice<'a, 'i>(n: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    n.kid("Choice").or_else(|| n.kid("Fallback"))
}

/// Formül, paragrafı olmadan gövdede duruyor.
fn bare_math(n: Node) -> bool {
    matches!(n.local(), "oMath" | "oMathPara")
}

/// Yazının içinde bulunduğu yer.
#[derive(Clone)]
pub(crate) struct Env<'r> {
    /// Belgenin varsayılanları.
    pub para: ParaProps,
    pub run: RunProps,
    /// İçinde bulunulan hücreye tablo stilinin verdiği biçim.
    pub table: Option<StyleProps>,
    pub rels: &'r HashMap<String, Rel>,
    /// Kullanılabilir genişlik, punto.
    pub width: f64,
    pub left_margin: f64,
    pub depth: usize,
    pub banner: bool,
    /// Yer sayfalara bölünmez (üst ve alt bilgi, metin kutusu): tablo satırları da bölünmez. Motor
    /// bölünebilen satırı kalan yere sığdırır, zemini ve çizgileri kısa kalırdı.
    pub solid: bool,
    /// Üst bilginin sayfanın tepesinden uzaklığı.
    pub banner_top: Option<f64>,
    /// İçinde bulunulan hücrenin zemini.
    pub back: Option<String>,
    /// Paragrafın alt aralığı sayfa sonunda yok sayılır (hücre dışında).
    pub loose_end: bool,
    /// Kâğıt boyutu ve kenar boşlukları (üst, sağ, alt, sol).
    pub page: (f64, f64),
    pub margins: [f64; 4],
}

impl<'r> Env<'r> {
    pub fn body(w: &Writer, rels: &'r HashMap<String, Rel>, width: f64) -> Self {
        Env {
            para: w.styles.para.clone(),
            run: w.styles.run.clone(),
            table: None,
            rels,
            width,
            left_margin: 72.0,
            depth: 0,
            banner: false,
            solid: false,
            banner_top: None,
            back: None,
            loose_end: true,
            page: (612.0, 792.0),
            margins: [72.0; 4],
        }
    }

    /// Gövde sayfada birden çok sütuna bölünmüş.
    pub fn in_columns(&self) -> bool {
        let [_, right, _, left] = self.margins;
        self.depth == 0 && !self.banner && self.width + 1.0 < self.page.0 - left - right
    }
}

/// HTML'den gelen "otomatik" paragraf aralığı.
const AUTO_SPACE: f64 = 14.0;
/// HTML aralığı kapalıysa otomatik aralık (ECMA-376, `doNotUseHTMLParagraphAutoSpacing`).
const FIXED_AUTO_SPACE: f64 = 5.0;

/// Bir önceki bloktan kalan aralık.
#[derive(Debug, Default)]
pub(crate) struct Gap {
    after: f64,
    /// `after` otomatik aralıktır.
    auto: bool,
    /// Son satırın altındaki satır aralığı payı: sayfa sonunda taşabilir, sonraki bloğu iter.
    pub hang: f64,
    /// Paragrafın boş bir satırının yüksekliği (yalnız ODT).
    pub line: f64,
    pub style: Option<String>,
    contextual: bool,
    /// Önceki paragraf bu (soyut) listenin satırıdır.
    list: Option<String>,
    /// Önceki paragrafın kenarlığı bununla aynıdır; ikisi tek kutudur.
    boxed: bool,
    /// Sayfa ya da hücre başı: ilk paragrafın üst aralığı korunur.
    strong: bool,
    /// Üst aralığın sayfa ya da bölüm başında yutulan kısmı.
    absorb: f64,
    /// Elle konan sayfa sonundan hemen sonrası.
    broken: bool,
}

impl Gap {
    pub fn start() -> Self {
        Gap {
            strong: true,
            ..Default::default()
        }
    }

    /// Tablodan sonra; alt kenarlık ardından geleni iter.
    pub fn after_table(rule: f64, mark: Option<String>) -> Self {
        Gap {
            hang: rule,
            style: mark,
            ..Default::default()
        }
    }

    /// Hücrenin ilk paragrafı: belge sırasında önündeki paragrafın stiliyle karşılaştırılır.
    pub fn cell_after(style: Option<String>) -> Self {
        Gap {
            style,
            ..Gap::start()
        }
    }

    /// Sayfa sonundan sonra: Word ilk paragrafın üst aralığını yok sayar.
    pub fn page() -> Self {
        Gap::broken(false)
    }

    fn broken(keeps: bool) -> Self {
        Gap {
            absorb: if keeps { 0.0 } else { f64::INFINITY },
            broken: true,
            ..Gap::start()
        }
    }

    /// Yeni sayfada başlayan bölüm: önceki paragrafın alt aralığı üst aralıktan düşülür.
    pub fn section(&self) -> Self {
        Gap {
            absorb: self.after,
            style: self.style.clone(),
            contextual: self.contextual,
            ..Gap::start()
        }
    }

    /// Sayfanın başında mı?
    pub fn fresh(&self) -> bool {
        self.strong
    }

    /// Ardından gelen bloğa bırakılan yer.
    pub fn below(&self) -> f64 {
        self.after + self.hang
    }

    /// Hücre sonunda kalan yer; liste dışındaki otomatik aralık orada düşer. `next`: belge sırasında
    /// ardından gelen paragrafın stili.
    pub fn cell_end(&self, next: Option<&str>) -> f64 {
        let auto = self.auto && self.list.is_none();
        let tight = self.contextual && self.style.is_some() && self.style.as_deref() == next;
        self.hang + if auto || tight { 0.0 } else { self.after }
    }

    /// Tablodan önce: "aynı stilde aralık bırakma" ilk hücrenin paragrafına bakar.
    pub fn meets(&mut self, next: Option<&str>) {
        if self.contextual && self.style.is_some() && self.style.as_deref() == next {
            self.after = 0.0;
        }
    }
}

/// Sekmenin gittiği yer; sayılar motorla ortaktır.
#[derive(Clone, Copy)]
enum TabKind {
    /// Sıradaki durak.
    Next = 0,
    /// Satırın sonu ve ortası (`w:ptab`).
    End = 1,
    Middle = 2,
    /// Liste etiketinin ardındaki; satır ondan sonra da kırılabilir.
    Label = 3,
}

/// Paragrafı bölen işaret.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Page,
    Column,
}

pub(super) enum Piece {
    Code(String),
    /// Sekme: motorun yerleştireceği boşluk ve durağa göre çizilebilecek dolgular.
    Tab(String),
    /// Elle konan satır sonu.
    Break(String),
    PageBreak,
    ColumnBreak,
}

#[derive(Default)]
pub(super) struct Inline {
    pub pieces: Vec<Piece>,
    over: Vec<String>,
    wraps: Vec<Wrap>,
}

pub(crate) type StyleProps = Rc<(ParaProps, RunProps)>;

pub(crate) struct Writer<'a, 'w> {
    pub pkg: &'a Package<'a>,
    pub fonts: &'a Fonts,
    pub styles: &'a Styles<'a>,
    pub(super) numbering: Numbering,
    pub warn: &'w mut Warnings,
    pub(super) tab_step: f64,
    pub old_tables: bool,
    /// Eski kipte tablo stilinin boyu ve hizası, "Normal"in 12 punto ve sola yazılışını yener.
    pub weak_normal: bool,
    pub font_table: super::font::FontTable,
    /// Belgeyi Word kaydetmiş: tablo ızgaraları onun kendi hesabıdır.
    pub from_word: bool,
    pub add_spacing: bool,
    /// Elle konan sayfa sonundan sonraki paragrafın üst aralığı korunur (belge öyle istiyorsa).
    pub space_after_break: bool,
    /// "Paragraf işaretini hep sayfa sonundan sonraya taşı": işaret yeni sayfada bir satırdır.
    pub mark_moves: bool,
    /// Asılı girinti sekme durağı sayılmaz.
    pub no_hanging_tab: bool,
    /// Yaslı paragrafta elle bölünen satır yaslanmaz.
    pub loose_breaks: bool,
    /// Gösterim formülünün hizası ve sınırların işlecin altında, üstünde duruşu (integral, öteki).
    pub math_align: String,
    pub math_limits: (bool, bool),
    /// Paragrafta formülden başka bir şey yok.
    pub math_alone: bool,
    pub page_format: Option<String>,
    pub images: Images,
    pub image_names: HashMap<String, Option<String>>,
    /// Dipnot ve son notlar.
    pub notes: [Option<(Node<'a, 'a>, HashMap<String, Rel>)>; 2],
    note_count: [i64; 2],
    note_lists: [Counters; 2],
    /// Yazılmakta olan notun numarası.
    note_mark: Option<NoteMark>,
    /// Numarası sayfaya bağlı notların sayısı.
    page_notes: usize,
    /// Belgenin sonuna konacak notlar.
    pub endnotes: String,
    run_names: HashMap<String, usize>,
    pub(super) run_defs: String,
    /// ODT'nin bağlı çerçevelerinin yazıları: zincirin sırası → kod (`linked.rs`).
    pub(super) linked: BTreeMap<usize, String>,
    metrics: HashMap<String, LineMetrics>,
    para_cache: HashMap<String, StyleProps>,
    bookmarks: HashMap<String, usize>,
    placed: HashSet<usize>,
    fields: Vec<Field>,
    /// Yazılmakta olan metnin (gövde, üst bilgi, not, kutu) sonu olmayan alanları.
    pub(super) unclosed: HashSet<NodeId>,
    pub palette: &'a Palette,
    pub locale: Locale,
    /// Sıradaki paragrafa tutturulacak nesneler.
    pub pending: Vec<Wrap>,
    /// Bölümde yazının yanından aktığı bir nesne var.
    pub wrapped: bool,
    /// Paragrafta sağdan sola yazı var.
    rtl_text: bool,
    /// Yazılmakta olan parça bir liste etiketidir.
    label: bool,
    /// Üst ve alt bilgilerin ortak liste sayaçları.
    banner_lists: Counters,
    /// Paragrafın satırları arasına konan ek satır aralığı.
    lead: f64,
    /// Paragrafın zemini koyu: rengi "otomatik" olan yazı beyazdır.
    dark: bool,
    /// Bölümün satır ızgarası; tabloda ve üst bilgide uygulanmaz.
    pub grid: Option<f64>,
    on_grid: bool,
    /// Belge otomatik heceleme istiyor.
    pub hyphens: bool,
    /// ODT'den çevrilmiş belge: Word'ün değil LibreOffice'in kuralları geçerlidir.
    pub open_document: bool,
    /// Bu bölümün ardından yeni sayfa başlıyor.
    pub page_follows: bool,
    /// Yazı tipinin kendi satır arası boşluğu sayılmaz (ODT'nin eski ayarı).
    pub no_leading: bool,
    /// ODT'nin üst ya da alt bilgisi bölüm adını gösteriyor: başlıklar kaydedilir.
    pub track_chapters: bool,
    /// Başlıklar: düzey, numara, yazı. Sıraları `<h…>` işaretidir.
    chapters: Vec<(usize, String, String)>,
    /// Yazılmakta olan paragrafın liste etiketi.
    label_text: String,
    /// Sonraki paragrafın kenarlığı da aynıdır.
    box_goes_on: bool,
    /// Paragraflar ortak bir kutunun içine yazılıyor.
    shared: Option<Shared>,
    /// Bu derinlikteki tablo paragraflara açılır.
    pub deepest: usize,
    /// Yazılmakta olan bölümün sırası ve onu taşıyan sayfaların `<sec…>` işareti.
    pub section: usize,
    pub page_run: usize,
    /// O sayfaların numarası buradan başlar.
    pub page_start: Option<i64>,
    /// Bir bölümde numaralar baştan başlıyor.
    pub renumbered: bool,
    /// Sayfa numarası gösterilen yer imleri; yer iminin bölümündeki numara biçimi.
    shown_pages: std::collections::BTreeSet<usize>,
    page_forms: HashMap<usize, String>,
    /// Dipnotların ve son notların numaralanması.
    pub note_rules: [NoteRule; 2],
    /// Yüksekliği kesin olduğu için taşanı kesilen bir hücre var.
    pub cuts: bool,
    /// Yazılan ya da bilerek atlanan (alan kodu, gizli) metin düğümleri; bkz. [`Writer::unread`].
    read: HashSet<usize>,
}

/// Notun işareti: yazısı ya da onu sayfasına göre bulan kod.
#[derive(Clone)]
enum NoteMark {
    Text(String),
    OnPage(String),
}

/// Notların numaralanması (`w:footnotePr`, `w:endnotePr`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NoteRule {
    pub format: String,
    pub start: i64,
    pub each_page: bool,
    pub each_section: bool,
}

impl NoteRule {
    fn usual(format: &str) -> Self {
        NoteRule {
            format: format.to_owned(),
            start: 1,
            ..Default::default()
        }
    }

    /// `n`de yazılanlar öncekilerin yerine geçer.
    pub fn over(&self, n: Option<Node>) -> Self {
        let mut out = self.clone();
        let Some(n) = n else { return out };
        if let Some(f) = n.val("numFmt") {
            out.format = f.to_owned();
        }
        if let Some(v) = n.val("numStart").and_then(|v| v.parse().ok()) {
            out.start = i64::clamp(v, 0, 1_000_000);
        }
        if let Some(r) = n.val("numRestart") {
            (out.each_page, out.each_section) = (r == "eachPage", r == "eachSect");
        }
        out
    }
}

/// Sayıyı `w:numFmt` biçimiyle yazan Typst işlevi.
fn number_form(format: &str) -> String {
    match format {
        "lowerRoman" => "numbering.with(\"i\")",
        "upperRoman" => "numbering.with(\"I\")",
        "lowerLetter" => "pf-letters.with(97)",
        "upperLetter" => "pf-letters.with(65)",
        "decimalZero" => "pf-digits.with(2)",
        "numberInDash" => "n => \"- \" + str(n) + \" -\"",
        "ordinal" => "pf-ordinal",
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" => "numbering.with(\"①\")",
        "chineseCounting"
        | "chineseCountingThousand"
        | "japaneseCounting"
        | "ideographDigital"
        | "taiwaneseCounting"
        | "taiwaneseCountingThousand" => "numbering.with(\"一\")",
        _ => "str",
    }
    .to_owned()
}

/// Aynı kenarlıklı paragrafların tek kutusu (yalnız ODT): LibreOffice kutuyu her sayfanın sonunda
/// kapatır, sonraki sayfada yeniden açar.
#[derive(Default)]
struct Shared {
    /// Kutunun üstünde kalan aralık: sayfa başında korunan ve korunmayan.
    top: f64,
    above: f64,
    /// Kutunun ayarları; ilk paragraf yazılınca dolar.
    look: Option<String>,
    lifted: String,
}

impl<'a, 'w> Writer<'a, 'w> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        pkg: &'a Package<'a>,
        fonts: &'a Fonts,
        styles: &'a Styles<'a>,
        numbering: Numbering,
        warn: &'w mut Warnings,
        tab_step: f64,
        old_tables: bool,
        palette: &'a Palette,
        locale: Locale,
    ) -> Self {
        Writer {
            pkg,
            fonts,
            styles,
            numbering,
            warn,
            tab_step,
            old_tables,
            weak_normal: false,
            font_table: Default::default(),
            from_word: false,
            add_spacing: false,
            space_after_break: false,
            mark_moves: false,
            no_hanging_tab: false,
            loose_breaks: false,
            math_align: "centerGroup".into(),
            math_limits: (false, true),
            math_alone: false,
            page_format: None,
            images: Images::new(),
            image_names: HashMap::new(),
            notes: [None, None],
            note_count: [0; 2],
            note_lists: Default::default(),
            note_mark: None,
            page_notes: 0,
            endnotes: String::new(),
            run_names: HashMap::new(),
            run_defs: String::new(),
            linked: BTreeMap::new(),
            metrics: HashMap::new(),
            para_cache: HashMap::new(),
            bookmarks: HashMap::new(),
            placed: HashSet::new(),
            fields: vec![],
            unclosed: HashSet::new(),
            palette,
            locale,
            pending: vec![],
            wrapped: false,
            rtl_text: false,
            label: false,
            banner_lists: Counters::default(),
            lead: 0.0,
            dark: false,
            grid: None,
            on_grid: false,
            hyphens: false,
            open_document: false,
            page_follows: false,
            no_leading: false,
            track_chapters: false,
            chapters: vec![],
            label_text: String::new(),
            box_goes_on: false,
            shared: None,
            deepest: usize::MAX,
            section: 1,
            page_run: 0,
            page_start: None,
            renumbered: false,
            shown_pages: Default::default(),
            page_forms: HashMap::new(),
            note_rules: [NoteRule::usual("decimal"), NoteRule::usual("lowerRoman")],
            cuts: false,
            read: HashSet::new(),
        }
    }

    pub fn known_bookmark(&mut self, name: &str) {
        let n = self.bookmarks.len();
        self.bookmarks.entry(name.to_owned()).or_insert(n);
    }

    /// Bağlantısı olup kendisi çıktıya girmeyen yer imleri (gizli yazıda, üst bilgide); eksik
    /// işaret dizgiyi durdurur. `all`: üst bilgi ölçümünde hiçbiri yerinde değildir.
    pub fn missing_bookmarks(&self, all: bool) -> String {
        let mut ids: Vec<_> = self
            .bookmarks
            .values()
            .filter(|i| all || !self.placed.contains(i))
            .collect();
        ids.sort();
        ids.iter()
            .map(|i| format!("#[#metadata(none) <b{i}>]"))
            .collect()
    }

    /// Yaslı satırda sözcük arası boşluğun en azı ve en çoğu, yüzde. Her paragraf bunu kendi yazar:
    /// üst bilgiler sayfanın ayarlarını devralmaz. En az boşluğun yazılması motora paragraf
    /// sonundaki boşlukların satırdan taşacağını da söyler.
    pub fn word_space(&mut self, min: u32, max: u32) {
        let _ = writeln!(
            self.run_defs,
            "#let squeeze = (spacing: (min: {min}%, max: {max}%))"
        );
    }

    /// Kullanılan yazı biçimlerinin ve gösterilen sayfa numaralarının tanımları.
    pub fn definitions(&self) -> String {
        let mut out = self.run_defs.clone();
        for i in &self.shown_pages {
            let f = self.page_forms.get(i).map_or("", String::as_str);
            let _ = writeln!(out, "#let pf-form{i} = {}", number_form(f));
        }
        out
    }

    /// Sayfadaki bölümün adını bulan işlev. `probe`: üst bilgiler ölçülürken başlıklar yoktur.
    pub fn chapter_list(&self, probe: bool) -> String {
        if !self.track_chapters {
            return String::new();
        }
        let mut list = String::new();
        for (i, (level, number, name)) in self.chapters.iter().enumerate().filter(|_| !probe) {
            let _ = write!(list, "(<h{i}>, {level}, {}, {}), ", lit(number), lit(name));
        }
        format!(
            r#"#let chapters = ({list})
#let chapter(level, last, top, part) = context {{
  let found = none
  for (mark, l, number, name) in chapters {{
    let at = locate(mark)
    if at.page() > here().page() {{ break }}
    if found == none or l <= level and (at.page() < here().page() or last or at.position().y < top) {{
      found = part(number, name)
    }}
  }}
  if found == none {{ "\u{{200b}}" }} else {{ found }}
}}
"#
        )
    }

    /// Motorun kendi yazdığı yerler (dipnot numarası) belgenin yazı tipini kullanır.
    pub fn base_text(&mut self) -> String {
        let mut r = self.styles.run.clone();
        r.over(
            &self
                .style_props(self.styles.default_para.clone().as_deref())
                .1,
        );
        let own = self.real_font(r.font.as_deref().unwrap_or("Times New Roman"));
        let (family, _) = map_font(&own, self.fonts);
        format!("#set text(font: ({}, \"DejaVu Sans\"))\n", lit(&family))
    }

    /// Yeni bölümde notların numaralanması; bölüm istiyorsa baştan.
    pub fn number_notes(&mut self, rules: [NoteRule; 2], first: bool) {
        for (k, r) in rules.iter().enumerate() {
            if first || r.each_section {
                self.note_count[k] = r.start - 1;
            }
        }
        self.note_rules = rules;
    }

    pub fn blocks(
        &mut self,
        nodes: &[Node<'_, '_>],
        env: &Env,
        gap: &mut Gap,
        top_level: bool,
    ) -> Result<String, OfficeError> {
        let mut out = String::new();
        let outer = std::mem::take(&mut self.pending);
        let outer_text = (self.rtl_text, self.lead, self.on_grid, self.dark);
        let outer_math = self.math_alone;
        // Dipnot ve kutu, içinde durduğu paragrafın kenarlığına karışmaz.
        let outer_box = self.box_goes_on;
        let mut i = 0;
        while let Some(mut n) = nodes.get(i) {
            i += 1;
            // İşareti silinmiş paragraf (değişiklik izleme) sonrakiyle birleşir.
            let from = i - 1;
            while lost_mark(*n) && nodes.get(i).is_some_and(|o| o.local() == "p") {
                n = &nodes[i];
                i += 1;
            }
            let ahead = &nodes[from..i - 1];
            if lost_mark(*n) && nodes.get(i).is_some_and(|o| o.local() == "tbl") && bare(*n) {
                self.warn.add(Warning::TrackedChanges);
                continue;
            }
            if n.local() == "tbl" {
                self.table(*n, env, gap, &mut out)?;
                continue;
            }
            // Hücredeki çerçeve ayarı eski belgelerde tablonun kendisine aittir; hücrede uygulanmaz.
            let frame = (env.depth == 0).then(|| frame_of(*n)).flatten();
            if let Some(fr) = frame {
                // Aynı çerçeveyi yazan ardışık paragraflar tek çerçevedir.
                let same = |o: &&Node| {
                    frame_of(**o).is_some_and(|f| {
                        f.attributes().len() == fr.attributes().len()
                            && f.attributes()
                                .zip(fr.attributes())
                                .all(|(a, b)| (a.name(), a.value()) == (b.name(), b.value()))
                    })
                };
                let count = 1 + nodes[i..].iter().take_while(same).count();
                self.framed(fr, &nodes[i - 1..i - 1 + count], env, &mut out)?;
                i += count - 1;
                continue;
            }
            let count = self.shared_box(&nodes[i - 1..]);
            if count > 1 {
                self.shared = Some(Shared::default());
                let mut inner = String::new();
                for p in &nodes[i - 1..i - 1 + count] {
                    self.paragraph(&[], *p, env, gap, false, &mut inner)?;
                }
                let b = self.shared.take().unwrap_or_default();
                if b.top > 0.0 {
                    let _ = writeln!(out, "#v({})", pt(b.top));
                }
                let _ = writeln!(
                    out,
                    "#block(width: 100%, above: {}, below: 0pt{})[#block({})[\n{inner}]]",
                    pt(b.above),
                    b.lifted,
                    b.look.as_deref().unwrap_or("width: 100%")
                );
                i += count - 1;
                continue;
            }
            let next = nodes.get(i).filter(|o| o.local() == "p");
            self.box_goes_on = next.is_some_and(|o| self.same_box(*n, *o));
            self.paragraph(ahead, *n, env, gap, top_level, &mut out)?;
        }
        self.flush(gap, &mut out);
        self.pending = outer;
        (self.rtl_text, self.lead, self.on_grid, self.dark) = outer_text;
        self.math_alone = outer_math;
        self.box_goes_on = outer_box;
        Ok(out)
    }

    /// Baştan kaç paragraf [`Shared`] kutuya girer? Kutunun içinde sayfa sonu ve yüzen nesne
    /// olamaz; çizgisiz ve zeminsiz kutuya gerek yoktur.
    fn shared_box(&mut self, nodes: &[Node]) -> usize {
        if !self.open_document || self.wrapped || !self.pending.is_empty() {
            return 0;
        }
        let drawn = |p: &Node| {
            let b = p.kid("pPr").and_then(|p| p.kid("pBdr"));
            b.is_some_and(|b| b.children().any(|s| s.attr("val") != Some("pfSpace")))
        };
        let plain = |p: &Node| {
            !p.descendants().any(|d| match d.local() {
                "br" => matches!(d.attr("type"), Some("page" | "column")),
                "anchor" | "sectPr" => true,
                _ => false,
            })
        };
        if !nodes.first().is_some_and(|p| drawn(p) && plain(p)) {
            return 0;
        }
        let shade = self.para_props(nodes[0]).shade;
        let mut n = 1;
        while let Some(b) = nodes.get(n).filter(|b| b.local() == "p" && plain(b)) {
            if self.breaks_before(*b)
                || !self.same_box(nodes[n - 1], *b)
                || self.para_props(*b).shade != shade
            {
                break;
            }
            n += 1;
        }
        // Yarım kalan kutu iki parçaya bölünmesin.
        let more = nodes.get(n).is_some_and(|b| b.local() == "p");
        if more && self.same_box(nodes[n - 1], nodes[n]) {
            return 0;
        }
        n
    }

    /// Biçemi ve kendi ayarlarıyla paragraf; listeninkiler olmadan.
    fn para_props(&mut self, p: Node) -> ParaProps {
        let ppr = p.kid("pPr");
        let id = ppr.and_then(|n| n.val("pStyle")).map(str::to_owned);
        let id = id.or_else(|| self.styles.default_para.clone());
        let mut q = self.style_props(id.as_deref()).0.clone();
        q.over(&ParaProps::read(ppr));
        q
    }

    /// Word, kenarlığı ve girintisi aynı olan ardışık paragrafları tek kutuya alır.
    fn same_box(&mut self, a: Node, b: Node) -> bool {
        // ODT'de paragraf, sonrakiyle ortak kutuyu istemeyebilir.
        let own = a.kid("pPr").and_then(|p| p.kid("pBdr"));
        if own.and_then(|b| b.attr("pfJoin")) == Some("0") {
            return false;
        }
        let (a, b) = (self.para_props(a), self.para_props(b));
        let any = [
            &a.borders.top,
            &a.borders.bottom,
            &a.borders.left,
            &a.borders.right,
        ]
        .into_iter()
        .any(|s| matches!(s, Some(Some(_))));
        any && a.borders == b.borders && a.left == b.left && a.right == b.right
    }

    /// Gövdeden ayrı sayılan metin: listeler kendi başına 1'den başlar.
    pub fn story(
        &mut self,
        nodes: &[Node<'_, '_>],
        env: &Env,
        gap: &mut Gap,
    ) -> Result<String, OfficeError> {
        // Üst ve alt bilgi aynı sayacı sürdürür.
        let own = if env.banner && env.depth == 0 {
            std::mem::take(&mut self.banner_lists)
        } else {
            Counters::default()
        };
        let body = std::mem::replace(&mut self.numbering.state, own);
        let fields = self.own_fields(nodes);
        let code = self.blocks(nodes, env, gap, false);
        (self.fields, self.unclosed) = fields;
        let own = std::mem::replace(&mut self.numbering.state, body);
        if env.banner && env.depth == 0 {
            self.banner_lists = own;
        }
        code
    }

    /// Yeni bir metin başlıyor: alanları bulunduğu yerinkilerden ayrıdır. Eskileri geri verir.
    pub fn own_fields(&mut self, nodes: &[Node]) -> (Vec<Field>, HashSet<NodeId>) {
        let fields = std::mem::take(&mut self.fields);
        (
            fields,
            std::mem::replace(&mut self.unclosed, unclosed(nodes)),
        )
    }

    /// `root` altında, hiç okunmamış bir yapının içinde kalmış yazı var. Kendi uyarısı olanlar
    /// (silinmiş yazı) ve başka yoldan okunanlar (formül, okunuş) sayılmaz.
    pub fn unread(&self, root: Node) -> bool {
        let space = root.tag_name().namespace();
        root.descendants()
            .filter(|t| t.is_element() && t.local() == "t" && t.tag_name().namespace() == space)
            .filter(|t| t.text().is_some_and(|s| !s.trim().is_empty()))
            .filter(|t| !self.read.contains(&address(*t)))
            .any(|t| {
                !t.ancestors().any(|a| match a.local() {
                    "del" | "moveFrom" | "fldSimple" | "rt" | "oMath" => true,
                    // Seçeneklerden yalnız biri okunur.
                    "Choice" | "Fallback" => a.parent().and_then(choice) != Some(a),
                    "tr" => super::table::deleted(a),
                    _ => false,
                })
            })
    }

    /// Ardından paragraf gelmeyen nesneler akıştaki yerlerine konur.
    pub fn flush(&mut self, gap: &Gap, out: &mut String) {
        for mut w in std::mem::take(&mut self.pending) {
            w.y += gap.below();
            out.push_str(&w.code(0.0));
        }
    }

    pub fn style_props(&mut self, id: Option<&str>) -> StyleProps {
        let Some(id) = id else { return Rc::default() };
        if let Some(p) = self.para_cache.get(id) {
            return p.clone();
        }
        let p = Rc::new(self.styles.paragraph(id));
        self.para_cache.insert(id.to_owned(), p.clone());
        p
    }

    /// Paragrafın stili; adı bilinmeyen stil yok sayılır.
    pub(super) fn style_of(&self, p: Node) -> Option<String> {
        p.kid("pPr")
            .and_then(|n| n.val("pStyle"))
            .filter(|id| self.styles.has(id))
            .map(str::to_owned)
            .or_else(|| self.styles.default_para.clone())
    }

    /// Paragrafların aynı stilde olup olmadığını karşılaştırmak için; stil yazmayanlar da bir stildir.
    pub(super) fn kind_of(&self, p: Node) -> Option<String> {
        self.style_of(p).or_else(|| Some(String::new()))
    }

    /// Paragrafın listesi ve düzeyi.
    pub(super) fn level_of(
        &self,
        direct: &ParaProps,
        style: &ParaProps,
    ) -> Option<(String, usize)> {
        let id = direct.num_id.clone().or_else(|| style.num_id.clone());
        let level = direct.level.or(style.level).unwrap_or(0).min(8);
        Some((id.filter(|i| i != "0")?, level))
    }

    /// `ahead`: işareti silindiği için bu paragrafın başına geçen paragraflar.
    fn paragraph(
        &mut self,
        ahead: &[Node<'_, '_>],
        p: Node,
        env: &Env,
        gap: &mut Gap,
        top_level: bool,
        out: &mut String,
    ) -> Result<(), OfficeError> {
        let ppr = p.kid("pPr");
        let style_id = self.style_of(p);
        let style = self.style_props(style_id.as_deref());
        let numbered = self.level_of(&ParaProps::read(ppr), &style.0);
        let list = numbered
            .as_ref()
            .and_then(|(i, l)| self.numbering.level(i, *l))
            .cloned();
        let (mut pp, base, _) = self.resolve(p, env);

        let alone = ahead.is_empty() && list.is_none();
        // LibreOffice'te formül satır içi bir nesnedir, ortalanmaz.
        let shown = if self.open_document {
            None
        } else if bare_math(p) {
            Some("center")
        } else {
            display_align(p, &self.math_align, alone)
        };
        self.math_alone = alone && shown.is_some();
        if let Some(jc) = shown {
            pp.align = Some(jc.to_owned());
            if alone {
                // Gösterim formülünün satırında ilk satır girintisi yoktur.
                pp.first = None;
            }
        }
        let mut inl = Inline::default();
        let rtl = pp.bidi == Some(true);
        self.rtl_text = rtl || has_rtl(p);
        self.on_grid = env.depth == 0 && !env.banner && pp.snap != Some(false);
        // 2013'ten önceki kipte hücrede tek kalan satıra ve bölünmez paragrafa bakılmaz.
        if self.old_tables && env.depth > 0 {
            pp.widow = Some(false);
            pp.keep_lines = None;
        }
        self.lead = self.leading(p, &base, &pp);
        let own = pp.shade.as_deref().filter(|c| rgb(c).is_some());
        self.dark = own.or(env.back.as_deref()).is_some_and(is_dark);
        // Numarası stilden gelen paragraf, düzey kendi stilinin değilse etiket almaz.
        let own = ppr.is_some_and(|n| n.kid("numPr").is_some());
        let foreign = !own
            && numbered.as_ref().is_some_and(|(id, level)| {
                let owner = self.numbering.owner(id, *level);
                let style = style_id.as_deref().unwrap_or("");
                owner.is_some_and(|o| !self.styles.derives(style, o))
            });
        self.label_text.clear();
        if let (Some(l), Some((id, level)), false) = (&list, &numbered, foreign) {
            // Yazısı olmayan liste satırı da sayılır.
            let label = self.numbering.next(id, *level).unwrap_or_default();
            self.label_text.clone_from(&label);
            // Etiket düzeyin ve paragraf işaretinin biçimini alır; yazı tipi önce düzeyindir.
            let mark = RunProps::read(ppr.and_then(|n| n.kid("rPr")), &self.styles.theme);
            let mut r = base.clone();
            r.over(&mark);
            r.over(&l.run);
            r.underline = l.run.underline;
            r.vanish = None;
            if !label.is_empty() {
                if l.shift != 0.0 {
                    let wanted = r.font.as_deref().unwrap_or("Times New Roman");
                    let family = map_font(wanted, self.fonts).0;
                    let em = self.fonts.width(&family, r.bold == Some(true), &label);
                    let by = em * r.size.unwrap_or(10.0) * l.shift;
                    pp.first = Some(pp.first.unwrap_or(0.0) - by);
                }
                // Word'de etiket satırı yalnız yukarı doğru büyütür.
                self.label = !self.open_document;
                let code = self.text(&label, &r, &pp);
                self.label = false;
                inl.pieces.push(Piece::Code(code));
                match l.suffix.as_str() {
                    "tab" => {
                        self.label = !self.open_document;
                        let code = self.tab(TabKind::Label, &r, &pp);
                        self.label = false;
                        inl.pieces.push(Piece::Tab(code));
                    }
                    "space" => inl.pieces.push(Piece::Code(self.text(" ", &r, &pp))),
                    _ => {}
                }
            }
        }
        let labels = inl.pieces.len();
        for a in ahead {
            self.inline(*a, env, &base, &pp, &mut inl, 0)?;
        }
        if bare_math(p) {
            self.equation(p, &base, &pp, &mut inl);
        } else {
            self.inline(p, env, &base, &pp, &mut inl, 0)?;
        }
        // Yalnız boşluklardan oluşan paragraf da boş sayılır: satırın boyu paragraf işaretinindir.
        if ahead.is_empty() && !self.open_document && only_spaces(p) {
            inl.pieces.truncate(labels);
        }
        if labels > 0 && inl.pieces.len() == labels {
            // Yalnız etiketi olan satır paragraf işareti kadar yüksektir.
            let mut r = base.clone();
            r.over(&RunProps::read(
                ppr.and_then(|n| n.kid("rPr")),
                &self.styles.theme,
            ));
            r.vanish = None;
            let blank = self.text(STRUT, &r, &pp);
            inl.pieces.push(Piece::Code(blank));
        }
        // Sayfa ya da sütun sonuyla başlayan paragrafın numarası, ondan sonraki yazının başındadır.
        let is_end = |p: &Piece| matches!(p, Piece::PageBreak | Piece::ColumnBreak);
        let ends = inl.pieces[labels..]
            .iter()
            .take_while(|p| is_end(p))
            .count();
        if ends > 0 && labels + ends < inl.pieces.len() {
            inl.pieces[..labels + ends].rotate_left(labels);
        }
        let ends_section =
            env.depth == 0 && ppr.is_some_and(|n| n.kid("sectPr").is_some()) && bare(p);
        if ends_section && self.open_document {
            // LibreOffice'te bölümü bitiren boş paragraf da bir satırdır; sayfa sonunun hemen ardından
            // gelmişse değildir. Aralığı sığmıyor diye yeni sayfaya geçmez.
            if gap.absorb == f64::INFINITY {
                return Ok(());
            }
            if self.page_follows {
                gap.after = 0.0;
                pp.before = None;
                pp.before_auto = None;
            }
        } else if ends_section && inl.pieces.is_empty() && self.pending.is_empty() {
            // Bölüm sonunu taşıyan boş paragrafa Word satır açmaz; yalnız alt aralığı sonraki bölümün
            // ilk paragrafının üst aralığından düşülür.
            out.push_str(&inl.over.concat());
            if gap.broken {
                gap.absorb = gap.absorb.max(pp.after.unwrap_or(0.0));
            } else {
                gap.after = pp.after.unwrap_or(0.0);
                gap.auto = false;
                gap.style = style_id.or_else(|| Some(String::new()));
            }
            return Ok(());
        }
        if matches!(
            ppr.and_then(|n| n.kid("rPr"))
                .and_then(|r| r.flag("vanish")),
            Some(true)
        ) && inl.pieces.is_empty()
        {
            return Ok(());
        }

        if pp.break_before == Some(true) && top_level && !gap.strong {
            out.push_str(NEXT_PAGE);
            *gap = Gap::page();
        }
        self.pending.append(&mut inl.wraps);

        // Sayfa ya da sütun sonu paragrafı böler.
        let mut chunks: Vec<(Vec<Piece>, Option<End>)> = vec![(vec![], None)];
        for piece in inl.pieces {
            let end = match piece {
                Piece::PageBreak => End::Page,
                Piece::ColumnBreak => End::Column,
                p => {
                    chunks.last_mut().expect("en az bir parça").0.push(p);
                    continue;
                }
            };
            if top_level {
                chunks.last_mut().expect("en az bir parça").1 = Some(end);
                chunks.push((vec![], None));
            }
        }
        // ODT'de sütun sonu paragrafın önündedir: satır açmaz, paragrafın üst aralığı da kalır.
        if self.open_document && chunks.len() > 1 && chunks[0].0.is_empty() {
            out.push_str(match chunks.remove(0).1 {
                Some(End::Page) => NEXT_PAGE,
                Some(End::Column) => "#colbreak()\n",
                None => "",
            });
            *gap = Gap::page();
        }
        let count = chunks.len();
        // Girinti ilk yazının satırınadır.
        let start = chunks.iter().position(|(p, _)| !p.is_empty());
        let mut over = std::mem::take(&mut inl.over).concat();
        let mut from = None;
        for (i, (pieces, end)) in chunks.into_iter().enumerate() {
            let first = i == 0;
            let last = i + 1 == count;
            // Word, sayfa sonundan sonra kalan boş paragraf işareti için satır açmaz; sayfa sonunun
            // kendisi ise durduğu sayfada bir satırdır. Paragraf sayfa sonuyla başlayıp yazıyla
            // sürüyorsa o satır da yoktur. Sütun sonunun iki yanında ise birer satır vardır.
            let skip = pieces.is_empty()
                && match (from, end) {
                    (None, Some(End::Page)) => start.is_some() && !gap.fresh(),
                    (Some(End::Page), _) => !(last && self.mark_moves),
                    _ => false,
                };
            if !skip {
                let mut q = pp.clone();
                if i != start.unwrap_or(0) {
                    q.first = None;
                }
                if from == Some(End::Page) {
                    q.before = None;
                }
                if !last {
                    q.after = None;
                }
                // Yalnız sayfa sonu olan satır, üst aralığı sığmıyor diye yeni sayfaya geçmez.
                if first && end == Some(End::Page) && pieces.is_empty() {
                    q.before = None;
                    q.before_auto = None;
                    gap.after = 0.0;
                }
                self.block(
                    pieces,
                    &q,
                    &base,
                    ppr,
                    &std::mem::take(&mut over),
                    style_id.as_deref(),
                    rtl,
                    env,
                    gap,
                    out,
                );
            }
            match end {
                Some(End::Page) => {
                    out.push_str(NEXT_PAGE);
                    *gap = Gap::broken(self.space_after_break);
                }
                Some(End::Column) => {
                    out.push_str("#colbreak()\n");
                    *gap = Gap::start();
                }
                None => {}
            }
            from = end;
        }
        out.push_str(&over);
        Ok(())
    }

    /// `w:framePr`: paragraflar akıştan çıkar, kendi yerine konur (sayfa numarası, gömme baş harf).
    fn framed(
        &mut self,
        fr: Node,
        nodes: &[Node<'_, '_>],
        env: &Env,
        out: &mut String,
    ) -> Result<(), OfficeError> {
        let get = |k: &str| super::style::twips(fr.attr(k));
        let [mt, mr, _, ml] = env.margins;
        let (from, room) = match fr.attr("hAnchor") {
            Some("page") => (-env.left_margin, env.page.0),
            Some("margin") => (ml - env.left_margin, env.page.0 - ml - mr),
            _ => (0.0, env.width),
        };
        let width = get("w").filter(|w| *w > 1.0);
        let mut inner = env.clone();
        inner.width = width.unwrap_or(room);
        inner.depth += 1;
        let mut gap = Gap::start();
        let mut code = self.blocks(nodes, &inner, &mut gap, false)?;
        if gap.below() > 0.0 {
            let _ = write!(code, "#v({})", pt(gap.below()));
        }
        let body = match width {
            Some(w) => format!("box(width: {})[{code}]", pt(w)),
            None => format!(
                "box[{}]",
                code.replace("#block(width: 100%", "#block(width: auto")
            ),
        };
        let body = match (get("h").filter(|h| *h > 1.0), fr.attr("hRule")) {
            (Some(h), Some("exact")) => format!("box(height: {}, clip: true, {body})", pt(h)),
            (Some(h), Some("atLeast")) => {
                format!("grid(columns: (0pt, auto), box(height: {}), {body})", pt(h))
            }
            _ => body,
        };
        let y = get("y").unwrap_or(0.0);
        let near = !matches!(fr.attr("vAnchor"), Some("page" | "margin"));
        let across = env.in_columns() && matches!(fr.attr("hAnchor"), Some("page" | "margin"));
        let free = env.banner || fr.attr("wrap") == Some("none");
        if let (false, Some(x)) = (free, frame_x(fr, from, room, width)) {
            let (h, v) = (get("hSpace").unwrap_or(0.0), get("vSpace").unwrap_or(0.0));
            self.wrapped = true;
            self.pending.push(Wrap {
                from: match fr.attr("vAnchor") {
                    _ if near => From::Line,
                    Some("page") if env.depth == 0 && !self.open_document => From::Paper(mt),
                    _ => From::Top,
                },
                x: x - h,
                y: y - v
                    - if fr.attr("vAnchor") == Some("page") {
                        mt
                    } else {
                        0.0
                    },
                alone: fr.attr("wrap") == Some("notBeside"),
                exact: false,
                reach: self.open_document.then_some(0.0),
                splits: false,
                across,
                body: format!("pad(x: {}, y: {}, {body})", pt(h), pt(v)),
            });
            return Ok(());
        }
        let (align, x) = match fr.attr("xAlign") {
            Some("right" | "outside") => ("right", from + room - env.width),
            Some("center") => ("center", from + (room - env.width) / 2.0),
            _ => ("left", from + get("x").unwrap_or(0.0)),
        };
        let y = if fr.attr("vAnchor") == Some("margin") {
            y + mt
        } else {
            y
        };
        let y = if near {
            pt(y)
        } else {
            format!("{} - here().position().y", pt(y))
        };
        let x = if across {
            format!("{} - here().position().x", pt(x + env.left_margin))
        } else {
            pt(x)
        };
        let _ = writeln!(
            out,
            "#block(width: 100%, height: 0pt, above: 0pt, below: 0pt, context place(top + {align}, dx: {x}, dy: {y}, {body}))"
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn block(
        &mut self,
        pieces: Vec<Piece>,
        pp: &ParaProps,
        base: &RunProps,
        ppr: Option<Node>,
        over: &str,
        style: Option<&str>,
        rtl: bool,
        env: &Env,
        gap: &mut Gap,
        out: &mut String,
    ) {
        let contextual = pp.contextual == Some(true);
        let style = style.or(Some(""));
        let same = gap.style.as_deref() == style;
        let list = pp.num_id.as_deref().and_then(|i| self.numbering.family(i));
        let in_list = list.is_some() && gap.list == list;
        // Otomatik aralık aynı listenin satırları arasında, metnin ve hücrenin başında yoktur.
        let mut before = match pp.before_auto {
            Some(true) if in_list || gap.strong => 0.0,
            Some(true) => self.auto_space(),
            _ => pp.before.unwrap_or(0.0),
        };
        let mut prev = if gap.auto && in_list { 0.0 } else { gap.after };
        // Aralık, öncekinin altı ve sonrakinin üstünün onu aşan kısmıdır; "aynı stilde aralık
        // bırakma" yalnız kendi paragrafının payını kaldırır.
        if contextual && same {
            before = 0.0;
        } else if gap.contextual && same {
            before = (before - prev).max(0.0);
        }
        if gap.contextual && same {
            prev = 0.0;
        }
        let absorb = if self.open_document { 0.0 } else { gap.absorb };
        let top = (before - absorb).max(0.0);
        let opens = self.shared.as_ref().is_some_and(|b| b.look.is_none());
        if gap.strong && top > 0.0 && !opens {
            let _ = writeln!(out, "#v({})", pt(top));
        }
        // İki paragrafın arası toplam değil, büyük olandır (eski bir ayar toplatabilir).
        let above = gap.hang
            + match (gap.strong, self.add_spacing) {
                (true, _) => 0.0,
                (_, true) => before + prev,
                _ => before.max(prev),
            };

        let joined = gap.boxed && !gap.strong;
        let goes_on = std::mem::take(&mut self.box_goes_on);
        let mut above = above;
        if let Some(b) = self.shared.as_mut().filter(|_| opens) {
            b.top = if gap.strong { top } else { 0.0 };
            b.above = std::mem::take(&mut above);
        }
        let fill = pp.shade.as_deref().and_then(rgb);
        // ODT'de yalnız iç boşluğu olan kutu. Her paragraf kendi boşluğunu taşır, aradakiler geri
        // alınır: sayfa başında ve sonunda boşluk böylece kendiliğinden kalır.
        let empty = self.open_document && fill.is_none() && edges(&pp.borders).is_empty();
        let room = |s: &super::style::Side| {
            s.as_ref()
                .and_then(Option::as_ref)
                .map_or(0.0, |e| e.space + e.width)
        };
        if joined && empty {
            above -= room(&pp.borders.top) + room(&pp.borders.bottom);
        }
        // Üst kenarlığın iki kez sayıldığı yerler: `odf::text` söyler, motor sayfa başında ekler.
        let twice = ppr
            .and_then(|p| p.kid("pBdr"))
            .and_then(|b| b.attr("pfTwice"))
            .filter(|t| *t != "0")
            .map(|t| (t == "2", room(&pp.borders.top)));
        let lifted = match twice {
            Some((_, r)) if r > 0.0 => format!(", outset: (top: {})", pt(8e6 + r)),
            _ => String::new(),
        };
        if let Some((true, r)) = twice.filter(|_| !gap.strong) {
            match self.shared.as_mut().filter(|_| opens) {
                Some(b) => b.above += r,
                None => above += r,
            }
        }
        if !self.pending.is_empty() {
            if above != 0.0 {
                let _ = writeln!(out, "#v({}, weak: true)", pt(above));
            }
            for w in std::mem::take(&mut self.pending) {
                out.push_str(&w.code(if gap.strong { top } else { before }));
            }
            above = 0.0;
        }

        let mut left = pp.left.unwrap_or(0.0);
        let mut right = pp.right.unwrap_or(0.0);
        if rtl {
            std::mem::swap(&mut left, &mut right);
        }
        // Girintiler yazıya yer bırakmıyorsa yok sayılır.
        if left + right > env.width - 18.0 {
            (left, right) = (0.0, 0.0);
        }
        let first = pp
            .first
            .unwrap_or(0.0)
            .clamp(-env.width.max(0.0), (env.width - left - right).max(0.0));

        let mut inner = String::new();
        let mark = |w: &mut Self| {
            let mut r = base.clone();
            r.over(&RunProps::read(
                ppr.and_then(|n| n.kid("rPr")),
                &w.styles.theme,
            ));
            r.vanish = None;
            w.text("\u{200b}", &r, pp)
        };
        if pieces
            .iter()
            .all(|p| matches!(p, Piece::PageBreak | Piece::ColumnBreak))
        {
            // Boş paragraf bir satır yer tutar.
            inner = mark(self);
        } else {
            if first != 0.0 {
                let _ = write!(inner, "#h({})", pt(first));
            }
            if pieces.iter().any(|p| matches!(p, Piece::Tab(_))) {
                // LibreOffice durakları yazının başladığı yandan sayar.
                let start = if rtl && self.open_document {
                    right
                } else {
                    left
                };
                inner.insert_str(0, &self.stops(pp, start, env));
            }
            // Satır sonundan sonra kalan boş satır paragraf işaretinindir.
            let open = matches!(pieces.last(), Some(Piece::Break(_)));
            for p in pieces {
                if let Piece::Code(c) | Piece::Tab(c) | Piece::Break(c) = p {
                    inner += &c;
                }
            }
            if open {
                inner += &mark(self);
            }
        }
        // Sağdan sola yazıda parçalar ayrı kalır: PDF'teki sözcük sırası onlara bağlıdır.
        if !self.rtl_text {
            inner = join_runs(&inner);
        }
        let outline = pp
            .outline
            .filter(|l| *l < 9 && !env.banner && env.depth == 0);
        if let Some(l) = outline {
            inner = format!("#heading(level: {}, numbering: none)[{inner}]", l + 1);
            if self.track_chapters {
                let _ = write!(inner, " <h{}>", self.chapters.len());
                let name = ppr.and_then(|n| n.parent()).map(heading_text);
                let label = std::mem::take(&mut self.label_text);
                self.chapters.push((l + 1, label, name.unwrap_or_default()));
            }
        }

        let align = match pp.align.as_deref() {
            Some("center") => "center",
            Some("right" | "end") => {
                if rtl {
                    "left"
                } else {
                    "right"
                }
            }
            _ => {
                if rtl {
                    "right"
                } else {
                    "left"
                }
            }
        };
        let mut set = format!("#set align({align})");
        if rtl {
            set += "\n#set text(dir: rtl)";
        }

        // Zeminli ya da kenarlıklı paragrafta satır aralığı kutunun içinde kalır.
        let mut hang = self.lead;
        // Dipnot içinde bulunduğu paragrafın ayarlarını devralır; bu yüzden hepsi açıkça yazılır.
        let justify = pp.justified();
        // Hücrede satır, altındaki paragraf aralığıyla birlikte sığmazsa sonraki sayfaya geçer.
        let tail = match (pp.after_auto, contextual) {
            _ if env.loose_end => 0.0,
            (_, true) => 0.0,
            (Some(true), _) => self.auto_space(),
            _ => pp.after.unwrap_or(0.0),
        };
        let _ = write!(
            set,
            "\n#set par(leading: {}, spacing: {}, justify: {justify}, justification-limits: squeeze, hanging-indent: {})",
            pt(hang),
            pt(if tail > 0.0 { 1e6 + tail } else { 0.0 }),
            // Motor, nesnelerin yerini paragrafın sol kenarına göre bilmelidir.
            pt(if self.wrapped && left > 0.0 {
                1e6 + left
            } else {
                0.0
            })
        );
        if pp.widow == Some(false) {
            set += "\n#set text(costs: (orphan: 0%, widow: 0%))";
        }
        if self.hyphens && pp.no_hyphens != Some(true) {
            set += "\n#set text(hyphenate: true)";
        }
        let mut boxed = String::new();
        let mut borders = pp.borders.clone();
        if joined && !empty {
            borders.top = None;
        }
        if goes_on && !empty {
            borders.bottom = None;
        }
        let strokes = edges(&borders);
        let spaced = [&borders.top, &borders.bottom, &borders.left, &borders.right]
            .into_iter()
            .any(|s| matches!(s, Some(Some(_))));
        if (fill.is_some() || spaced) && (self.shared.is_none() || opens) {
            let _ = write!(boxed, "width: 100%");
            if let Some(f) = fill {
                let _ = write!(boxed, ", fill: {f}");
            }
            // LibreOffice'te zemin ve kenarlık asılı girintiyi de kapsar.
            let hung = if self.open_document {
                (-first).max(0.0)
            } else {
                0.0
            };
            // Ortak kutu paragrafların girintisinin dışındadır.
            let (dl, dr) = if opens { (left, right) } else { (0.0, 0.0) };
            if !spaced && hung > 0.0 {
                let _ = write!(boxed, ", outset: (left: {})", pt(hung));
            }
            if spaced {
                let b = &borders;
                if !strokes.is_empty() {
                    let _ = write!(boxed, ", stroke: ({strokes})");
                }
                let _ = write!(
                    boxed,
                    ", outset: (left: {}, right: {}), inset: (top: {}, bottom: {})",
                    pt(room(&b.left) + hung - dl),
                    pt(room(&b.right) - dr),
                    pt(room(&b.top)),
                    pt(room(&b.bottom))
                );
                // Kutunun içindeki paragraf arası da kutunun içinde kalır.
                if joined && above > 0.0 && !empty {
                    inner = format!("#v({}){inner}", pt(std::mem::take(&mut above)));
                }
            }
            match self.shared.as_mut() {
                Some(b) => (b.look, b.lifted) = (Some(boxed), lifted.clone()),
                None => {
                    inner = format!("#block({boxed})[{inner}");
                    if hang > 0.0 {
                        let _ = write!(inner, "#v({})", pt(std::mem::take(&mut hang)));
                    }
                    inner.push(']');
                }
            }
        }
        if left != 0.0 || right != 0.0 {
            inner = format!("#pad(left: {}, right: {})[{inner}]", pt(left), pt(right));
        }
        let below = if empty && goes_on { -999.0 } else { 0.0 };
        let _ = write!(
            out,
            "#block(width: 100%, above: {}, below: {}{}",
            pt(above),
            pt(below),
            if self.shared.is_some() { "" } else { &lifted }
        );
        if pp.keep_next == Some(true) {
            out.push_str(", sticky: true");
        }
        if pp.keep_lines == Some(true) {
            out.push_str(", breakable: false");
        }
        let _ = writeln!(out, ")[{set}\n{over}{inner}]");
        let auto = pp.after_auto == Some(true);
        let line = if self.open_document {
            let size = base.size.unwrap_or(10.0);
            let m = self.metric(base.font.as_deref().unwrap_or("Times New Roman"), size);
            (m.ascent + m.descent) * size
        } else {
            0.0
        };
        *gap = Gap {
            line,
            after: if auto {
                self.auto_space()
            } else {
                pp.after.unwrap_or(0.0)
            },
            auto,
            hang,
            style: style.map(str::to_owned),
            contextual,
            list,
            boxed: goes_on,
            ..Default::default()
        };
    }

    pub fn breaks_before(&mut self, p: Node) -> bool {
        let ppr = p.kid("pPr");
        let id = ppr.and_then(|n| n.val("pStyle"));
        let own = ppr.and_then(|n| n.flag("pageBreakBefore"));
        own.or(self.style_props(id).0.break_before) == Some(true)
    }

    pub fn keeps_next(&mut self, p: Node) -> bool {
        let ppr = p.kid("pPr");
        let id = ppr.and_then(|n| n.val("pStyle"));
        let own = ppr.and_then(|n| n.flag("keepNext"));
        own.or(self.style_props(id).0.keep_next) == Some(true)
    }

    /// Paragrafın satır aralığı payı: en çok yazıyı taşıyan biçimin satır yüksekliğinden.
    fn leading(&mut self, p: Node, base: &RunProps, pp: &ParaProps) -> f64 {
        let Some(LineRule::Times(k)) = pp
            .line
            .filter(|l| matches!(l, LineRule::Times(k) if *k > 1.0))
        else {
            return 0.0;
        };
        let mut seen: Vec<(String, f64, usize)> = vec![];
        for r in p
            .descendants()
            .filter(|n| n.is_element() && n.local() == "r")
        {
            let text: String = r.kids("t").filter_map(|t| t.text()).collect();
            if text.is_empty() {
                continue;
            }
            let mut q = base.clone();
            self.run_props(run_format(r), &mut q);
            for (part, q, _) in self.by_font(&text, &q) {
                let font = q.font.unwrap_or_default();
                let size = q.size.unwrap_or(10.0);
                match seen.iter_mut().find(|s| s.0 == font && s.1 == size) {
                    Some(s) => s.2 += part.len(),
                    None => seen.push((font, size, part.len())),
                }
            }
        }
        let main = seen.into_iter().max_by_key(|s| s.2);
        let (font, size) = main.map_or_else(
            || {
                let mut q = base.clone();
                let mark = p.kid("pPr").and_then(|n| n.kid("rPr"));
                q.over(&RunProps::read(mark, &self.styles.theme));
                let font = self.real_font(q.font.as_deref().unwrap_or_default());
                (font, q.size.unwrap_or(10.0))
            },
            |(f, s, _)| (f, s),
        );
        let m = self.metric(&font, size);
        let h = (m.ascent + m.descent) * size;
        self.stretch(k, h + self.snap(h))
    }

    /// Satır aralığı oranının `h` boyundaki satıra kattığı yükseklik; LibreOffice twip'in küsuratını
    /// atar.
    fn stretch(&self, k: f64, h: f64) -> f64 {
        if self.open_document {
            (h * k * 20.0 + 1e-6).floor() / 20.0 - h
        } else {
            (k - 1.0) * h
        }
    }

    /// Boş paragrafın yüksekliği, alt ve üst aralığıyla.
    pub(super) fn empty_line(&mut self, p: Node, env: &Env) -> f64 {
        let (pp, mut r, _) = self.resolve(p, env);
        let mark = p.kid("pPr").and_then(|n| n.kid("rPr"));
        r.over(&RunProps::read(mark, &self.styles.theme));
        let size = r.size.unwrap_or(10.0);
        let font = self.real_font(r.font.as_deref().unwrap_or("Times New Roman"));
        let m = self.metric(&font, size);
        let line = (m.ascent + m.descent) * size;
        let line = match pp.line.unwrap_or(LineRule::Times(1.0)) {
            LineRule::Times(k) => line * k,
            LineRule::Exact(v) => v,
            LineRule::AtLeast(v) => line.max(v),
        };
        let gap = |auto: Option<bool>, v: Option<f64>| {
            if auto == Some(true) {
                0.0
            } else {
                v.unwrap_or(0.0)
            }
        };
        line + gap(pp.before_auto, pp.before) + gap(pp.after_auto, pp.after)
    }

    /// "Otomatik" paragraf aralığı.
    fn auto_space(&self) -> f64 {
        if self.add_spacing {
            FIXED_AUTO_SPACE
        } else {
            AUTO_SPACE
        }
    }

    /// Izgaranın satıra eklediği yükseklik.
    fn snap(&self, height: f64) -> f64 {
        match self.grid.filter(|_| self.on_grid) {
            Some(g) => ((height - 0.05) / g).ceil().max(1.0) * g - height,
            None => 0.0,
        }
    }

    /// Belgedeki yazı tipinin satır ölçüleri. LibreOffice'inki boya da bağlıdır.
    fn metric(&mut self, wanted: &str, size: f64) -> LineMetrics {
        let key = if self.open_document {
            Cow::Owned(format!("{wanted}|{size}"))
        } else {
            Cow::Borrowed(wanted)
        };
        if let Some(m) = self.metrics.get(key.as_ref()) {
            return *m;
        }
        let map = map_font(wanted, self.fonts);
        let known = if self.fonts.has(wanted) {
            None
        } else if self.open_document {
            // Aynı genişlikteki karşılığın ölçüleri aşağıda, LibreOffice'in yuvarlamasıyla.
            faces::own_box(wanted)
                .filter(|b| !map.1 && !b.east)
                .map(|b| LineMetrics {
                    ascent: b.ascent + b.lead,
                    descent: b.descent,
                })
        } else {
            faces::line_box(wanted)
        };
        let m = known.unwrap_or_else(|| {
            if self.open_document {
                let leading = !self.no_leading;
                self.fonts
                    .twip_metrics(&map.0, wanted == SYMBOLS, leading, size)
            } else {
                self.fonts.line_metrics(&map.0)
            }
        });
        self.metrics.insert(key.into_owned(), m);
        m
    }

    /// Sekmenin kodu: motorun durağa göre açacağı boşluk ve durağın isteyebileceği dolgular
    /// (vendor/typst-layout, `tabs.rs`).
    fn tab(&mut self, kind: TabKind, r: &RunProps, pp: &ParaProps) -> String {
        const MARK: f64 = 9e6;
        let mut out = format!("#h({})", pt(MARK + f64::from(kind as u8)));
        let mut q = r.clone();
        q.underline = None;
        q.font = Some(self.real_font(r.font.as_deref().unwrap_or("Times New Roman")));
        let known = self.warn.has(Warning::FontSubstituted);
        let name = self.run_name(&q, pp);
        self.warn.unseen_font(known);
        // Yalnız sekme olan satır sekmenin yazısı kadar yüksektir.
        let _ = write!(out, "#box(width: {MARK}fr, {name}(\"\u{200b}\"))");
        let mut seen = [false; 9];
        for t in &pp.tabs {
            let Some((i, c)) = t.leader.filter(|(i, _)| !seen[*i as usize]) else {
                continue;
            };
            seen[i as usize] = true;
            let fill = if self.open_document {
                // LibreOffice dolgu harflerini boşluğa eşit yayar.
                format!("repeat({name}(\"{c}\"))")
            } else {
                // Word onları inçin üç yüzde birine yuvarlanmış aralıkla dizer.
                let dot = 72.0 / 300.0;
                let step = ((self.letter_width(&q, c) / dot).round() * dot).max(dot);
                format!(
                    "repeat(justify: false, box(width: {}, {name}(\"{c}\")))",
                    pt(step)
                )
            };
            let _ = write!(out, "#box(width: {}fr, {fill})", MARK + f64::from(i));
        }
        if r.underline == Some(true) {
            let (offset, thickness) = self.under_line(&q);
            let paint = r.color.as_deref().and_then(rgb).unwrap_or("black".into());
            let _ = write!(
                out,
                "#box(width: {}fr, height: 0pt, place(dy: {}, line(length: 100%, stroke: {} + {paint})))",
                MARK + 9.0,
                pt(offset),
                pt(thickness)
            );
        }
        out
    }

    /// Paragrafın sekme durakları; yerleri yazı alanının kenarından ölçülür.
    fn stops(&self, pp: &ParaProps, left: f64, env: &Env) -> String {
        let mut stops: Vec<(f64, char, u8)> = pp
            .tabs
            .iter()
            .filter(|t| !matches!(t.kind.as_str(), "bar" | "clear"))
            .map(|t| {
                let kind = match t.kind.as_str() {
                    "right" | "end" => 'r',
                    "center" => 'c',
                    "decimal" => 'd',
                    _ => 'l',
                };
                (t.at, kind, t.leader.map_or(0, |l| l.0))
            })
            .collect();
        if pp.first.unwrap_or(0.0) < 0.0 && !self.no_hanging_tab && !self.open_document {
            // Asılı girinti kendi başına bir sekme durağıdır. ODT çevirisi bu durağı, listenin kendi
            // durağı yoksa, açıkça yazar.
            stops.push((left, 'l', 0));
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Boşluk olmadan motor işareti paragrafın dışına çıkarır.
        let mut out = format!(
            "#h(0pt)#metadata(\"pf-tabs {:.3} {left:.3} {:.3} {:.3} {}{}",
            env.left_margin,
            env.width,
            self.tab_step,
            if env.banner { "s" } else { "" },
            if self.old_tables && env.depth > 0 {
                "p"
            } else {
                ""
            },
        );
        for (at, kind, lead) in stops {
            let _ = write!(out, ";{at:.3}{kind}{lead}");
        }
        out + "\")"
    }

    /// Paragrafın ya da bağlantının içindeki parçalar.
    fn inline(
        &mut self,
        n: Node,
        env: &Env,
        base: &RunProps,
        pp: &ParaProps,
        out: &mut Inline,
        depth: usize,
    ) -> Result<(), OfficeError> {
        if depth > MAX_DEPTH {
            // Daha derindeki sarmalar açılmaz, yazıları sırayla alınır.
            for r in n
                .descendants()
                .filter(|r| r.is_element() && r.local() == "r")
            {
                let mut above = r.ancestors().skip(1).take_while(|a| *a != n);
                if !above.any(|a| matches!(a.local(), "r" | "del" | "moveFrom" | "Fallback")) {
                    self.run(r, env, base, pp, out)?;
                }
            }
            return Ok(());
        }
        for c in n.children().filter(Node::is_element) {
            match c.local() {
                "r" => self.run(c, env, base, pp, out)?,
                "AlternateContent" => {
                    if let Some(x) = choice(c) {
                        self.inline(x, env, base, pp, out, depth + 1)?;
                    }
                }
                "ins" | "smartTag" | "customXml" | "moveTo" | "dir" | "bdo" | "sdtContent" => {
                    self.inline(c, env, base, pp, out, depth + 1)?;
                }
                "sdt" => {
                    if let Some(x) = c.kid("sdtContent") {
                        self.inline(x, env, base, pp, out, depth + 1)?;
                    }
                }
                "del" | "moveFrom" => self.warn.add(Warning::TrackedChanges),
                "hyperlink" => {
                    let target = c
                        .attr("id")
                        .and_then(|i| env.rels.get(i))
                        .filter(|r| r.external)
                        .and_then(|r| web_link(&r.target))
                        .map(|u| lit(&u))
                        .or_else(|| {
                            let i = self.bookmarks.get(c.attr("anchor")?)?;
                            Some(format!("<b{i}>"))
                        });
                    let from = out.pieces.len();
                    self.inline(c, env, base, pp, out, depth + 1)?;
                    if let Some(t) = target {
                        for p in &mut out.pieces[from..] {
                            if let Piece::Code(code) = p {
                                *code = format!("#link({t})[{code}]");
                            }
                        }
                    }
                }
                "fldSimple" => {
                    let code = c.attr("instr").unwrap_or("");
                    match computed(code) {
                        Some(k) if self.can_show(&k, code, env) => {
                            let rpr = c.kid("r").and_then(|r| r.kid("rPr"));
                            self.field_value(k, form(code), rpr, base, pp, env, out);
                        }
                        _ => self.inline(c, env, base, pp, out, depth + 1)?,
                    }
                }
                "oMath" | "oMathPara" => self.equation(c, base, pp, out),
                "bookmarkStart" if !env.banner => {
                    if let Some(&i) = c.attr("name").and_then(|n| self.bookmarks.get(n)) {
                        if self.placed.insert(i) {
                            if let Some(f) = self.page_format.clone() {
                                self.page_forms.insert(i, f);
                            }
                            // Boş paragrafı doldurmaz: önündeki parçaya eklenir.
                            out.over.push(format!("#[#metadata(none) <b{i}>]"));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Sayfanın numarasını bulan kod. Üst bilgi sayfanın gövdesinden önce gelir: numarayı baştan
    /// başlatan bölümün ilk sayfasında sayaç henüz eskidir.
    pub fn page_number(&self, header: bool) -> String {
        match self.page_start.filter(|_| header) {
            Some(n) => format!("pf-page({}, {n})", self.page_run),
            None => "counter(page).get().first()".into(),
        }
    }

    /// Alanın değerini biz yazabiliyoruz; yoksa dosyadaki son sonucu gösterilir. Üst bilgideki kayıtlı
    /// sonuç her sayfada aynı olurdu: orada bilinmeyen biçim yerine düz sayı yazılır.
    fn can_show(&self, k: &Computed, code: &str, env: &Env) -> bool {
        match k {
            Computed::PageOf(b) if !self.bookmarks.contains_key(b) => false,
            _ => env.banner || form(code) != Form::Unknown,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn field_value(
        &mut self,
        k: Computed,
        form: Form,
        rpr: Option<Node>,
        base: &RunProps,
        pp: &ParaProps,
        env: &Env,
        out: &mut Inline,
    ) {
        let mut r = base.clone();
        self.run_props(rpr, &mut r);
        let name = self.run_name(&r, pp);
        let pattern = match self.page_format.as_deref() {
            Some("lowerRoman") => "i",
            Some("upperRoman") => "I",
            Some("lowerLetter") => "a",
            Some("upperLetter") => "A",
            _ => "1",
        };
        let own = match form {
            Form::Named(f) => Some(number_form(f)),
            Form::Digits(n) => Some(format!("pf-digits.with({n})")),
            Form::Usual | Form::Unknown => None,
        };
        let plain = own.as_deref().unwrap_or("str");
        let page = self.page_number(env.banner_top.is_some());
        let body = match k {
            Computed::Page if self.open_document => {
                format!("context numbering(\"{pattern}\", {page})")
            }
            Computed::Page => {
                let usual = number_form(self.page_format.as_deref().unwrap_or(""));
                let f = own.unwrap_or(usual);
                format!("context ({f})({page})")
            }
            // LibreOffice son sayfadan ötesini boş bırakır; numaralar baştan başlıyorsa bilemez, yazar.
            Computed::PageBy(by) => format!(
                "context {{ let n = {page} + ({by}); if n > 0 and ({} or n <= counter(page).final().first()) {{ numbering(\"{pattern}\", n) }} else if n == 0 {{ \"0\" }} }}",
                self.renumbered
            ),
            Computed::Pages => format!("context ({plain})(locate(<end>).page())"),
            Computed::SectionPages => {
                format!("context ({plain})(pf-section-pages({}))", self.page_run)
            }
            Computed::Section => format!("({plain})({})", self.section),
            Computed::Chapter(c) => {
                let part = match (c.number, c.name) {
                    (true, true) => "(n, t) => (n + \" \" + t).trim()",
                    (true, false) => "(n, t) => n",
                    _ => "(n, t) => t",
                };
                // Sayfanın başındaki başlık o sayfanın bölümüdür.
                let top = pt(env.margins[0] + 60.0);
                format!("chapter({}, {}, {top}, {part})", c.level, c.last)
            }
            Computed::PageOf(b) => match self.bookmarks.get(&b) {
                // Numara, gösterilen yerin bölümündeki biçimle yazılır; o bölüm daha okunmamış olabilir.
                // LibreOffice düz sayı yazar.
                Some(i) if own.is_none() && !self.open_document => {
                    self.shown_pages.insert(*i);
                    format!("context pf-form{i}(counter(page).at(<b{i}>).first())")
                }
                Some(i) => format!("context ({plain})(counter(page).at(<b{i}>).first())"),
                None => return,
            },
        };
        out.pieces.push(Piece::Code(format!("#{name}({body})")));
    }

    pub(super) fn run_props(&self, rpr: Option<Node>, r: &mut RunProps) {
        if let Some(id) = rpr.and_then(|n| n.val("rStyle")) {
            r.level(&self.styles.character(id));
        }
        r.over(&RunProps::read(rpr, &self.styles.theme));
    }

    fn run(
        &mut self,
        n: Node,
        env: &Env,
        base: &RunProps,
        pp: &ParaProps,
        out: &mut Inline,
    ) -> Result<(), OfficeError> {
        let rpr = n.kid("rPr");
        let mut r = base.clone();
        self.run_props(rpr, &mut r);
        let hidden = r.vanish == Some(true);
        self.run_content(n, env, &r, rpr, base, pp, hidden, out, 0)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_content(
        &mut self,
        n: Node,
        env: &Env,
        r: &RunProps,
        rpr: Option<Node>,
        base: &RunProps,
        pp: &ParaProps,
        hidden: bool,
        out: &mut Inline,
        depth: usize,
    ) -> Result<(), OfficeError> {
        if depth > MAX_DEPTH {
            return Ok(());
        }
        let mut buf = String::new();
        macro_rules! flush {
            () => {
                if !buf.is_empty() {
                    let code = self.text(&std::mem::take(&mut buf), r, pp);
                    out.pieces.push(Piece::Code(code));
                }
            };
        }
        for c in n.children().filter(Node::is_element) {
            if c.local() == "t" {
                self.read.insert(address(c));
            }
            match c.local() {
                "fldChar" => {
                    flush!();
                    match c.attr("fldCharType") {
                        Some("begin") if self.fields.len() < 64 => {
                            let b = c.kid("ffData").and_then(|d| d.kid("checkBox"));
                            let checked =
                                b.map(|b| b.flag("checked").or(b.flag("default")).unwrap_or(false));
                            self.fields.push(Field {
                                checked,
                                // Sonu olmayan alanın kodu yazılmaz, ardındaki yazı gizlenmez.
                                result: self.unclosed.contains(&c.id()),
                                ..Default::default()
                            });
                        }
                        Some(k @ ("separate" | "end")) => {
                            let Some(f) = self.fields.last_mut() else {
                                continue;
                            };
                            let own = std::mem::take(&mut f.code);
                            let value = if f.result { None } else { computed(&own) };
                            f.result = true;
                            let value = value.filter(|v| self.can_show(v, &own, env));
                            let Some(f) = self.fields.last_mut() else {
                                continue;
                            };
                            f.replaced |= value.is_some();
                            let tick = f.checked.filter(|_| k == "end");
                            if k == "end" {
                                self.fields.pop();
                            }
                            if let Some(t) = tick {
                                let mut s = r.clone();
                                s.drawn = Some("DejaVu Sans");
                                let code = self.text(if t { "☒" } else { "☐" }, &s, pp);
                                out.pieces.push(Piece::Code(code));
                            }
                            // İçteki alan yalnız dıştaki sonucunu gösteriyorsa yazılır.
                            if let Some(v) = value.filter(|_| self.visible_outer(k)) {
                                self.field_value(v, form(&own), rpr, base, pp, env, out);
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                "instrText" => {
                    if let Some(f) = self.fields.last_mut().filter(|f| !f.result) {
                        f.code.push_str(c.text().unwrap_or(""));
                    }
                    continue;
                }
                _ => {}
            }
            if self.fields.iter().any(|f| !f.result || f.replaced) {
                continue;
            }
            if hidden {
                if matches!(c.local(), "t" | "drawing" | "pict") {
                    self.warn.add(Warning::HiddenContent);
                }
                continue;
            }
            match c.local() {
                "t" => {
                    let t = c.text().unwrap_or("");
                    let keep = c.attr("space") == Some("preserve");
                    let t = if keep {
                        t
                    } else {
                        t.trim_matches([' ', '\n', '\r', '\t'])
                    };
                    buf.push_str(&t.replace(['\n', '\r'], " "));
                }
                "tab" => {
                    flush!();
                    out.pieces.push(Piece::Tab(self.tab(TabKind::Next, r, pp)));
                }
                "ptab" => {
                    flush!();
                    let kind = match c.attr("alignment") {
                        Some("right") => TabKind::End,
                        Some("center") => TabKind::Middle,
                        _ => TabKind::Next,
                    };
                    out.pieces.push(Piece::Tab(self.tab(kind, r, pp)));
                }
                "br" => {
                    flush!();
                    out.pieces.push(match c.attr("type") {
                        Some("page") => Piece::PageBreak,
                        Some("column") => Piece::ColumnBreak,
                        // Sıfır genişlikli harf, boş kalan satırın da yazı kadar yer tutmasını sağlar. ODT
                        // çevirisi son satırın harfini kendisi koyar.
                        _ if self.open_document => {
                            let blank = self.text("\u{200b}", r, pp);
                            let stretch = match c.attr("pfJustify") {
                                Some(_) => "justify: true",
                                None => "",
                            };
                            Piece::Code(format!("{blank}#linebreak({stretch})"))
                        }
                        _ => Piece::Break(self.line_end(r, pp)),
                    });
                }
                "cr" => {
                    flush!();
                    out.pieces.push(Piece::Break(self.line_end(r, pp)));
                }
                "noBreakHyphen" => buf.push('\u{2011}'),
                "softHyphen" => buf.push('\u{ad}'),
                "sym" => {
                    let code = c.attr("char").and_then(|h| u32::from_str_radix(h, 16).ok());
                    if let Some(ch) = code.and_then(char::from_u32) {
                        flush!();
                        let mut s = r.clone();
                        s.font = c.attr("font").map(str::to_owned).or(s.font);
                        let code = self.text(&ch.to_string(), &s, pp);
                        out.pieces.push(Piece::Code(code));
                    }
                }
                "ruby" => {
                    flush!();
                    // Okunuş üste değil, yazının ardına ayraç içinde yazılır.
                    if let Some(b) = c.kid("rubyBase") {
                        self.inline(b, env, base, pp, out, depth + 1)?;
                    }
                    let read: String = c
                        .kid("rt")
                        .into_iter()
                        .flat_map(|n| n.descendants())
                        .filter(|n| n.is_element() && n.local() == "t")
                        .filter_map(|n| n.text())
                        .collect();
                    if !read.is_empty() {
                        buf = format!("({read})");
                    }
                }
                "drawing" => {
                    flush!();
                    let mut d = self.drawing(c, env)?;
                    if let Some(up) = r.raise.filter(|u| *u != 0.0) {
                        lower(&mut d, -up);
                    }
                    if !self.open_document && d.iter().any(|d| matches!(d, Drawn::Inline(_))) {
                        // Yalnız resim olan satır, resim kısaysa yazının satırı kadar yüksektir.
                        out.pieces.push(Piece::Code(self.text(FLOOR, r, pp)));
                    }
                    put(d, out);
                }
                "pict" => {
                    flush!();
                    if super::picture::ruled(c) {
                        // Yatay çizginin satırı, çevresi ne olursa olsun Times New Roman yüksekliğindedir.
                        let font = Some("Times New Roman".to_owned());
                        let q = RunProps {
                            high: font.clone(),
                            font,
                            size: r.size,
                            ..Default::default()
                        };
                        out.pieces.push(Piece::Code(self.text(STRUT, &q, pp)));
                    }
                    let d = self.vml(c, env)?;
                    put(d, out);
                }
                "object" => {
                    flush!();
                    self.warn.add(Warning::EmbeddedObject);
                    let d = self.vml(c, env)?;
                    put(d, out);
                }
                "AlternateContent" => {
                    flush!();
                    if let Some(x) = choice(c) {
                        self.run_content(x, env, r, rpr, base, pp, hidden, out, depth + 1)?;
                    }
                }
                "footnoteReference" | "endnoteReference" => {
                    flush!();
                    let i = usize::from(c.local() == "endnoteReference");
                    // Kendi işaretini yazan not sayılmaz.
                    let own = matches!(c.attr("customMarkFollows"), Some("1" | "true" | "on"));
                    if let Some(id) = c.attr("id") {
                        if let Some(code) = self.note(i, id, own, r, pp, env)? {
                            out.pieces.push(Piece::Code(code));
                        }
                    }
                }
                "footnoteRef" | "endnoteRef" => match self.note_mark.clone() {
                    Some(NoteMark::Text(m)) => buf.push_str(&m),
                    Some(NoteMark::OnPage(code)) => {
                        flush!();
                        let name = self.run_name(r, pp);
                        out.pieces.push(Piece::Code(format!("#{name}({code})")));
                    }
                    None => {}
                },
                "separator" | "continuationSeparator" => {
                    flush!();
                    let long = c.local() != "separator";
                    let blank = self.text("\u{200b}", r, pp);
                    let length = if long {
                        env.width
                    } else {
                        env.width.min(144.0)
                    };
                    out.pieces.push(Piece::Code(format!(
                        "{blank}#box(width: 0pt, height: 0pt, place(top + left, dy: -3pt, line(length: {}, stroke: 0.5pt)))",
                        pt(length)
                    )));
                }
                "commentReference" => self.warn.add(Warning::Comments),
                "delText" => self.warn.add(Warning::TrackedChanges),
                _ => {}
            }
        }
        flush!();
        Ok(())
    }

    /// Elle konan satır sonu; yaslı paragrafta satırı da yaslar (belge istemezse yaslamaz). Başka
    /// bir şey olmayan satır onun yazısı kadar yüksektir: motor sıfır genişlikli harfi ancak o
    /// zaman sayar.
    pub(super) fn line_end(&mut self, r: &RunProps, pp: &ParaProps) -> String {
        let blank = self.text("\u{200b}", r, pp);
        if pp.justified() && !self.loose_breaks {
            blank + "#linebreak(justify: true)"
        } else {
            blank + "#linebreak()"
        }
    }

    fn visible_outer(&self, kind: &str) -> bool {
        // "separate" anında alanın kendisi hâlâ yığındadır.
        let n = self.fields.len() - usize::from(kind == "separate");
        self.fields[..n].iter().all(|f| f.result && !f.replaced)
    }

    /// Notun yazıdaki işareti; metni dipnotta sayfanın, son notta belgenin sonuna gider.
    fn note(
        &mut self,
        kind: usize,
        id: &str,
        own_mark: bool,
        r: &RunProps,
        pp: &ParaProps,
        env: &Env,
    ) -> Result<Option<String>, OfficeError> {
        if env.banner || self.note_mark.is_some() {
            return Ok(None);
        }
        let Some((root, rels)) = self.notes[kind].take() else {
            return Ok(None);
        };
        let found = root
            .children()
            .find(|n| n.is_element() && n.attr("id") == Some(id));
        let mut result = Ok(String::new());
        let mut mark = NoteMark::Text(String::new());
        // Her sayfada yeniden başlayan numara ancak dizince belli olur; işaretin sayfası aranır.
        let mut place = String::new();
        if let Some(n) = found {
            if !own_mark {
                let rule = &self.note_rules[kind];
                if rule.each_page && kind == 0 {
                    let i = self.page_notes;
                    self.page_notes += 1;
                    place = format!("#[#metadata(none) <pfn{i}>]");
                    let f = number_form(&rule.format);
                    mark = NoteMark::OnPage(format!("pf-note({i}, {}, {f})", rule.start));
                } else {
                    self.note_count[kind] += 1;
                    let v = self.note_count[kind];
                    mark = NoteMark::Text(ordinal(v, &rule.format));
                }
            }
            self.note_mark = Some(mark.clone());
            result = self.note_text(n, kind, &rels, env);
            self.note_mark = None;
            if self.unread(n) {
                self.warn.add(Warning::HiddenContent);
            }
        }
        self.notes[kind] = Some((root, rels));
        let code = result?;
        if found.is_none() {
            return Ok(None);
        }
        let mark = match mark {
            NoteMark::Text(t) if t.is_empty() => t,
            NoteMark::Text(t) => self.text(&t, r, pp),
            NoteMark::OnPage(code) => format!("#{}({code})", self.run_name(r, pp)),
        };
        if kind == 1 {
            self.endnotes += &code;
            return Ok(Some(mark));
        }
        Ok(Some(format!(
            "{place}#footnote(numbering: _ => [{mark}])[{code}]"
        )))
    }

    fn note_text(
        &mut self,
        n: Node<'a, 'a>,
        kind: usize,
        rels: &HashMap<String, Rel>,
        env: &Env,
    ) -> Result<String, OfficeError> {
        let mut inner = Env::body(self, rels, env.page.0 - env.margins[1] - env.margins[3]);
        inner.depth = env.depth + 1;
        let mut nodes = vec![];
        flatten(n, &mut nodes);
        let lists = std::mem::take(&mut self.note_lists[kind]);
        let body = std::mem::replace(&mut self.numbering.state, lists);
        let fields = self.own_fields(&nodes);
        let mut gap = Gap::start();
        let code = self.blocks(&nodes, &inner, &mut gap, false);
        (self.fields, self.unclosed) = fields;
        self.note_lists[kind] = std::mem::replace(&mut self.numbering.state, body);
        let mut code = code?;
        if gap.below() > 0.0 {
            let _ = write!(code, "#v({})", pt(gap.below()));
        }
        Ok(code)
    }

    /// Notların üstündeki çizgi: belgenin kendi ayırıcı paragrafı.
    pub fn note_line(&mut self, kind: usize, width: f64) -> Result<String, OfficeError> {
        let Some((root, rels)) = self.notes[kind].take() else {
            return Ok(String::new());
        };
        let mut env = Env::body(self, &rels, width);
        env.page.0 = width;
        env.margins = [0.0; 4];
        let line = root
            .children()
            .find(|n| n.is_element() && n.attr("type") == Some("separator"));
        let code = match line {
            Some(n) => self.note_text(n, kind, &rels, &env),
            None => Ok(
                "#block(height: 12pt, align(horizon, line(length: 144pt, stroke: 0.5pt)))".into(),
            ),
        };
        self.notes[kind] = Some((root, rels));
        code
    }

    /// Yazı parçası → kod.
    pub fn text(&mut self, t: &str, r: &RunProps, pp: &ParaProps) -> String {
        if lost(t, r) {
            self.warn.add(Warning::MissingLetters);
        }
        let (t, r) = symbols(t, r);
        // ODT'de her yazı türü için aynı ad yazılıdır.
        let parts = if r.drawn.is_some() || self.open_document {
            vec![(t, r, false)]
        } else {
            self.by_font(&t, &r)
        };
        let mut out = String::new();
        for (t, r, other) in parts {
            let known = self.warn.has(Warning::FontSubstituted);
            out += &self.piece(&t, &r, pp);
            if invisible(&t) {
                self.warn.unseen_font(known);
            } else if other {
                self.warn.add(Warning::FontSubstituted);
            }
        }
        out
    }

    fn piece(&mut self, t: &str, r: &RunProps, pp: &ParaProps) -> String {
        let shade = match r.highlight.as_deref() {
            Some(h) => highlight(h).map(str::to_owned),
            None => r.shade.clone(),
        };
        let behind = shade.as_deref().filter(|c| rgb(c).is_some());
        let mut own = r;
        let mut white = r.clone();
        if matches!(r.color.as_deref(), None | Some("auto")) && behind.map_or(self.dark, is_dark) {
            white.color = Some("FFFFFF".into());
            own = &white;
        }
        let r = own;
        let turkish = r.lang.as_deref().is_some_and(|l| l.starts_with("tr"));
        let upper = |s: &str| -> String {
            if turkish {
                s.replace('i', "İ").to_uppercase()
            } else {
                s.to_uppercase()
            }
        };
        let mut out = String::new();
        if r.caps == Some(true) {
            let name = self.run_name(r, pp);
            let _ = write!(out, "#{name}({})", lit(&upper(t)));
        } else if r.small_caps == Some(true) {
            let mut small = r.clone();
            small.size = r.size.map(|s| s * 0.8);
            let names = [self.run_name(r, pp), self.run_name(&small, pp)];
            let mut part = String::new();
            let mut low = false;
            for c in t.chars().map(Some).chain([None]) {
                let l = c.is_some_and(char::is_lowercase);
                if c.is_none() || l != low {
                    if !part.is_empty() {
                        let s = if low { upper(&part) } else { part.clone() };
                        let _ = write!(out, "#{}({})", names[usize::from(low)], lit(&s));
                        part.clear();
                    }
                    low = l;
                }
                part.extend(c);
            }
        } else {
            let name = self.run_name(r, pp);
            let _ = write!(out, "#{name}({})", lit(t));
        }
        if let Some(c) = shade.as_deref().and_then(rgb) {
            out = format!("#highlight(fill: {c}, extent: 0pt)[{out}]");
        }
        if r.underline == Some(true) {
            out = format!("#underline[{out}]");
        }
        if r.strike == Some(true) {
            out = format!("#strike[{out}]");
        }
        out
    }

    /// Biçimin kaynaktaki kısa adı (`r12`).
    pub(super) fn run_name(&mut self, r: &RunProps, pp: &ParaProps) -> String {
        let wanted = r.font.as_deref().unwrap_or("Times New Roman");
        let bold = r.bold == Some(true);
        // Satırlar asıl yazı tipinin harf genişlikleriyle kırılır.
        let face = (r.drawn.is_none() && !self.open_document && !self.fonts.has(wanted))
            .then(|| faces::face(wanted, bold, r.italic == Some(true)))
            .flatten();
        let mut scale = 1.0;
        let (family, exact) = match (r.drawn, face) {
            (Some(d), _) => (d.to_owned(), true),
            (_, Some(f)) => {
                let (family, k) = faces::drawn(f);
                scale = k;
                (family.to_owned(), false)
            }
            _ => map_font(wanted, self.fonts),
        };
        if !exact {
            self.warn.add(Warning::FontSubstituted);
        }
        let full = r.size.unwrap_or(10.0);
        let m = self.metric(wanted, full);
        let (size, shift) = raised(r.vert.as_deref(), full);
        let shift = shift - r.raise.unwrap_or(0.0);
        // Üst ve alt simge de satırda tam boyuyla yer tutar.
        let (asc, desc) = (m.ascent * full, m.descent * full);
        let more = match pp.line {
            None | Some(LineRule::Times(_)) => self.snap(asc + desc) / 2.0,
            _ => 0.0,
        };
        // Word'de yükseltilen ya da alçaltılan yazı satırdaki yeriyle birlikte kayar: yanında düz yazı
        // varsa satır o kadar uzar.
        let up = r.raise.filter(|_| !self.open_document).unwrap_or(0.0);
        let (asc, desc) = (asc + more + up, desc + more - up);
        // Word fazladan satır aralığını yazının altına koyar.
        let (top, bottom) = match pp.line.unwrap_or(LineRule::Times(1.0)) {
            LineRule::Times(k) if k >= 1.0 => (
                asc,
                desc + (self.stretch(k, asc + desc) - self.lead).max(0.0),
            ),
            LineRule::Times(k) => (asc + self.stretch(k, asc + desc), desc),
            LineRule::Exact(v) => (v * 0.8, v * 0.2),
            LineRule::AtLeast(_) if self.label => (asc, desc),
            LineRule::AtLeast(v) => (asc.max(v - desc), desc),
        };
        let bottom = if self.label { 0.0 } else { bottom };
        let mut a = format!(
            "font: ({}, \"DejaVu Sans\"), size: {}, top-edge: {}, bottom-edge: {}",
            lit(&family),
            pt(size * scale),
            pt(top),
            pt(-bottom)
        );
        if shift != 0.0 {
            let _ = write!(a, ", baseline: {}", pt(shift));
        }
        if r.bold == Some(true) {
            a += ", weight: \"bold\"";
        }
        if r.italic == Some(true) {
            a += ", style: \"italic\"";
        }
        if let Some(c) = r.color.as_deref().and_then(rgb) {
            let _ = write!(a, ", fill: {c}");
        }
        let mut spacing = r.spacing.unwrap_or(0.0);
        match face {
            _ if r.wide => a += ", features: (\"pfea\",)",
            Some(f) => {
                let _ = write!(a, ", features: (\"{}\",)", faces::tag(f));
            }
            None if r.drawn.is_none() => spacing += fit_font(wanted, bold, self.fonts) * size,
            None => {}
        }
        if spacing != 0.0 {
            let _ = write!(a, ", tracking: {}", pt(spacing));
        }
        // Word harf çiftlerini ancak belge isterse sıkıştırır. Motor sağdan sola yazıda bu ayar
        // kapalıyken çöküyor (typst 0.15.1); orada açık kalır.
        let kern = r.kern.is_some_and(|k| k > 0.0 && full >= k);
        if !kern && !self.rtl_text {
            a += ", kerning: false";
        }
        let lang = r.lang.as_deref().and_then(|l| l.split('-').next());
        if let Some(l) =
            lang.filter(|l| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase()))
        {
            let _ = write!(a, ", lang: \"{l}\"");
        }
        let next = self.run_names.len();
        let id = *self.run_names.entry(a).or_insert_with_key(|a| {
            let _ = writeln!(self.run_defs, "#let r{next} = text.with({a})");
            next
        });
        format!("r{id}")
    }
}

/// Düğümün yazısının bellekteki yeri: belgenin bütün parçalarında tektir.
fn address(t: Node) -> usize {
    t.text().map_or(0, |s| s.as_ptr() as usize)
}

/// Üst ve alt simgenin boyu ve taban çizgisinden kayması; Word ikisini de yarım puntoya yuvarlar.
pub(super) fn raised(vert: Option<&str>, size: f64) -> (f64, f64) {
    let half = |v: f64| (v * 2.0).round() / 2.0;
    match vert {
        Some("superscript") => (half(size * 0.65), -half(size * 0.344)),
        Some("subscript") => (half(size * 0.65), half(size * 0.09)),
        _ => (size, 0.0),
    }
}

/// Akıştan çıkan çerçeve. Yeri ve genişliği söylenmemiş olan sütun genişliğindedir; akışta kalır.
fn frame_of<'a, 'i>(p: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    p.kid("pPr")?
        .kid("framePr")
        .filter(|f| match f.attr("dropCap") {
            Some("drop") => true,
            Some("margin") => false,
            _ => f.attr("w").is_some() || f.attr("xAlign").is_some(),
        })
}

/// Çerçevenin sol kenarı; içeriğe göre genişleyen çerçeve sağa ya da ortaya dayanıyorsa bilinmez.
fn frame_x(fr: Node, from: f64, room: f64, width: Option<f64>) -> Option<f64> {
    match (fr.attr("xAlign"), width) {
        (Some("right" | "outside"), w) => Some(from + room - w?),
        (Some("center"), w) => Some(from + (room - w?) / 2.0),
        _ => Some(from + super::style::twips(fr.attr("x")).unwrap_or(0.0)),
    }
}

/// Başlığın düz yazısı.
fn heading_text(p: Node) -> String {
    let mut out = String::new();
    for t in p.descendants().filter(|n| n.is_element()) {
        match t.local() {
            "t" => out.extend(t.text()),
            "tab" | "br" => out.push(' '),
            _ => {}
        }
    }
    let out: String = out.chars().filter(|c| *c != '\u{2060}').collect();
    out.trim().chars().take(400).collect()
}

/// Paragrafta görünen bir şey var: yazı ya da nesne.
pub(super) fn has_content(p: Node) -> bool {
    p.descendants().filter(Node::is_element).any(|n| {
        matches!(n.local(), "drawing" | "pict" | "object" | "tab" | "sym")
            || n.local() == "t" && n.text().is_some_and(|t| !t.is_empty())
    })
}

/// Ardışık ve biçimi aynı yazılar tek parça olur: `#r3("a")#r3("b")` → `#r3("ab")`. Word de harf
/// aralığını ve çiftlerini parça sınırına bakmadan uygular.
fn join_runs(code: &str) -> String {
    let b = code.as_bytes();
    let mut out = String::with_capacity(code.len());
    // `out`un sonundaki çağrının adı.
    let mut last = "";
    let mut i = 0;
    while i < b.len() {
        let next = code[i..].find("#r").map_or(b.len(), |n| i + n);
        if next > i {
            out.push_str(&code[i..next]);
            last = "";
            i = next;
            continue;
        }
        let digits = b[i + 2..].iter().take_while(|c| c.is_ascii_digit()).count();
        let open = i + 2 + digits;
        let mut end = open + 2;
        while b.get(end).is_some_and(|c| *c != b'"') {
            end += if b[end] == b'\\' { 2 } else { 1 };
        }
        if digits == 0
            || !b[open..].starts_with(b"(\"")
            || !b[end.min(b.len())..].starts_with(b"\")")
        {
            out.push_str("#r");
            last = "";
            i += 2;
            continue;
        }
        let (name, text) = (&code[i..open], &code[open + 2..end]);
        // Satır yüksekliğini tutan görünmez harfler ayrı kalır.
        let mark = text
            .chars()
            .all(|c| matches!(c, '\u{200b}' | '\u{200c}' | '\u{2060}'));
        if name == last && !mark {
            out.truncate(out.len() - 2);
        } else {
            out.push_str(name);
            out.push_str("(\"");
        }
        out.push_str(text);
        out.push_str("\")");
        last = if mark { "" } else { name };
        i = end + 2;
    }
    out
}

/// Koddaki son sayfa sonunun ardında yalnız yer imleri varsa onu siler.
pub(super) fn drop_last_break(code: &mut String) -> bool {
    let Some(at) = code.rfind(NEXT_PAGE) else {
        return false;
    };
    let rest = code[at + NEXT_PAGE.len()..].trim();
    let only_marks = rest.split_inclusive(">]").all(|m| {
        m.strip_prefix("#[#metadata(none) <b")
            .and_then(|m| m.strip_suffix(">]"))
            .is_some_and(|m| m.bytes().all(|b| b.is_ascii_digit()))
    });
    if only_marks {
        code.replace_range(at..at + NEXT_PAGE.len(), "");
    }
    only_marks
}

/// İçinde biçimden (ve silinmiş yazıdan) başka bir şey olmayan paragraf.
pub(crate) fn bare(p: Node) -> bool {
    p.local() == "p"
        && p.children().all(|c| {
            !c.is_element()
                || matches!(
                    c.local(),
                    "pPr" | "bookmarkStart" | "bookmarkEnd" | "proofErr" | "del" | "moveFrom"
                )
        })
}

/// Paragrafın görünen içeriği yalnızca boşluk.
fn only_spaces(p: Node) -> bool {
    let mut seen = false;
    for n in p.descendants().filter(Node::is_element) {
        match n.local() {
            "t" => match n.text() {
                Some(t) if t.chars().any(|c| c != ' ') => return false,
                Some(_) => seen = true,
                None => {}
            },
            "drawing" | "pict" | "object" | "tab"
                if n.parent().is_some_and(|r| r.local() != "tabs") =>
            {
                return false
            }
            "ptab"
            | "br"
            | "cr"
            | "sym"
            | "fldChar"
            | "fldSimple"
            | "footnoteReference"
            | "endnoteReference"
            | "footnoteRef"
            | "endnoteRef"
            | "noBreakHyphen"
            | "ruby"
            | "oMath"
            | "separator"
            | "continuationSeparator" => return false,
            _ => {}
        }
    }
    seen
}

/// Paragraf işareti silinmiş (ya da başka yere taşınmış).
fn lost_mark(p: Node) -> bool {
    p.local() == "p"
        && p.kid("pPr")
            .and_then(|n| n.kid("rPr"))
            .is_some_and(|r| r.kid("del").is_some() || r.kid("moveFrom").is_some())
}

fn has_rtl(n: Node) -> bool {
    n.descendants()
        .filter(|t| t.is_text())
        .filter_map(|t| t.text())
        .flat_map(str::chars)
        .any(is_rtl)
}

/// Satır içi çizimleri taban çizgisinin altına indirir.
fn lower(drawn: &mut [Drawn], by: f64) {
    for d in drawn {
        if let Drawn::Inline(c) = d {
            // Boyu içeriğine uyan kutunun payı zaten yazılıdır.
            const SHARE: &str = "#box(baseline: ";
            *c = if c.starts_with(SHARE) {
                c.replacen(SHARE, &format!("{SHARE}{} + ", pt(by)), 1)
            } else {
                c.replacen("#box(", &format!("{SHARE}{}, ", pt(by)), 1)
            };
        }
    }
}

fn put(drawn: Vec<Drawn>, out: &mut Inline) {
    for d in drawn {
        match d {
            Drawn::Inline(c) => out.pieces.push(Piece::Code(c)),
            Drawn::Over(c) => out.over.push(c),
            Drawn::Wrap(w) => out.wraps.push(w),
        }
    }
}

/// Yalnız web ve e-posta bağlantıları PDF'e geçer (`file:`, `javascript:` geçmez).
pub(crate) fn web_link(url: &str) -> Option<String> {
    let l = url.trim().to_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|p| l.starts_with(p))
        .then(|| url.trim().to_owned())
}

/// Typst kenarlık sözlüğünün içi; çizgi yoksa boş.
pub(crate) fn edges(e: &Edges) -> String {
    [
        ("top", &e.top),
        ("bottom", &e.bottom),
        ("left", &e.left),
        ("right", &e.right),
    ]
    .into_iter()
    .filter_map(|(n, s)| Some((n, s.as_ref()?.as_ref()?)))
    .filter(|(_, e)| e.width > 0.0)
    .map(|(n, e)| format!("{n}: {}", edge(e)))
    .collect::<Vec<_>>()
    .join(", ")
}

pub(crate) fn edge(e: &super::style::Edge) -> String {
    let color = rgb(&e.color).unwrap_or("black".into());
    let dash = e.dash.map_or(String::new(), |d| format!(", dash: \"{d}\""));
    format!("(thickness: {}, paint: {color}{dash})", pt(e.width))
}

fn highlight(name: &str) -> Option<&'static str> {
    Some(match name {
        "yellow" => "FFFF00",
        "green" => "00FF00",
        "cyan" => "00FFFF",
        "magenta" => "FF00FF",
        "blue" => "0000FF",
        "red" => "FF0000",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "C0C0C0",
        "black" => "000000",
        _ => return None,
    })
}

/// Üstüne "otomatik" renkli yazının beyaz yazıldığı zemin.
fn is_dark(hex: &str) -> bool {
    let part = |i: usize| {
        hex.get(i..i + 2)
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .unwrap_or(255)
    };
    (part(0) * 76 + part(2) * 151 + part(4) * 29) >> 8 <= 62
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_runs_are_joined() {
        let r = join_runs(r##"#r1("a")#r1("b \"c\\")#r2("d")#h(2pt)#r2("e")#r2("f")"##);
        assert_eq!(r, r##"#r1("ab \"c\\")#r2("d")#h(2pt)#r2("ef")"##);
        // Satır yüksekliğini tutan harfler, işlev adları ve sarılı parçalar olduğu gibi kalır.
        let same = "#r1(\"a\")#r1(\"\u{200b}\")#r1(\"ş\")#rect()#underline[#r1(\"x\")]#r1(\"y\")#r";
        assert_eq!(join_runs(same), same);
    }

    #[test]
    fn dark_ground() {
        assert!(is_dark("000000") && is_dark("1F3864"));
        assert!(!is_dark("808080") && !is_dark("FFFF00") && !is_dark("x"));
    }
}
