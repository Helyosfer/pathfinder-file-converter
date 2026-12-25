//! Tabloların okunması. Belge büyük olabilir: satırlar tek bir ağaç olarak değil, parça parça
//! çözülür ve yalnız basımda görünen hücreler tutulur.

use std::ops::Range;
use std::rc::Rc;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use roxmltree::Node;

use super::cond;
use super::look::{over, Font, Line, Look, Looks};
use super::{Area, Art, Cell, Col, Row, Run, Sheet, Text, MAX_COL, MAX_ROW, ROW, WIDTH};
use crate::odf::style::{Bag, Scope, Script, Styles};
use crate::odf::{number, repeat, MAX_DEPTH};
use crate::warning::{Warning, Warnings};
use crate::xlsx::numfmt::{self, Rule};
use crate::xml::{parse, real, NodeExt};
use crate::{Locale, OfficeError};

/// Bir kerede ağaca çevrilen satırların boyu (bayt).
const CHUNK: usize = 1 << 20;
/// Belge başına en çok dolu hücre.
const MAX_CELLS: usize = 2_000_000;
/// Hücre başına en çok harf (LibreOffice'te de yaklaşık bu kadardır).
const MAX_TEXT: usize = 65_535;

pub(super) type Attrs = Vec<(String, String)>;

fn get<'x>(a: &'x Attrs, k: &str) -> Option<&'x str> {
    a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

/// Tablonun belgedeki parçaları.
#[derive(Default)]
pub(super) struct Raw {
    pub attrs: Attrs,
    cols: Vec<(Attrs, bool)>,
    rows: Vec<(Range<usize>, bool)>,
    shapes: Vec<Range<usize>>,
    rules: Vec<Range<usize>>,
    sparks: bool,
}

pub(super) struct Parts<'t> {
    text: &'t str,
    /// Gövdesi çıkarılmış belge; biçemler buradan okunur.
    pub head: String,
    /// Kök öğenin öznitelikleri: parçalar aynı ad alanlarıyla sarılır.
    names: &'t str,
    pub tables: Vec<Raw>,
    /// Gövdede hesap tablosu var (tablosu olmasa da).
    pub spreadsheet: bool,
    filters: Vec<Range<usize>>,
}

fn attrs(e: &BytesStart) -> Result<Attrs, OfficeError> {
    e.attributes()
        .map(|a| {
            let a = a.map_err(|_| OfficeError::Decode)?;
            let v = quick_xml::escape::unescape(&a.value).map_err(|_| OfficeError::Decode)?;
            Ok((a.key.local_name().as_ref().to_owned(), v.into_owned()))
        })
        .collect()
}

