//! Şekil ağacı (`spTree`): şekil, resim, grup, bağlayıcı, tablo, grafik ve SmartArt. Sunumun
//! slaytlarını ve SmartArt'ın kayıtlı çizimini bu çizer.

use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

use roxmltree::Node;

use super::color::{color, slot, Fill, Rgba};
use super::shape::{draw, geometry, group_map, look_over, reference, Frame, Look};
use super::text::{Body, Levels, Run};
use super::{chart, load_picture, percent, Kit};
use crate::package::{Package, Rel};
use crate::typeset::{lit, pt, Images};
use crate::warning::{Warning, Warnings};
use crate::xlsx::styles::Palette;
use crate::xml::{parse, real, NodeExt};
use crate::OfficeError;

/// İç içe grup sınırı.
const MAX_DEPTH: usize = 24;
/// Düzende karşılığı kalmamış yer tutucunun numarası.
const ORPHAN: &str = "4294967295";
/// Bir çizimde çizilen en çok şekil.
const MAX_SHAPES: usize = 200_000;

/// Şeklin biçim aldığı üst katman: düzen ya da ana slayt.
#[derive(Clone, Copy)]
pub(crate) struct Layer<'a, 'w> {
    pub master: bool,
    pub tree: Node<'a, 'a>,
    pub rels: &'w HashMap<String, Rel>,
}

/// Yazının türüne göre temel stiller.
#[derive(Clone, Default)]
pub(crate) struct TextStyles {
    pub title: Rc<Levels>,
    pub body: Rc<Levels>,
    pub other: Rc<Levels>,
    pub table: Rc<Levels>,
}

/// Slaydın zemini.
#[derive(Clone, Debug)]
pub(crate) struct Back {
    /// Sayfanın bütününü kaplayan kod.
    pub code: String,
    /// Düz renkse boyası.
    pub plain: Option<String>,
    pub size: (f64, f64),
}

/// Bir şeklin üst katmanlardan aldıkları.
pub(crate) struct Heir<'a> {
    /// Yer tutucunun düzendeki ve ana slayttaki karşılıkları, yakından uzağa.
    pub under: Vec<Node<'a, 'a>>,
    pub levels: Rc<Levels>,
    pub title: bool,
}

pub(crate) struct Painter<'a: 'w, 'w> {
    pub kit: Kit<'a>,
    pub pkg: &'a Package<'a>,
    /// Çizilen parçanın ilişkileri.
    pub rels: &'w HashMap<String, Rel>,
    pub images: &'w mut Images,
    pub names: &'w mut HashMap<String, Option<String>>,
    pub warn: &'w mut Warnings,
    pub layers: Vec<Layer<'a, 'w>>,
    pub styles: TextStyles,
    /// `tableStyles.xml`.
    pub tables: Option<Node<'a, 'a>>,
    /// Slayt numarasının Typst ifadesi.
    pub number: String,
    /// Yenilenen tarih alanlarına yazılacak an; bilinmiyorsa kayıtlı yazı kalır.
    pub now: Option<crate::Moment>,
    /// Slayt dosyası → bağlantı hedefinin numarası; gizli slaytlar yoktur.
    pub slides: Option<&'w HashMap<String, usize>>,
    /// Katmanın kendi şekilleri çiziliyor: yer tutucular atlanır.
    pub backdrop: bool,
    /// SmartArt'ın kayıtlı çizimi.
    pub diagram: bool,
    /// Ölçülmüş yazı tipleri: taban çizgisinin satırdaki yeri.
    pub metrics: HashMap<String, f64>,
    /// Yazılmakta olan paragrafta sağdan sola yazı var.
    pub rtl_text: bool,
    /// Yazılmakta olan paragrafta taban çizgisinin satır yüksekliğindeki yeri.
    pub baseline: f64,
    /// Yazılmakta olan paragrafta tek aralıklı satırın yüksekliği, boyun katı.
    pub high: f64,
    /// Son yazılan gövdenin en büyük yazı boyu.
    pub tallest: f64,
    /// Son yazılan gövdenin satır yüksekliği; satırlar eşit ve aralıksızsa.
    pub even: Option<f64>,
    /// Yazı saydam yazılır; görüneni bükülmüş harflerdir (`warp.rs`).
    pub unseen: bool,
    /// Çizimi olmayan SmartArt'ın yazıları listeleniyor: şekilleri yok, renkleri zemine göredir.
    pub listing: bool,
    /// Sayfanın boyu; Word'de bilinmez.
    pub page: Option<(f64, f64)>,
    pub group_fill: Fill,
    /// Temanın biçimi çizilirken `phClr`in yerine geçen renk.
    pub holder: Option<Rgba>,
    /// Zeminle dolu şekiller (`useBgFill`) için slaydın zemini.
    pub back: Option<Back>,
    /// Çizilen grubun slayttaki yeri.
    pub origin: (f64, f64),
    pub shapes: usize,
    /// Boyut sınırı aşıldı; bütün iş durur.
    pub failed: Option<OfficeError>,
}

