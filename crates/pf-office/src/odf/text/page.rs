//! Sayfa biçemleri → Word bölümleri. ODF'te her sayfanın bir biçemi, onun da bir "sonraki" biçemi
//! vardır; Word'de aynı şey bölümün ilk, tek ve çift sayfa üst bilgileriyle anlatılır.

use std::fmt::Write as _;
use std::rc::Rc;

use roxmltree::Node;

use super::super::len;
use super::super::pack::Rels;
use super::super::shape::{fill, Rect};
use super::super::style::{Bag, Border, Scope, Style};
use super::{Block, Env, Par, Place, Writer};
use crate::drawing::MAX_SIDE;
use crate::warning::Warning;
use crate::xml::{real, NodeExt};
use crate::OfficeError;

/// Kâğıt ve yazı alanı, punto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Paper {
    pub size: (f64, f64),
    /// Üst, sağ, alt, sol. Üst ve alt, üst/alt bilginin dış kenarıdır.
    pub margins: [f64; 4],
}

impl Default for Paper {
    fn default() -> Self {
        Paper {
            size: (595.3, 841.9),
            margins: [56.7; 4],
        }
    }
}

impl Paper {
    pub fn width(&self) -> f64 {
        (self.size.0 - self.margins[1] - self.margins[3]).max(36.0)
    }
}

/// Üst ya da alt bilginin yeri ve çerçevesi.
#[derive(Clone, Debug, Default, PartialEq)]
struct Banner {
    /// En az yükseklik (aralık dahil).
    tall: f64,
    /// Yazı alanıyla arası.
    gap: f64,
    lines: [Option<Border>; 4],
    pad: [f64; 4],
    /// Sol ve sağ kenar boşluğu.
    sides: [f64; 2],
    back: Option<String>,
    rtl: bool,
}

impl Banner {
    fn framed(&self) -> bool {
        self.back.is_some()
            || self.lines.iter().any(Option::is_some)
            || self.sides.iter().any(|v| v.abs() > 0.05)
    }
}

pub(crate) struct Layout<'a> {
    pub paper: Paper,
    pub style: Style<'a>,
    head: Banner,
    foot: Banner,
    usage: &'a str,
    pub format: &'a str,
    /// Sayfanın yazı yönü sağdan sola.
    pub rtl: bool,
}

/// Yürüyen Word bölümü.
#[derive(Clone, Debug, Default)]
pub(crate) struct Section<'a> {
    pub master: &'a str,
    pub continuous: bool,
    /// Yeni sayfa numarası.
    pub page: Option<i64>,
    /// `text:section`ın sütunları: sayı ve ara.
    pub columns: Option<(usize, f64)>,
}

