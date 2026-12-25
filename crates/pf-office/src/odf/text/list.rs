//! Listeler ve numaralı başlıklar. Numaralar burada, ODF'in kurallarıyla sayılır; Word motoruna
//! her satırın hazır etiketi ("1.2.3", "•") verilir.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;

use roxmltree::Node;

use super::super::style::{ordinal, symbolic, Bag, Scope, Script, Styles};
use super::super::{esc, len, percent};
use crate::docx::symbol_text;
use crate::xml::NodeExt;

const LEVELS: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Follow {
    #[default]
    Tab,
    Space,
    Nothing,
}

#[derive(Clone, Default, Debug)]
pub(crate) struct Level<'a> {
    /// Madde işareti; numarada `None`.
    pub bullet: Option<String>,
    /// Resimli madde işaretinin öğesi.
    pub image: Option<Node<'a, 'a>>,
    format: &'a str,
    prefix: &'a str,
    suffix: &'a str,
    sync: bool,
    start: i64,
    shown: usize,
    /// `%1%.%2%)` gibi açık kalıp (LibreOffice 7.2+).
    pattern: Option<&'a str>,
    char_style: Option<&'a str>,
    text: Bag<'a>,
    scale: Option<f64>,
    /// Yeni düzen: girintiler doğrudan yazılır. Eskisinde paragrafın girintisine eklenir.
    pub aligned: bool,
    pub left: f64,
    pub first: f64,
    pub tab: Option<f64>,
    pub follow: Follow,
    /// Sağa dayalı etiketin sağ kenarı, ortalı etiketin ortası girintiye oturur.
    shift: f64,
    /// Eski düzende etiketin en az genişliği ve yazıya uzaklığı.
    pub width: f64,
    pub distance: f64,
}

impl<'a> Level<'a> {
    fn read(n: Node<'a, 'a>) -> Self {
        let get = |k: &str| n.attr(k);
        let props = n.kid("list-level-properties");
        let p = |k: &str| props.and_then(|p| p.attr(k)).and_then(len);
        let align = props.and_then(|p| p.kid("list-level-label-alignment"));
        let a = |k: &str| align.and_then(|p| p.attr(k)).and_then(len);
        let mut text = Bag::default();
        if let Some(t) = n.kid("text-properties") {
            text.read(t);
        }
        let mut l = Level {
            bullet: match n.local() {
                "list-level-style-bullet" => Some(get("bullet-char").unwrap_or("•").to_owned()),
                // Resim açılamazsa yerine nokta konur.
                "list-level-style-image" => Some("•".into()),
                _ => None,
            },
            image: (n.local() == "list-level-style-image").then_some(n),
            format: get("num-format").unwrap_or(""),
            prefix: get("num-prefix").unwrap_or(""),
            suffix: get("num-suffix").unwrap_or(""),
            sync: get("num-letter-sync") == Some("true"),
            start: get("start-value").and_then(|v| v.parse().ok()).unwrap_or(1),
            shown: get("display-levels")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1)
                .clamp(1, LEVELS),
            pattern: get("num-list-format"),
            char_style: get("style-name").filter(|s| !s.is_empty()),
            text,
            scale: get("bullet-relative-size").and_then(percent),
            aligned: align.is_some(),
            shift: match props.and_then(|p| p.attr("text-align")) {
                Some("end" | "right") if align.is_some() => 1.0,
                Some("center") if align.is_some() => 0.5,
                _ => 0.0,
            },
            ..Default::default()
        };
        if let Some(x) = align {
            l.left = a("margin-left").unwrap_or(0.0);
            l.first = a("text-indent").unwrap_or(0.0);
            l.tab = a("list-tab-stop-position");
            l.follow = match x.attr("label-followed-by") {
                Some("space") => Follow::Space,
                Some("nothing") => Follow::Nothing,
                _ => Follow::Tab,
            };
        } else {
            l.left = p("space-before").unwrap_or(0.0);
            l.width = p("min-label-width").unwrap_or(0.0);
            l.distance = p("min-label-distance").unwrap_or(0.0);
        }
        l
    }

    /// Etiketin yazı biçimi (`w:rPr` içeriği) ve işaret yazı tipi, varsa.
    fn run(&self, st: &Styles<'a>, scope: Scope, size: f64) -> (String, Option<String>) {
        let mut b = Bag::default();
        if let Some(c) = self.char_style {
            b.over(&st.resolve("text", c, scope).text);
        }
        b.over(&self.text);
        let mut size = size;
        if let Some(k) = self.scale.filter(|k| (k - 1.0).abs() > 0.01) {
            size = b.len("font-size").unwrap_or(size) * k;
            b.set("font-size", format!("{size}pt"));
        }
        let symbol = st.font(&b, "").filter(|f| symbolic(f));
        if symbol.is_some() {
            b.symbols();
        }
        (st.run(&b, size, Script::Latin), symbol)
    }
}