impl<'a: 'w, 'w> Painter<'a, 'w> {
    pub fn new(
        kit: Kit<'a>,
        pkg: &'a Package<'a>,
        rels: &'w HashMap<String, Rel>,
        images: &'w mut Images,
        names: &'w mut HashMap<String, Option<String>>,
        warn: &'w mut Warnings,
    ) -> Self {
        Painter {
            kit,
            pkg,
            rels,
            images,
            names,
            warn,
            layers: vec![],
            styles: TextStyles::default(),
            tables: None,
            number: "\"\"".into(),
            now: None,
            slides: None,
            backdrop: false,
            diagram: false,
            metrics: HashMap::new(),
            rtl_text: false,
            baseline: 0.8,
            high: 1.2,
            tallest: 0.0,
            even: None,
            unseen: false,
            listing: false,
            page: None,
            group_fill: Fill::None,
            holder: None,
            back: None,
            origin: (0.0, 0.0),
            shapes: 0,
            failed: None,
        }
    }

    /// Başka bir bölümün (SmartArt çizimi, grafik) ressamı: kendi ilişkilerini kullanır; katmanlar ve
    /// yer tutucular orada yoktur.
    pub fn inner<'s>(&'s mut self, rels: &'s HashMap<String, Rel>) -> Painter<'a, 's>
    where
        'a: 's,
    {
        Painter {
            rels,
            images: self.images,
            names: self.names,
            warn: self.warn,
            layers: vec![],
            styles: self.styles.clone(),
            tables: self.tables,
            number: self.number.clone(),
            now: self.now,
            slides: None,
            backdrop: false,
            diagram: false,
            metrics: std::mem::take(&mut self.metrics),
            rtl_text: false,
            baseline: 0.8,
            high: 1.2,
            tallest: 0.0,
            even: None,
            unseen: false,
            listing: false,
            page: self.page,
            group_fill: Fill::None,
            holder: None,
            back: self.back.clone(),
            origin: self.origin,
            shapes: self.shapes,
            failed: None,
            kit: self.kit,
            pkg: self.pkg,
        }
    }

    /// Öteki bölümün ressamından geri alınacaklar ([`Self::rejoin`]).
    pub fn leave(self) -> (HashMap<String, f64>, usize, Option<OfficeError>) {
        (self.metrics, self.shapes, self.failed)
    }

    pub fn rejoin(
        &mut self,
        (metrics, shapes, failed): (HashMap<String, f64>, usize, Option<OfficeError>),
    ) {
        (self.metrics, self.shapes) = (metrics, shapes);
        self.failed = self.failed.take().or(failed);
    }

    /// Bölümün metni. Bozuk bölüm yok sayılır, sınırı aşan her şeyi durdurur.
    pub fn text(&mut self, target: &str) -> Option<String> {
        match self.pkg.text(target) {
            Ok(t) => t,
            Err(OfficeError::TooLarge) => {
                self.failed = Some(OfficeError::TooLarge);
                None
            }
            Err(_) => None,
        }
    }

    fn rel(&self, id: &str) -> Option<Rel> {
        self.rels.get(id).filter(|r| !r.external).cloned()
    }

    /// Ağacın bütün şekilleri, sırayla.
    pub fn tree(&mut self, parent: Node, depth: usize) -> String {
        self.inside(parent, depth, &|f| f)
    }

    /// `map`: şekillerin yerini, çizildikleri yerin ölçüsüne çevirir.
    fn inside(&mut self, parent: Node, depth: usize, map: &dyn Fn(Frame) -> Frame) -> String {
        let mut out = String::new();
        for n in drawable(parent) {
            if let Some(f) = self.frame(n) {
                out += &self.item(n, map(f), depth);
            } else if n.local() == "grpSp" && depth < MAX_DEPTH {
                // Çerçevesi yazılmamış grubun içi, dışarının ölçüsündedir.
                if hidden(n) {
                    self.warn.add(Warning::HiddenContent);
                } else {
                    out += &self.members(n, Frame::default(), depth, map);
                }
            } else if self.has_content(n) {
                self.warn.add(Warning::Shape);
            }
        }
        out
    }

    /// Yeri bilinmediği için çizilemeyen şekilde görünecek bir şey var mı.
    fn has_content(&self, n: Node) -> bool {
        if self.backdrop && placeholder(n).is_some() {
            return false;
        }
        match n.local() {
            "sp" => n.kid("txBody").is_some_and(super::text::has_text),
            "cxnSp" => false,
            "pic" => n.find("blip").is_some_and(|b| b.attr("embed").is_some()),
            _ => true,
        }
    }

    /// Şeklin çerçevesi; yazılmamışsa yerini tuttuğu şekilden gelir.
    fn frame(&mut self, n: Node) -> Option<Frame> {
        own_frame(n).or_else(|| {
            let heir = self.heir(n);
            heir.under.iter().find_map(|u| own_frame(*u))
        })
    }

    /// Yer tutucunun düzendeki ve ana slayttaki karşılıkları.
    pub fn heir(&mut self, sp: Node) -> Heir<'a> {
        let plain = |levels: &Rc<Levels>| Heir {
            under: vec![],
            levels: levels.clone(),
            title: false,
        };
        let Some(ph) = placeholder(sp) else {
            return plain(&self.styles.other);
        };
        let mut kind = ph.attr("type").unwrap_or("obj").to_owned();
        let mut idx = ph.attr("idx").map(str::to_owned);
        let mut under: Vec<(usize, Node<'a, 'a>)> = vec![];
        for (i, l) in self.layers.iter().enumerate() {
            let all: Vec<(Node<'a, 'a>, Node<'a, 'a>)> = drawable(l.tree)
                .into_iter()
                .filter_map(|n| Some((n, placeholder(n)?)))
                .collect();
            let same = |p: &Node| p.attr("type").unwrap_or("obj") == kind;
            // Düzende numara (idx) bağlar, ana slaytta tür. Yazılmamış numara sıfırdır: başlıktan başka
            // yer tutucu, türü ne olursa olsun, o numaradaki ilk kutuya bağlanır; başlık kutusuna da.
            // Düzeni değiştirilince açıkta kalan yer tutucunun numarası en büyük sayıdır; o yalnız ana
            // slayda bakar.
            let named = by_type(&kind);
            let found = if l.master {
                all.iter().find(|(_, p)| same(p)).or_else(|| {
                    let base = match kind.as_str() {
                        "ctrTitle" => "title",
                        "dt" | "ftr" | "sldNum" | "title" => return None,
                        _ => "body",
                    };
                    all.iter()
                        .find(|(_, p)| p.attr("type").unwrap_or("obj") == base)
                })
            } else if idx.as_deref() == Some(ORPHAN) {
                None
            } else {
                let key = idx.as_deref().unwrap_or("0");
                all.iter()
                    .filter(|(_, p)| p.attr("idx").unwrap_or("0") == key)
                    .find(|(_, p)| !named || same(p))
                    .or_else(|| {
                        (named || kind == "subTitle" || idx.is_none())
                            .then(|| all.iter().find(|(_, p)| same(p)))
                            .flatten()
                    })
                    .or_else(|| {
                        let twin = match kind.as_str() {
                            "ctrTitle" => "title",
                            "title" => "ctrTitle",
                            _ => return None,
                        };
                        all.iter().find(|(_, p)| p.attr("type") == Some(twin))
                    })
            };
            if let Some((n, p)) = found {
                under.push((i, *n));
                if let Some(t) = p.attr("type") {
                    kind = t.to_owned();
                }
                idx = p.attr("idx").map(str::to_owned);
            }
        }
        let own = match ph.attr("type") {
            Some(t) if !matches!(kind.as_str(), "title" | "ctrTitle") => t,
            _ => &kind,
        };
        let title = matches!(own, "title" | "ctrTitle");
        let base = match own {
            "title" | "ctrTitle" => self.styles.title.clone(),
            "dt" | "ftr" | "sldNum" => self.styles.other.clone(),
            _ => self.styles.body.clone(),
        };
        let mut levels = (*base).clone();
        for (i, n) in under.iter().rev() {
            let list = n.kid("txBody").and_then(|t| t.kid("lstStyle"));
            if list.is_some_and(|l| l.has_children()) {
                let mine = std::mem::replace(&mut self.rels, self.layers[*i].rels);
                let l = self.levels(list);
                self.rels = mine;
                levels.over(&l);
            }
        }
        Heir {
            under: under.into_iter().map(|u| u.1).collect(),
            levels: Rc::new(levels),
            title,
        }
    }

    pub fn item(&mut self, n: Node, f: Frame, depth: usize) -> String {
        if self.failed.is_some() {
            return String::new();
        }
        if depth > MAX_DEPTH {
            self.warn.add(Warning::Shape);
            return String::new();
        }
        self.shapes += 1;
        if self.shapes > MAX_SHAPES {
            self.warn.add(Warning::Shape);
            return String::new();
        }
        let info = info(n);
        if hidden(n) {
            self.warn.add(Warning::HiddenContent);
            return String::new();
        }
        if self.backdrop && placeholder(n).is_some() {
            return String::new();
        }
        let mut code = match n.local() {
            "sp" | "cxnSp" => self.shape(n, f),
            "pic" => self.picture(n, f),
            "grpSp" => self.group(n, f, depth),
            "graphicFrame" => self.graphic(n, f, depth),
            // El yazısı ve benzeri; yedeği de yoksa çizilemez.
            _ => {
                self.warn.add(Warning::Shape);
                return String::new();
            }
        };
        if let Some(to) = info
            .and_then(|i| i.kid("hlinkClick"))
            .and_then(|l| self.target(l))
        {
            if !code.is_empty() {
                let _ = write!(
                    code,
                    "#place(top + left, link({to}, box(width: {}, height: {})))",
                    pt(f.w),
                    pt(f.h)
                );
            }
        }
        if code.is_empty() {
            return code;
        }
        // Grubunki içindekilerde sayılmıştır.
        if n.local() != "grpSp" && !self.pkg.budget.wrote(code.len()) {
            self.failed = Some(OfficeError::TooLarge);
        }
        f.place(&code)
    }

    /// Slayttaki düğme ve kutular (ActiveX) kayıtlı görüntüleriyle çizilir.
    pub fn controls(&mut self, list: Node) -> String {
        let mut out = String::new();
        let all = list.descendants().filter(|n| n.is_element());
        let (mut named, mut drawn) = (0, 0);
        for n in all.take(5_000) {
            match n.local() {
                // Aynı düğme iki seçenekte de yazılıdır.
                "control" if !n.ancestors().any(|a| a.local() == "Choice") => named += 1,
                "pic" => {
                    if let Some(f) = own_frame(n) {
                        drawn += 1;
                        out += &self.item(n, f, 0);
                    }
                }
                _ => {}
            }
        }
        if drawn < named {
            self.warn.add(Warning::EmbeddedObject);
        }
        out
    }

    fn group(&mut self, n: Node, f: Frame, depth: usize) -> String {
        let map = group_map(
            n.kid("grpSpPr").and_then(|p| p.kid("xfrm")),
            Frame {
                x: 0.0,
                y: 0.0,
                ..f
            },
        );
        let origin = self.origin;
        self.origin = (origin.0 + f.x, origin.1 + f.y);
        let out = self.members(n, f, depth, &map);
        self.origin = origin;
        out
    }

    /// Grubun içindekiler; grubun dolgusu onlara geçer (`grpFill`).
    fn members(&mut self, n: Node, f: Frame, depth: usize, map: &dyn Fn(Frame) -> Frame) -> String {
        let own = n.kid("grpSpPr").map_or(Fill::Unset, |p| self.fill(p, f));
        let own = match own {
            Fill::Unset => self.group_fill.clone(),
            f => f,
        };
        let outer = std::mem::replace(&mut self.group_fill, own);
        let out = self.inside(n, depth + 1, map);
        self.group_fill = outer;
        out
    }

    /// Slayt zemininin, şeklin durduğu yerden görünen parçası.
    fn window(&self, f: Frame) -> Fill {
        let Some(b) = &self.back else {
            return Fill::Paint("white".into());
        };
        if let Some(p) = &b.plain {
            return Fill::Paint(p.clone());
        }
        let (w, h) = b.size;
        Fill::Paint(format!(
            "tiling(size: ({}, {}), offset: ({}, {}))[{}]",
            pt(w),
            pt(h),
            pt((-self.origin.0 - f.x).rem_euclid(w)),
            pt((-self.origin.1 - f.y).rem_euclid(h)),
            b.code
        ))
    }

    /// Dolgu: resimli olanlar ve gruptan gelenler dahil.
    fn fill(&mut self, props: Node, f: Frame) -> Fill {
        for c in props.children().filter(Node::is_element) {
            match c.local() {
                "blipFill" => {
                    return self.blip_paint(c, f).map_or(Fill::None, Fill::Paint);
                }
                "grpFill" => return self.group_fill.clone(),
                _ => {}
            }
        }
        super::color::fill(props, self.kit.palette, None)
    }

    /// Temanın resimli bir biçimini çizer: resim temanın ilişkilerindedir.
    fn themed<T>(&mut self, holder: Option<Rgba>, draw: impl FnOnce(&mut Self) -> T) -> T {
        let palette = self.kit.palette;
        let mine = std::mem::replace(&mut self.rels, &palette.art.rels);
        let before = std::mem::replace(&mut self.holder, holder);
        let out = draw(self);
        (self.rels, self.holder) = (mine, before);
        out
    }

    /// `fillRef`in gösterdiği tema dolgusu resimliyse boyası.
    fn theme_picture(&mut self, r: Node, f: Frame) -> Option<Fill> {
        let palette = self.kit.palette;
        let text = palette.art.fill(r.attr("idx")?.parse().ok()?)?;
        if !text.contains("blipFill") {
            return None;
        }
        let doc = parse(text).ok()?;
        let b = doc.root_element().kid("blipFill")?;
        let c = color(r, palette, None);
        let paint = self.themed(c.clone(), |p| p.blip_paint(b, f));
        // Açılamayan resmin yerine düz renk.
        paint.or(c.map(|c| c.code())).map(Fill::Paint)
    }

    /// Şeklin dolgusu ve çizgisi. Geçiş şekille birlikte aynalanır; şekille dönmüyorsa geri döndürülür.
    fn look(&mut self, n: Node, under: &[Node<'a, 'a>], f: Frame) -> Look {
        let mut look = look_over(n, under, self.kit);
        let all = || std::iter::once(n).chain(under.iter().copied());
        // Dolguyu söyleyen katman; `look_over` resimli dolguyu ve gruptan geleni bilmez.
        let source = all()
            .enumerate()
            .find(|(_, n)| filled(*n).is_some() || reference(*n, "fillRef").is_some());
        let mut fixed = false;
        if let Some((i, n)) = source {
            if let Some(p) = filled(n) {
                let turns = p.kid("gradFill").and_then(|g| g.attr("rotWithShape"));
                fixed = matches!(turns, Some("0" | "false"));
                if rich(p) {
                    let mine = self.rels;
                    if i > 0 {
                        let same = |l: &&Layer| std::ptr::eq(l.tree.document(), n.document());
                        self.rels = self.layers.iter().find(same).map_or(mine, |l| l.rels);
                    }
                    look.fill = self.fill(p, f);
                    self.rels = mine;
                }
            } else if let Some((_, r)) = reference(n, "fillRef") {
                if let Some(p) = self.theme_picture(r, f) {
                    look.fill = p;
                }
            }
        }
        let (flip, turn) = if fixed {
            ((false, false), -f.turn)
        } else {
            (f.flip, 0.0)
        };
        if flip != (false, false) || turn != 0.0 {
            if let Fill::Paint(p) = &look.fill {
                look.fill = Fill::Paint(super::color::mirror(p, flip, turn));
            }
        }
        look
    }

    fn shape(&mut self, n: Node, f: Frame) -> String {
        let heir = self.heir(n);
        let t = n.kid("txBody");
        // Boş yer tutucunun dolgusu basılır, "Başlık eklemek için tıklayın" yazısı basılmaz. Resim
        // yer tutucusundaki yazı da yalnız düzenlerken görünür.
        let hint = placeholder(n).is_some_and(|p| p.attr("type") == Some("pic"));
        let empty = hint
            || t.is_none_or(|t| {
                !super::text::has_text(t) && t.find("fld").is_none() && t.find("m").is_none()
            });
        let mut look = self.look(n, &heir.under, f);
        if matches!(n.attr("useBgFill"), Some("1" | "true")) {
            look.fill = self.window(f);
        }
        let props = std::iter::once(n)
            .chain(heir.under.iter().copied())
            .filter_map(|n| n.kid("spPr"))
            .find(|p| p.kid("prstGeom").is_some() || p.kid("custGeom").is_some());
        let (g, known) = geometry(props, f);
        if !known {
            self.warn.add(Warning::Shape);
        }
        // Biçimi hiçbir yerde yazmayan şeklin yalnız yazısı görünür.
        let look = if props.is_some() {
            look
        } else {
            Look {
                fill: Fill::None,
                line: None,
                ..look
            }
        };
        let name = props
            .and_then(|p| p.kid("prstGeom"))
            .and_then(|g| g.attr("prst"));
        let mut code = self.shadow(n, &heir.under, props, f, name, &look);
        let plain = look.fill.paint().is_some_and(|p| !p.starts_with("tiling"));
        code += &match self.soft_edge(n, &heir.under).filter(|_| plain) {
            Some(soft) => Self::melt(props, f, name, &look, soft),
            None => draw(&g, f, name, &look),
        };
        if look.fill.paint().is_some() {
            if let Some(fill) = self.inner_shadow(n, &heir.under, &g, f) {
                let shade = Look {
                    fill,
                    line: None,
                    text: None,
                };
                code += &draw(&g, f, name, &shade);
            }
        }
        let Some(t) = t.filter(|_| !empty) else {
            return code;
        };
        let mut levels = (*heir.levels).clone();
        if let Some(r) = n.kid("style").and_then(|s| s.kid("fontRef")) {
            let mut run = self.font_ref(r);
            if self.diagram {
                run.paint = self.readable(r, run.paint, &look.fill);
            }
            levels.run_over(&run);
        }
        let mut body = Body::default();
        for u in heir.under.iter().rev() {
            body.over(&Body::read(u.kid("txBody").and_then(|t| t.kid("bodyPr"))));
        }
        body.over(&Body::read(t.kid("bodyPr")));
        // SmartArt yazının yerini şekilden ayrı söyler: ortası çizimdeki son yeridir, dönüşü şekle
        // göredir. Şekil dönük çizildiği için ortası geri döndürülür.
        if let Some(x) = n.kid("txXfrm").and_then(Frame::read) {
            let (dx, dy) = (
                x.x + x.w / 2.0 - f.x - f.w / 2.0,
                x.y + x.h / 2.0 - f.y - f.h / 2.0,
            );
            let (sin, cos) = f.turn.to_radians().sin_cos();
            let own = Frame {
                x: (f.w - x.w) / 2.0 + dx * cos + dy * sin,
                y: (f.h - x.h) / 2.0 - dx * sin + dy * cos,
                ..x
            };
            if let Some(c) = self.body(t, &levels, &body, [0.0, 0.0, own.w, own.h], own, false) {
                code += &own.place(&c);
            }
            return code;
        }
        if let Some(c) = self.body(t, &levels, &body, g.text, f, heir.title) {
            code += &c;
        }
        code
    }

    /// SmartArt, dolgusuyla aynı renkteki ya da dolgusuz şekilde zeminden seçilmeyen yazıyı
    /// söylemeden temanın ona en karşıt zemin ya da yazı rengine çevirir.
    fn readable(&self, r: Node, paint: Option<Fill>, under: &Fill) -> Option<Fill> {
        let own = color(r, self.kit.palette, None).map_or(0.0, |c| light(&c.0));
        let ground = match under {
            _ if paint.as_ref() == Some(under) => own,
            Fill::None => match self.ground() {
                Some(g) => g,
                None => return paint,
            },
            _ => return paint,
        };
        if (own - ground).abs() > 60.0 {
            return paint;
        }
        self.contrast(ground).map(Fill::Paint)
    }

    /// Düz zeminin aydınlığı (0–255); resimli ya da geçişliyse bilinmez.
    fn ground(&self) -> Option<f64> {
        match &self.back {
            None => Some(255.0),
            Some(b) => Some(shine(b.plain.as_deref()?).unwrap_or(255.0)),
        }
    }

    /// Temanın zemin ve yazı renklerinden `ground` aydınlığına en karşıt olanı.
    fn contrast(&self, ground: f64) -> Option<String> {
        let p = self.kit.palette;
        [1, 0, 3, 2]
            .iter()
            .filter_map(|i| p.theme.get(p.map[*i]))
            .rev()
            .max_by(|a, b| {
                let far = |c: &str| (light(c) - ground).abs();
                far(a).total_cmp(&far(b))
            })
            .and_then(|c| crate::typeset::rgb(c))
    }

    /// Listelenen SmartArt yazısının boyası: zeminden seçilmiyorsa ya da zemin bilinmiyorsa yazı
    /// rengine çevrilir.
    pub fn legible(&self, paint: Option<&Fill>) -> Option<String> {
        let own = paint.and_then(Fill::paint);
        let Some(ground) = self.ground() else {
            let p = self.kit.palette;
            return p.theme.get(p.map[1]).and_then(|c| crate::typeset::rgb(c));
        };
        let far = own.and_then(shine).map_or(0.0, |v| (v - ground).abs());
        if far > 60.0 {
            return own.map(str::to_owned);
        }
        self.contrast(ground)
    }

    /// `style/fontRef`: yazının rengi ve tema yazı tipi.
    pub fn font_ref(&mut self, r: Node) -> Run {
        Run {
            font: match r.attr("idx") {
                Some("major") => Some("+mj-lt".into()),
                Some("minor") => Some("+mn-lt".into()),
                _ => None,
            },
            paint: color(r, self.kit.palette, None).map(|c| Fill::Paint(c.code())),
            ..Default::default()
        }
    }

    fn picture(&mut self, n: Node, f: Frame) -> String {
        let heir = self.heir(n);
        let look = self.look(n, &heir.under, f);
        let props = std::iter::once(n)
            .chain(heir.under.iter().copied())
            .filter_map(|n| n.kid("spPr"))
            .find(|p| p.kid("prstGeom").is_some() || p.kid("custGeom").is_some());
        let (g, _) = geometry(props, f);
        let name = props
            .and_then(|p| p.kid("prstGeom"))
            .map_or(Some("rect"), |g| g.attr("prst"))
            .filter(|_| props.is_none_or(|p| p.kid("custGeom").is_none()));
        let bare = |fill: Fill| Look {
            fill,
            line: None,
            text: None,
        };
        // Saydam resmin arkasındaki dolgu.
        let filled = look.fill.paint().is_some();
        let mut code = self.picture_shadow(n, &heir.under, props, f, name, filled);
        let soft = self.soft_edge(n, &heir.under);
        if soft.is_none() {
            code += &draw(&g, f, name, &bare(look.fill.clone()));
        }
        // Filmin ve sesin yalnız resmi basılır.
        let media = n.kid("nvPicPr").and_then(|p| p.kid("nvPr"));
        if media.is_some_and(|m| m.children().any(|c| c.local().ends_with("File"))) {
            self.warn.add(Warning::Media);
        }
        let Some(b) = n.kid("blipFill") else {
            return code;
        };
        let alt = n
            .children()
            .find_map(|c| c.kid("cNvPr"))
            .and_then(|c| c.attr("descr"))
            .map(|d| d.chars().take(1000).collect::<String>())
            .filter(|d| !d.trim().is_empty());
        let melted = soft.and_then(|s| self.melted(b, &g, f, s, alt.as_deref()));
        if let Some(c) = melted {
            let _ = write!(code, "#place(top + left, {c})");
        } else if name == Some("rect") {
            if let Some(c) = self.stretched(b, f, alt.as_deref()) {
                let _ = write!(code, "#place(top + left, {c})");
            }
        } else if let Some(p) = self.blip_paint(b, f) {
            code += &draw(&g, f, name, &bare(Fill::Paint(p)));
        }
        if look.line.is_some() {
            code += &draw(
                &g,
                f,
                name,
                &Look {
                    fill: Fill::None,
                    ..look
                },
            );
        }
        code
    }

    /// İlişki numarasından bellekteki resmin adı.
    pub fn picture_name(&mut self, id: &str) -> Option<String> {
        let rel = self.rels.get(id)?.clone();
        if rel.external {
            self.warn.add(Warning::ExternalImage);
            return None;
        }
        let name = match load_picture(self.pkg, &rel.target, self.images, self.names) {
            Ok(n) => n,
            Err(OfficeError::TooLarge) => {
                self.failed = Some(OfficeError::TooLarge);
                None
            }
            Err(_) => None,
        };
        if name.is_none() {
            self.warn.add(Warning::UnsupportedImage);
        }
        name
    }

    /// `blipFill`in resmi, etkileri uygulanmış.
    pub fn blip(&mut self, b: Node) -> Option<String> {
        let blip = b.kid("blip")?;
        let of = |n: Node<'_, '_>| n.attr("embed").filter(|i| !i.is_empty()).map(str::to_owned);
        // Yalnız SVG'si olan resmin kendisi uzantıda yazılıdır.
        let Some(id) = of(blip).or_else(|| blip.find("svgBlip").and_then(of)) else {
            if blip.attr("link").is_some() {
                self.warn.add(Warning::ExternalImage);
            }
            return None;
        };
        let name = self.picture_name(&id)?;
        let effects = super::effect::Effects::read(blip, self.kit.palette, self.holder.as_ref());
        if effects.is_empty() {
            return Some(name);
        }
        let key = format!("{name} {effects:?}");
        if let Some(n) = self.names.get(&key) {
            return n.clone();
        }
        let made = effects.apply(self.images, &name, &self.pkg.budget);
        let made = made.or(Some(name));
        self.names.insert(key, made.clone());
        made
    }

    /// Kırpılmış ve yayılmış resim: şeklin boyunda bir kutu.
    fn stretched(&mut self, b: Node, f: Frame, alt: Option<&str>) -> Option<String> {
        let name = self.blip(b)?;
        let sides = |n: Option<Node>, low: f64| {
            ["l", "t", "r", "b"].map(|k| {
                n.and_then(|r| r.attr(k))
                    .and_then(percent)
                    .unwrap_or(0.0)
                    .clamp(low, 0.99)
            })
        };
        let crop = sides(b.kid("srcRect"), -10.0);
        let to = sides(b.kid("stretch").and_then(|s| s.kid("fillRect")), -10.0);
        let (x, y) = (f.w * to[0], f.h * to[1]);
        let (w, h) = (
            (f.w * (1.0 - to[0] - to[2])).max(0.01),
            (f.h * (1.0 - to[1] - to[3])).max(0.01),
        );
        let (fw, fh) = (
            (w / (1.0 - crop[0] - crop[2]).max(0.001)).min(1e6),
            (h / (1.0 - crop[1] - crop[3]).max(0.001)).min(1e6),
        );
        let alt = alt.map_or(String::new(), |a| format!(", alt: {}", lit(a)));
        let image = format!(
            "image(\"{name}\", width: {}, height: {}, fit: \"stretch\"{alt})",
            pt(fw),
            pt(fh)
        );
        let plain = crop == [0.0; 4] && to == [0.0; 4];
        let mut code = if plain {
            format!("box(width: {}, height: {}, {image})", pt(f.w), pt(f.h))
        } else {
            format!(
                "box(width: {}, height: {}, clip: true, place(top + left, dx: {}, dy: {}, {image}))",
                pt(f.w),
                pt(f.h),
                pt(x - fw * crop[0]),
                pt(y - fh * crop[1])
            )
        };
        if f.flip.0 || f.flip.1 {
            let k = |on: bool| if on { "-100%" } else { "100%" };
            code = format!("scale(x: {}, y: {}, {code})", k(f.flip.0), k(f.flip.1));
        }
        Some(code)
    }

    /// Şekli dolduran resim, Typst boyası olarak.
    pub fn blip_paint(&mut self, b: Node, f: Frame) -> Option<String> {
        if f.w < 0.05 || f.h < 0.05 {
            return None;
        }
        let Some(t) = b.kid("tile") else {
            let code = self.stretched(b, f, None)?;
            // Karo şekilden biraz büyüktür; kenarda ikinci karo görünmez.
            return Some(format!(
                "tiling(size: ({}, {}), {code})",
                pt(f.w + 2.0),
                pt(f.h + 2.0)
            ));
        };
        let name = self.blip(b)?;
        let (iw, ih) = super::image_points(self.images, &name)?;
        let get = |k: &str, d: f64| t.attr(k).and_then(percent).unwrap_or(d);
        let (w, h) = (
            (iw * get("sx", 1.0).abs()).clamp(1.0, 5000.0),
            (ih * get("sy", 1.0).abs()).clamp(1.0, 5000.0),
        );
        let shift = |k: &str| super::emu(t.attr(k)).unwrap_or(0.0).clamp(-5000.0, 5000.0);
        // Karoların başlangıcı şeklin bir kenarına ya da ortasına dayanır.
        let at = t.attr("algn").unwrap_or("tl");
        let ax = match at {
            "t" | "ctr" | "b" => (f.w - w) / 2.0,
            "tr" | "r" | "br" => f.w - w,
            _ => 0.0,
        };
        let ay = match at {
            "l" | "ctr" | "r" => (f.h - h) / 2.0,
            "bl" | "b" | "br" => f.h - h,
            _ => 0.0,
        };
        Some(format!(
            "tiling(size: ({0}, {1}), offset: ({2}, {3}), image(\"{name}\", width: {0}, height: {1}, fit: \"stretch\"))",
            pt(w),
            pt(h),
            pt((ax + shift("tx")).rem_euclid(w)),
            pt((ay + shift("ty")).rem_euclid(h))
        ))
    }

    /// Bağlantının hedefi: web adresi ya da slayt.
    pub fn target(&mut self, link: Node) -> Option<String> {
        let action = link.attr("action").unwrap_or("");
        let rel = link.attr("id").and_then(|i| self.rels.get(i));
        if action.contains("hlinksldjump") {
            let n = self.slides?.get(&rel?.target.to_lowercase())?;
            return Some(format!("<slayt{n}>"));
        }
        if action.starts_with("ppaction") && !action.contains("hlinkfile") {
            return None;
        }
        crate::docx::web_link(&rel.filter(|r| r.external)?.target).map(|u| lit(&u))
    }

    /// Grafik, tablo, SmartArt ya da gömülü nesne.
    fn graphic(&mut self, n: Node, f: Frame, depth: usize) -> String {
        let Some(data) = n.find("graphicData") else {
            return String::new();
        };
        let uri = data.attr("uri").unwrap_or("");
        if let Some(t) = data.kid("tbl") {
            return self.table(t, f);
        }
        if let Some(c) = data.kid("chart").filter(|_| !uri.contains("chartex")) {
            return self.chart(c, f);
        }
        if let Some(r) = data.kid("relIds") {
            return self.diagram(r, f, depth);
        }
        // Gömülü nesne kayıtlı önizleme resmiyle görünür.
        if let Some(p) = data.find("pic") {
            let code = self.picture(
                p,
                Frame {
                    x: 0.0,
                    y: 0.0,
                    flip: (false, false),
                    ..f
                },
            );
            if !code.is_empty() {
                return code;
            }
        }
        if let Some(code) = data.find("oleObj").and_then(|o| self.preview(o, f)) {
            return code;
        }
        self.warn.add(if uri.contains("chart") {
            Warning::Chart
        } else {
            Warning::EmbeddedObject
        });
        String::new()
    }

    /// PowerPoint 2007'nin nesne önizlemesi: resim, `spid` numarasıyla VML bölümündedir.
    fn preview(&mut self, ole: Node, f: Frame) -> Option<String> {
        let id = ole.attr("spid")?;
        let drawings: Vec<Rel> = self
            .rels
            .values()
            .filter(|r| r.kind == "vmlDrawing" && !r.external)
            .cloned()
            .collect();
        for d in drawings {
            let Some(text) = self.text(&d.target) else {
                continue;
            };
            let Ok(doc) = parse(&text) else { continue };
            // Adı değiştirilmiş nesnede `id` addır, numara `o:spid`dedir.
            let image = doc
                .descendants()
                .filter(|n| n.is_element() && n.local() == "shape")
                .find(|n| n.attr("spid") == Some(id) || n.attr("id") == Some(id))
                .and_then(|s| s.kid("imagedata"));
            let Some(rel) = image.and_then(|i| i.attr("relid").or_else(|| i.attr("id"))) else {
                continue;
            };
            let rels = self.pkg.rels(&d.target).unwrap_or_default();
            let target = rels.get(rel).filter(|r| !r.external);
            let name = load_picture(self.pkg, &target?.target, self.images, self.names)
                .ok()
                .flatten()?;
            return Some(format!(
                "#place(top + left, image(\"{name}\", width: {}, height: {}, fit: \"stretch\"))",
                pt(f.w),
                pt(f.h)
            ));
        }
        None
    }

    fn chart(&mut self, c: Node, f: Frame) -> String {
        let code = (|| {
            let rel = self.rel(c.attr("id")?)?;
            let text = self.text(&rel.target)?;
            let doc = parse(&text).ok()?;
            // Sayı tablosu yalnız kategorileri altta olan grafikte çizilir.
            let root = doc.root_element();
            let drawn = ["barChart", "lineChart", "areaChart"]
                .iter()
                .any(|k| root.find(k).is_some())
                && root.find("barDir").and_then(|d| d.attr("val")) != Some("bar");
            if root.find("dTable").is_some() && !drawn {
                self.warn.add(Warning::Chart);
            }
            // Grafik zemini ve yazıyı slaydın renk eşlemesiyle görür; kendi eşlemesi varsa onunla.
            let rels = self.pkg.rels(&rel.target).unwrap_or_default();
            let theme = rels
                .values()
                .find(|r| r.kind == "themeOverride" && !r.external)
                .and_then(|r| self.text(&r.target));
            let mut palette = match theme {
                Some(t) => Palette::with_theme(Some(&t)).ok()?,
                None => self.kit.palette.clone(),
            };
            palette.map = self.kit.palette.map;
            if let Some(own) = doc.root_element().kid("clrMapOvr") {
                for a in own.attributes() {
                    if let (Some(from), Some(to)) = (slot(a.name()), slot(a.value())) {
                        palette.map[from] = to;
                    }
                }
            }
            palette.theme = (0..12)
                .map(|i| palette.theme[palette.map[i]].clone())
                .collect();
            palette.map = std::array::from_fn(|i| i);
            palette.art.clear_charts = true;
            let kit = Kit {
                palette: &palette,
                ..self.kit
            };
            let code = chart::chart(doc.root_element(), f.w, f.h, kit)?;
            let upon = doc.root_element().kid("userShapes");
            let upon = upon.and_then(|u| rels.get(u.attr("id")?)).cloned();
            let code = match upon.filter(|r| !r.external) {
                Some(r) => code + &self.upon(&r, f),
                None => code,
            };
            // Grafiğin resimli zemini; resmi grafiğin ilişkilerindedir.
            let props = doc.root_element().kid("spPr");
            let Some(p) = props.filter(|p| p.kid("blipFill").is_some()) else {
                return Some(code);
            };
            let flat = Frame {
                w: f.w,
                h: f.h,
                ..Default::default()
            };
            let mut inner = self.inner(&rels);
            let under = inner.back_code(p, flat, None);
            let left = inner.leave();
            self.rejoin(left);
            Some(under.map_or(String::new(), |b| b.code) + &code)
        })();
        match code {
            Some(c) => format!("#place(top + left)[{c}]"),
            None => {
                self.warn.add(Warning::Chart);
                String::new()
            }
        }
    }

    /// Grafiğin üstüne çizilmiş şekiller; yerleri grafiğin boyuna orandır.
    fn upon(&mut self, part: &Rel, f: Frame) -> String {
        let text = self.text(&part.target);
        let Some(doc) = text.as_deref().and_then(|t| parse(t).ok()) else {
            self.warn.add(Warning::Shape);
            return String::new();
        };
        let rels = self.pkg.rels(&part.target).unwrap_or_default();
        let mut inner = self.inner(&rels);
        let mut out = String::new();
        for a in doc.root_element().children().filter(Node::is_element) {
            let at = |n: Node, k: &str| {
                let v = n.kid(k).and_then(|n| n.text()).and_then(real);
                v.unwrap_or(0.0).clamp(-3.0, 3.0)
            };
            let Some(from) = a.kid("from") else { continue };
            let (x, y) = (at(from, "x") * f.w, at(from, "y") * f.h);
            let (w, h) = match (a.kid("to"), a.kid("ext")) {
                (Some(t), _) => (at(t, "x") * f.w - x, at(t, "y") * f.h - y),
                (None, e) => {
                    let get = |k: &str| super::emu(e.and_then(|e| e.attr(k))).unwrap_or(0.0);
                    (get("cx"), get("cy"))
                }
            };
            for n in drawable(a) {
                let place = Frame {
                    x,
                    y,
                    w: w.clamp(0.0, 5000.0),
                    h: h.clamp(0.0, 5000.0),
                    ..own_frame(n).unwrap_or_default()
                };
                out += &inner.item(n, place, 1);
            }
        }
        let left = inner.leave();
        self.rejoin(left);
        out
    }

    /// Zemin: `p:bg`. Boya ya da ilk sıraya konacak resim.
    pub fn background(&mut self, bg: Node, size: (f64, f64)) -> Option<Back> {
        let f = Frame {
            w: size.0,
            h: size.1,
            ..Default::default()
        };
        if let Some(p) = bg.kid("bgPr") {
            return self.back_code(p, f, None);
        }
        let r = bg.kid("bgRef")?;
        let idx = r.attr("idx")?.parse().ok()?;
        let palette = self.kit.palette;
        let c = color(r, palette, None);
        let doc = parse(palette.art.fill(idx)?).ok()?;
        let made = self.themed(c.clone(), |p| {
            p.back_code(doc.root_element(), f, c.as_ref())
        });
        // Resmi açılamayan zemin düz renge iner: üstündeki yazı okunur kalır.
        made.or_else(|| {
            doc.root_element().kid("blipFill")?;
            Some(flat(f, c?.code()))
        })
    }

    fn back_code(&mut self, p: Node, f: Frame, holder: Option<&Rgba>) -> Option<Back> {
        let paint = match p.kid("blipFill") {
            Some(b) if b.kid("tile").is_none() => {
                let c = self.stretched(b, f, None)?;
                return Some(Back {
                    code: format!("#place(top + left, {c})"),
                    plain: None,
                    size: (f.w, f.h),
                });
            }
            Some(b) => self.blip_paint(b, f)?,
            None => super::color::fill(p, self.kit.palette, holder)
                .paint()?
                .to_owned(),
        };
        Some(flat(f, paint))
    }
}