pub(super) fn split(text: &str) -> Result<Parts<'_>, OfficeError> {
    let bad = |_| OfficeError::Decode;
    let mut rd = Reader::from_str(text);
    let mut names = None;
    let mut body: Option<Range<usize>> = None;
    let mut inside = false;
    let mut spreadsheet = false;
    let mut tables = vec![];
    let mut filters = vec![];
    let mut open: Option<Raw> = None;
    let (mut head_rows, mut head_cols) = (false, false);
    loop {
        let ev = rd.read_event().map_err(bad)?;
        let end = rd.buffer_position() as usize;
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                let from = text[..end].rfind('<').ok_or(OfficeError::Decode)?;
                let Some(_) = names else {
                    if empty {
                        return Err(OfficeError::Decode);
                    }
                    let tag = &text[from + 1..end - 1];
                    names = Some(tag.find(char::is_whitespace).map_or("", |i| &tag[i..]));
                    continue;
                };
                // Öğenin bütünü; okuyucu sonuna ilerler.
                let mut whole = || -> Result<Range<usize>, OfficeError> {
                    if !empty {
                        rd.read_to_end(e.name()).map_err(bad)?;
                    }
                    Ok(from..rd.buffer_position() as usize)
                };
                let name = e.local_name();
                match (name.as_ref(), &mut open) {
                    ("body", None) if !inside && !empty => {
                        inside = true;
                        body = Some(from..from);
                    }
                    ("spreadsheet", None) if inside => spreadsheet = true,
                    ("table", None) if inside => {
                        let raw = Raw {
                            attrs: attrs(&e)?,
                            ..Default::default()
                        };
                        if !empty {
                            open = Some(raw);
                        }
                        (head_rows, head_cols) = (false, false);
                    }
                    ("table-column", Some(t)) => {
                        t.cols.push((attrs(&e)?, head_cols));
                        whole()?;
                    }
                    ("table-row", Some(t)) => t.rows.push((whole()?, head_rows)),
                    ("table-header-rows", Some(_)) => head_rows = !empty,
                    ("table-header-columns", Some(_)) => head_cols = !empty,
                    (
                        "table-row-group" | "table-rows" | "table-column-group" | "table-columns",
                        Some(_),
                    ) => {}
                    ("shapes", Some(t)) => t.shapes.push(whole()?),
                    ("conditional-formats", Some(t)) => t.rules.push(whole()?),
                    ("sparkline-groups", Some(t)) => {
                        t.sparks = true;
                        whole()?;
                    }
                    ("database-ranges", None) if inside => filters.push(whole()?),
                    _ => {
                        whole()?;
                    }
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                "table-header-rows" => head_rows = false,
                "table-header-columns" => head_cols = false,
                "table" => tables.extend(open.take()),
                "body" => {
                    if let Some(b) = &mut body {
                        b.end = end;
                    }
                    inside = false;
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    let (Some(names), Some(body)) = (names, body.filter(|b| b.end > b.start)) else {
        return Err(OfficeError::Decode);
    };
    Ok(Parts {
        text,
        head: [&text[..body.start], &text[body.end..]].concat(),
        names,
        tables,
        spreadsheet,
        filters,
    })
}

impl Parts<'_> {
    /// Belgenin bir ya da birkaç parçası, tek başına çözülebilen XML olarak.
    pub fn wrap<'r>(&self, parts: impl Iterator<Item = &'r Range<usize>>) -> String {
        let mut out = format!("<w {}>", self.names);
        for p in parts {
            out.push_str(&self.text[p.clone()]);
        }
        out.push_str("</w>");
        out
    }

    /// Başlığında süzme düğmesi olan alanlar: sayfa adı ve alan.
    pub fn filters(&self) -> Result<Vec<(String, Area)>, OfficeError> {
        let text = self.wrap(self.filters.iter());
        let doc = parse(&text)?;
        Ok(doc
            .descendants()
            .filter(|n| n.attr("display-filter-buttons") == Some("true"))
            .filter_map(|n| {
                let (sheet, a) = area(n.attr("target-range-address")?)?;
                Some((sheet?, a))
            })
            .take(10_000)
            .collect())
    }
}

/// Bir tabloyu okurken gerekenler.
pub(super) struct Maker<'s, 'a> {
    pub parts: &'s Parts<'s>,
    pub looks: &'s Looks<'s, 'a>,
    pub locale: Locale,
    pub warn: &'s mut Warnings,
    pub cells: usize,
}

/// Kendiliğinden boyu açılırken yeniden hesaplanan son satır (0'dan).
const RESIZED: u32 = 200;

