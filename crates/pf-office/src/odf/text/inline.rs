//! Paragrafın içi: yazı parçaları, bağlantılar, alanlar, notlar.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::fmt::Write as _;
use std::rc::Rc;

use roxmltree::Node;

use super::super::style::{ordinal, symbolic, Bag, Scope, Script, Style, Styles};
use super::super::{dark, esc, repeat, MAX_DEPTH};
use super::{plain, unescape, words, Block, Env, Place, Spot, Writer};
use crate::docx::{symbol_text, web_link};
use crate::typeset::SYMBOLS;
use crate::warning::Warning;
use crate::xml::NodeExt;
use crate::OfficeError;

/// Elle bölünen ama yine de iki yana yaslanan satırın sonu.
const STRETCHED: &str = "<w:br pfJustify=\"1\"/>";

/// Bir yazı parçasının biçimi: paragraf biçeminin üstüne binen `text:span` özellikleri.
pub(crate) struct Ctx<'a> {
    key: String,
    bag: Bag<'a>,
    para: Rc<Style<'a>>,
    size: f64,
    back: Option<String>,
    /// İçinde bulunulan bağlantının biçimi.
    link: Option<Rc<Bag<'a>>>,
    /// İşaret yazı tipi: harfler Unicode karşılıklarıyla yazılır.
    symbol: Option<String>,
    runs: [OnceCell<String>; 3],
}

impl<'a> Ctx<'a> {
    fn new(
        key: String,
        mut bag: Bag<'a>,
        para: Rc<Style<'a>>,
        size: f64,
        back: Option<String>,
    ) -> Self {
        // Koyu zeminde kendiliğinden renkli yazı beyazdır.
        let auto = if bag.get("color").is_some() || bag.get("use-window-font-color").is_some() {
            bag.is("use-window-font-color", "true")
        } else {
            para.text.is("use-window-font-color", "true") || para.text.get("color").is_none()
        };
        let under = bag.color("background-color").or(back.clone());
        if auto && under.is_some_and(|c| dark(&c)) {
            bag.set("use-window-font-color", "false");
            bag.set("color", "#ffffff");
        }
        Ctx {
            key,
            bag,
            para,
            size,
            back,
            link: None,
            symbol: None,
            runs: Default::default(),
        }
    }

    fn run(&self, st: &Styles<'a>, script: Script) -> &str {
        self.runs[script as usize].get_or_init(|| {
            if script == Script::Latin {
                return st.run(&self.bag, self.size, script);
            }
            // Word biçeminde yalnız Latin yazının tipi ve boyu durur.
            let mut all = self.para.text.clone();
            all.over(&self.bag);
            st.run(&all, self.size, script)
        })
    }

    /// Yazı tipi ve boyu.
    fn face(&self, st: &Styles<'a>) -> (Option<String>, f64) {
        let own = st.font(&self.bag, "");
        (
            own.or_else(|| st.font(&self.para.text, "")),
            self.bag.len("font-size").unwrap_or(self.size),
        )
    }

    fn para_size(&self) -> f64 {
        self.para.text.len("font-size").unwrap_or(12.0)
    }

    fn case(&self) -> Case {
        let get = |k: &str| self.bag.get(k).or_else(|| self.para.text.get(k));
        let turkish = matches!(get("language"), Some("tr" | "az"));
        match get("text-transform") {
            Some("lowercase") => Case::Lower { turkish },
            Some("capitalize") => Case::First { turkish },
            _ => Case::Same,
        }
    }
}

/// Harf dönüşümü; `turkish`: `i` ↔ `İ`, `ı` ↔ `I`. Hepsini büyütmeyi Word motoru yapar.
#[derive(Clone, Copy)]
enum Case {
    Same,
    Lower { turkish: bool },
    First { turkish: bool },
}

/// Sayfada kendi yeri olan çizim yazının altında mı? Satır içi nesnede `None`.
fn behind(code: &str) -> Option<bool> {
    let own = code.strip_prefix("<w:r><w:drawing><wp:anchor behindDoc=\"")?;
    Some(own.starts_with('1'))
}