/// Bir listenin sayaçları.
type Counts = [Option<i64>; LEVELS];

/// Yürüyen liste.
#[derive(Clone, Debug)]
pub(crate) struct At<'a> {
    pub style: Option<&'a str>,
    pub level: usize,
    list: usize,
    /// Sıradaki ilk paragrafa etiket konur.
    pub pending: bool,
    /// Maddenin istediği başlangıç.
    pub start: Option<i64>,
}

#[derive(Default)]
pub(crate) struct Lists<'a> {
    styles: HashMap<(Scope, &'a str), Vec<Level<'a>>>,
    outline: Vec<Level<'a>>,
    counts: Vec<Counts>,
    heads: Counts,
    by_id: HashMap<&'a str, usize>,
    by_style: HashMap<&'a str, usize>,
    /// Etiket → numara kimliği.
    known: HashMap<String, usize>,
    xml: String,
}

impl<'a> Lists<'a> {
    pub fn new(st: &Styles<'a>) -> Self {
        Lists {
            outline: st.outline.map_or(vec![], levels),
            ..Default::default()
        }
    }

    pub fn level(
        &mut self,
        st: &Styles<'a>,
        style: &'a str,
        level: usize,
        scope: Scope,
    ) -> Option<Level<'a>> {
        self.styles
            .entry((scope, style))
            .or_insert_with(|| st.node("list-style", style, scope).map_or(vec![], levels))
            .get(level)
            .cloned()
    }

    /// `text:list` açılır. `outer`: içinde bulunduğu liste.
    pub fn open(&mut self, n: Node<'a, 'a>, outer: Option<&At<'a>>) -> At<'a> {
        let style = n
            .attr("style-name")
            .filter(|s| !s.is_empty())
            .or(outer.and_then(|o| o.style));
        let goes_on = n.attr("continue-numbering") == Some("true");
        let level = outer.map_or(0, |o| o.level + 1).min(LEVELS - 1);
        let list = match outer {
            Some(o) => {
                // İç liste, dıştakinin sayımını sürdürür; aynı maddedeki ikinci liste baştan sayar.
                let second = n
                    .prev_siblings()
                    .skip(1)
                    .any(|s| s.has_tag_name(n.tag_name()));
                if n.attr("continue-numbering") == Some("false") || second && !goes_on {
                    for c in &mut self.counts[o.list][level..] {
                        *c = None;
                    }
                }
                o.list
            }
            None => {
                let old = n
                    .attr("continue-list")
                    .and_then(|i| self.by_id.get(i))
                    .or_else(|| style.filter(|_| goes_on).and_then(|s| self.by_style.get(s)));
                match old {
                    Some(i) => *i,
                    None => {
                        self.counts.push([None; LEVELS]);
                        self.counts.len() - 1
                    }
                }
            }
        };
        if let Some(id) = n.attr("id") {
            self.by_id.insert(id, list);
        }
        if let (Some(s), None) = (style, outer) {
            self.by_style.insert(s, list);
        }
        At {
            style,
            level,
            list,
            pending: false,
            start: None,
        }
    }

    /// Sayacı ilerletir; maddenin etiketini verir.
    pub fn next(&mut self, st: &Styles<'a>, at: &At<'a>, scope: Scope) -> Option<String> {
        self.level(st, at.style?, at.level, scope)?;
        let all = &self.styles[&(scope, at.style?)];
        let c = &mut self.counts[at.list];
        step(c, at.level, all, at.start);
        Some(label(c, at.level, all))
    }

    /// Numaralı başlık: sayaç bütün belgede ortaktır.
    pub fn heading(&mut self, level: usize, start: Option<i64>) -> Option<(String, Level<'a>)> {
        let l = self.outline.get(level)?.clone();
        step(&mut self.heads, level, &self.outline, start);
        Some((label(&self.heads, level, &self.outline), l))
    }

    /// Etiketi taşıyan `w:numPr`.
    pub fn number(
        &mut self,
        text: &str,
        l: &Level<'a>,
        level: usize,
        st: &Styles<'a>,
        scope: Scope,
        size: f64,
    ) -> String {
        let level = level.min(8);
        let suffix = match l.follow {
            Follow::Tab => "tab",
            Follow::Space => "space",
            Follow::Nothing => "nothing",
        };
        let (run, symbol) = l.run(st, scope, size);
        let text = match symbol {
            Some(f) => Cow::Owned(symbol_text(&f, text)),
            None => Cow::Borrowed(text),
        };
        let body = format!(
            "<w:lvl w:ilvl=\"{level}\" pfShift=\"{}\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"{}\"/><w:suff w:val=\"{suffix}\"/><w:rPr>{}</w:rPr></w:lvl>",
            l.shift,
            esc(&text),
            run
        );
        let next = self.known.len() + 1;
        let id = *self.known.entry(body).or_insert_with_key(|b| {
            let _ = write!(
                self.xml,
                "<w:abstractNum w:abstractNumId=\"{next}\">{b}</w:abstractNum><w:num w:numId=\"{next}\"><w:abstractNumId w:val=\"{next}\"/></w:num>"
            );
            next
        });
        format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{id}\"/></w:numPr>")
    }

    pub fn xml(&self) -> &str {
        &self.xml
    }
}