impl<'a> Maker<'_, 'a> {
    pub fn sheet(&mut self, raw: &Raw) -> Result<Sheet<'a>, OfficeError> {
        let name = get(&raw.attrs, "name").unwrap_or("").to_owned();
        let st = self.looks.st;
        let style = st.resolve(
            "table",
            get(&raw.attrs, "style-name").unwrap_or(""),
            Scope::Body,
        );
        let mut sh = Sheet {
            master: style.master.map(str::to_owned),
            hidden: style.own.is("display", "false"),
            mirrored: style
                .own
                .get("writing-mode")
                .is_some_and(|m| m.starts_with("rl")),
            whole: get(&raw.attrs, "print") != Some("false"),
            ranges: get(&raw.attrs, "print-ranges")
                .map(|r| ranges(r, &name))
                .unwrap_or_default(),
            name,
            ..Default::default()
        };
        if sh.hidden {
            return Ok(sh);
        }
        if raw.sparks {
            self.warn.add(Warning::Chart);
        }
        let mut at = 0u32;
        for (a, head) in &raw.cols {
            let n = get(a, "number-columns-repeated")
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, MAX_COL);
            if at >= MAX_COL {
                break;
            }
            let last = (at + n - 1).min(MAX_COL - 1);
            let s = st.resolve(
                "table-column",
                get(a, "style-name").unwrap_or(""),
                Scope::Body,
            );
            sh.cols.push(Col {
                first: at,
                last,
                width: s
                    .own
                    .len("column-width")
                    .map_or(WIDTH, twips)
                    .clamp(0.0, 56_700.0),
                hidden: hidden(get(a, "visibility")),
                brk: s.own.is("break-before", "page"),
                look: get(a, "default-cell-style-name").map(|n| self.looks.cell(n)),
            });
            if *head {
                sh.head_cols = Some(sh.head_cols.map_or((at, last), |h| (h.0, last)));
            }
            at = last + 1;
        }

        let mut at = 0u32;
        let mut from = 0;
        while from < raw.rows.len() {
            let mut size = 0;
            let n = raw.rows[from..]
                .iter()
                .take_while(|(r, _)| {
                    let fits = size < CHUNK;
                    size += r.len();
                    fits
                })
                .count();
            let part = &raw.rows[from..from + n];
            let text = self.parts.wrap(part.iter().map(|(r, _)| r));
            let doc = parse(&text)?;
            for (r, (_, head)) in doc
                .root_element()
                .children()
                .filter(Node::is_element)
                .zip(part)
            {
                if at < MAX_ROW {
                    self.row(r, *head, &mut at, &mut sh)?;
                }
            }
            from += n;
        }
        for s in &raw.shapes {
            let text = self.parts.wrap([s].into_iter());
            let doc = parse(&text)?;
            for n in doc
                .root_element()
                .children()
                .flat_map(|s| s.children())
                .filter(Node::is_element)
            {
                sh.arts.push(Art {
                    row: 0,
                    col: 0,
                    code: self.piece(n),
                });
            }
        }
        for r in &raw.rules {
            let text = self.parts.wrap([r].into_iter());
            cond::read(parse(&text)?.root_element(), &mut sh, self.warn);
        }
        for (i, r) in sh.rows.iter().enumerate() {
            let own = r.cells.iter().enumerate();
            let own = own.filter(|(_, c)| c.span != (1, 1)).map(|(k, _)| (i, k));
            sh.merged.extend(own);
        }
        Ok(sh)
    }

    /// Öğe, tek başına çözülebilen XML olarak.
    fn piece(&self, n: Node) -> String {
        format!(
            "<w {}>{}</w>",
            self.parts.names,
            &n.document().input_text()[n.range()]
        )
    }

    fn row(
        &mut self,
        n: Node,
        head: bool,
        at: &mut u32,
        sh: &mut Sheet<'a>,
    ) -> Result<(), OfficeError> {
        let count = repeat(n, "number-rows-repeated", (MAX_ROW - *at) as usize) as u32;
        let st = self.looks.st;
        let s = st.resolve("table-row", n.attr("style-name").unwrap_or(""), Scope::Body);
        let height = s
            .own
            .len("row-height")
            .map(|h| twips(h).clamp(0.0, 56_700.0));
        // LibreOffice açarken yalnız ilk satırların boyunu yeniden hesaplar; ötekilerde (ve oraya
        // uzanan yinelenmiş satırlarda) dosyadaki boy kalır.
        let auto = height.is_none()
            || s.own.is("use-optimal-row-height", "true") && *at + count - 1 <= RESIZED;
        let base = n
            .attr("default-cell-style-name")
            .map(|n| self.looks.cell(n));
        let mut row = Row {
            first: *at,
            last: *at + count - 1,
            height: height.filter(|_| !auto),
            said: height.filter(|_| auto),
            hidden: hidden(n.attr("visibility")),
            brk: s.own.is("break-before", "page"),
            least: ROW,
            tail: None,
            cells: vec![],
        };
        let mut x = 0u32;
        for c in n.children().filter(Node::is_element) {
            let covered = c.local() == "covered-table-cell";
            if !covered && c.local() != "table-cell" || x >= MAX_COL {
                continue;
            }
            let wide = repeat(c, "number-columns-repeated", (MAX_COL - x) as usize) as u32;
            let end = x + wide;
            let own = c.attr("style-name").map(|s| self.looks.cell(s));
            let span = |k: &str| {
                c.attr(k)
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1)
                    .max(1)
            };
            let span = if covered {
                (1, 1)
            } else {
                (
                    span("number-columns-spanned").min(MAX_COL - x),
                    span("number-rows-spanned").min(MAX_ROW - *at),
                )
            };
            // Biçemi yazılmamış hücre satırın, o da yoksa sütunun varsayılanını alır.
            let mut from = x;
            while from < end {
                let (look, to) = match own.as_ref().or(base.as_ref()) {
                    Some(l) => (l.clone(), end),
                    None => match sh.col(from) {
                        Some(c) => (
                            c.look.clone().unwrap_or_else(|| self.looks.cell("Default")),
                            end.min(c.last + 1),
                        ),
                        None => (self.looks.cell("Default"), end),
                    },
                };
                let least = look.least();
                let edited = self.cell(c, look, (from, to), span, covered, &mut row, *at, sh)?;
                if to == MAX_COL && to - from > 1 {
                    row.tail = Some((from, least));
                } else {
                    sh.used = sh.used.max(to);
                    if !covered && !edited && span.1 == 1 {
                        row.least = row.least.max(least);
                    }
                }
                from = to;
            }
            x = end;
        }
        if head {
            sh.head_rows = Some(
                sh.head_rows
                    .map_or((row.first, row.last), |h| (h.0, row.last)),
            );
        }
        *at += count;
        let plain = row.height.is_none()
            && row.said.is_none_or(|h| h == ROW)
            && row.cells.is_empty()
            && !row.hidden
            && !row.brk
            && row.least == ROW
            && row.tail.is_none_or(|t| t.1 == ROW);
        if !plain {
            sh.rows.push(row);
        }
        Ok(())
    }

    /// Hücreyi satıra ekler; yazısı ayrıca ölçülecekse `true`.
    #[allow(clippy::too_many_arguments)]
    fn cell(
        &mut self,
        c: Node,
        look: Rc<Look<'a>>,
        (from, to): (u32, u32),
        span: (u32, u32),
        covered: bool,
        row: &mut Row<'a>,
        y: u32,
        sh: &mut Sheet<'a>,
    ) -> Result<bool, OfficeError> {
        let mut paras = vec![];
        for k in c.children().filter(Node::is_element) {
            match k.local() {
                "p" => {
                    let font = |name: &str, script, bag: &Bag<'a>| {
                        self.looks.span(&look, name, script, bag)
                    };
                    let pen = Pen::new(self.looks.st, &font, Scope::Body, false);
                    paras.push(pen.paragraph(k, &look.style.text)?);
                }
                // Açık bırakılan not basılır; yeri sayfanın köşesinden sayılır.
                "annotation" if k.attr("display") == Some("true") => sh.arts.push(Art {
                    row: 0,
                    col: 0,
                    code: self.piece(k),
                }),
                "annotation" => self.warn.add(Warning::Comments),
                "cell-range-source" | "detective" => {}
                "table" => self.warn.add(Warning::EmbeddedObject),
                _ => sh.arts.push(Art {
                    row: y,
                    col: from,
                    code: self.piece(k),
                }),
            }
        }
        // Yazının ardındaki boş paragraflar da satırdır; yalnız boş paragrafı olan hücre boştur.
        if paras.iter().all(Vec::is_empty) {
            paras.clear();
        }
        let value = value(c);
        if paras.is_empty() {
            // Görünen yazısı yazılmamış sayı, biçimine göre yazılır.
            if let Some(v) = value.filter(|_| c.attr("value-type").is_some()) {
                let code = look
                    .style
                    .number
                    .and_then(|n| number::code(self.looks.st, n, Scope::Body))
                    .unwrap_or_else(|| "General".into());
                let shown = numfmt::number(v, &code, self.locale, Rule::LibreOffice).text;
                if !shown.is_empty() {
                    paras.push(vec![Run {
                        text: shown,
                        font: look.fonts[0].clone(),
                        link: None,
                    }]);
                }
            }
        }
        // Boş yazı veren formül de basılan alanı genişletir.
        let formula = c.attr("formula").is_some();
        if paras.is_empty() && !look.drawn() && !covered && !formula && span == (1, 1) {
            return Ok(false);
        }
        self.cells += 1;
        if self.cells > MAX_CELLS {
            return Err(OfficeError::TooLarge);
        }
        // Biçimli ya da çok satırlı yazının yüksekliği, kaydırılmıyorsa yalnız kendisinden bulunur.
        let edited = !look.wrap
            && look.turn == 0.0
            && !look.stacked
            && (paras.len() > 1
                || paras
                    .iter()
                    .flatten()
                    .any(|r| r.font != look.fonts[0] || r.link.is_some() || r.text.contains('\n')));
        let text = (!paras.is_empty()).then(|| Box::new(Text { paras }));
        row.cells.push(Cell {
            first: from,
            last: to - 1,
            look,
            text,
            value,
            formula,
            span,
            covered,
        });
        Ok(edited)
    }
}