/// Bir `style:page-layout`.
pub(crate) fn layout<'a>(n: Option<Node<'a, 'a>>) -> Layout<'a> {
    let mut style = Style::default();
    let props = n.and_then(|n| n.kid("page-layout-properties"));
    if let Some(p) = props {
        style.own.read(p);
        style.columns = p.kid("columns");
        style.image = p.kid("background-image");
    }
    let o = &style.own;
    let mut paper = Paper::default();
    if let (Some(w), Some(h)) = (o.len("page-width"), o.len("page-height")) {
        paper.size = (w.clamp(14.0, MAX_SIDE), h.clamp(14.0, MAX_SIDE));
    }
    paper.margins = o.sides("margin");
    if o.get("margin-top").is_none() && o.get("margin-left").is_none() {
        paper.margins = [56.7; 4];
    }
    // Sayfa kenarlığı ve iç boşluğu yazıyı içeri iter; boşluk kenarlıksız da geçerlidir.
    let lines = o.borders();
    let pad = o.sides("padding");
    for i in 0..4 {
        paper.margins[i] += lines[i].as_ref().map_or(0.0, |b| b.width) + pad[i];
        paper.margins[i] = paper.margins[i].clamp(0.0, 2000.0);
    }
    let rtl = super::from_right(o.get("writing-mode"), false);
    let banner = |k: &str, side: &str| {
        let p = n
            .and_then(|n| n.kid(k))
            .and_then(|h| h.kid("header-footer-properties"));
        let get = |a: &str| p.and_then(|p| p.attr(a)).and_then(len);
        let mut own = Bag::default();
        if let Some(p) = p {
            own.read(p);
        }
        let margins = own.sides("margin");
        // Devingen aralıkta içerik boşluğun yerini yiyebilir.
        let moves = p.and_then(|p| p.attr("dynamic-spacing")) == Some("true");
        Banner {
            tall: get("min-height")
                .or_else(|| get("height"))
                .unwrap_or(0.0)
                .clamp(0.0, 2000.0),
            gap: if moves {
                0.0
            } else {
                own.len(side).unwrap_or(0.0).clamp(0.0, 1000.0)
            },
            lines: own.borders(),
            pad: own.sides("padding"),
            sides: [margins[3], margins[1]],
            back: match own.get("fill") {
                Some("none") => None,
                Some("solid") => own.color("fill-color"),
                _ => own.color("background-color"),
            },
            rtl: super::from_right(own.get("writing-mode"), rtl),
        }
    };
    let (head, foot) = (
        banner("header-style", "margin-bottom"),
        banner("footer-style", "margin-top"),
    );
    Layout {
        paper,
        head,
        foot,
        usage: n.and_then(|n| n.attr("page-usage")).unwrap_or("all"),
        format: props.and_then(|p| p.attr("num-format")).unwrap_or("1"),
        rtl,
        style,
    }
}

/// `style:columns` → sayı ve ara.
pub(crate) fn columns(n: Option<Node>) -> Option<(usize, f64)> {
    let n = n?;
    let count = n
        .attr("column-count")
        .and_then(|c| c.parse::<usize>().ok())?
        .clamp(1, 12);
    let gap = n.attr("column-gap").and_then(len).or_else(|| {
        // Ara, komşu sütunların iç boşluklarının toplamıdır.
        let c: Vec<Node> = n.kids("column").collect();
        let [a, b, ..] = c.as_slice() else {
            return None;
        };
        let get = |n: &Node, k: &str| n.attr(k).and_then(len).unwrap_or(0.0);
        Some(get(a, "end-indent") + get(b, "start-indent"))
    });
    (count > 1).then_some((count, gap.unwrap_or(0.0).clamp(0.0, 300.0)))
}

/// Word'ün sayfa numarası biçimi.
pub(crate) fn number_format(f: &str) -> &'static str {
    match f {
        "a" => "lowerLetter",
        "A" => "upperLetter",
        "i" => "lowerRoman",
        "I" => "upperRoman",
        _ => "decimal",
    }
}

fn shown(n: Option<Node>) -> bool {
    n.is_some_and(|n| n.attr("display") != Some("false"))
}

impl<'a> Writer<'a> {
    pub(super) fn master(&self, name: &str) -> Option<Node<'a, 'a>> {
        self.st
            .masters
            .iter()
            .find(|m| m.attr("name") == Some(name))
            .copied()
    }

