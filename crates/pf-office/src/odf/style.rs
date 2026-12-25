//! ODF biçemleri: kalıtım zinciri tek bir özellik listesine indirgenir. Karşılığı olan yazı
//! özellikleri OOXML'e çevrilir.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use roxmltree::Node;

use super::{color, esc, len, percent};
use crate::typeset::SYMBOLS;
use crate::xml::{real, NodeExt};

/// Kendiliğinden (automatic) biçemler iki ayrı yerdedir: gövdeninkiler ve sayfa biçemlerininkiler.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Scope {
    Body,
    Master,
}

/// Özellikler: yerel ad → değer. Kısa yazımlar (`fo:margin`) dört kenara açılır.
#[derive(Clone, Default, Debug)]
pub(crate) struct Bag<'a>(HashMap<&'a str, Cow<'a, str>>);

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// LibreOffice bu özellikleri birlikte saklar: bir biçem grubun birini yazarsa ötekiler üst
/// biçemden gelmez. İlk iki grupta belgenin varsayılanına döner (ölçülmüş), ötekilerde silinir.
/// LibreOffice hepsini birden yazdığı için fark yalnız başka programların belgelerinde görülür.
const GROUPS: &[(bool, &[&str])] = &[
    (true, &["margin-top", "margin-bottom", "contextual-spacing"]),
    (
        true,
        &[
            "border-top",
            "border-right",
            "border-bottom",
            "border-left",
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
            "border-line-width-top",
            "border-line-width-right",
            "border-line-width-bottom",
            "border-line-width-left",
        ],
    ),
    (
        false,
        &["line-height", "line-height-at-least", "line-spacing"],
    ),
    (false, &["font-name", "font-family"]),
    (false, &["font-name-asian", "font-family-asian"]),
    (false, &["font-name-complex", "font-family-complex"]),
    (false, &["color", "use-window-font-color"]),
    (false, &["language", "country"]),
    (
        false,
        &[
            "text-underline-style",
            "text-underline-type",
            "text-underline-width",
            "text-underline-color",
        ],
    ),
    (
        false,
        &["text-line-through-style", "text-line-through-type"],
    ),
    (false, &["break-before", "break-after"]),
    (false, &["text-indent", "auto-text-indent"]),
];