/// Yazının tipini verir: biçem yolu, yazı sistemi ve özellikler.
pub(super) type Fontist<'p, 'a> = &'p dyn Fn(&str, Script, &Bag<'a>) -> Rc<Font>;

/// Paragrafın içini parçalara ayırır.
pub(super) struct Pen<'p, 'a> {
    st: &'p Styles<'a>,
    font: Fontist<'p, 'a>,
    scope: Scope,
    /// Alanlar (sayfa numarası, sayfa adı …) işaret olarak yazılır.
    fields: bool,
    out: Vec<Run>,
    /// Son yazılan harf boşluktu; ardışık boşluklar tek sayılır.
    blank: bool,
    size: usize,
}

/// Üst ve alt bilgideki alanların yerini tutan harfler; belge yazısında bulunamazlar.
pub(super) const FIELDS: [(&str, char); 4] = [
    ("page-number", '\u{1}'),
    ("page-count", '\u{2}'),
    ("sheet-name", '\u{3}'),
    ("title", '\u{4}'),
];

impl<'p, 'a> Pen<'p, 'a> {
    pub fn new(st: &'p Styles<'a>, font: Fontist<'p, 'a>, scope: Scope, fields: bool) -> Self {
        Pen {
            st,
            font,
            scope,
            fields,
            out: vec![],
            blank: true,
            size: 0,
        }
    }