/// Görünmeyen, yer kaplamayan ama satıra yazı tipinin yüksekliğini veren harf.
const STRUT: char = '\u{2060}';

/// Yazılmakta olan paragrafın içeriği.
pub(crate) struct Inline<'a> {
    out: String,
    buf: String,
    ctx: Option<Rc<Ctx<'a>>>,
    /// Son yazılan boşluktu (ya da paragrafın başı): sıradaki boşluklar yutulur.
    space: bool,
    /// Son harf bir sözcüğün içindeydi.
    word: bool,
    pub tabs: bool,
    /// En son açılan `text:span`ın biçimi.
    last_span: Option<Rc<Ctx<'a>>>,
    pub letters: usize,
    /// Gömme baş harf: ayrılacak harf sayısı ve ayrılanlar.
    pub cap: usize,
    pub caps: String,
    /// Kendi yeri olan çizimler ve sıraları: yazının altındakiler önce, sonra `draw:z-index`; büyük
    /// olan üstte durur.
    free: Vec<((bool, i64), String)>,
}

impl Default for Inline<'_> {
    fn default() -> Self {
        Inline {
            out: String::new(),
            buf: String::new(),
            ctx: None,
            space: true,
            word: false,
            tabs: false,
            last_span: None,
            letters: 0,
            cap: 0,
            caps: String::new(),
            free: vec![],
        }
    }
}

impl<'a> Inline<'a> {
    fn switch(&mut self, st: &Styles<'a>, ctx: &Rc<Ctx<'a>>) {
        if !self.ctx.as_ref().is_some_and(|c| Rc::ptr_eq(c, ctx)) {
            self.flush(st);
            self.ctx = Some(ctx.clone());
        }
    }

    fn put(&mut self, c: char, case: Case) {
        self.letters += 1;
        if self.cap > 0 {
            self.cap = if c == ' ' { 0 } else { self.cap - 1 };
            self.caps.push(c);
            return;
        }
        match (case, c) {
            (Case::Lower { turkish: true }, 'I') => self.buf.push('ı'),
            (Case::Lower { turkish: true }, 'İ') => self.buf.push('i'),
            (Case::First { turkish: true }, 'i') if !self.word => self.buf.push('İ'),
            (Case::Lower { .. }, _) => self.buf.extend(c.to_lowercase()),
            (Case::First { .. }, _) if !self.word => self.buf.extend(c.to_uppercase()),
            _ => self.buf.push(c),
        }
        self.word = c.is_alphanumeric() || c == '\'' || c == '’';
    }

    fn text(&mut self, st: &Styles<'a>, t: &str, ctx: &Rc<Ctx<'a>>) {
        self.switch(st, ctx);
        let case = ctx.case();
        for c in t.chars() {
            let blank = matches!(c, ' ' | '\n' | '\r' | '\t');
            if !(blank && self.space) {
                self.put(if blank { ' ' } else { c }, case);
            }
            self.space = blank;
        }
    }

    fn spaces(&mut self, st: &Styles<'a>, n: usize, ctx: &Rc<Ctx<'a>>) {
        self.switch(st, ctx);
        self.buf.extend(std::iter::repeat_n(' ', n));
        (self.space, self.word) = (false, false);
    }

    /// `<w:tab/>` gibi, yazının biçimini taşıyan öğe.
    fn special(&mut self, st: &Styles<'a>, xml: &str, ctx: &Rc<Ctx<'a>>) {
        self.flush(st);
        let _ = write!(
            self.out,
            "<w:r><w:rPr>{}</w:rPr>{xml}</w:r>",
            ctx.run(st, Script::Latin)
        );
        (self.space, self.word) = (false, false);
    }