/// Rengin aydınlığı, 0–255.
fn light(hex: &str) -> f64 {
    let v = u32::from_str_radix(hex, 16).unwrap_or(0).to_be_bytes();
    0.299 * f64::from(v[1]) + 0.587 * f64::from(v[2]) + 0.114 * f64::from(v[3])
}

/// Düz boyanın aydınlığı; adıyla yazılan ("white") ya da geçişli boyada `None`.
fn shine(paint: &str) -> Option<f64> {
    let hex = paint.strip_prefix("rgb(\"#")?.get(..6)?;
    Some(light(hex))
}

/// Sayfayı dolduran boya.
fn flat(f: Frame, paint: String) -> Back {
    Back {
        code: format!(
            "#place(top + left, rect(width: {}, height: {}, fill: {paint}, stroke: none))",
            pt(f.w),
            pt(f.h)
        ),
        plain: (!paint.starts_with("gradient") && !paint.starts_with("tiling")).then_some(paint),
        size: (f.w, f.h),
    }
}

/// Düzende numarasıyla değil türüyle bulunan yer tutucular.
fn by_type(kind: &str) -> bool {
    matches!(kind, "title" | "ctrTitle" | "dt" | "ftr" | "sldNum")
}

/// `cNvPr`: ad, açıklama, gizlilik ve bağlantı.
fn info<'x>(n: Node<'x, 'x>) -> Option<Node<'x, 'x>> {
    n.children().find_map(|c| c.kid("cNvPr"))
}