impl<'a> Bag<'a> {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.0.get(k).map(AsRef::as_ref)
    }

    pub fn len(&self, k: &str) -> Option<f64> {
        self.get(k).and_then(len)
    }

    pub fn is(&self, k: &str, v: &str) -> bool {
        self.get(k) == Some(v)
    }

    pub fn color(&self, k: &str) -> Option<String> {
        self.get(k).and_then(color)
    }

    pub fn set(&mut self, k: &'a str, v: impl Into<Cow<'a, str>>) {
        self.0.insert(k, v.into());
    }

    pub fn remove(&mut self, k: &str) {
        self.0.remove(k);
    }

    /// Yazı tipini motorun işaret tipi yapar; harfler ayrıca Unicode'a çevrilir.
    pub fn symbols(&mut self) {
        self.remove("font-name");
        self.set("font-family", SYMBOLS);
    }

    /// Öğenin öznitelikleri üstüne yazılır; yüzdeler alttaki değere göre hesaplanır.
    pub fn read(&mut self, n: Node<'a, 'a>) {
        self.layer(n, None, None);
    }

    /// Bir biçemin özelliklerini ekler; `base`: ailenin varsayılanı ([`GROUPS`]), `fonts`: belgenin
    /// bildirdiği yazı tipleri. Bildirilmemiş tipin adı yok sayılır, üst biçeminki kalır.
    fn layer(&mut self, n: Node<'a, 'a>, base: Option<&Bag<'a>>, fonts: Option<&Fonts<'a>>) {
        let mut own = Bag::default();
        own.attributes(n, self);
        if let Some(f) = fonts {
            for k in ["font-name", "font-name-asian", "font-name-complex"] {
                if own.get(k).is_some_and(|n| !f.contains_key(n)) {
                    own.0.remove(k);
                }
            }
        }
        self.merge(&own, base);
    }

    fn merge(&mut self, own: &Bag<'a>, base: Option<&Bag<'a>>) {
        for (reset, g) in GROUPS {
            if g.iter().any(|k| own.0.contains_key(k)) {
                for k in *g {
                    let old = base.filter(|_| *reset).and_then(|b| b.0.get_key_value(k));
                    match old {
                        Some((k, v)) => self.0.insert(*k, v.clone()),
                        None => self.0.remove(k),
                    };
                }
            }
        }
        // Zemin rengi, üst biçemden gelen dolgunun yerine geçer.
        if own.0.contains_key("background-color") && !own.0.contains_key("fill") {
            for k in ["fill", "fill-color", "fill-gradient-name"] {
                self.0.remove(k);
            }
        }
        for (k, v) in &own.0 {
            self.0.insert(k, v.clone());
        }
    }

    /// Öğenin öznitelikleri; `under`: yüzdelerin dayandığı değerler.
    fn attributes(&mut self, n: Node<'a, 'a>, under: &Bag<'a>) {
        let attrs = || n.attributes();
        for a in attrs() {
            let keys: [&'static str; 4] = match a.name() {
                "margin" => ["margin-top", "margin-right", "margin-bottom", "margin-left"],
                "padding" => [
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                ],
                "border" => ["border-top", "border-right", "border-bottom", "border-left"],
                "border-line-width" => [
                    "border-line-width-top",
                    "border-line-width-right",
                    "border-line-width-bottom",
                    "border-line-width-left",
                ],
                _ => continue,
            };
            for k in keys {
                self.0.insert(k, Cow::Borrowed(a.value()));
            }
        }
        for a in attrs() {
            let key = match a.name() {
                "margin" | "padding" | "border" | "border-line-width" => continue,
                // `style:shadow` (kutu) ile `draw:shadow` (şekil) aynı ada düşmesin.
                "shadow" if a.namespace().is_some_and(|n| n.contains("drawing")) => "draw-shadow",
                k => k,
            };
            if let Some(v) = under.scaled(key, Cow::Borrowed(a.value())) {
                self.0.insert(key, v);
            }
        }
        // İkisi birden yazılıysa kendiliğinden renk geçerlidir.
        if self.is("use-window-font-color", "true") {
            self.0.remove("color");
        }
    }

    /// Yüzdeyle yazılmış boyut ve kenar boşluğu buradaki değere göre hesaplanır; değer yoksa
    /// boyut yüzde olarak kalır, kenar boşluğu düşer.
    fn scaled(&self, key: &str, v: Cow<'a, str>) -> Option<Cow<'a, str>> {
        let size = key.starts_with("font-size");
        let Some(p) = percent(&v).filter(|_| size || key.starts_with("margin-")) else {
            return Some(v);
        };
        match self.len(key) {
            Some(base) => Some(Cow::Owned(format!("{}pt", base * p))),
            None => size.then_some(v),
        }
    }

    /// `o`da yazılı olanlar üstüne yazılır.
    pub fn over(&mut self, o: &Bag<'a>) {
        let own =
            o.0.iter()
                .filter_map(|(k, v)| Some((*k, self.scaled(k, v.clone())?)))
                .collect();
        self.merge(&Bag(own), None);
    }

    pub fn sides(&self, prefix: &str) -> [f64; 4] {
        SIDES.map(|s| self.len(&format!("{prefix}-{s}")).unwrap_or(0.0))
    }

    /// Tek bir çizgi (`diagonal-bl-tr` gibi).
    pub fn border(&self, k: &str) -> Option<Border> {
        Border::read(self.get(k)?, None)
    }

    /// Kenarlıklar: üst, sağ, alt, sol.
    pub fn borders(&self) -> [Option<Border>; 4] {
        SIDES.map(|s| {
            let v = self.get(&format!("border-{s}"))?;
            Border::read(v, self.get(&format!("border-line-width-{s}")))
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Border {
    pub width: f64,
    /// ODF çizgi türü (`solid`, `double`, `dashed` …).
    pub kind: String,
    pub color: String,
}

impl Border {
    fn read(v: &str, lines: Option<&str>) -> Option<Self> {
        let mut b = Border {
            width: 0.5,
            kind: String::new(),
            color: "000000".into(),
        };
        for w in v.split_whitespace() {
            if let Some(c) = color(w) {
                b.color = c;
            } else if let Some(l) = len(w) {
                b.width = l;
            } else {
                match w {
                    "thin" => b.width = 0.5,
                    "medium" => b.width = 1.5,
                    "thick" => b.width = 2.5,
                    k => b.kind = k.to_owned(),
                }
            }
        }
        // Çift çizginin gerçek kalınlığı ayrıca yazılır: iç, boşluk, dış.
        if let Some(l) = lines.filter(|_| b.kind == "double" || b.kind.contains("thin")) {
            let sum: f64 = l.split_whitespace().filter_map(len).sum();
            if sum > 0.0 {
                b.width = sum;
            }
        }
        (!matches!(b.kind.as_str(), "" | "none" | "hidden") && b.width > 0.0).then_some(b)
    }

    /// `w:top` gibi bir kenarlık öğesi; `space` punto.
    pub fn word(&self, name: &str, space: f64) -> String {
        let val = match self.kind.as_str() {
            "dotted" => "dotted",
            k if k.contains("dash") => "dashed",
            k if k == "double" || k.contains("thin") => "double",
            _ => "single",
        };
        // Çift çizgide yazılan kalınlık tek çizgininkidir.
        let w = if val == "double" {
            self.width / 2.0
        } else {
            self.width
        };
        format!(
            "<w:{name} w:val=\"{val}\" w:sz=\"{:.1}\" w:space=\"{:.1}\" w:color=\"{}\"/>",
            w * 8.0,
            space,
            self.color
        )
    }
}

/// Zinciri çözülmüş biçem.
#[derive(Clone, Default, Debug)]
pub(crate) struct Style<'a> {
    pub para: Bag<'a>,
    pub text: Bag<'a>,
    /// Türün kendi özellikleri (tablo, hücre, çerçeve, bölüm, grafik).
    pub own: Bag<'a>,
    pub tabs: Option<Node<'a, 'a>>,
    pub drop_cap: Option<Node<'a, 'a>>,
    pub columns: Option<Node<'a, 'a>>,
    pub image: Option<Node<'a, 'a>>,
    /// En yakın adlandırılmış (kendiliğinden olmayan) biçem.
    pub named: Option<&'a str>,
    /// Adlı bir biçeme dayanıyor; o biçem belgede tanımlı olmayabilir.
    pub based: bool,
    /// Bu biçemle başlayan paragraf yeni sayfayı şu sayfa biçemiyle açar.
    pub master: Option<&'a str>,
    /// Liste biçemi; boş ad "liste yok" demektir.
    pub list: Option<&'a str>,
    pub number: Option<&'a str>,
    /// Koşullu biçemler (`style:map`).
    pub maps: Vec<Node<'a, 'a>>,
}

impl<'a> Style<'a> {
    fn add(&mut self, s: Node<'a, 'a>, base: Option<&Style<'a>>, fonts: &Fonts<'a>) {
        for p in s.children().filter(Node::is_element) {
            match p.local() {
                "paragraph-properties" => {
                    self.para.layer(p, base.map(|b| &b.para), None);
                    self.tabs = p.kid("tab-stops").or(self.tabs);
                    self.drop_cap = p.kid("drop-cap").or(self.drop_cap);
                    self.image = p.kid("background-image").or(self.image);
                }
                "text-properties" => self.text.layer(p, base.map(|b| &b.text), Some(fonts)),
                "map" => self.maps.push(p),
                k if k.ends_with("-properties") => {
                    self.own.layer(p, base.map(|b| &b.own), None);
                    self.columns = p.kid("columns").or(self.columns);
                    self.image = p.kid("background-image").or(self.image);
                }
                _ => {}
            }
        }
    }
}

type Key<'a> = (&'a str, &'a str);
/// Bildirilen ad → yazı tipi.
type Fonts<'a> = HashMap<&'a str, String>;

pub(crate) struct Styles<'a> {
    common: HashMap<Key<'a>, Node<'a, 'a>>,
    auto: [HashMap<Key<'a>, Node<'a, 'a>>; 2],
    defaults: HashMap<&'a str, Node<'a, 'a>>,
    fonts: Fonts<'a>,
    /// Sayfa biçemleri, belgedeki sırayla.
    pub masters: Vec<Node<'a, 'a>>,
    pub outline: Option<Node<'a, 'a>>,
    pub notes: Vec<Node<'a, 'a>>,
    cache: RefCell<HashMap<(Scope, String, String), Rc<Style<'a>>>>,
}

impl<'a> Styles<'a> {
    pub fn load(content: Node<'a, 'a>, styles: Option<Node<'a, 'a>>) -> Self {
        let mut st = Styles {
            common: HashMap::new(),
            auto: [HashMap::new(), HashMap::new()],
            defaults: HashMap::new(),
            fonts: HashMap::new(),
            masters: vec![],
            outline: None,
            notes: vec![],
            cache: RefCell::default(),
        };
        let roots = [Some(content), styles];
        for (i, root) in roots.into_iter().enumerate() {
            let Some(root) = root else { continue };
            for group in root.children().filter(Node::is_element) {
                match group.local() {
                    "font-face-decls" => {
                        for f in group.kids("font-face") {
                            if let (Some(n), Some(v)) = (f.attr("name"), f.attr("font-family")) {
                                st.fonts.entry(n).or_insert_with(|| family(v));
                            }
                        }
                    }
                    "styles" => {
                        for s in group.children().filter(Node::is_element) {
                            match s.local() {
                                "default-style" => {
                                    if let Some(f) = s.attr("family") {
                                        st.defaults.insert(f, s);
                                    }
                                }
                                "outline-style" => st.outline = Some(s),
                                "notes-configuration" => st.notes.push(s),
                                _ => {
                                    if let Some(k) = key(s) {
                                        st.common.insert(k, s);
                                    }
                                }
                            }
                        }
                    }
                    "automatic-styles" => {
                        for s in group.children().filter(Node::is_element) {
                            if let Some(k) = key(s) {
                                st.auto[i].insert(k, s);
                                // Düz XML belgede iki küme birdir.
                                if styles.is_none() {
                                    st.auto[1].insert(k, s);
                                }
                            }
                        }
                    }
                    "master-styles" => st.masters.extend(group.kids("master-page")),
                    _ => {}
                }
            }
        }
        st
    }

    pub fn node(&self, family: &str, name: &str, scope: Scope) -> Option<Node<'a, 'a>> {
        let k = (family, name);
        self.auto[scope as usize]
            .get(&k)
            .or_else(|| self.common.get(&k))
            .copied()
    }

    /// Biçemi kökünden başlayarak birleştirir. Yazı (`text`) ailesinde yalnız yazılı olanlar
    /// gelir; ötekilerin altında ailenin varsayılanı vardır.
    pub fn resolve(&self, family: &str, name: &str, scope: Scope) -> Rc<Style<'a>> {
        let key = (scope, family.to_owned(), name.to_owned());
        if let Some(s) = self.cache.borrow().get(&key) {
            return s.clone();
        }
        let chain = self.chain(family, name, scope);
        let mut base = Style::default();
        if let Some(d) = self.defaults.get(family) {
            base.add(*d, None, &self.fonts);
        }
        let mut s = base.clone();
        for n in chain.iter().rev() {
            s.add(*n, Some(&base), &self.fonts);
            s.master = n.attr("master-page-name").or(s.master);
            s.list = n.attr("list-style-name").or(s.list);
            s.number = n.attr("data-style-name").or(s.number);
        }
        s.based = chain.iter().any(|n| {
            n.attr("parent-style-name").is_some_and(|p| !p.is_empty())
                || self
                    .common
                    .contains_key(&(family, n.attr("name").unwrap_or("")))
        });
        s.named = chain
            .iter()
            .filter_map(|n| n.attr("name"))
            .find(|n| self.common.contains_key(&(family, *n)));
        let s = Rc::new(s);
        self.cache.borrow_mut().insert(key, s.clone());
        s
    }

    /// `base`in üstüne, adı verilen biçemin (ve atalarının) yazılı özellikleri.
    pub fn layered(&self, family: &str, base: &Style<'a>, name: &str, scope: Scope) -> Style<'a> {
        let mut s = base.clone();
        for n in self.chain(family, name, scope).iter().rev() {
            s.add(*n, None, &self.fonts);
            s.number = n.attr("data-style-name").or(s.number);
        }
        s
    }

    /// Biçemlerin açtığı sayfa biçemleri.
    pub fn with_master(&self) -> Vec<&'a str> {
        let mut out: Vec<&str> = self.auto[0]
            .values()
            .chain(self.common.values())
            .filter_map(|n| n.attr("master-page-name"))
            .filter(|m| !m.is_empty())
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Adlandırılmış (kendiliğinden olmayan) biçem mi?
    pub fn is_common(&self, family: &str, name: &str, scope: Scope) -> bool {
        let k = (family, name);
        !self.auto[scope as usize].contains_key(&k) && self.common.contains_key(&k)
    }

    /// Yazı biçemi, bağlantının içinde: LibreOffice bağlantının kendi biçemini adlandırılmış
    /// biçemlerin üstüne, doğrudan verilen özelliklerin altına koyar. İlk değer adlandırılmış
    /// kısım, ikincisi doğrudan verilendir.
    pub fn split_text(&self, name: &str, scope: Scope) -> (Bag<'a>, Bag<'a>) {
        let mut out = (Bag::default(), Bag::default());
        for n in self.chain("text", name, scope).iter().rev() {
            let named = n
                .attr("name")
                .is_some_and(|n| self.common.contains_key(&("text", n)));
            if let Some(p) = n.kid("text-properties") {
                if named { &mut out.0 } else { &mut out.1 }.read(p);
            }
        }
        out
    }

    /// Biçem zinciri, kendisinden köküne.
    fn chain(&self, family: &str, name: &str, scope: Scope) -> Vec<Node<'a, 'a>> {
        let mut out = vec![];
        let mut at = self.node(family, name, scope);
        while let Some(n) = at.filter(|n| out.len() < 40 && !out.contains(n)) {
            out.push(n);
            at = n
                .attr("parent-style-name")
                .and_then(|p| self.common.get(&(family, p)))
                .copied();
        }
        // Hesap tablosunda üst biçemi yazılmamış her hücre biçemi "Default"tan türer.
        if family == "table-cell" {
            let base = self.common.get(&(family, "Default"));
            out.extend(base.filter(|d| !out.contains(d)).copied());
        }
        out
    }

    /// Paragraf biçeminin bağlı olduğu başlık düzeyi.
    pub fn outline_level(&self, name: &str, scope: Scope) -> Option<usize> {
        self.chain("paragraph", name, scope)
            .iter()
            .find_map(|n| n.attr("default-outline-level"))
            .and_then(|l| l.parse().ok())
            .filter(|l| *l > 0)
    }

    /// Listedeki paragrafın sol ve ilk satır girintisini kendi biçemi mi belirliyor, listesi mi?
    /// LibreOffice'in kuralı: paragrafın kendi biçeminde yazılı girinti kazanır; adlandırılmış
    /// biçemlerde önce hangisine rastlanırsa o. `list`: içinde bulunduğu liste (başlıkta `None`).
    pub fn own_indent(&self, name: &str, scope: Scope, list: Option<&str>) -> (bool, bool) {
        let chain = self.chain("paragraph", name, scope);
        let has = |n: &Node, k: &str| {
            n.kid("paragraph-properties").is_some_and(|p| {
                p.attr(k).is_some() || k == "margin-left" && p.attr("margin").is_some()
            })
        };
        let listed = |n: &Node<'a, 'a>| n.attr("list-style-name").filter(|l| !l.is_empty());
        let auto = usize::from(self.auto[scope as usize].contains_key(&("paragraph", name)));
        let mut own = (false, false);
        for n in chain.iter().take(auto) {
            own = (has(n, "margin-left"), has(n, "text-indent"));
        }
        let direct = chain.iter().take(auto).any(|n| listed(n).is_some())
            || list.is_some() && chain.iter().skip(auto).find_map(listed) != list;
        if direct {
            return own;
        }
        for n in chain.iter().skip(auto) {
            own.0 |= has(n, "margin-left");
            own.1 |= has(n, "text-indent");
            if listed(n).is_some() || n.attr("default-outline-level").is_some() {
                break;
            }
        }
        own
    }

    /// Yazının tipi; `suffix`: "", "-asian", "-complex".
    pub fn font(&self, b: &Bag, suffix: &str) -> Option<String> {
        b.get(&format!("font-name{suffix}"))
            .and_then(|n| self.fonts.get(n).cloned())
            .or_else(|| b.get(&format!("font-family{suffix}")).map(family))
            .filter(|f| !f.is_empty())
    }

    /// Yazı özellikleri → `w:rPr` içeriği. `base`: yüzdeyle yazılmış boyutun dayandığı punto.
    pub fn run(&self, b: &Bag, base: f64, script: Script) -> String {
        let x = script.suffix();
        let mut o = String::new();
        if let Some(f) = self.font(b, x).or_else(|| self.font(b, "")) {
            let f = esc(&f).into_owned();
            let _ = write!(
                o,
                "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\" w:eastAsia=\"{f}\"/>"
            );
        }
        let get = |k: &str| {
            b.get(&format!("{k}{x}"))
                .or_else(|| b.get(k).filter(|_| x.is_empty()))
        };
        let toggle = |o: &mut String, tag: &str, on: bool| {
            let _ = write!(o, "<w:{tag} w:val=\"{}\"/>", u8::from(on));
        };
        if let Some(w) = get("font-weight") {
            toggle(
                &mut o,
                "b",
                w == "bold" || real(w).is_some_and(|w| w >= 600.0),
            );
        }
        if let Some(s) = get("font-style") {
            toggle(&mut o, "i", s != "normal");
        }
        let size = get("font-size").and_then(|v| len(v).or_else(|| Some(percent(v)? * base)));
        let own = size.unwrap_or(base);
        // Üst ve alt simge: ODF hem kaydırmayı hem boyutu yüzdeyle yazar.
        let raised = b.get("text-position").map(position);
        let shown = match raised {
            // LibreOffice twip'in küsuratını atar.
            Some((_, k)) => Some((own * k * 20.0 + 1e-6).floor() / 20.0),
            None => size,
        };
        if let Some(s) = shown {
            let _ = write!(o, "<w:sz w:val=\"{:.2}\"/>", (s * 2.0).clamp(2.0, 1600.0));
        }
        if let Some((up, _)) = raised {
            // Yükseklik, yazının asıl boyuna göredir.
            let _ = write!(
                o,
                "<w:position w:val=\"{:.2}\"/>",
                (own * up * 2.0).clamp(-400.0, 400.0)
            );
        }
        if b.is("use-window-font-color", "true") {
            o.push_str("<w:color w:val=\"auto\"/>");
        } else if let Some(c) = b.color("color") {
            let _ = write!(o, "<w:color w:val=\"{c}\"/>");
        }
        if let Some(v) = b.get("background-color") {
            let c = color(v).unwrap_or("auto".into());
            let _ = write!(o, "<w:shd w:val=\"clear\" w:fill=\"{c}\"/>");
        }
        if let Some(u) = b
            .get("text-underline-style")
            .or_else(|| b.get("text-underline-type"))
        {
            let bold = b.is("text-underline-width", "bold");
            let val = match u {
                "none" => "none",
                _ if b.is("text-underline-type", "none") => "none",
                _ if b.is("text-underline-type", "double") => "double",
                "dotted" => "dotted",
                "dash" => "dash",
                "long-dash" => "dashLong",
                "dot-dash" => "dotDash",
                "dot-dot-dash" => "dotDotDash",
                "wave" => "wave",
                _ if bold => "thick",
                _ => "single",
            };
            let c = b.color("text-underline-color").unwrap_or("auto".into());
            let _ = write!(o, "<w:u w:val=\"{val}\" w:color=\"{c}\"/>");
        }
        if let Some(s) = b.get("text-line-through-style").or_else(|| {
            b.get("text-line-through-type")
                .map(|t| if t == "none" { "none" } else { "solid" })
        }) {
            let on = s != "none" && !b.is("text-line-through-type", "none");
            toggle(&mut o, "strike", on);
        }
        if let Some(t) = b.get("text-transform") {
            toggle(&mut o, "caps", t == "uppercase");
        }
        if let Some(v) = b.get("font-variant") {
            toggle(&mut o, "smallCaps", v == "small-caps");
        }
        if let Some(d) = b.get("display") {
            toggle(&mut o, "vanish", d == "none");
        }
        if let Some(v) = b.get("letter-spacing") {
            let s = len(v).unwrap_or(0.0).clamp(-50.0, 200.0);
            let _ = write!(o, "<w:spacing w:val=\"{:.2}\"/>", s * 20.0);
        }
        if let Some(k) = b.get("letter-kerning") {
            // Bu boydan (yarım punto) büyük bütün yazıda.
            let _ = write!(o, "<w:kern w:val=\"{}\"/>", u8::from(k == "true"));
        }
        if let Some(s) = b.get("text-scale").and_then(percent) {
            let _ = write!(o, "<w:w w:val=\"{:.0}\"/>", (s * 100.0).clamp(1.0, 600.0));
        }
        let lang = |k: &str| get(k).filter(|v| !matches!(*v, "none" | "zxx" | "qtz"));
        if let Some(l) = lang("language") {
            let country = lang("country").map_or(String::new(), |c| format!("-{c}"));
            let _ = write!(o, "<w:lang w:val=\"{}\"/>", esc(&format!("{l}{country}")));
        }
        o
    }
}

/// `style:text-position`: yukarı kayma ve boyut, yazının boyuna oranla.
pub(crate) fn position(v: &str) -> (f64, f64) {
    let mut w = v.split_whitespace();
    let first = w.next().unwrap_or("");
    // Boyutu yazılmamış üst simge %58'dir.
    let plain = percent(first) == Some(0.0);
    let size = w
        .next()
        .and_then(percent)
        .unwrap_or(if plain { 1.0 } else { 0.58 })
        .clamp(0.05, 1.0);
    let up = match first {
        // LibreOffice'in kendiliğinden yükseltmesi (ölçülmüş): 12 punto, %58 → 4,7.
        "super" => 0.93 * (1.0 - size),
        "sub" => -0.21 * (1.0 - size),
        p => percent(p).unwrap_or(0.0).clamp(-1.0, 1.0),
    };
    (up, size)
}

fn key<'a>(s: Node<'a, 'a>) -> Option<Key<'a>> {
    let name = s.attr("name")?;
    let family = match s.local() {
        "style" => s.attr("family")?,
        // Bunların ailesi öğenin adıdır (`list-style`, `page-layout`, `gradient` …).
        k => k,
    };
    Some((family, name))
}

/// `'Liberation Serif', serif` → ilk ad, tırnaksız.
fn family(v: &str) -> String {
    let v = v.trim();
    match v.chars().next() {
        Some(q @ ('\'' | '"')) => v[1..].split(q).next().unwrap_or("").to_owned(),
        _ => v.split([',', ';']).next().unwrap_or("").trim().to_owned(),
    }
}

/// Harfleri yazı değil işaret olan yazı tipi mi? LibreOffice bunları OpenSymbol tipiyle çizer.
pub(crate) fn symbolic(font: &str) -> bool {
    let f = font.to_lowercase();
    [
        "opensymbol",
        "starsymbol",
        "symbol",
        "wingdings",
        "webdings",
    ]
    .iter()
    .any(|s| f.starts_with(s))
}

/// Yazının türü: üçünün yazı tipi ve boyutu ayrı yazılır.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Script {
    Latin,
    Asian,
    Complex,
}

impl Script {
    pub fn suffix(self) -> &'static str {
        match self {
            Script::Latin => "",
            Script::Asian => "-asian",
            Script::Complex => "-complex",
        }
    }

    /// Boşluk ve noktalama öncekine uyar: `None`.
    pub fn of(c: char) -> Option<Script> {
        match c as u32 {
            0x590..=0x8FF | 0x900..=0xDFF | 0xE00..=0xEFF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE => {
                Some(Script::Complex)
            }
            0x1100..=0x11FF
            | 0x2E80..=0xD7FF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x20000..=0x3FFFF => Some(Script::Asian),
            _ if c.is_alphanumeric() => Some(Script::Latin),
            _ => None,
        }
    }
}

/// Sıra sayısının yazılışı (`style:num-format`). `sync`: z'den sonra aa, bb (yoksa aa, ab).
pub(crate) fn ordinal(v: i64, format: &str, sync: bool) -> String {
    let letters = |base: u8| {
        if v < 1 {
            return v.to_string();
        }
        let at = |k: i64| char::from(base + (k % 26) as u8);
        if sync {
            let n = ((v - 1) / 26 + 1).min(50) as usize;
            return String::from(at(v - 1)).repeat(n);
        }
        let mut out = vec![];
        let mut k = v;
        while k > 0 {
            out.push(at(k - 1));
            k = (k - 1) / 26;
        }
        out.iter().rev().collect()
    };
    match format {
        "a" => letters(b'a'),
        "A" => letters(b'A'),
        "i" => crate::docx::ordinal(v, "lowerRoman"),
        "I" => crate::docx::ordinal(v, "upperRoman"),
        "" => String::new(),
        // `01`, `001` …: önü sıfırla doldurulur.
        f if f.len() < 10 && f.trim_start_matches('0') == "1" => format!("{v:0>w$}", w = f.len()),
        // LibreOffice'in öteki biçimleri ilk sayılarıyla yazılır: `001, 002, 003, ...`.
        f if f.contains(", ") => {
            let first = f.split(", ").next().unwrap_or("");
            if first.len() > 1 && first.trim_start_matches('0') == "1" {
                return ordinal(v, first, sync);
            }
            sampled(v, first, f).unwrap_or_else(|| v.to_string())
        }
        _ => v.to_string(),
    }
}

/// İlk sayısı `first` olan sayı yazısı; tanınmıyorsa `None`.
fn sampled(v: i64, first: &str, format: &str) -> Option<String> {
    const RUSSIAN: &str = "абвгдежзиклмнопрстуфхцчшщэюя";
    const DIGITS: [&str; 10] = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    let n = usize::try_from(v).ok().filter(|n| *n > 0)?;
    let small = first.to_lowercase();
    let letters = |all: &str| {
        let count = all.chars().count();
        let c = all.chars().nth((n - 1) % count)?;
        let out = String::from(c).repeat(((n - 1) / count + 1).min(50));
        Some(if small == first {
            out
        } else {
            out.to_uppercase()
        })
    };
    match small.as_str() {
        "а" if format.contains("(ru)") => letters(RUSSIAN),
        "①" if n <= 20 => char::from_u32(0x2460 + n as u32 - 1).map(String::from),
        "一" if n < 100 => {
            let (ten, one) = (n / 10, n % 10);
            let ten = match ten {
                0 => String::new(),
                1 => "十".into(),
                t => format!("{}十", DIGITS[t]),
            };
            Some(ten + DIGITS[one])
        }
        // Eski Macar sayıları küçükten büyüğe toplanarak yazılır (6: bir, beş).
        "𐳺" if n < 5000 => {
            let mut rest = n;
            let mut out = vec![];
            for (value, c) in [
                (1000, '𐳿'),
                (100, '𐳾'),
                (50, '𐳽'),
                (10, '𐳼'),
                (5, '𐳻'),
                (1, '𐳺'),
            ] {
                out.extend(std::iter::repeat_n(c, rest / value));
                rest %= value;
            }
            Some(out.iter().rev().collect())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    #[test]
    fn styles_inherit_and_percentages_are_computed() {
        let doc = parse(
            r#"<document><font-face-decls><font-face name="F1" font-family="'Liberation Serif', serif"/></font-face-decls>
            <styles><default-style family="paragraph"><text-properties font-size="10pt" font-name="F1"/></default-style>
            <style name="Text" family="paragraph"><paragraph-properties margin="1cm"/><text-properties font-size="12pt"/></style>
            <style name="Head" family="paragraph" parent-style-name="Text"><paragraph-properties margin-top="200%"/><text-properties font-size="150%" font-weight="bold"/></style></styles>
            <automatic-styles><style name="P1" family="paragraph" parent-style-name="Head"><paragraph-properties margin-left="0.5cm"/></style>
            <style name="L" family="paragraph" parent-style-name="L"/></automatic-styles></document>"#,
        )
        .unwrap();
        let st = Styles::load(doc.root_element(), None);
        let s = st.resolve("paragraph", "P1", Scope::Body);
        assert_eq!(s.text.len("font-size"), Some(18.0));
        let m = s
            .para
            .sides("margin")
            .map(|v| (v / 72.0 * 2.54 * 100.0).round() / 100.0);
        // Yalnız üst boşluk yazılınca alt boşluk varsayılana döner ([`GROUPS`]).
        assert_eq!(m, [2.0, 1.0, 0.0, 0.5]);
        assert_eq!(s.named, Some("Head"));
        assert_eq!(st.font(&s.text, "").as_deref(), Some("Liberation Serif"));
        assert!(st
            .run(&s.text, 18.0, Script::Latin)
            .contains("<w:b w:val=\"1\"/>"));
        // Kendini gösteren biçem sonsuz döngü olmaz; bilinmeyen biçem varsayılanı alır.
        st.resolve("paragraph", "L", Scope::Body);
        let none = st.resolve("paragraph", "yok", Scope::Master);
        assert_eq!(none.text.len("font-size"), Some(10.0));
    }

    #[test]
    fn cell_styles_without_a_parent_follow_default() {
        let doc = parse(
            r#"<document><font-face-decls><font-face name="F" font-family="Caladea"/></font-face-decls>
            <styles><style name="Default" family="table-cell"><text-properties font-size="12pt" font-name="F"/></style>
            <style name="Percent" family="table-cell"/></styles>
            <automatic-styles><style name="c" family="table-cell" parent-style-name="Percent"><text-properties font-weight="bold" font-name="Aptos"/></style></automatic-styles></document>"#,
        )
        .unwrap();
        let st = Styles::load(doc.root_element(), None);
        let s = st.resolve("table-cell", "c", Scope::Body);
        assert_eq!(s.text.len("font-size"), Some(12.0));
        // Bildirilmemiş yazı tipinin adı üstteki adı silmez.
        assert_eq!(st.font(&s.text, "").as_deref(), Some("Caladea"));
    }

    #[test]
    fn half_a_group_takes_the_other_half_from_the_default() {
        let doc = parse(
            r##"<document><styles><default-style family="paragraph"><paragraph-properties margin-bottom="8pt"/><text-properties use-window-font-color="true"/></default-style>
            <style name="N" family="paragraph"><paragraph-properties margin-top="12pt" margin-bottom="6pt" margin-left="5pt" line-height="115%"/></style>
            <style name="A" family="paragraph" parent-style-name="N"><paragraph-properties margin-top="1pt" line-height-at-least="20pt"/><text-properties color="#ff0000"/></style>
            <style name="B" family="paragraph" parent-style-name="N"><paragraph-properties margin-bottom="0pt" margin-right="3pt"/></style></styles></document>"##,
        )
        .unwrap();
        let st = Styles::load(doc.root_element(), None);
        let m = |n: &str| st.resolve("paragraph", n, Scope::Body);
        assert_eq!(m("A").para.sides("margin"), [1.0, 0.0, 8.0, 5.0]);
        assert_eq!(m("B").para.sides("margin"), [0.0, 3.0, 0.0, 5.0]);
        assert_eq!(m("A").para.get("line-height"), None);
        assert_eq!(m("B").para.get("line-height"), Some("115%"));
        assert_eq!(m("A").text.get("use-window-font-color"), None);
    }

    #[test]
    fn borders_and_positions() {
        let doc = parse(r#"<p border="0.05pt solid #ff0000" border-left="none" border-line-width-top="0.1cm 0.1cm 0.1cm" border-top="1pt double #000000"/>"#).unwrap();
        let mut b = Bag::default();
        b.read(doc.root_element());
        let [t, r, _, l] = b.borders();
        assert_eq!(l, None);
        assert_eq!(r.unwrap().color, "FF0000");
        assert!((t.unwrap().width - 8.55).abs() < 0.01);
        assert_eq!(position("0% 100%"), (0.0, 1.0));
        assert!((position("super 58%").0 - 0.39).abs() < 0.01);
        assert_eq!(position("33%"), (0.33, 0.58));
        assert!(position("sub 58%").0 < 0.0);
    }

    #[test]
    fn numbers_in_letters() {
        assert_eq!(ordinal(28, "a", true), "bb");
        assert_eq!(ordinal(28, "a", false), "ab");
        assert_eq!(ordinal(702, "A", false), "ZZ");
        assert_eq!(ordinal(4, "i", false), "iv");
        assert_eq!(ordinal(0, "a", false), "0");
        assert_eq!(ordinal(7, "001, 002, 003, ...", false), "007");
        assert_eq!(ordinal(24, "一, 二, 三, ...", false), "二十四");
        assert_eq!(ordinal(6, "𐳺, 𐳺𐳺, 𐳺𐳺𐳺, ...", false), "𐳺𐳻");
        assert_eq!(ordinal(9, "А, Б, .., Аа, Аб, ... (ru)", false), "И");
        assert_eq!(ordinal(9, "?, ??, ???, ...", false), "9");
        assert_eq!(ordinal(i64::MAX, "A", false).len(), 14);
        assert_eq!(ordinal(7, "", false), "");
        assert_eq!(
            (ordinal(7, "001", false), ordinal(1234, "01", false)),
            ("007".into(), "1234".into())
        );
    }
}