    /// `base`: paragrafın dışından gelen yazı özellikleri.
    pub fn paragraph(mut self, n: Node, base: &Bag<'a>) -> Result<Vec<Run>, OfficeError> {
        let name = n.attr("style-name").unwrap_or("");
        let own = self
            .st
            .node("paragraph", name, self.scope)
            .and_then(|n| n.kid("text-properties"));
        match own {
            // Paragraf biçeminin yazı özellikleri de geçerlidir.
            Some(p) => {
                let mut b = base.clone();
                b.read(p);
                self.write(n, name, &b, None, 0)?;
            }
            None => self.write(n, "", base, None, 0)?,
        }
        if self.out.iter().all(|r| r.text.is_empty()) {
            self.out.clear();
        }
        Ok(self.out)
    }

    fn write(
        &mut self,
        n: Node,
        name: &str,
        bag: &Bag<'a>,
        link: Option<&Rc<str>>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        if depth > MAX_DEPTH {
            return Err(OfficeError::Decode);
        }
        for c in n.children() {
            if let Some(t) = c.text().filter(|_| c.is_text()) {
                let mut s = String::with_capacity(t.len());
                for ch in t.chars() {
                    let space = matches!(ch, ' ' | '\t' | '\n' | '\r');
                    if !space {
                        s.push(ch);
                    } else if !self.blank {
                        s.push(' ');
                    }
                    self.blank = space;
                }
                self.put(&s, name, bag, link);
                continue;
            }
            match c.local() {
                "" => {}
                "s" => {
                    let n = repeat(c, "c", 2000);
                    self.put(&" ".repeat(n), name, bag, link);
                    self.blank = false;
                }
                "tab" => {
                    self.put("\t", name, bag, link);
                    self.blank = false;
                }
                "line-break" => {
                    self.put("\n", name, bag, link);
                    self.blank = true;
                }
                "span" => {
                    let own = c.attr("style-name").unwrap_or("");
                    if own.is_empty() {
                        self.write(c, name, bag, link, depth + 1)?;
                    } else {
                        let b = over(self.st, bag, own, self.scope);
                        self.write(c, &format!("{name}/{own}"), &b, link, depth + 1)?;
                    }
                }
                "a" => {
                    let to = c.attr("href").and_then(crate::docx::web_link);
                    let to = Rc::from(to.unwrap_or_default());
                    self.write(c, name, bag, Some(&to), depth + 1)?;
                }
                "annotation" | "note" | "ruby-text" => {}
                // Öteki alanların belgede yazılı son hâli gösterilir.
                k => match FIELDS.iter().find(|f| self.fields && f.0 == k) {
                    Some((_, mark)) => {
                        self.put(mark.encode_utf8(&mut [0; 4]), name, bag, link);
                        self.blank = false;
                    }
                    None => self.write(c, name, bag, link, depth + 1)?,
                },
            }
        }
        Ok(())
    }