fn hidden(n: Node) -> bool {
    info(n).is_some_and(|c| matches!(c.attr("hidden"), Some("1" | "true")))
}

/// Dolgusu yazılmış `spPr`.
fn filled<'x, 'i>(n: Node<'x, 'i>) -> Option<Node<'x, 'i>> {
    n.kid("spPr").filter(|p| {
        p.children().any(|c| {
            matches!(
                c.local(),
                "noFill" | "solidFill" | "gradFill" | "pattFill" | "blipFill" | "grpFill"
            )
        })
    })
}

/// Dolgusu resimli ya da gruptan gelen.
fn rich(p: Node) -> bool {
    p.children()
        .any(|c| matches!(c.local(), "blipFill" | "grpFill"))
}

/// `nvSpPr/nvPr/ph`.
pub(crate) fn placeholder<'x>(n: Node<'x, 'x>) -> Option<Node<'x, 'x>> {
    n.children()
        .filter(Node::is_element)
        .take(1)
        .find_map(|c| c.kid("nvPr")?.kid("ph"))
}

/// Öğenin kendi yazdığı çerçeve.
fn own_frame(n: Node) -> Option<Frame> {
    let props = n.kid("spPr").or_else(|| n.kid("grpSpPr"));
    let mut f = props
        .and_then(|p| p.kid("xfrm"))
        .or_else(|| n.kid("xfrm"))
        .and_then(Frame::read)?;
    // Üç boyutlu görünüşün yalnız düz dönüşü uygulanır.
    let turn = props
        .and_then(|p| p.kid("scene3d")?.kid("camera")?.kid("rot"))
        .filter(|r| {
            ["lat", "lon"]
                .iter()
                .all(|k| matches!(r.attr(k), None | Some("0")))
        })
        .and_then(|r| r.attr("rev"))
        .and_then(real);
    f.turn -= turn.unwrap_or(0.0) / 60_000.0;
    Some(f)
}