    pub(super) fn first_master(&self) -> &'a str {
        ["Standard", "Default"]
            .iter()
            .find_map(|n| self.master(n))
            .or(self.st.masters.first().copied())
            .and_then(|m| m.attr("name"))
            .unwrap_or("")
    }

    pub(super) fn layout_of(&mut self, master: &str) -> Rc<Layout<'a>> {
        if let Some(l) = self.layouts.get(master) {
            return l.clone();
        }
        let node = self
            .master(master)
            .and_then(|m| m.attr("page-layout-name"))
            .and_then(|n| self.st.node("page-layout", n, Scope::Master));
        let mut l = layout(node);
        // Bugünkü belgeler zemini burada yazar; sayfa düzenindeki, eski programlar içindir.
        let page = self.master(master).and_then(|m| m.attr("style-name"));
        if let Some(n) = page {
            let s = self.st.resolve("drawing-page", n, Scope::Master);
            if s.own.get("fill").is_some() {
                l.style.own.remove("background-color");
                l.style.own.over(&s.own);
                l.style.image = None;
            }
        }
        let l = Rc::new(l);
        self.layouts.insert(master.to_owned(), l.clone());
        l
    }

    /// Üst ve alt bilgi alanlarının en az yüksekliği; olmayanınki sıfır.
    pub(super) fn bands(&mut self, master: &str) -> [f64; 2] {
        let l = self.layout_of(master);
        let m = self.master(master);
        let on = |k: &'static str| m.is_some_and(|m| shown(m.kid(k)));
        [
            if on("header") { l.head.tall } else { 0.0 },
            if on("footer") { l.foot.tall } else { 0.0 },
        ]
    }

    /// Bölümün gövde sayfalarının biçemi ve varsa farklı ilk sayfası.
    pub(super) fn chain(&self, master: &'a str) -> (Option<&'a str>, &'a str, Option<&'a str>) {
        let next = |m: &str| {
            self.master(m)
                .and_then(|n| n.attr("next-style-name"))
                .filter(|n| *n != m && self.master(n).is_some())
        };
        let Some(b) = next(master) else {
            return (None, master, None);
        };
        match next(b) {
            // İkisi birbirini izliyor: tek ve çift sayfalar.
            Some(c) if c == master => (None, master, Some(b)),
            // Üçüncü bir biçeme geçen ikinci sayfa Word'de anlatılamaz; kalıcı olan alınır.
            Some(c) => (Some(master), c, None),
            None => (Some(master), b, None),
        }
    }

    /// Belge çift sayfaya farklı üst bilgi koyuyor mu? Word'de bu bütün belgenin ayarıdır.
    pub(super) fn even_pages(&self) -> bool {
        self.st.masters.iter().any(|m| {
            shown(m.kid("header-left")) || shown(m.kid("footer-left")) || {
                let name = m.attr("name").unwrap_or("");
                self.chain(name).2.is_some()
            }
        })
    }

    pub(super) fn section(&mut self, s: &Section<'a>) -> Result<String, OfficeError> {
        let (mut first, mut main, mut other) = self.chain(s.master);
        // Belge kendi sayfa sonlarını yazmışsa tek sayfalık bölüm bellidir: sonraki sayfanın alt
        // bilgisi ona yer ayırmasın. Hiç sayfa sonu yoksa (Word hep "yazdım" der) belli değildir.
        if let Some(f) = first.filter(|_| self.all_breaks > 0 && self.short) {
            (first, main, other) = (None, f, None);
        }
        let l = self.layout_of(main);
        // Yazı alanı farklı ilk sayfa: tek sayfalık belgede (mektup) onun ölçüleri ve sütunları
        // geçerlidir.
        let (paper, cols) = match first {
            Some(f) if self.short => {
                let f = self.layout_of(f);
                (f.paper, f.style.columns)
            }
            _ => (l.paper, l.style.columns),
        };
        let swap = l.usage == "left";
        let (odd, even) = match other {
            Some(o) if swap => (o, main),
            Some(o) => (main, o),
            None => (main, main),
        };
        let mut o = String::from("<w:sectPr>");
        let node = |m: &str| self.master(m);
        let own_first = |m: &str| {
            node(m).is_some_and(|n| shown(n.kid("header-first")) || shown(n.kid("footer-first")))
        };
        let title = first.is_some() || own_first(main);
        let mut any = false;
        for (k, kind) in ["header", "footer"].iter().enumerate() {
            let mut refs = vec![("default", odd, "")];
            if self.even {
                refs.push(("even", even, if other.is_none() { "-left" } else { "" }));
            }
            if title {
                refs.push(match first {
                    Some(f) => ("first", f, ""),
                    None => ("first", main, "-first"),
                });
            }
            for (name, master, suffix) in refs {
                let Some(m) = self.master(master) else {
                    continue;
                };
                let tag = match (k, suffix) {
                    (0, "-left") => "header-left",
                    (1, "-left") => "footer-left",
                    (0, "-first") => "header-first",
                    (1, "-first") => "footer-first",
                    (0, _) => "header",
                    _ => "footer",
                };
                let base = m.kid(kind);
                let node = m
                    .kid(tag)
                    .filter(|n| shown(Some(*n)))
                    .or(base)
                    .filter(|_| shown(base));
                let own = self.layout_of(master);
                let b = if k == 0 { &own.head } else { &own.foot };
                any |= k == 0 && node.is_some();
                // Sayfanın kendi zemini üst bilginin arkasına konur.
                let back = if k == 0 {
                    self.backdrop(master, paper)?
                } else {
                    None
                };
                let id = if node.is_some() || back.is_some() {
                    self.shown_banners.insert((k, name));
                    self.banner(node, k, b, paper, back)?
                } else if self.shown_banners.contains(&(k, name)) {
                    // Word'de yazılmamış üst bilgi önceki bölümünküdür: boşu açıkça yazılır.
                    self.no_banner(k)?
                } else {
                    continue;
                };
                let _ = write!(o, "<w:{kind}Reference w:type=\"{name}\" r:id=\"{id}\"/>");
            }
        }
        let _ = write!(
            o,
            "<w:type w:val=\"{}\"/><w:pgSz w:w=\"{:.1}\" w:h=\"{:.1}\"/>",
            if s.continuous {
                "continuous"
            } else {
                "nextPage"
            },
            paper.size.0 * 20.0,
            paper.size.1 * 20.0
        );
        let [t, r, b, lf] = paper.margins.map(|v| v * 20.0);
        // Tek ve çift sayfada sol ve sağ boşluk yer değiştirir.
        let mirrored = l.usage == "mirrored"
            || other.is_some_and(|o| {
                let m = self.layout_of(o).paper.margins;
                (m[1] - m[3]).abs() > 0.5
                    && (m[1] - paper.margins[3]).abs() < 0.5
                    && (m[3] - paper.margins[1]).abs() < 0.5
            });
        // Üst ve alt bilginin yeri burada sayılmaz: motor her sayfayı kendi bilgisinin boyuna göre
        // daraltır.
        let _ = write!(
            o,
            "<w:pgMar w:top=\"{t:.1}\" w:right=\"{r:.1}\" w:bottom=\"{b:.1}\" w:left=\"{lf:.1}\" w:header=\"{:.1}\" w:footer=\"{b:.1}\" pfMirror=\"{}\"/>",
            // Yalnız zemin taşıyan üst bilgi yazıyı itmesin.
            if any { t } else { 0.0 },
            u8::from(mirrored)
        );
        let mut num = String::new();
        if let Some(n) = s.page {
            let _ = write!(num, " w:start=\"{n}\"");
        }
        let format = self.page_format.unwrap_or(l.format);
        let _ = write!(o, "<w:pgNumType w:fmt=\"{}\"{num}/>", number_format(format));
        if let Some((n, gap)) = s.columns.or_else(|| columns(cols)) {
            let _ = write!(o, "<w:cols w:num=\"{n}\" w:space=\"{:.1}\"/>", gap * 20.0);
        }
        if title {
            o.push_str("<w:titlePg/>");
        }
        let lines: String = l
            .style
            .own
            .borders()
            .iter()
            .zip(["top", "right", "bottom", "left"])
            .filter_map(|(b, n)| Some(b.as_ref()?.word(n, 1.0)))
            .collect();
        if !lines.is_empty() {
            let _ = write!(
                o,
                "<w:pgBorders w:offsetFrom=\"text\">{lines}</w:pgBorders>"
            );
        }
        o.push_str("</w:sectPr>");
        Ok(o)
    }

    /// İçi boş üst ya da alt bilgi.
    fn no_banner(&mut self, kind: usize) -> Result<String, OfficeError> {
        let name = kind_name(kind);
        let target = format!("word/{name}-none.xml");
        if self
            .banners
            .insert(target.clone(), target.clone())
            .is_none()
        {
            let tag = if kind == 0 { "hdr" } else { "ftr" };
            self.pack
                .xml(&target, &format!("<w:{tag} {}/>", super::NS))?;
        }
        Ok(self.rels.add(name, &target, false))
    }

    /// Üst ya da alt bilgi bölümü; aynısı bir kez yazılır.
    fn banner(
        &mut self,
        n: Option<Node<'a, 'a>>,
        kind: usize,
        b: &Banner,
        paper: Paper,
        back: Option<String>,
    ) -> Result<String, OfficeError> {
        let key = format!(
            "{kind}|{:?}|{:.0}|{}|{b:?}",
            n.map(|n| n.id()),
            paper.width() * 10.0,
            back.as_deref().unwrap_or("")
        );
        let name = kind_name(kind);
        self.at_foot = kind == 1;
        if let Some(target) = self.banners.get(&key) {
            let target = target.clone();
            return Ok(self.rels.add(name, &target, false));
        }
        let own = std::mem::take(&mut self.rels);
        let wide = paper.width() - b.sides[0] - b.sides[1];
        let room = line_room(&b.lines, &b.pad);
        let mut env = Env {
            width: paper.width(),
            paper,
            rtl: b.rtl,
            ..Env::new(Scope::Master, Place::Banner)
        };
        if b.framed() {
            env.width = (wide - room[1] - room[3]).max(12.0);
            env.back.clone_from(&b.back);
        }
        let mut blocks = vec![];
        if let Some(n) = n {
            self.blocks(n, &env, &mut blocks, 0)?;
            // Son paragrafın alt aralığı üst bilgide yer tutmaz.
            if let Some(Block::Par(p)) = blocks.last_mut() {
                p.after = 0.0;
            }
            if b.framed() {
                blocks = vec![Block::Table(framed(b, wide, blocks))];
            }
            // Yazı alanıyla arası, içerikle birlikte yer tutar.
            if b.gap > 0.0 {
                if kind == 0 {
                    super::space_after(&mut blocks, b.gap, true);
                } else {
                    super::space_before(&mut blocks, b.gap);
                }
            }
        }
        if let Some(b) = back {
            let code = match b.split_once('|') {
                // Resmin ilişki numarası bu bölüme göredir.
                Some((target, xml)) => {
                    let id = self.rels.add("image", target, false);
                    xml.replace("r:embed=\"\"", &format!("r:embed=\"{id}\""))
                }
                None => b,
            };
            if blocks.is_empty() {
                blocks.push(Block::Par(Par::spacer(1.0)));
            }
            match blocks.first_mut() {
                Some(Block::Par(p)) => p.body.insert_str(0, &code),
                _ => {
                    let mut p = Par::spacer(1.0);
                    p.body = code;
                    blocks.insert(0, Block::Par(p));
                }
            }
        }
        let mut body = super::join(blocks);
        if body.is_empty() {
            body.push_str("<w:p/>");
        }
        let tag = if kind == 0 { "hdr" } else { "ftr" };
        self.count += 1;
        let target = format!("word/{name}{}.xml", self.count);
        // `pfMin`: en az yükseklik; içerik alanın tepesinde durur.
        let xml = format!(
            "<w:{tag} {} pfMin=\"{:.1}\">{body}</w:{tag}>",
            super::NS,
            b.tall * 20.0
        );
        self.pack.xml(&target, &xml)?;
        let rels: Rels = std::mem::replace(&mut self.rels, own);
        self.pack.rels(&target, &rels)?;
        self.banners.insert(key, target.clone());
        Ok(self.rels.add(name, &target, false))
    }

    /// Sayfayı kaplayan zemin: resim (`hedef|kod`) ya da dolgu. Bütün sayfalarda ortak olan düz
    /// renk burada değil, belgenin zeminindedir.
    fn backdrop(&mut self, master: &str, paper: Paper) -> Result<Option<String>, OfficeError> {
        let l = self.layout_of(master);
        let g = &l.style.own;
        let page = Rect {
            w: paper.size.0,
            h: paper.size.1,
            ..Default::default()
        };
        // Zemin kenar boşluklarını yalnız belge öyle diyorsa kaplar (LibreOffice 7'den önce hiç).
        let full = if spreads(g) {
            page
        } else {
            let [top, right, bottom, left] = g.sides("margin").map(|v| v.max(0.0));
            Rect {
                x: left,
                y: top,
                w: (page.w - left - right).max(1.0),
                h: (page.h - top - bottom).max(1.0),
                ..page
            }
        };
        let named = g
            .get("fill-image-name")
            .filter(|_| g.is("fill", "bitmap"))
            .and_then(|n| self.st.node("fill-image", n, Scope::Master));
        let node = l.style.image.or(named);
        if let Some((node, href)) = node.and_then(|n| Some((n, n.attr("href")?))) {
            let Some((target, size)) = self.media_of(href)? else {
                self.warn.add(Warning::UnsupportedImage);
                return Ok(None);
            };
            let mode = node
                .attr("repeat")
                .or_else(|| g.get("repeat"))
                .unwrap_or("repeat");
            let own = size.unwrap_or((full.w, full.h));
            let side = |k: &str, own: f64| g.len(k).filter(|v| *v > 1.0).unwrap_or(own);
            let one = (
                side("fill-image-width", own.0),
                side("fill-image-height", own.1),
            );
            let found = match mode {
                "stretch" => Some((target, vec![(full, [0.0; 4])])),
                "no-repeat" => {
                    let at = node.attr("position").unwrap_or("center");
                    super::frame::tiles(full, one, at, true).map(|l| (target, l))
                }
                _ => self.tiled(href, target, full, one)?,
            };
            let Some((target, list)) = found else {
                self.warn.add(Warning::UnsupportedImage);
                return Ok(None);
            };
            return Ok(Some(format!(
                "{target}|{}",
                on_page(page, &super::frame::pictures(&list, page))
            )));
        }
        let plain = matches!(g.get("fill"), None | Some("solid"));
        if plain && self.back.is_some() {
            return Ok(None);
        }
        let look = fill(&self.st, g, Scope::Master);
        if look.contains("noFill") {
            return Ok(None);
        }
        let shape = super::frame::shape(
            full,
            "<a:prstGeom prst=\"rect\"/>",
            &format!("{look}<a:ln><a:noFill/></a:ln>"),
            "",
            [0.0; 4],
            "t",
        );
        Ok(Some(on_page(
            page,
            &super::frame::group("wgp", page, (0.0, 0.0), &shape),
        )))
    }

    /// Sayfayı döşeyen resim. Çok küçükse önce büyük bir parça hâline getirilir.
    fn tiled(
        &mut self,
        href: &str,
        target: String,
        full: Rect,
        one: (f64, f64),
    ) -> Result<Option<Tiles>, OfficeError> {
        if let Some(l) = super::frame::tiles(full, one, "top left", false) {
            return Ok(Some((target, l)));
        }
        let Some(data) = self.src.read(href)? else {
            return Ok(None);
        };
        for k in [4, 16, 64] {
            let big = (one.0 * f64::from(k), one.1 * f64::from(k));
            let Some(l) = super::frame::tiles(full, big, "top left", false) else {
                continue;
            };
            let Some(data) = super::super::picture::repeated(&data, k) else {
                return Ok(None);
            };
            let made = self.keep(&data, &format!("{href}*{k}"))?;
            return Ok(made.map(|(target, _)| (target, l)));
        }
        Ok(None)
    }

    /// Bütün sayfaların ortak zemin rengi; Word'de belgenin tek zemini olur.
    pub(super) fn page_color(&mut self) -> Option<String> {
        let mut names = vec![self.section.master];
        for n in self.st.with_master() {
            names.push(n);
        }
        let mut i = 0;
        while let Some(n) = names.get(i).and_then(|n| self.master(n)) {
            if let Some(next) = n.attr("next-style-name") {
                if !names.contains(&next) && self.master(next).is_some() {
                    names.push(next);
                }
            }
            i += 1;
        }
        let mut all = vec![];
        for m in names {
            let l = self.layout_of(m);
            let o = &l.style.own;
            let color = match o.get("fill") {
                Some("solid") => o.color("fill-color"),
                None => o.color("background-color"),
                _ => None,
            };
            all.push(color.filter(|c| spreads(o) || c == "FFFFFF"));
        }
        let first = all.first().cloned().flatten();
        first.filter(|_| all.iter().all(|c| *c == all[0]))
    }
}