    fn put(&mut self, t: &str, name: &str, bag: &Bag<'a>, link: Option<&Rc<str>>) {
        if t.is_empty() || self.size > MAX_TEXT {
            return;
        }
        self.size += t.len();
        for (script, part) in scripts(t) {
            let mut font = (self.font)(name, script, bag);
            // Bağlantının rengi ve alt çizgisi, hücrenin yazı biçiminden bağımsızdır.
            if link.is_some() {
                font = Rc::new(Font {
                    color: Some("000080".into()),
                    under: Some(Line::Single),
                    ..(*font).clone()
                });
            }
            match self.out.last_mut() {
                Some(r) if r.font == font && r.link.as_ref() == link => {
                    r.text.push_str(part);
                }
                _ => self.out.push(Run {
                    text: part.to_owned(),
                    font,
                    link: link.cloned(),
                }),
            }
        }
    }
}

/// Yazıyı, yazı sistemi değiştiği yerlerde böler; boşluk ve noktalama öncekine uyar.
fn scripts(t: &str) -> Vec<(Script, &str)> {
    if t.is_ascii() {
        return vec![(Script::Latin, t)];
    }
    let mut out = vec![];
    let mut now = t.chars().find_map(Script::of).unwrap_or(Script::Latin);
    let mut from = 0;
    for (i, c) in t.char_indices() {
        if let Some(s) = Script::of(c).filter(|s| *s != now) {
            if i > from {
                out.push((now, &t[from..i]));
            }
            (now, from) = (s, i);
        }
    }
    out.push((now, &t[from..]));
    out
}

/// Hücrenin sayı değeri; yazıda `None`.
fn value(c: Node) -> Option<f64> {
    match c.attr("value-type")? {
        "float" | "percentage" | "currency" => {
            let v = c.attr("value")?.trim().parse::<f64>().ok();
            v.filter(|v| v.is_finite())
        }
        "boolean" => Some(f64::from(u8::from(c.attr("boolean-value") == Some("true")))),
        "date" => date(c.attr("date-value")?),
        "time" => duration(c.attr("time-value")?),
        _ => None,
    }
}