fn levels<'a>(n: Node<'a, 'a>) -> Vec<Level<'a>> {
    let mut out = vec![Level::default(); LEVELS];
    for l in n.children().filter(Node::is_element) {
        let i = l.attr("level").and_then(|v| v.parse::<usize>().ok());
        if let Some(i) = i.filter(|i| (1..=LEVELS).contains(i)) {
            out[i - 1] = Level::read(l);
        }
    }
    out
}

fn step(c: &mut Counts, level: usize, all: &[Level], start: Option<i64>) {
    let first = all.get(level).map_or(1, |l| l.start);
    c[level] = Some(match (start, c[level]) {
        (Some(s), _) => s,
        (None, Some(v)) => v.saturating_add(1),
        (None, None) => first,
    });
    // Yazısız geçilen üst düzeyler de sayılır.
    for (x, l) in c[..level].iter_mut().zip(all) {
        x.get_or_insert(l.start);
    }
    for x in &mut c[level + 1..] {
        *x = None;
    }
}

fn label(c: &Counts, level: usize, all: &[Level]) -> String {
    let l = &all[level];
    // LibreOffice madde iminin önüne ve ardına bir şey yazmaz.
    if let Some(b) = &l.bullet {
        return b.to_string();
    }
    let part = |i: usize| {
        let x = &all[i];
        // Başlatılmamış üst düzey kendi başlangıcını gösterir.
        ordinal(c[i].unwrap_or(x.start), x.format, x.sync)
    };
    if let Some(p) = l.pattern {
        let mut out = String::new();
        let mut rest = p;
        while let Some(i) = rest.find('%') {
            out.push_str(&rest[..i]);
            let tail = &rest[i + 1..];
            let Some(j) = tail.find('%') else { break };
            match tail[..j].parse::<usize>() {
                Ok(k) if (1..=LEVELS).contains(&k) => out += &part(k - 1),
                _ => {}
            }
            rest = &tail[j + 1..];
        }
        return out + rest;
    }
    if l.format.is_empty() {
        // Numarasız düzeyde yalnız ön ve son ek yazılır.
        return format!("{}{}", l.prefix, l.suffix);
    }
    let from = (level + 1).saturating_sub(l.shown);
    let parts: Vec<String> = (from..=level).map(part).filter(|p| !p.is_empty()).collect();
    format!("{}{}{}", l.prefix, parts.join("."), l.suffix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    const STYLES: &str = r#"<d><automatic-styles><list-style name="L">
        <list-level-style-number level="1" num-format="1" num-suffix="."/>
        <list-level-style-number level="2" num-format="a" num-suffix=")" display-levels="2"/>
        <list-level-style-number level="3" num-format="i" num-list-format="[%2%-%3%]"/>
        <list-level-style-bullet level="4" bullet-char="•"/></list-style></automatic-styles></d>"#;

    /// `(düzey, başlangıç)` adımlarının etiketleri.
    fn run(lists: &str, steps: &[(usize, Option<i64>)]) -> Vec<String> {
        let doc = parse(STYLES).unwrap();
        let st = Styles::load(doc.root_element(), None);
        let ls = parse(lists).unwrap();
        let mut l = Lists::new(&st);
        let mut out = vec![];
        for n in ls.root_element().children().filter(Node::is_element) {
            let top = l.open(n, None);
            for (level, start) in steps {
                let mut at = top.clone();
                (at.level, at.start) = (*level, *start);
                out.push(l.next(&st, &at, Scope::Body).unwrap());
            }
        }
        out
    }

    #[test]
    fn labels_follow_the_list_style() {
        let steps = [
            (0, None),
            (1, None),
            (1, None),
            (2, None),
            (3, None),
            (0, None),
            (1, None),
            (0, Some(9)),
            (0, None),
        ];
        assert_eq!(
            run(r#"<l><list style-name="L"/></l>"#, &steps),
            ["1.", "1.a)", "1.b)", "[b-i]", "•", "2.", "2.a)", "9.", "10."]
        );
    }

    #[test]
    fn lists_restart_unless_they_continue() {
        let one = [(0, None)];
        assert_eq!(
            run(
                r#"<l><list style-name="L" id="a"/><list style-name="L"/><list style-name="L" continue-numbering="true"/><list style-name="L" continue-list="a"/></l>"#,
                &one
            ),
            ["1.", "1.", "2.", "2."]
        );
    }
}