/// Çizilecek çocuklar; seçenekli içerikte (`mc:AlternateContent`) çizebildiğimiz seçilir.
pub(crate) fn drawable<'x>(parent: Node<'x, 'x>) -> Vec<Node<'x, 'x>> {
    let is_shape = |n: &Node| {
        matches!(
            n.local(),
            "sp" | "pic" | "grpSp" | "graphicFrame" | "cxnSp" | "contentPart"
        )
    };
    let mut out = vec![];
    for n in parent.children().filter(Node::is_element) {
        if is_shape(&n) {
            out.push(n);
            continue;
        }
        if n.local() != "AlternateContent" {
            continue;
        }
        let list = |k: Option<Node<'x, 'x>>| -> Vec<Node<'x, 'x>> {
            k.into_iter()
                .flat_map(|k| k.children())
                .filter(|c| c.is_element() && is_shape(c))
                .collect()
        };
        let (choice, back) = (list(n.kid("Choice")), list(n.kid("Fallback")));
        // Yedek, Office'in kendi çizdiği resimdir: yeni tür grafik, el yazısı, 3B model, bir de
        // dizemediğimiz formül.
        let odd = |c: &Node| {
            c.local() == "contentPart"
                || c.descendants().any(|d| {
                    d.is_element()
                        && match d.local() {
                            "model3d" | "sldZm" | "summaryZm" | "sectionZm" => true,
                            "oMath" => !crate::docx::math::known(d),
                            "graphicData" => d.attr("uri").is_some_and(|u| u.contains("chartex")),
                            _ => false,
                        }
                })
        };
        let pictured = back
            .iter()
            .any(|b| b.find("blip").is_some_and(|b| b.attr("embed").is_some()));
        out.extend(if choice.is_empty() || choice.iter().any(odd) && pictured {
            back
        } else {
            choice
        });
    }
    out
}