    pub fn flush(&mut self, st: &Styles<'a>) {
        let buf = std::mem::take(&mut self.buf);
        let Some(ctx) = self.ctx.clone().filter(|_| !buf.is_empty()) else {
            return;
        };
        let buf = match &ctx.symbol {
            Some(f) => symbol_text(f, &buf),
            None => buf,
        };
        let mut put = |script: Script, t: &str| {
            let _ = write!(
                self.out,
                "<w:r><w:rPr>{}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                ctx.run(st, script),
                esc(t)
            );
        };
        if buf.chars().all(|c| (c as u32) < 0x590) {
            put(Script::Latin, &buf);
            return;
        }
        let mut now = buf.chars().find_map(Script::of).unwrap_or(Script::Latin);
        let mut from = 0;
        for (i, c) in buf.char_indices() {
            if let Some(s) = Script::of(c).filter(|s| *s != now) {
                if i > from {
                    put(now, &buf[from..i]);
                }
                (now, from) = (s, i);
            }
        }
        put(now, &buf[from..]);
    }

    pub fn push(&mut self, xml: &str) {
        self.out.push_str(xml);
    }

    /// Kendi yeri olan çizimi sırasına, satır içindekini bulunduğu yere koyar.
    pub fn draw(&mut self, n: Node, code: String) {
        let order = n.attr("z-index").and_then(|z| z.parse::<i64>().ok());
        match (order, behind(&code)) {
            (Some(z), Some(b)) => self.free.push(((!b, z), code)),
            _ => self.push(&code),
        }
    }

    /// Yazısı olmayan paragrafın satırı, içindeki boş `text:span`ın biçimindedir: `w:pPr` içeriği.
    pub fn mark(&self, st: &Styles<'a>) -> Option<String> {
        let shown = ["</w:t>", "<w:tab/>", "<w:br", "<wp:inline", "<m:oMath"]
            .iter()
            .any(|k| self.out.contains(k));
        let run = self.last_span.as_ref().filter(|_| !shown)?;
        Some(format!("<w:rPr>{}</w:rPr>", run.run(st, Script::Latin)))
    }

    /// Yalnız resimden ve sekmeden ya da boşluktan oluşan satırın yüksekliğinde onların yazı tipi
    /// de sayılır; motor ise satırı resmin boyunda bırakırdı.
    pub fn brace(&mut self, st: &Styles<'a>, ctx: &Ctx<'a>) {
        const BLANK: &str = "<w:t xml:space=\"preserve\"> </w:t></w:r>";
        let blank = self.out.ends_with(BLANK);
        let texts = self.out.matches("</w:t>").count();
        if (self.tabs || blank) && texts == usize::from(blank) && self.out.contains("<wp:inline") {
            let run = ctx.run(st, Script::Latin);
            let strut = format!("<w:r><w:rPr>{run}</w:rPr><w:t>{STRUT}</w:t></w:r>");
            self.out.insert_str(0, &strut);
        }
    }

    pub fn finish(mut self) -> String {
        if !self.free.is_empty() {
            let mut list = std::mem::take(&mut self.free);
            list.sort_by_key(|f| f.0);
            let all: String = list.into_iter().map(|f| f.1).collect();
            self.out.insert_str(0, &all);
        }
        // Sondaki sekmenin görünen bir etkisi yoktur; sığmazsa önündeki sözcüğü alt satıra iter.
        // Yalnız yazı tipinin yüksekliği kalır.
        let strut = format!("<w:tab/><w:t>{STRUT}</w:t></w:r>");
        let mut tall = None;
        while let Some(at) = self.out.rfind("<w:r>") {
            let last = self.out[at..].replace(STRETCHED, "<w:br/>");
            if last.ends_with("<w:br/></w:r>") {
                // Son satır boştur; yüksekliğini görünmez bir harf tutar.
                self.out
                    .push_str(&last.replace("<w:br/>", "<w:t>\u{200b}</w:t>"));
                break;
            }
            let last = &self.out[at..];
            let braced = last.ends_with(&strut);
            if !(braced || last.ends_with("<w:tab/></w:r>"))
                || last.contains("<w:u ")
                || last.contains("<w:shd ")
            {
                break;
            }
            if braced {
                tall.get_or_insert_with(|| last.replace("<w:tab/>", ""));
            }
            self.out.truncate(at);
        }
        self.out + tall.as_deref().unwrap_or("")
    }
}