/// `2024-03-01T12:00:00` → 1899-12-30'dan bu yana gün.
pub(super) fn date(v: &str) -> Option<f64> {
    let (day, time) = v.split_once('T').unwrap_or((v, ""));
    let mut p = day.trim_start_matches('-').split('-');
    let mut next = || p.next()?.parse::<i64>().ok().filter(|n| *n < 100_000);
    let (y, m, d) = (next()?, next()?, next()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Takvim günü: martla başlayan yıl.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let era = y.div_euclid(400);
    let (yoe, doy) = (y.rem_euclid(400), (153 * m + 2) / 5 + d - 1);
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 693_899;
    let mut t = time.trim_end_matches('Z').split(':');
    let mut part = |k: f64| t.next().and_then(real).unwrap_or(0.0) / k;
    let share = part(24.0) + part(1440.0) + part(86_400.0);
    Some(days as f64 + share)
}

/// `PT12H30M05S` → gün.
fn duration(v: &str) -> Option<f64> {
    let (sign, v) = match v.strip_prefix('-') {
        Some(v) => (-1.0, v),
        None => (1.0, v),
    };
    let mut days = 0.0;
    let mut time = false;
    let mut n = String::new();
    for c in v.strip_prefix('P')?.chars() {
        match c {
            'T' => time = true,
            '0'..='9' | '.' => n.push(c),
            ',' => n.push('.'),
            _ => {
                let x = real(&n)?;
                n.clear();
                days += match (c, time) {
                    ('D', _) => x,
                    ('H', _) => x / 24.0,
                    ('M', true) => x / 1440.0,
                    ('S', _) => x / 86_400.0,
                    _ => return None,
                };
            }
        }
    }
    Some(sign * days)
}

fn hidden(v: Option<&str>) -> bool {
    matches!(v, Some("collapse" | "filter"))
}

fn twips(pt: f64) -> f64 {
    (pt * 20.0).round()
}

/// `$'Sayfa 1'.$A$1:$D$20 …`: bu sayfadaki alanlar.
pub(super) fn ranges(list: &str, sheet: &str) -> Vec<Area> {
    let mut out = vec![];
    let mut quoted = false;
    let parts = list.split(|c: char| {
        quoted ^= c == '\'';
        c.is_whitespace() && !quoted
    });
    for p in parts.filter(|p| !p.is_empty()) {
        if let Some((s, a)) = area(p) {
            if s.is_none_or(|s| s == sheet) && out.len() < 1000 {
                out.push(a);
            }
        }
    }
    out
}

/// Adres ya da alan; sayfa adı yazılıysa o da döner.
pub(super) fn area(t: &str) -> Option<(Option<String>, Area)> {
    let (sheet, a, rest) = address(t)?;
    let b = match rest.strip_prefix(':') {
        Some(r) => address(r)?.1,
        None if rest.is_empty() => a,
        None => return None,
    };
    let area = Area {
        top: a.0.min(b.0),
        left: a.1.min(b.1),
        bottom: a.0.max(b.0),
        right: a.1.max(b.1),
    };
    Some((sheet, area))
}

/// `$'Sayfa 1'.$A$1` ya da `.A1`: sayfa, (satır, sütun) ve kalan yazı.
pub(super) fn address(t: &str) -> Option<(Option<String>, (u32, u32), &str)> {
    let t = t.strip_prefix('$').unwrap_or(t);
    let (sheet, rest) = if let Some(q) = t.strip_prefix('\'') {
        // Addaki tırnak iki kez yazılır.
        let mut at = 0;
        loop {
            at += q[at..].find('\'')?;
            if !q[at + 1..].starts_with('\'') {
                break;
            }
            at += 2;
        }
        let name = q[..at].replace("''", "'");
        (Some(name), q[at + 1..].strip_prefix('.')?)
    } else if let Some(r) = t.strip_prefix('.') {
        (None, r)
    } else {
        match t.split_once('.') {
            Some((s, r)) if !s.contains(':') => (Some(s.to_owned()), r),
            _ => (None, t),
        }
    };
    let rest = rest.strip_prefix('$').unwrap_or(rest);
    let n = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (letters, rest) = rest.split_at(n);
    let col = letters.bytes().try_fold(0u32, |v, b| {
        v.checked_mul(26)?
            .checked_add(u32::from(b.to_ascii_uppercase() - b'A') + 1)
    })?;
    let rest = rest.strip_prefix('$').unwrap_or(rest);
    let n = rest.bytes().take_while(u8::is_ascii_digit).count();
    let row = rest[..n].parse::<u32>().ok()?;
    ((1..=MAX_COL).contains(&col) && (1..=MAX_ROW).contains(&row))
        .then(|| (sheet, (row - 1, col - 1), &rest[n..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_with_sheet_names() {
        let a = |top, left, bottom, right| Area {
            top,
            left,
            bottom,
            right,
        };
        assert_eq!(
            ranges(
                "$'Bir ''iki'''.$A$1:$'Bir ''iki'''.$C$20 $'Bir ''iki'''.B2 Öteki.A1:B2",
                "Bir 'iki'"
            ),
            [a(0, 0, 19, 2), a(1, 1, 1, 1)]
        );
        assert_eq!(
            area("Sheet1.AA10:.AB12"),
            Some((Some("Sheet1".into()), a(9, 26, 11, 27)))
        );
        for bad in [
            "",
            "A",
            "A0",
            ".1",
            "A1:",
            "XFE1",
            "'a",
            "'a'A1",
            "A99999999999",
        ] {
            assert_eq!(area(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn dates_and_times_are_day_numbers() {
        assert_eq!(date("1899-12-30"), Some(0.0));
        assert_eq!(date("2024-02-29T12:00:00"), Some(45351.5));
        assert_eq!(date("1600-03-01"), Some(-109_511.0));
        assert_eq!(duration("PT36H30M00S"), Some(1.5208333333333333));
        assert_eq!(duration("-P1DT12H"), Some(-1.5));
        for bad in ["", "2024", "2024-13-01", "x-1-1"] {
            assert_eq!(date(bad), None);
        }
        assert_eq!(duration("P1Y"), None);
    }

    #[test]
    fn rows_and_columns_are_found_without_reading_the_body_as_a_tree() {
        let t = r#"<?xml version="1.0"?><o:doc xmlns:o="o" xmlns:t="t"><o:styles/><o:body><o:spreadsheet><t:x/><t:table t:name="A&amp;B">
            <t:table-header-columns><t:table-column/></t:table-header-columns><t:table-column/>
            <t:table-header-rows><t:table-row><t:table-cell/></t:table-row></t:table-header-rows>
            <t:table-row-group><t:table-row><t:table-cell><t:table><t:table-row/></t:table></t:table-cell></t:table-row><t:table-row/></t:table-row-group>
            </t:table></o:spreadsheet></o:body></o:doc>"#;
        let p = split(t).unwrap();
        assert_eq!(
            p.head,
            r#"<?xml version="1.0"?><o:doc xmlns:o="o" xmlns:t="t"><o:styles/></o:doc>"#
        );
        let [raw] = p.tables.as_slice() else {
            panic!("tek tablo");
        };
        assert_eq!(get(&raw.attrs, "name"), Some("A&B"));
        assert_eq!(
            raw.cols.iter().map(|c| c.1).collect::<Vec<_>>(),
            [true, false]
        );
        assert_eq!(
            raw.rows.iter().map(|r| r.1).collect::<Vec<_>>(),
            [true, false, false]
        );
        assert!(parse(&p.wrap(raw.rows.iter().map(|r| &r.0))).is_ok());
        for bad in [
            "",
            "<a/>",
            "<a>",
            "<a><b/></a>",
            "<a><body>",
            "<a><body/></a>",
        ] {
            assert!(split(bad).is_err(), "{bad}");
        }
    }
}