/// Resmin paketteki yeri ve sayfadaki parçaları.
type Tiles = (String, Vec<(Rect, [f64; 4])>);

/// Sayfanın zemini kenar boşluklarını da kaplıyor mu?
fn spreads(g: &Bag) -> bool {
    g.is("background-size", "full")
}

/// Sayfanın köşesine, yazının arkasına konan çizim.
fn on_page(r: Rect, graphic: &str) -> String {
    let e = |v: f64| (v * 12_700.0).round();
    format!(
        "<w:r><w:drawing><wp:anchor behindDoc=\"1\" distT=\"0\" distR=\"0\" distB=\"0\" distL=\"0\"><wp:positionH relativeFrom=\"page\"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"page\"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx=\"{}\" cy=\"{}\"/><wp:wrapNone/><wp:docPr id=\"0\" name=\"\"/><a:graphic><a:graphicData>{graphic}</a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>",
        e(r.w),
        e(r.h)
    )
}

/// Kenarlıklı ya da zeminli üst bilgi alanı: tek hücreli tablo.
fn framed(b: &Banner, wide: f64, blocks: Vec<Block>) -> String {
    let lines: String = b
        .lines
        .iter()
        .zip(["top", "right", "bottom", "left"])
        .filter_map(|(l, side)| Some(l.as_ref()?.word(side, 0.0)))
        .collect();
    let fill = b.back.as_ref().map_or(String::new(), |c| {
        format!("<w:shd w:val=\"clear\" w:fill=\"{c}\"/>")
    });
    let [t, r, bo, l] = b.pad.map(|v| v * 20.0);
    let rule = b.lines[0].as_ref().map_or(0.0, |l| l.width);
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"{0:.1}\" w:type=\"dxa\"/><w:tblInd w:w=\"{1:.1}\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"{0:.1}\"/></w:tblGrid><w:tr><w:trPr><w:trHeight w:val=\"{2:.1}\" w:hRule=\"atLeast\"/></w:trPr><w:tc><w:tcPr><w:tcBorders>{lines}</w:tcBorders>{fill}<w:tcMar><w:top w:w=\"{t:.1}\"/><w:left w:w=\"{l:.1}\"/><w:bottom w:w=\"{bo:.1}\"/><w:right w:w=\"{r:.1}\"/></w:tcMar></w:tcPr>{3}</w:tc></w:tr></w:tbl>",
        wide * 20.0,
        b.sides[0] * 20.0,
        (b.tall - b.gap - rule).max(0.0) * 20.0,
        super::join(blocks)
    )
}

fn kind_name(k: usize) -> &'static str {
    if k == 0 {
        "header"
    } else {
        "footer"
    }
}

/// Kenarlığın toplam genişliği (sol ve sağ, iç boşlukla).
pub(crate) fn line_room(b: &[Option<Border>; 4], pad: &[f64; 4]) -> [f64; 4] {
    [0, 1, 2, 3].map(|i| b[i].as_ref().map_or(0.0, |l| l.width + pad[i]))
}

/// `style:page-number`: sayı ya da "auto".
pub(crate) fn page_number(v: Option<&str>) -> Option<i64> {
    v.and_then(real)
        .filter(|n| (0.0..1e6).contains(n))
        .map(|n| n as i64)
        // Sıfır "sürdür" demektir.
        .filter(|n| *n > 0)
}