impl<'a> Writer<'a> {
    /// Paragrafın kök yazı biçimi.
    pub(super) fn context(
        &mut self,
        name: &str,
        scope: Scope,
        s: &Rc<Style<'a>>,
        back: Option<&str>,
    ) -> Rc<Ctx<'a>> {
        let back = s
            .para
            .color("background-color")
            .or_else(|| back.map(str::to_owned));
        let key = format!("{scope:?}|{name}|{}", back.as_deref().unwrap_or(""));
        self.contexts
            .entry(key.clone())
            .or_insert_with(|| {
                Rc::new(Ctx::new(
                    key,
                    Bag::default(),
                    s.clone(),
                    s.text.len("font-size").unwrap_or(12.0),
                    back,
                ))
            })
            .clone()
    }

    /// `style` yazı biçeminin eklendiği biçim.
    fn enter(&mut self, ctx: &Rc<Ctx<'a>>, style: &str, scope: Scope) -> Rc<Ctx<'a>> {
        let key = format!("{}|{style}", ctx.key);
        if let Some(c) = self.contexts.get(&key) {
            return c.clone();
        }
        let mut bag = ctx.bag.clone();
        // Yüzdeyle yazılmış boyut, dıştaki yazının boyuna göredir.
        if bag.get("font-size").is_none() {
            bag.set("font-size", format!("{}pt", ctx.size));
        }
        match &ctx.link {
            Some(l) => {
                let (named, own) = self.st.split_text(style, scope);
                bag.over(&named);
                bag.over(l);
                bag.over(&own);
            }
            None => bag.over(&self.st.resolve("text", style, scope).text),
        }
        let symbol = match self.st.font(&bag, "") {
            // Tipi yazılmamış iç parça dıştakinin tipindedir.
            Some(f) if f == SYMBOLS => ctx.symbol.clone(),
            Some(f) if symbolic(&f) => {
                bag.symbols();
                Some(f)
            }
            _ => None,
        };
        let mut c = Ctx::new(
            key.clone(),
            bag,
            ctx.para.clone(),
            ctx.size,
            ctx.back.clone(),
        );
        c.link = ctx.link.clone();
        c.symbol = symbol;
        let c = Rc::new(c);
        self.contexts.insert(key, c.clone());
        c
    }

    /// Bağlantının biçimi: kendi biçemi, yoksa belgenin "Internet Link"i, o da yoksa altı çizili.
    fn linked(&mut self, n: Node<'a, 'a>, ctx: &Rc<Ctx<'a>>, scope: Scope) -> Rc<Ctx<'a>> {
        let own = n.attr("style-name").filter(|s| !s.is_empty());
        let name = own.or_else(|| {
            ["Internet_20_link", "Internet_20_Link"]
                .into_iter()
                .find(|s| self.st.node("text", s, scope).is_some())
        });
        let key = format!("{}|#{}", ctx.key, name.unwrap_or(""));
        if let Some(c) = self.contexts.get(&key) {
            return c.clone();
        }
        let own = match name {
            Some(s) => self.st.resolve("text", s, scope).text.clone(),
            None => {
                let mut b = Bag::default();
                b.set("color", "#000080");
                b.set("text-underline-style", "solid");
                b
            }
        };
        let mut bag = ctx.bag.clone();
        bag.over(&own);
        let mut c = Ctx::new(
            key.clone(),
            bag,
            ctx.para.clone(),
            ctx.size,
            ctx.back.clone(),
        );
        c.link = Some(Rc::new(own));
        let c = Rc::new(c);
        self.contexts.insert(key, c.clone());
        c
    }

    pub(super) fn inline(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        ctx: &Rc<Ctx<'a>>,
        out: &mut Inline<'a>,
        at: Option<Spot>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        if depth > MAX_DEPTH {
            return Err(OfficeError::Decode);
        }
        for c in n.children() {
            if c.is_text() {
                out.text(&self.st, c.text().unwrap_or(""), ctx);
                continue;
            }
            if !c.is_element() {
                continue;
            }
            match c.local() {
                "span" => {
                    let inner = match c.attr("style-name") {
                        Some(s) => self.enter(ctx, s, env.scope),
                        None => ctx.clone(),
                    };
                    out.last_span = Some(inner.clone());
                    self.inline(c, env, &inner, out, at, depth + 1)?;
                }
                "s" => out.spaces(&self.st, repeat(c, "c", 4096), ctx),
                "tab" => {
                    out.tabs = true;
                    // Sekmenin yazı tipi de satırın boyunu belirler; motorda sekme yalnız boşluktur.
                    if ctx.face(&self.st) == (self.st.font(&ctx.para.text, ""), ctx.para_size()) {
                        out.special(&self.st, "<w:tab/>", ctx);
                    } else {
                        let xml = format!("<w:tab/><w:t>{STRUT}</w:t>");
                        out.special(&self.st, &xml, ctx);
                    }
                }
                "line-break" => {
                    let stretch =
                        self.set.stretch_breaks && ctx.para.para.is("text-align", "justify");
                    let br = if stretch { STRETCHED } else { "<w:br/>" };
                    out.special(&self.st, br, ctx);
                }
                "soft-page-break" => self.page_break(),
                // `draw:a` da bağlantıdır; resmi sarar.
                "a" => self.link(c, env, ctx, out, at, depth)?,
                "bookmark" | "bookmark-start" | "reference-mark" | "reference-mark-start" => {
                    if let Some(name) = c.attr("name").filter(|n| self.wanted.contains(*n)) {
                        out.flush(&self.st);
                        self.count += 1;
                        let _ = write!(
                            out.out,
                            "<w:bookmarkStart w:id=\"{}\" w:name=\"{}\"/>",
                            self.count + 1_000_000,
                            esc(name)
                        );
                    }
                }
                "page-number" => {
                    let more: i32 = c
                        .attr("page-adjust")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    let by = more.clamp(-9999, 9999)
                        + match c.attr("select-page") {
                            Some("next") => 1,
                            Some("previous") => -1,
                            _ => 0,
                        };
                    let code = if by == 0 {
                        Cow::Borrowed("PAGE")
                    } else {
                        Cow::Owned(format!("pfPage {by}"))
                    };
                    self.field(&code, c, ctx, out);
                }
                "page-count" => self.field("NUMPAGES", c, ctx, out),
                // Üst ve alt bilgide bölümün adı sayfadan sayfaya değişir.
                "chapter" if env.scope == Scope::Master => {
                    let level: u32 = c
                        .attr("outline-level")
                        .and_then(|l| l.parse().ok())
                        .unwrap_or(1);
                    let show = match c.attr("display") {
                        Some("number" | "plain-number") => "number",
                        Some("number-and-name" | "plain-number-and-name") => "number-and-name",
                        _ => "name",
                    };
                    let place = if self.at_foot { "last" } else { "first" };
                    self.chapters = true;
                    let code = format!("pfChapter {} {place} {show}", level.clamp(1, 10));
                    self.field(&code, c, ctx, out);
                }
                "bookmark-ref" | "reference-ref"
                    if c.attr("reference-format").is_none_or(|f| f == "page") =>
                {
                    // Sayfa numarası yeniden hesaplanır; boşluklu ad Word alanına yazılamaz.
                    let name = c.attr("ref-name").unwrap_or("");
                    if name.is_empty() || name.contains(char::is_whitespace) {
                        self.inline(c, env, ctx, out, at, depth + 1)?;
                    } else {
                        self.field(&format!("PAGEREF {name}"), c, ctx, out);
                    }
                }
                "note" => self.note(c, env, ctx, out)?,
                "annotation" => self.warn.add(Warning::Comments),
                "change" => self.warn.add(Warning::TrackedChanges),
                "ruby" => {
                    out.flush(&self.st);
                    let base = c.kid("ruby-base");
                    let read = c.kid("ruby-text").map(plain).unwrap_or_default();
                    let mut inner = Inline::default();
                    if let Some(b) = base {
                        self.inline(b, env, ctx, &mut inner, at, depth + 1)?;
                        inner.flush(&self.st);
                    }
                    let _ = write!(
                        out.out,
                        "<w:r><w:ruby><w:rt><w:r><w:t>{}</w:t></w:r></w:rt><w:rubyBase>{}</w:rubyBase></w:ruby></w:r>",
                        esc(&read),
                        inner.finish()
                    );
                    out.space = false;
                }
                "hidden-text" => {
                    if c.attr("is-hidden") != Some("true") {
                        let t = c.attr("string-value").unwrap_or("");
                        out.text(&self.st, t, ctx);
                    } else {
                        self.warn.add(Warning::HiddenContent);
                    }
                }
                // Değişken atamasının sonucu gizli olabilir.
                _ if c.attr("display") == Some("none") => {}
                // Yer tutucular yalnız ekranda görünür, basılmaz.
                "placeholder" | "script" | "event-listeners" | "label" | "number"
                | "hidden-paragraph" | "note-citation" | "tracked-changes" | "forms" => {}
                "frame" | "g" | "rect" | "line" | "ellipse" | "circle" | "path" | "polygon"
                | "polyline" | "custom-shape" | "connector" | "regular-polygon" | "control"
                | "caption" | "measure" | "scene" => {
                    out.flush(&self.st);
                    let code = self.drawing(c, env, at)?;
                    if code.contains("wp:inline") {
                        out.space = false;
                    }
                    out.draw(c, code);
                }
                _ => self.inline(c, env, ctx, out, at, depth + 1)?,
            }
        }
        Ok(())
    }

    fn link(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        ctx: &Rc<Ctx<'a>>,
        out: &mut Inline<'a>,
        at: Option<Spot>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        let href = n.attr("href").unwrap_or("");
        let target = match href.strip_prefix('#') {
            Some(h) => self
                .anchor(&unescape(h))
                .map(|a| format!("w:anchor=\"{}\"", esc(&a))),
            None => web_link(href).map(|u| {
                let id = self.rels.add("hyperlink", &u, true);
                format!("r:id=\"{id}\"")
            }),
        };
        let inner = if n.tag_name().namespace().is_some_and(|n| n.contains("text")) {
            self.linked(n, ctx, env.scope)
        } else {
            ctx.clone()
        };
        out.flush(&self.st);
        if let Some(t) = &target {
            let _ = write!(out.out, "<w:hyperlink {t}>");
        }
        self.inline(n, env, &inner, out, at, depth + 1)?;
        out.flush(&self.st);
        if target.is_some() {
            out.out.push_str("</w:hyperlink>");
        }
        Ok(())
    }

    /// Belge içi bağlantının Word yer imi.
    fn anchor(&self, name: &str) -> Option<String> {
        let Some((what, kind)) = name.rsplit_once('|') else {
            return Some(name.to_owned());
        };
        if kind != "outline" {
            return None;
        }
        // `1.2.Başlık|outline`: numara başlığın önüne yapışıktır.
        let text = words(what);
        let i = self
            .heads
            .iter()
            .position(|h| !h.is_empty() && *h == text)
            .or_else(|| {
                let bare = text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
                self.heads
                    .iter()
                    .position(|h| !h.is_empty() && h == bare.trim_start())
            })?;
        Some(format!("_pf{i}"))
    }

    /// Değeri dizgi sırasında hesaplanan alan.
    fn field(&mut self, code: &str, n: Node<'a, 'a>, ctx: &Rc<Ctx<'a>>, out: &mut Inline<'a>) {
        out.flush(&self.st);
        let r = ctx.run(&self.st, Script::Latin);
        let _ = write!(
            out.out,
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText>{}</w:instrText></w:r><w:r><w:rPr>{r}</w:rPr><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:rPr>{r}</w:rPr><w:t>{}</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
            esc(code),
            esc(&plain(n))
        );
        (out.space, out.word) = (false, false);
    }

    fn note(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        ctx: &Rc<Ctx<'a>>,
        out: &mut Inline<'a>,
    ) -> Result<(), OfficeError> {
        // Notun ya da üst bilginin içindeki not Word'de olamaz.
        let Some(body) = n
            .kid("note-body")
            .filter(|_| !self.in_note && env.place != Place::Banner)
        else {
            return Ok(());
        };
        let kind = usize::from(n.attr("note-class") == Some("endnote"));
        let class = ["footnote", "endnote"][kind];
        let conf = self
            .st
            .notes
            .iter()
            .rev()
            .find(|c| c.attr("note-class") == Some(class))
            .copied();
        let style = |k: &str| conf.and_then(|c| c.attr(k)).filter(|s| !s.is_empty());
        self.note_count[kind] += 1;
        let id = self.note_count[kind];
        // LibreOffice notları yeniden numaralar. Özel işaret olduğu gibi, bölüm ya da sayfa başına
        // sayılanlar kayıtlı hâliyle yazılır.
        let citation = n.kid("note-citation");
        let special = citation.is_some_and(|c| c.attr("label").is_some());
        let restarts = !matches!(style("start-numbering-at"), None | Some("document"));
        let stored = citation.map(plain).unwrap_or_default();
        let mut cited = stored.trim().to_owned();
        let mut usual = String::new();
        if !special {
            self.note_auto[kind] += 1;
            let v = self.note_auto[kind];
            // Word motorunun kendi sayımı.
            usual = ordinal(v, if kind == 1 { "i" } else { "1" }, false);
            if !restarts || cited.is_empty() {
                let from: i64 = style("start-value")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let sync = style("num-letter-sync") == Some("true");
                let format = style("num-format").unwrap_or(if kind == 1 { "i" } else { "1" });
                cited = ordinal(v.saturating_add(from.clamp(0, 99_999)), format, sync);
            }
        }
        let around = |k: &str| style(k).filter(|_| !special).unwrap_or("");
        let body_mark = format!("{}{cited}{}", around("num-prefix"), around("num-suffix"));
        let own = cited != usual;
        out.flush(&self.st);
        let mark = match style("citation-body-style-name") {
            Some(s) => self.enter(ctx, s, env.scope),
            None => ctx.clone(),
        };
        let (follow, label) = if own {
            (
                " w:customMarkFollows=\"1\"",
                format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(&cited)),
            )
        } else {
            ("", String::new())
        };
        let _ = write!(
            out.out,
            "<w:r><w:rPr>{}</w:rPr><w:{class}Reference w:id=\"{id}\"{follow}/>{label}</w:r>",
            mark.run(&self.st, Script::Latin)
        );
        (out.space, out.word) = (false, false);

        let mut inner = Env::new(env.scope, Place::Note);
        (inner.paper, inner.width) = (env.paper, env.paper.width());
        inner.rtl = self.running().rtl;
        let rels = std::mem::replace(&mut self.rels, std::mem::take(&mut self.note_rels[kind]));
        self.in_note = true;
        let mut blocks = vec![];
        let done = self.blocks(body, &inner, &mut blocks, 0);
        self.in_note = false;
        self.note_rels[kind] = std::mem::replace(&mut self.rels, rels);
        done?;
        // Sayfadaki son notun altında boşluk kalmaz. Aynı sayfadaki iki notun arasında kalırdı, ama
        // hangisinin son olduğunu dizgi bilir.
        if let Some(Block::Par(p)) = blocks.last_mut() {
            p.after = 0.0;
        }
        // Notun kendi içindeki işaret.
        let symbol = style("citation-style-name").map(|s| {
            let mut b = self.st.resolve("text", s, Scope::Master).text.clone();
            // Üst simge biçemi yalnız gövdedeki işarette etkilidir.
            b.remove("text-position");
            self.st.run(&b, 10.0, Script::Latin)
        });
        let ink = if own || body_mark != cited {
            format!("<w:t>{}</w:t>", esc(&body_mark))
        } else {
            format!("<w:{class}Ref/>")
        };
        let code = format!(
            "<w:r><w:rPr>{}</w:rPr>{ink}</w:r>",
            symbol.unwrap_or_default()
        );
        match blocks.first_mut() {
            Some(Block::Par(p)) if p.before >= 0.0 => {
                // Asılı girintide yazı girintiden başlar.
                let hangs = p.props.contains("w:firstLine=\"-");
                let gap = if hangs { "<w:r><w:tab/></w:r>" } else { "" };
                p.body.insert_str(0, &format!("{code}{gap}"));
            }
            _ => {}
        }
        let _ = write!(
            self.notes[kind],
            "<w:{class} w:id=\"{id}\">{}</w:{class}>",
            super::join(blocks)
        );
        Ok(())
    }
}
