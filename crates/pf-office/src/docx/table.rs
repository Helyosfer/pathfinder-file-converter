//! Tablolar.

use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

use roxmltree::Node;

use super::autofit::{columns, distribute, percent, stated, Ask, Goal, Want};
use super::body::{edge, flatten, Env, Gap, Writer};
use super::picture::{From, Wrap};
use super::style::{margins, shade, twips, Edges, Side, Styles, TablePart, TableStyle};
use crate::typeset::{pt, rgb};
use crate::warning::Warning;
use crate::xml::NodeExt;
use crate::OfficeError;

/// Word'ün sınırı 63 sütundur; daha fazlası bozuk dosya sayılır.
const MAX_COLUMNS: usize = 128;

/// Bir arada tutulan satırların en çoğu; bir sayfaya bundan çok satır sığmaz.
const LONGEST_CHAIN: usize = 400;

/// Satırları birbirine bağlı tablonun bir arada durması.
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    No,
    Whole,
    /// Sayfaya sığıyorsa; dizerken ölçülür.
    IfItFits,
}

pub(crate) struct Cell<'a> {
    pub node: Node<'a, 'a>,
    pub x: usize,
    pub span: usize,
    /// Dikey birleşme: `Some(true)` başlangıç, `Some(false)` devam.
    pub merge: Option<bool>,
}

pub(crate) struct Row<'a> {
    pub cells: Vec<Cell<'a>>,
    pub height: Option<f64>,
    pub exact: bool,
    pub header: bool,
    pub whole: bool,
}

/// Hücrenin bölge içindeki yeri; kenar mı, ara çizgi mi seçilir.
#[derive(Clone, Copy)]
struct At {
    top: bool,
    bottom: bool,
    left: bool,
    right: bool,
}

/// Tablonun bütününe ait ayarlar.
struct Shape {
    style: TableStyle,
    borders: Edges,
    /// Hücre boşluğu: üst, sağ, alt, sol.
    pad: [f64; 4],
    first_row: bool,
    last_row: bool,
    first_col: bool,
    last_col: bool,
    /// Şeridin kaç satır ve kaç sütun olduğu; hiçbir yerde yazmıyorsa şerit yoktur.
    bands: [Option<usize>; 2],
    /// Hücreler arasındaki boşluğun yarısı; varsa her hücrenin kenarlığı ayrıdır.
    spacing: Option<f64>,
}

/// Hücre aralıkları; önce yatay, sonra düşey.
struct Gaps {
    /// Komşu iki hücrenin çizgileri arası.
    inner: [f64; 2],
    /// Tablonun dış çizgisiyle hücreninki arası.
    outer: [f64; 2],
    /// Aralıkların bir sütuna düşen payı.
    each: f64,
}

impl Shape {
    fn read(t: Node, styles: &Styles) -> Self {
        let pr = t.kid("tblPr");
        let style = pr
            .and_then(|p| p.val("tblStyle"))
            .filter(|id| styles.has(id))
            .map(str::to_owned)
            .or_else(|| styles.default_table.clone())
            .map(|id| styles.table(&id))
            .unwrap_or_else(|| TableStyle {
                standard: true,
                ..Default::default()
            });
        let mut borders = style.whole.borders.clone();
        borders.over(&Edges::read(pr.and_then(|p| p.kid("tblBorders"))));
        let own = pr
            .and_then(|p| p.kid("tblCellMar"))
            .map(margins)
            .unwrap_or_default();
        let side = if style.standard { 5.4 } else { 0.0 };
        let mut pad = [0.0, side, 0.0, side];
        for i in 0..4 {
            pad[i] = own[i].or(style.margins[i]).unwrap_or(pad[i]);
        }
        let look = pr.and_then(|p| p.kid("tblLook"));
        let mask = look
            .and_then(|l| u32::from_str_radix(l.attr("val")?, 16).ok())
            .unwrap_or(0x04A0);
        let on = |name: &str, bit: u32| match look.and_then(|l| l.attr(name)) {
            Some(v) => matches!(v, "1" | "true" | "on"),
            None => mask & bit != 0,
        };
        let size = |k: &str, own: Option<usize>| {
            pr.and_then(|p| p.val(k)?.parse().ok())
                .or(own)
                .filter(|n| (1..1000).contains(n))
        };
        let rows = size("tblStyleRowBandSize", style.bands[0]);
        let cols = size("tblStyleColBandSize", style.bands[1]);
        Shape {
            first_row: on("firstRow", 0x20),
            last_row: on("lastRow", 0x40),
            first_col: on("firstColumn", 0x80),
            last_col: on("lastColumn", 0x100),
            bands: [
                rows.filter(|_| !on("noHBand", 0x200)),
                cols.filter(|_| !on("noVBand", 0x400)),
            ],
            spacing: pr
                .and_then(|p| p.kid("tblCellSpacing"))
                .filter(|n| matches!(n.attr("type"), None | Some("dxa")))
                .and_then(|n| twips(n.attr("w")))
                .map(|v| v.clamp(0.0, 72.0)),
            borders,
            pad,
            style,
        }
    }

    /// Hücre aralıkları. Aralıklı hücrelerde her iki yanın çizgisi de yer tutar; hepsi ızgaranın
    /// içindedir.
    fn gaps(&self, cells: &[Ready], count: usize) -> Option<Gaps> {
        let s = 2.0 * self.spacing?;
        let line = |i: usize| cells.iter().map(|c| thick(&c.lines[i])).fold(0.0, f64::max);
        let (across, down) = (line(1).max(line(3)), line(0).max(line(2)));
        let outer = &self.borders;
        let frame = thick(&outer.top).max(thick(&outer.bottom));
        let (x, y) = (s + across / 2.0, s + (down + frame) / 2.0);
        Some(Gaps {
            inner: [s + across, s + down],
            outer: [x, y],
            each: ((s + across) * (count - 1) as f64 + 2.0 * x) / count as f64,
        })
    }

    /// Hücreye uygulanan koşullu biçimler, zayıftan güçlüye; her biri kendi bölgesindeki yeriyle.
    fn parts(
        &self,
        y: usize,
        tall: usize,
        c: &Cell,
        rows: usize,
        cols: usize,
    ) -> Vec<(&TablePart, At)> {
        let (top, bottom) = (y == 0, y + tall == rows);
        let (left, right) = (c.x == 0, c.x + c.span == cols);
        let across = |top, bottom| At {
            top,
            bottom,
            left,
            right,
        };
        let down = |left, right| At {
            top,
            bottom,
            left,
            right,
        };
        let corner = At {
            top: true,
            bottom: true,
            left: true,
            right: true,
        };
        let (head, foot) = (self.first_row && top, self.last_row && bottom);
        let (stub, end) = (self.first_col && left, self.last_col && right);
        let mut out: Vec<(&str, At)> = vec![];
        // Şeritler, kendi biçimi olan ilk satırdan ve sütundan sonra sayılır.
        if let Some(n) = self.bands[1].filter(|_| !stub && !end) {
            let i = c.x - usize::from(self.first_col);
            let k = if (i / n).is_multiple_of(2) {
                "band1Vert"
            } else {
                "band2Vert"
            };
            let last = i + c.span;
            out.push((
                k,
                down(i.is_multiple_of(n), last.is_multiple_of(n) || right),
            ));
        }
        if let Some(n) = self.bands[0].filter(|_| !head && !foot) {
            let i = y - usize::from(self.first_row);
            let k = if (i / n).is_multiple_of(2) {
                "band1Horz"
            } else {
                "band2Horz"
            };
            out.push((
                k,
                across(i.is_multiple_of(n), (i + tall).is_multiple_of(n) || bottom),
            ));
        }
        for (on, k, at) in [
            (stub, "firstCol", down(true, true)),
            (end, "lastCol", down(true, true)),
            (head, "firstRow", across(true, true)),
            (foot, "lastRow", across(true, true)),
            (head && stub, "nwCell", corner),
            (head && end, "neCell", corner),
            (foot && stub, "swCell", corner),
            (foot && end, "seCell", corner),
        ] {
            if on {
                out.push((k, at));
            }
        }
        out.into_iter()
            .filter_map(|(k, at)| Some((self.style.parts.get(k)?, at)))
            .collect()
    }
}

/// Hücreler: birleşmiş biçimleri, kenarlıkları ve boşlukları. İkinci liste, üstündekinin devamı
/// olan hücrelerdir. `settled`: ortak kenarların çizgileri uzlaştırılır.
fn ready<'r, 'a>(
    rows: &'r [Row<'a>],
    count: usize,
    shape: &Shape,
    env: &Env<'r>,
    settled: bool,
) -> (Vec<Ready<'r, 'a>>, Vec<Ready<'r, 'a>>) {
    let mut out: Vec<Ready> = vec![];
    let mut rest: Vec<Ready> = vec![];
    for (y, r) in rows.iter().enumerate() {
        for c in &r.cells {
            let tall = if c.merge == Some(true) {
                1 + rows[y + 1..]
                    .iter()
                    .take_while(|r| r.cells.iter().any(|d| d.x == c.x && d.merge == Some(false)))
                    .count()
            } else {
                1
            };
            let at = At {
                top: y == 0,
                bottom: y + tall == rows.len(),
                left: c.x == 0,
                right: c.x + c.span == count,
            };
            // Hücreler aralıklıysa tablonun dış çizgisi hiçbirine değmez.
            let at = match shape.spacing {
                Some(_) => At {
                    top: false,
                    bottom: false,
                    left: false,
                    right: false,
                },
                None => at,
            };
            let tc = c.node.kid("tcPr");
            let whole = &shape.style.whole;
            let mut lines = pick(&shape.borders, &at);
            let mut fill = whole.fill.clone();
            let mut valign = whole.valign.clone();
            let mut inner = env.clone();
            inner.depth += 1;
            inner.loose_end = false;
            // Tablo stili tek düzeydir ve içteki tabloya geçmez.
            let mut level = (whole.para.clone(), whole.run.clone());
            for (p, a) in shape.parts(y, tall, c, rows.len(), count) {
                for (l, n) in lines.iter_mut().zip(pick(&p.borders, &a)) {
                    *l = n.or(l.take());
                }
                fill = p.fill.clone().or(fill);
                valign = p.valign.clone().or(valign);
                level.0.over(&p.para);
                level.1.over(&p.run);
            }
            inner.table = Some(Rc::new(level));
            let own = Edges::read(tc.and_then(|n| n.kid("tcBorders")));
            for (l, n) in lines
                .iter_mut()
                .zip([own.top, own.right, own.bottom, own.left])
            {
                *l = n.or(l.take());
            }
            let mut pad = shape.pad;
            if let Some(m) = tc.and_then(|n| n.kid("tcMar")).map(margins) {
                for i in 0..4 {
                    pad[i] = m[i].unwrap_or(pad[i]);
                }
            }
            let list = if c.merge == Some(false) {
                &mut rest
            } else {
                &mut out
            };
            let fill = tc.and_then(|n| n.kid("shd")).and_then(shade).or(fill);
            if let Some(f) = fill.as_deref().filter(|f| rgb(f).is_some()) {
                inner.back = Some(f.to_owned());
            }
            list.push(Ready {
                cell: c,
                y,
                tall,
                lines,
                fill,
                valign: tc
                    .and_then(|n| n.val("vAlign"))
                    .map(str::to_owned)
                    .or(valign),
                env: inner,
                pad,
                blank: false,
            });
        }
    }
    if settled && shape.spacing.is_none() {
        settle(&mut out);
    }
    (out, rest)
}

fn thick(s: &Side) -> f64 {
    s.as_ref().and_then(Option::as_ref).map_or(0.0, |e| e.width)
}

/// Tablonun sütun sayısı.
fn column_count(rows: &[Row]) -> usize {
    rows.iter()
        .filter_map(|r| r.cells.last().map(|c| c.x + c.span))
        .max()
        .unwrap_or(0)
}

/// Hücre → belge sırasında önündeki ve ardındaki paragrafın stili.
type Neighbours = HashMap<(usize, usize), (Option<String>, Option<String>)>;

impl Writer<'_, '_> {
    pub(crate) fn table(
        &mut self,
        t: Node,
        env: &Env,
        gap: &mut Gap,
        out: &mut String,
    ) -> Result<(), OfficeError> {
        if env.depth >= self.deepest {
            // Motorun iç içelik sınırı aşılsa belgenin tümü çevrilemezdi.
            self.warn.add(Warning::Nesting);
            *out += &self.blocks(&paragraphs(t), env, gap, false)?;
            return Ok(());
        }
        let pr = t.kid("tblPr");
        let shape = Shape::read(t, self.styles);
        let mut rows = read_rows(t);
        let mut every = vec![];
        collect(t, "tr", &mut every);
        if every.len() > rows.len() {
            self.warn.add(Warning::TrackedChanges);
        }
        let count = column_count(&rows);
        if count == 0 {
            return Ok(());
        }
        if count > MAX_COLUMNS {
            self.warn.add(Warning::Nesting);
            *out += &self.blocks(&paragraphs(t), env, gap, false)?;
            return Ok(());
        }
        if shape.first_row && shape.style.parts.get("firstRow").is_some_and(|p| p.header) {
            rows[0].header = true;
        }
        let rows = rows;
        // LibreOffice'te her hücre kendi çizgisini çizer.
        let (mut cells, rest) = ready(&rows, count, &shape, env, !self.open_document);
        let widths = self.widths(t, &rows, &cells, count, &shape, env);
        let (heads, split) = heads(&rows, &cells, &widths, env);
        if split {
            cells = split_at(heads, cells, &rows);
        }
        // Birleşmenin devamındaki yazıyı Word de göstermez.
        let shows = |n: Node| match n.local() {
            "t" => n.text().is_some_and(|t| !t.trim().is_empty()),
            k => matches!(k, "drawing" | "pict" | "object"),
        };
        if rest.iter().any(|c| c.cell.node.descendants().any(shows)) {
            self.warn.add(Warning::HiddenContent);
        }

        // İlk satırdaki "önce sayfa sonu" tabloyu yeni sayfaya taşır.
        if env.depth == 0 && !env.banner && !gap.fresh() {
            let breaks = rows[0]
                .cells
                .iter()
                .any(|c| c.node.kid("p").is_some_and(|p| self.breaks_before(p)));
            if breaks {
                out.push_str(super::body::NEXT_PAGE);
                *gap = Gap::page();
            }
        }

        let float = pr.and_then(|p| p.kid("tblpPr"));
        let total: f64 = widths.iter().sum();
        let mut near = self.neighbours(&rows, gap.style.clone());
        if float.is_none() {
            let first = rows[0].cells.first().map(|c| self.edge_styles(c.node).0);
            gap.meets(first.flatten().as_deref());
        }
        let mut gap_before = gap.below();
        let mut wrap = None;
        if let Some(f) = float {
            let y = twips(f.attr("tblpY")).unwrap_or(0.0);
            let text = f.attr("vertAnchor") == Some("text");
            // Yanında hiç yer kalmayan tablo akışta durur.
            let side = |k: &str| twips(f.attr(k)).unwrap_or(0.0).clamp(0.0, 72.0);
            let gaps = side("leftFromText") + side("rightFromText");
            // Hücredeki geniş tablo da öyle: yanından yazı akan nesne hücrede sayfalara bölünemez.
            let wide = total + gaps > env.width - 1.0 || env.depth > 0 && total > env.width * 0.8;
            let y = match f.attr("vertAnchor") {
                Some("page") => y - env.margins[0],
                _ => y,
            };
            if env.banner {
                // Üst bilgideki yüzen tablo yer kaplamaz; ama gövdeye kadar iniyorsa gövdeyi iter.
                let tall: f64 = rows.iter().map(|r| guess(r, &widths)).sum();
                let top = if text {
                    env.margins[0] / 2.0
                } else {
                    env.margins[0]
                };
                if y + top + tall <= env.margins[0] + 6.0 || y + top < env.margins[0] - 10.0 {
                    wrap = Some((f, From::Paragraph, y, wide));
                }
            } else if text && wide {
                // Yanına yazı girmeyen tablo akışta durur, yalnız kayması eklenir.
                gap_before += y.max(0.0);
            } else if text || env.depth == 0 {
                let from = match f.attr("vertAnchor") {
                    _ if text => From::Paragraph,
                    Some("page") if !self.open_document => From::Paper(env.margins[0]),
                    _ => From::Top,
                };
                wrap = Some((f, from, y, wide));
            }
        }
        let align = match (
            float.and_then(|f| f.attr("tblpXSpec")),
            pr.and_then(|p| p.val("jc")),
        ) {
            (Some("center"), _) | (None, Some("center")) => "center",
            (Some("right" | "outside"), _) | (None, Some("right" | "end")) => "right",
            _ => "left",
        };
        // Eski uyumluluk kipinde hücre yazısı kenar boşluğuna hizalanır, tablo dışa taşar.
        let mut indent =
            twips(pr.and_then(|p| p.kid("tblInd")).and_then(|i| i.attr("w"))).unwrap_or(0.0);
        if self.old_tables && env.depth == 0 {
            let first = cells.first();
            indent -= first.map_or(shape.pad[3], |c| c.pad[3] + thick(&c.lines[3]) / 2.0);
            if let Some(s) = shape.spacing {
                indent -= 2.0 * s + first.map_or(0.0, |c| thick(&c.lines[3]) / 2.0);
            }
        }
        if let Some(x) = float
            .and_then(|f| twips(f.attr("tblpX")))
            .filter(|_| align == "left")
        {
            indent = match float.and_then(|f| f.attr("horzAnchor")) {
                Some("page") => x - env.left_margin,
                _ => x,
            };
        }
        if align != "left" {
            indent = 0.0;
        }
        let (chains, hold) = self.chains(&rows, &widths, env);
        // Son satır da sonrakine bağlıysa tablo ardından gelen paragrafla birlikte kalır.
        let whole = hold != Hold::No || chains.first().is_some_and(|c| *c == (0, rows.len()));
        let last = rows.last().and_then(|r| r.cells.first()?.node.kid("p"));
        let mut keep = String::new();
        if hold == Hold::Whole {
            keep += ", breakable: false";
        }
        if whole && last.is_some_and(|p| self.keeps_next(p)) {
            keep += ", sticky: true";
        }
        // LibreOffice satırı dipnotu için sonraki sayfaya geçirmez; sığmayan not sonraki sayfada başlar.
        if self.open_document && hold == Hold::No && chains.is_empty() {
            keep += ", outset: (bottom: 8000000pt)";
        }
        let home = std::mem::take(out);
        // ODT satırı yazısı sığmıyorsa en az yüksekliğine varmadan da bölünür; o yükseklik
        // hücrede değil, motorun tanıdığı ayrı bir sütunda durur.
        let strut_column = self.open_document && rows.iter().any(|r| r.height.is_some());
        // İç tabloda en az yüksekliği de boş bir sütun tutar: hücreye bir kap daha eklemek motorun
        // iç içelik sınırını yaklaştırırdı.
        let inside = env.depth > 0 && !strut_column;
        let held = inside && rows.iter().any(|r| r.height.is_some() && !r.exact);
        let list = |v: Vec<String>| format!("({},)", v.join(", "));
        let mut spread = String::new();
        let mut frame = String::new();
        let mut boxes = widths.clone();
        if let Some(g) = shape.gaps(&cells, count) {
            for b in &mut boxes {
                *b = (*b - g.each).max(1.0);
            }
            spread = format!(
                "column-gutter: {}, row-gutter: {}, ",
                pt(g.inner[0]),
                pt(g.inner[1])
            );
            let lines = super::body::edges(&shape.borders);
            let stroke = if lines.is_empty() {
                lines
            } else {
                format!("stroke: ({lines}), ")
            };
            frame = format!(
                "block({stroke}inset: (x: {}, y: {}), ",
                pt(g.outer[0]),
                pt(g.outer[1])
            );
        }
        let widths = boxes;
        let _ = write!(
            out,
            "{frame}table({spread}columns: {}, rows: {}, ",
            list(
                widths
                    .iter()
                    .map(|w| pt(*w))
                    // Birlikte kalan satırları, onları kapsayan sıfır genişlikte bir hücre tutar;
                    // birleşik hücrenin devamındaki boş satır da yüksekliğini orada korur.
                    .chain(
                        (!chains.is_empty() || !rest.is_empty() || strut_column || held)
                            .then(|| "0pt".into()),
                    )
                    .chain(strut_column.then(|| "0.005pt".into()))
                    .collect()
            ),
            list(
                rows.iter()
                    .map(|r| match r.height {
                        Some(h) if r.exact => pt(h),
                        _ => "auto".into(),
                    })
                    .collect()
            ),
        );
        if heads > 0 {
            out.push_str("table.header(");
        }
        // Satırın üst çizgisi, üstündeki hücrelerin alt çizgisi de sayılarak, bütün hücreleri iter.
        let mut rules = vec![0f64; rows.len() + 1];
        for c in &cells {
            if shape.spacing.is_none() {
                rules[c.y] = rules[c.y].max(thick(&c.lines[0]));
                rules[c.y + c.tall] = rules[c.y + c.tall].max(thick(&c.lines[2]));
            }
        }
        let rule_below = rules[rows.len()];
        // ODT'de birleşik hücrenin devamı boştur.
        let marks = if self.open_document {
            vec![]
        } else {
            self.marks(&rows, &cells, &rest)
        };
        let mut ready = cells.into_iter().peekable();
        for (y, r) in rows.iter().enumerate() {
            if heads > 0 && y == heads {
                out.push_str("),");
            }
            if let Some((_, n)) = chains.iter().find(|(from, _)| *from == y) {
                // Son satır bölünebiliyorsa yalnız ilk satırlarının aynı sayfada olması yeter.
                let last = &rows[y + n - 1];
                let start = if last.whole || last.exact {
                    "#metadata(\"pf-keep\")".to_owned()
                } else {
                    let tall = self.start_of(last, env);
                    format!("#metadata(\"pf-keep {tall:.3}\")")
                };
                let _ = write!(
                    out,
                    "table.cell(x: {count}, y: {y}, rowspan: {n}, breakable: false)[{start}],"
                );
            }
            let mark = marks.iter().find(|(at, _)| *at == y).map(|(_, code)| *code);
            if let Some(code) = mark.filter(|_| !held) {
                let _ = write!(
                    out,
                    "table.cell(x: {count}, y: {y}, inset: (top: {}, rest: 0pt), box(width: 0pt, height: {})),",
                    pt(rules[y]),
                    pt(code)
                );
            }
            let mut strut = r.height.filter(|_| !r.exact);
            // Bu satırdaki boş sütunun yüksekliği.
            let mut least = mark.filter(|_| held).map(|code| rules[y] + code);
            if let Some(h) = strut.take_if(|_| strut_column) {
                let _ = write!(
                    out,
                    "table.cell(x: {}, y: {y}, inset: 0pt, stroke: none, breakable: {})[#block(height: {})],",
                    count + 1,
                    !r.whole,
                    pt(h)
                );
            }
            while let Some(Ready {
                cell: c,
                tall,
                lines,
                fill,
                valign,
                env: mut inner,
                pad: mut p,
                blank,
                ..
            }) = ready.next_if(|c| c.y == y)
            {
                // Aralıklı hücrenin kendi çizgileri kendi içindedir.
                let (rule, under) = match shape.spacing {
                    Some(_) => (thick(&lines[0]), thick(&lines[2])),
                    None if self.open_document => (thick(&lines[0]), 0.0),
                    None => (rules[y], 0.0),
                };
                p[0] += rule;
                p[2] += under;
                // Sol çizgi yazıyı kalınlığının yarısı kadar iter; satır genişliği değişmez. ODT'de çizgi
                // hücrenin içindedir.
                let side = if self.open_document {
                    0.0
                } else {
                    thick(&lines[3]).min(3.0) / 2.0
                };
                p[3] += side;
                p[1] -= side;
                let _ = write!(out, "table.cell(x: {}, y: {y}", c.x);
                if c.span > 1 {
                    let _ = write!(out, ", colspan: {}", c.span);
                }
                if tall > 1 {
                    let _ = write!(out, ", rowspan: {tall}");
                }
                if r.whole || env.solid {
                    out.push_str(", breakable: false");
                }
                if let Some(f) = fill.as_deref().and_then(rgb) {
                    let _ = write!(out, ", fill: {f}");
                }
                let strokes: Vec<String> = ["top", "right", "bottom", "left"]
                    .iter()
                    .zip(&lines)
                    .filter_map(|(n, l)| Some(format!("{n}: {}", edge(l.as_ref()?.as_ref()?))))
                    .collect();
                if !strokes.is_empty() {
                    let _ = write!(out, ", stroke: ({})", strokes.join(", "));
                }
                let v = match valign.as_deref() {
                    Some("center") => "horizon",
                    Some("bottom") => "bottom",
                    _ => "top",
                };
                let _ = write!(
                    out,
                    ", align: {v}, inset: (top: {}, right: {}, bottom: {}, left: {}))[",
                    pt(p[0]),
                    pt(p[1]),
                    pt(p[2]),
                    pt(p[3])
                );
                let total: f64 = widths[c.x..c.x + c.span].iter().sum();
                inner.width = (total - p[1] - p[3]).max(6.0);
                let mut nodes = vec![];
                flatten(c.node, &mut nodes);
                // Hücre bir paragrafla bitmek zorundadır; iç tablodan sonraki boş olanı gösterilmez.
                if let [.., t, last] = nodes.as_slice() {
                    let bare = last.local() == "p"
                        && last
                            .children()
                            .all(|c| !c.is_element() || c.local() == "pPr");
                    if t.local() == "tbl" && bare {
                        nodes.pop();
                    }
                }
                // "İşareti gizle": boş hücre satırı yükseltmez.
                let hidden = c.node.kid("tcPr").and_then(|p| p.flag("hideMark")) == Some(true);
                if blank || hidden && nodes.iter().all(|n| super::body::bare(*n)) {
                    nodes.clear();
                }
                let (before, after) = near.remove(&(y, c.x)).unwrap_or_default();
                let mut g = Gap::cell_after(before);
                let mut code = self.blocks(&nodes, &inner, &mut g, false)?;
                let end = g.cell_end(after.as_deref());
                if end > 0.0 && self.open_document && env.depth == 0 {
                    // LibreOffice, son paragrafının alt aralığı sayfaya sığmayan satırı sonraki
                    // sayfada boş bir yazı satırıyla sürdürür.
                    let _ = write!(
                        code,
                        "#block(width: 100%, height: {}, above: 0pt, below: 0pt, breakable: false, outset: (top: {}))",
                        pt(end),
                        pt(8e6 + g.line)
                    );
                } else if end > 0.0 {
                    let _ = write!(code, "#v({})", pt(end));
                }
                if let Some(h) = strut.take_if(|_| held && tall == 1) {
                    let room = if self.old_tables { rule } else { p[0] + p[2] };
                    least = Some((h + room).max(least.unwrap_or(0.0)));
                }
                match strut.take_if(|_| tall == 1) {
                    // Sıfır genişlikli sütun satırın en az yüksekliğini tutar.
                    Some(h) => {
                        // Yazılı yükseklik üst kenarlığı kapsamaz; 2013 kipinde hücre boşluklarını
                        // da kapsamaz.
                        let h = if self.old_tables {
                            (h - p[0] - p[2] + rule).max(0.0)
                        } else {
                            h
                        };
                        let strut = held_height(h, env);
                        let strut = &strut[1..];
                        let _ = write!(
                            out,
                            "#grid(columns: (0pt, 1fr), align: {v}, {strut}, [{code}])"
                        );
                    }
                    None => match fixed_height(&rows[y..y + tall]) {
                        // Boyu kesin olan satırın yazısı satırın kenarında kesilir; yüzen resim kesilmez.
                        Some(h) if !code.trim().is_empty() => {
                            self.cuts = true;
                            let _ = write!(
                                out,
                                "#cut({}, ({}))[{code}]",
                                pt((h - p[0] - p[2]).max(0.0)),
                                ["top", "right", "bottom", "left"]
                                    .iter()
                                    .zip(p)
                                    .map(|(side, v)| format!("{side}: {}", pt(v)))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            );
                        }
                        _ => out.push_str(&code),
                    },
                }
                out.push_str("],\n");
            }
            if let Some(h) = least {
                let _ = writeln!(
                    out,
                    "table.cell(x: {count}, y: {y}, inset: 0pt, stroke: none)[{}],",
                    held_height(h, env)
                );
            }
        }
        out.push(')');
        if !frame.is_empty() {
            out.push(')');
        }
        let table = std::mem::replace(out, home);
        let table = match pr.and_then(|p| p.attr("pfWhole")) {
            Some(_) if env.depth == 0 => whole_if_it_fits(&table),
            _ if hold == Hold::IfItFits => whole_if_it_fits(&table),
            _ => table,
        };
        if let Some((f, from, y, wide)) = wrap {
            let anchor = f.attr("horzAnchor");
            let across = env.in_columns() && matches!(anchor, Some("page" | "margin"));
            let (start, room) = match anchor {
                Some("page") => (-env.left_margin, env.page.0),
                Some("margin") if across => (0.0, env.page.0 - env.margins[1] - env.margins[3]),
                _ => (0.0, env.width),
            };
            let x = match align {
                "center" => start + (room - total) / 2.0,
                "right" => start + room - total,
                _ => indent,
            };
            let side = |k: &str, d: f64| twips(f.attr(k)).unwrap_or(d).clamp(0.0, 72.0);
            let (l, r) = (side("leftFromText", 0.0), side("rightFromText", 0.0));
            let (t, b) = (side("topFromText", 0.0), side("bottomFromText", 0.0));
            if env.banner {
                // Yazılmamış dayanak yazı alanının tepesidir.
                let near = f.attr("vertAnchor") == Some("text");
                let y = if near {
                    y + gap.below()
                } else {
                    y + env.margins[0]
                };
                let body = format!("block(width: {}, {table})", pt(total));
                let _ = writeln!(
                    out,
                    "#block(width: 100%, height: 0pt, above: 0pt, below: 0pt)[{}]",
                    super::picture::place(x, y, near, &body)
                );
                return Ok(());
            }
            self.wrapped = true;
            self.pending.push(Wrap {
                from,
                x: x - l,
                y: y - t,
                alone: wide,
                exact: false,
                reach: self.open_document.then_some(0.0),
                splits: env.depth == 0,
                across,
                body: format!(
                    "pad(top: {}, right: {}, bottom: {}, left: {}, block(width: {}, {table}))",
                    pt(t),
                    pt(r),
                    pt(b),
                    pt(l),
                    pt(total)
                ),
            });
            return Ok(());
        }
        self.flush(gap, out);
        if self.wrapped {
            // Akıştaki tablo, yanından yazı akan nesnelerin altına iner.
            let _ = writeln!(
                out,
                "#place(left, dx: {}, clearance: 4000000pt, box(width: {}, height: 1pt))",
                pt(indent),
                pt(total)
            );
        }
        // İç tabloyu hizalamak için ayrı kaplar açılmaz (iç içelik sınırı).
        let shift = match align {
            "center" => (env.width - total) / 2.0,
            "right" => env.width - total,
            _ => indent,
        };
        if env.depth > 0 && shift > -0.01 {
            let table = if shift < 0.01 {
                table
            } else {
                format!("pad(left: {}, {table})", pt(shift))
            };
            let _ = writeln!(out, "#v({})\n#set align(left)\n#{table}", pt(gap_before));
        } else {
            let _ = writeln!(
                out,
                "#block(above: {}, below: 0pt, width: 100%{keep})[#align({align}, pad(left: {}, {table}))]",
                pt(gap_before),
                pt(indent)
            );
        }
        *gap = Gap::after_table(rule_below, self.styles.normal.clone());
        Ok(())
    }

    /// Hücrenin ilk ve son paragrafının stilleri.
    fn edge_styles(&self, cell: Node) -> (Option<String>, Option<String>) {
        let mut nodes = vec![];
        flatten(cell, &mut nodes);
        let first = nodes.first().and_then(|n| match n.local() {
            "tbl" => n.find("p"),
            _ => Some(*n),
        });
        let last = nodes.last().filter(|n| n.local() == "p");
        (
            first.and_then(|p| self.kind_of(p)),
            last.and_then(|p| self.kind_of(*p)),
        )
    }

    /// "Aynı stilde aralık bırakma" hücre sınırlarını aşar: her hücrenin (satır, sütun) belge
    /// sırasında önündeki ve ardındaki paragrafın stili. Satırın sonunda "Normal" stilinde bir işaret
    /// vardır.
    fn neighbours(&self, rows: &[Row], before: Option<String>) -> Neighbours {
        let mut out = HashMap::new();
        let mut prev = before;
        for (y, r) in rows.iter().enumerate() {
            let edges: Vec<_> = r.cells.iter().map(|c| self.edge_styles(c.node)).collect();
            for (i, c) in r.cells.iter().enumerate() {
                let next = match edges.get(i + 1) {
                    Some((first, _)) => first.clone(),
                    None => self.styles.normal.clone(),
                };
                out.insert((y, c.x), (std::mem::take(&mut prev), next));
                prev.clone_from(&edges[i].1);
            }
            prev.clone_from(&self.styles.normal);
        }
        out
    }

    /// Birleşik hücrenin devamındaki boş paragraf da satırını yükseltir. Bütün hücreleri birleşik
    /// olan satır, birleşmenin başında da bir satır yazı kadardır.
    fn marks(&mut self, rows: &[Row], cells: &[Ready], rest: &[Ready]) -> Vec<(usize, f64)> {
        let mut out: Vec<(usize, f64)> = vec![];
        let merged = |y: usize| cells.iter().filter(|c| c.y == y).all(|c| c.tall > 1);
        let first = cells.iter().filter(|c| c.tall > 1 && merged(c.y));
        for c in rest.iter().chain(first).filter(|c| !rows[c.y].exact) {
            let mut nodes = vec![];
            flatten(c.cell.node, &mut nodes);
            let Some(p) = nodes.first().filter(|n| n.local() == "p") else {
                continue;
            };
            let tall = self.empty_line(*p, &c.env) + c.pad[0] + c.pad[2];
            match out.iter_mut().find(|(y, _)| *y == c.y) {
                Some((_, h)) => *h = h.max(tall),
                None => out.push((c.y, tall)),
            }
        }
        out
    }

    /// "Sonrakiyle birlikte tut" ile birbirine bağlanan satırlar: ilk satır ve satır sayısı; bir de
    /// tablonun bütün olarak bir arada durup durmadığı. Bağlı satırların bir sayfaya sığıp
    /// sığmadığına motor, yüksekliklerini ölçerek karar verir.
    fn chains(&mut self, rows: &[Row], widths: &[f64], env: &Env) -> (Vec<(usize, usize)>, Hold) {
        if env.depth > 0 || env.banner {
            return (vec![], Hold::No);
        }
        let keeps: Vec<bool> = rows
            .iter()
            .map(|r| {
                r.cells
                    .first()
                    .and_then(|c| c.node.kid("p"))
                    .is_some_and(|p| self.keeps_next(p))
            })
            .collect();
        // Birleşik hücreler ve yinelenen başlık motorun kendi gruplarıyla çakışır.
        let plain = rows
            .iter()
            .all(|r| !r.header && r.cells.iter().all(|c| c.merge.is_none()));
        if !plain {
            if rows.len() < 2 || !keeps[..rows.len() - 1].iter().all(|k| *k) {
                return (vec![], Hold::No);
            }
            // Kabaca bilinen yükseklik sayfaya yakınsa motor ölçer; bölünebilen son satırın yalnız
            // başı sayılır.
            let last = rows.len() - 1;
            let tall: f64 = rows
                .iter()
                .enumerate()
                .map(|(i, r)| match guess(r, widths) {
                    t if i == last && !r.whole && !r.exact => t.min(40.0),
                    t => t,
                })
                .sum();
            let hold = match tall / env.page.1 {
                k if k < 0.4 => Hold::Whole,
                k if k < 2.0 => Hold::IfItFits,
                _ => Hold::No,
            };
            return (vec![], hold);
        }
        let mut out = vec![];
        let mut y = 0;
        while y < rows.len() {
            let n = keeps[y..].iter().take_while(|k| **k).count();
            let n = (n + 1).min(rows.len() - y);
            if n > 1 {
                // Sayfadan uzun zincirin yalnız ilk sayfası bir aradadır.
                out.push((y, n.min(LONGEST_CHAIN)));
            }
            y += n;
        }
        (out, Hold::No)
    }

    /// Satırın sayfada kalması gereken başı: hücrelerindeki ilk paragrafın iki satırı.
    fn start_of(&mut self, r: &Row, env: &Env) -> f64 {
        let first = r.cells.iter().filter_map(|c| c.node.find("p"));
        let tall = first.map(|p| 2.0 * self.empty_line(p, env));
        tall.fold(0.0, f64::max).max(r.height.unwrap_or(0.0))
    }

    /// Sütun genişlikleri. Word'ün kaydettiği ızgara onun kendi hesabının sonucudur ve bizimkinden
    /// kesindir; başka programın yazdığı ya da içeriğine uymayan ızgara yeniden hesaplanır.
    fn widths(
        &mut self,
        t: Node,
        rows: &[Row],
        cells: &[Ready],
        count: usize,
        shape: &Shape,
        env: &Env,
    ) -> Vec<f64> {
        let pr = t.kid("tblPr");
        let mut grid: Vec<f64> = t
            .kid("tblGrid")
            .iter()
            .flat_map(|g| g.kids("gridCol"))
            .map(|c| twips(c.attr("w")).unwrap_or(0.0).max(0.0))
            .take(count)
            .collect();
        grid.resize(count, 0.0);
        let total: f64 = grid.iter().sum();
        let complete = grid.iter().all(|v| *v > 0.0);
        let fixed = pr
            .and_then(|p| p.kid("tblLayout"))
            .and_then(|l| l.attr("type"))
            == Some("fixed");
        // Eski kipte hizalanan yazıdır; tablo iki yandan birer hücre boşluğu taşar.
        let room = env.width
            + if self.old_tables && env.depth == 0 {
                let first = cells.first().map_or(shape.pad, |c| c.pad);
                first[1] + first[3]
            } else {
                0.0
            };
        let tw = pr.and_then(|p| p.kid("tblW"));
        // İki hücre boşluğundan dar yüzde genişlik sayılmaz.
        let share = tw
            .and_then(percent)
            .map(|k| k * room)
            .filter(|v| *v >= 10.8);
        let exact = tw
            .filter(|n| n.attr("type") == Some("dxa"))
            .and_then(|n| twips(n.attr("w")))
            .filter(|v| *v > 0.0);
        if fixed {
            return self.fixed(grid, rows, exact.or(share).unwrap_or(room));
        }
        let base = share
            .or(exact)
            .unwrap_or(if complete { total } else { room });
        let own: Vec<Option<f64>> = cells
            .iter()
            .map(|c| stated(c.cell.node, Some(base)))
            .collect();
        let scale = |w: f64| grid.iter().map(|v| v * w / total).collect::<Vec<_>>();
        let known = complete && self.from_word;
        // Bütün hücreler aynı genişlikleri yazıyor ve bunlar tablonunkini tutuyorsa Word onları kullanır;
        // kayıtlı ızgara eski kalmış olabilir.
        let agreed = exact.and_then(|w| agreed(cells, &own, count, w));
        let agreed = agreed.filter(|c| c.iter().zip(&grid).any(|(a, b)| (a - b).abs() > 0.5));
        if known {
            if let Some(w) = share {
                return scale(w);
            }
            if agreed.is_none() && exact.is_some_and(|w| (total - w).abs() <= w * 0.01) {
                return grid;
            }
        }
        let asks: Vec<Ask> = cells
            .iter()
            .zip(&own)
            .map(|(c, s)| Ask {
                x: c.cell.x,
                span: c.cell.span,
                want: self.want(c.cell.node, &c.env, c.pad),
                stated: *s,
            })
            .collect();
        let mut wants = columns(count, &asks);
        if let Some(g) = shape.gaps(cells, count) {
            for w in &mut wants {
                (w.min, w.max, w.floor) = (w.min + g.each, w.max + g.each, w.floor + g.each);
            }
        }
        let wants = wants;
        if known {
            let loose = if asks.iter().any(|a| a.want.rough) {
                0.15
            } else {
                0.02
            };
            if let Some(c) = agreed {
                let fits = c.iter().zip(&wants);
                if fits.clone().all(|(c, w)| w.min <= c * (1.0 + loose) + 0.05) {
                    return c;
                }
                if exact.is_some_and(|w| (total - w).abs() <= w * 0.01) {
                    return grid;
                }
            }
            let min: f64 = wants.iter().map(|w| w.min).sum();
            if exact.is_none() && total > room * 1.25 {
                // Kayıtlı ızgara başka bir sayfaya göre; Word sığdırır.
                if min <= room {
                    return scale(room);
                }
            } else if own.iter().any(Option::is_some) || exact.is_some() {
                if !stale(&grid, &asks, exact) {
                    return grid;
                }
            } else {
                let fits = grid.iter().zip(&wants).all(|(g, w)| {
                    w.min <= g * (1.0 + loose) + 0.05 && *g <= w.max * (1.0 + loose) + 7.5
                });
                if fits || total > room {
                    return grid;
                }
            }
        }
        let goal = match share.or(exact) {
            Some(w) => Goal::Exactly(w, room.max(w)),
            None => Goal::UpTo(room),
        };
        // İçeriğine göre dizilen sütundaki satır, yuvarlama yüzünden bölünmesin.
        distribute(&wants, goal)
            .into_iter()
            .map(|w| (w + 0.02).max(1.0))
            .collect()
    }

    /// Sabit düzenli tablo ızgarasını olduğu gibi kullanır; ızgarası eksikse hücre genişlikleri.
    fn fixed(&self, mut w: Vec<f64>, rows: &[Row], room: f64) -> Vec<f64> {
        for r in rows {
            for c in r.cells.iter().filter(|c| c.span == 1) {
                if w[c.x] <= 0.0 {
                    w[c.x] = stated(c.node, Some(room)).unwrap_or(0.0);
                }
            }
        }
        let known: f64 = w.iter().sum();
        let missing = w.iter().filter(|v| **v <= 0.0).count();
        if missing > 0 {
            let each = ((room - known) / missing as f64).max(room / w.len() as f64 / 2.0);
            for v in w.iter_mut().filter(|v| **v <= 0.0) {
                *v = each;
            }
        }
        w.into_iter().map(|v| v.max(1.0)).collect()
    }
}

/// Bütün satırlarda aynı olan ve toplamı tablonun yazılı genişliğini tutan hücre genişlikleri.
fn agreed(cells: &[Ready], own: &[Option<f64>], count: usize, room: f64) -> Option<Vec<f64>> {
    let mut out = vec![None::<f64>; count];
    for (c, w) in cells.iter().zip(own).filter(|(c, _)| c.cell.span == 1) {
        let w = (*w)?;
        let slot = out.get_mut(c.cell.x)?;
        if slot.is_some_and(|v| (v - w).abs() > 0.6) {
            return None;
        }
        *slot = Some(w);
    }
    let out: Vec<f64> = out.into_iter().collect::<Option<_>>()?;
    let sum = |from: usize, n: usize| out[from..from + n].iter().sum::<f64>();
    let spans = cells.iter().zip(own).filter(|(c, _)| c.cell.span > 1);
    for (c, w) in spans {
        if ((*w)? - sum(c.cell.x, c.cell.span)).abs() > 1.5 {
            return None;
        }
    }
    ((sum(0, count) - room).abs() <= room * 0.01).then_some(out)
}

/// Hücrelerde yazan genişlikler ızgarayla çelişiyor: tablonun yazılı genişliğini ızgara değil
/// hücreler tutuyor ya da ızgara, içerik zorlamadığı hâlde yazılı genişliği beşte birden çok aşıyor.
fn stale(grid: &[f64], asks: &[Ask], exact: Option<f64>) -> bool {
    let mut own = vec![0f64; grid.len()];
    for a in asks.iter().filter(|a| a.span == 1) {
        own[a.x] = own[a.x].max(a.stated.unwrap_or(0.0));
    }
    if own.iter().any(|v| *v <= 0.0) {
        return false;
    }
    let near = |a: f64, b: f64| (a - b).abs() <= b * 0.02;
    if let Some(w) = exact {
        return near(own.iter().sum(), w) && !near(grid.iter().sum(), w);
    }
    (0..grid.len()).any(|x| {
        let need = asks.iter().filter(|a| a.span == 1 && a.x == x);
        let min = need.map(|a| a.want.min).fold(0.0, f64::max);
        grid[x] > own[x] * 1.2 && min <= own[x]
    })
}

/// İç içe tablonun istediği genişlik.
pub(crate) fn want(w: &mut Writer, t: Node, env: &Env) -> Want {
    if env.depth >= w.deepest {
        return w.content_want(&paragraphs(t), env);
    }
    let rows = read_rows(t);
    let count = column_count(&rows);
    if count == 0 || count > MAX_COLUMNS {
        return Want::default();
    }
    let shape = Shape::read(t, w.styles);
    let (cells, _) = ready(&rows, count, &shape, env, !w.open_document);
    let pr = t.kid("tblPr");
    let line = thick(&shape.borders.left).max(thick(&shape.borders.right));
    let exact = pr
        .and_then(|p| p.kid("tblW"))
        .filter(|n| n.attr("type") == Some("dxa"))
        .and_then(|n| twips(n.attr("w")))
        .filter(|v| *v > 0.0);
    let asks: Vec<Ask> = cells
        .iter()
        .map(|c| Ask {
            x: c.cell.x,
            span: c.cell.span,
            want: w.want(c.cell.node, &c.env, c.pad),
            stated: stated(c.cell.node, exact),
        })
        .collect();
    let mut out = Want::default();
    for c in columns(count, &asks) {
        out.min += c.min;
        out.max += c.max;
        out.floor += c.floor;
        out.rough |= c.rough;
    }
    if let Some(g) = shape.gaps(&cells, count) {
        let gaps = g.each * count as f64;
        (out.min, out.max, out.floor) = (out.min + gaps, out.max + gaps, out.floor + gaps);
    }
    if let Some(v) = exact {
        out.min = out.min.max(v);
        out.max = out.min;
    }
    out.min += line;
    out.max += line;
    out
}

/// ODT'nin "sayfalara bölünmesin" denmiş tablosu; sayfadan uzunsa yine bölünür.
fn whole_if_it_fits(table: &str) -> String {
    format!(
        "layout(size => {{ let t = {table}; let tall = measure(t, width: size.width).height; if tall < size.height {{ block(breakable: false, t) }} else {{ t }} }})"
    )
}

/// Hepsinin boyu kesin olan satırların toplam yüksekliği.
fn fixed_height(rows: &[Row]) -> Option<f64> {
    rows.iter().map(|r| r.height.filter(|_| r.exact)).sum()
}

/// Satırın en az yüksekliğini tutan genişliksiz kap. Sayfadan yüksek satır, çizgileriyle birlikte
/// sayfa kadardır.
fn held_height(h: f64, env: &Env) -> String {
    if h > env.page.1 * 0.4 {
        format!(
            "#layout(s => block(height: calc.min({}, s.height - 1pt), breakable: false))",
            pt(h)
        )
    } else {
        format!("#block(height: {}, breakable: false)", pt(h))
    }
}

/// Tablonun bütün hücrelerindeki paragraflar, sırayla; içteki tablolarınkiler de. Metin
/// kutularınınkiler kendi paragrafıyla yazılır.
fn paragraphs<'a>(t: Node<'a, 'a>) -> Vec<Node<'a, 'a>> {
    let own = |p: &Node| {
        let above = p.ancestors().skip(1).take_while(|a| *a != t);
        !above.into_iter().any(|a| match a.local() {
            "p" | "del" | "moveFrom" => true,
            "tr" => deleted(a),
            _ => false,
        })
    };
    t.descendants()
        .filter(|n| n.is_element() && n.local() == "p")
        .filter(own)
        .collect()
}

/// Değişiklik izlemeyle silinmiş satır.
pub(super) fn deleted(row: Node) -> bool {
    row.kid("trPr").is_some_and(|p| p.kid("del").is_some())
}

/// Satırın kabaca yüksekliği: en uzun hücresinin yazısından.
fn guess(r: &Row, widths: &[f64]) -> f64 {
    let tall = r.cells.iter().map(|c| guess_cell(c, widths));
    tall.fold(r.height.unwrap_or(0.0), f64::max)
}

fn guess_cell(c: &Cell, widths: &[f64]) -> f64 {
    let width: f64 = widths[c.x..c.x + c.span].iter().sum();
    let lines: f64 = c
        .node
        .descendants()
        .filter(|n| n.is_element() && n.local() == "p")
        .map(|p| {
            let text = p
                .descendants()
                .filter(|n| n.is_element() && n.local() == "t");
            let chars: usize = text.filter_map(|t| t.text()).map(str::len).sum();
            (chars as f64 * 5.2 / (width - 10.0).max(20.0))
                .ceil()
                .max(1.0)
        })
        .sum();
    lines * 14.0
}

struct Ready<'r, 'a> {
    cell: &'r Cell<'a>,
    y: usize,
    tall: usize,
    /// Üst, sağ, alt, sol.
    lines: [Side; 4],
    fill: Option<String>,
    valign: Option<String>,
    env: Env<'r>,
    pad: [f64; 4],
    /// Başlık sınırında ikiye ayrılan birleşmenin yazısız alt parçası.
    blank: bool,
}

/// Yinelenen başlığın satır sayısı ve başlıktan aşağı süren birleşmelerin sınırda ikiye ayrılıp
/// ayrılmayacağı. Motor böyle birleşmeyi kabul etmez. Word yalnız işaretli satırları yineler; o
/// yüzden yazısı başlığa sığan birleşme ayrılır. Sığmıyorsa ya da tablo zaten bir sayfalıksa başlık
/// birleşmenin sonuna uzar; birleşme uzun sürüyorsa yinelenmez.
fn heads(rows: &[Row], cells: &[Ready], widths: &[f64], env: &Env) -> (usize, bool) {
    const FAR: usize = 3;
    let marked = rows.iter().take_while(|r| r.header).count();
    if marked == rows.len() {
        return (0, false);
    }
    let over = |heads: usize| {
        cells
            .iter()
            .filter(move |c| c.y < heads && c.y + c.tall > heads)
    };
    let mut reach = marked;
    while let Some(end) = over(reach).map(|c| c.y + c.tall).max() {
        reach = end;
    }
    if reach == marked {
        return (marked, false);
    }
    let room = |c: &Ready| -> f64 {
        let own = |y: usize| {
            let whole = cells.iter().filter(|d| d.y == y && d.y + d.tall <= marked);
            let tall = whole.map(|d| guess_cell(d.cell, widths));
            tall.fold(rows[y].height.unwrap_or(14.0), f64::max)
        };
        (c.y..marked).map(own).sum()
    };
    let fits = over(marked).all(|c| guess_cell(c.cell, widths) <= room(c));
    let near = reach < rows.len() && reach <= marked + FAR;
    let long = rows.iter().map(|r| guess(r, widths)).sum::<f64>() > env.page.1;
    match (fits, near) {
        (true, _) if long || !near => (marked, true),
        (_, true) => (reach, false),
        _ => (0, false),
    }
}

/// `heads` satırlık başlıktan aşağı süren birleşmeler ikiye ayrılır; yazı üst parçada kalır, arada
/// çizgi olmaz.
fn split_at<'r, 'a>(
    heads: usize,
    cells: Vec<Ready<'r, 'a>>,
    rows: &'r [Row<'a>],
) -> Vec<Ready<'r, 'a>> {
    let mut out = Vec::with_capacity(cells.len() + 4);
    for mut c in cells {
        let end = c.y + c.tall;
        let below = rows[heads].cells.iter().find(|d| d.x == c.cell.x);
        if let Some(cell) = below.filter(|_| c.y < heads && end > heads) {
            let [_, right, bottom, left] = c.lines.clone();
            out.push(Ready {
                cell,
                y: heads,
                tall: end - heads,
                lines: [None, right, bottom, left],
                fill: c.fill.clone(),
                valign: None,
                env: c.env.clone(),
                pad: c.pad,
                blank: true,
            });
            c.tall = heads - c.y;
            c.lines[2] = None;
        }
        out.push(c);
    }
    out.sort_by_key(|c| (c.y, c.cell.x));
    out
}

/// İki hücrenin ortak kenarında Word gibi kalın olan çizilir.
fn settle(cells: &mut [Ready]) {
    let at: HashMap<(usize, usize), usize> = cells
        .iter()
        .enumerate()
        .flat_map(|(i, c)| {
            (c.y..c.y + c.tall)
                .flat_map(move |y| (c.cell.x..c.cell.x + c.cell.span).map(move |x| ((y, x), i)))
        })
        .collect();
    for i in 0..cells.len() {
        let c = &cells[i];
        let below = (c.y + c.tall, c.cell.x);
        let beside = (c.y, c.cell.x + c.cell.span);
        for (key, mine, theirs) in [(below, 2, 0), (beside, 1, 3)] {
            let Some(&j) = at.get(&key).filter(|j| **j != i) else {
                continue;
            };
            let (a, b) = (cells[i].lines[mine].clone(), cells[j].lines[theirs].clone());
            let win = if thick(&a) > thick(&b) { a } else { b };
            // Farklı genişlikteki hücrelerde çizgi komşunun ötesine uzamasın.
            let (p, q) = (cells[i].cell, cells[j].cell);
            let same = if mine == 2 {
                (p.x, p.span) == (q.x, q.span)
            } else {
                (cells[i].y, cells[i].tall) == (cells[j].y, cells[j].tall)
            };
            if same {
                cells[i].lines[mine] = win.clone();
                cells[j].lines[theirs] = win;
            }
        }
    }
}

/// Üst, sağ, alt, sol.
fn pick(e: &Edges, at: &At) -> [Side; 4] {
    let or = |outer: bool, a: &Side, b: &Side| if outer { a.clone() } else { b.clone() };
    [
        or(at.top, &e.top, &e.inside_h),
        or(at.right, &e.right, &e.inside_v),
        or(at.bottom, &e.bottom, &e.inside_h),
        or(at.left, &e.left, &e.inside_v),
    ]
}

pub(crate) fn read_rows<'a>(t: Node<'a, 'a>) -> Vec<Row<'a>> {
    let mut rows = vec![];
    collect(t, "tr", &mut rows);
    let mut rows: Vec<Row> = rows
        .into_iter()
        .filter(|r| !deleted(*r))
        .map(|r| {
            let pr = r.kid("trPr");
            let skip = |k: &str| {
                pr.and_then(|p| p.val(k)?.parse::<usize>().ok())
                    .unwrap_or(0)
                    .min(MAX_COLUMNS)
            };
            let mut x = skip("gridBefore");
            let mut cells = vec![];
            let mut nodes = vec![];
            collect(r, "tc", &mut nodes);
            for c in nodes {
                let tc = c.kid("tcPr");
                let span = tc
                    .and_then(|p| p.val("gridSpan")?.parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, MAX_COLUMNS);
                cells.push(Cell {
                    node: c,
                    x,
                    span,
                    merge: tc
                        .and_then(|p| p.kid("vMerge"))
                        .map(|m| m.attr("val") == Some("restart")),
                });
                x += span;
            }
            let h = pr.and_then(|p| p.kid("trHeight"));
            Row {
                cells,
                height: twips(h.and_then(|h| h.attr("val"))).filter(|h| *h > 0.0),
                exact: h.and_then(|h| h.attr("hRule")) == Some("exact"),
                header: pr.and_then(|p| p.flag("tblHeader")).unwrap_or(false),
                whole: pr.and_then(|p| p.flag("cantSplit")).unwrap_or(false),
            }
        })
        .collect();
    // Başı yazılmamış birleşmede yazısı olan her hücre bir baştır; yoksa yazı kaybolurdu.
    let mut above: Vec<(usize, bool)> = vec![];
    for r in &mut rows {
        for c in r.cells.iter_mut().filter(|c| c.merge == Some(false)) {
            let known = above
                .iter()
                .find(|(x, _)| *x == c.x)
                .map(|(_, known)| *known);
            if known.is_none() || known == Some(false) && super::body::has_content(c.node) {
                c.merge = Some(true);
            }
        }
        let known = |x: usize| above.contains(&(x, true));
        let merged = r.cells.iter().filter(|c| c.merge.is_some());
        above = merged
            .map(|c| {
                let mark = c.node.kid("tcPr").and_then(|p| p.kid("vMerge"));
                let start = mark.and_then(|m| m.attr("val")) == Some("restart");
                (c.x, start || known(c.x))
            })
            .collect();
    }
    rows
}

/// Satır ve hücreler içerik denetiminin içinde de olabilir.
fn collect<'a>(n: Node<'a, 'a>, name: &str, out: &mut Vec<Node<'a, 'a>>) {
    let mut open = vec![n.children()];
    while let Some(next) = open.last_mut().map(Iterator::next) {
        match next {
            None => {
                open.pop();
            }
            Some(c) if c.is_element() && c.local() == name => out.push(c),
            Some(c) => {
                if matches!(
                    c.local(),
                    "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo"
                ) {
                    open.push(c.children());
                }
            }
        }
    }
}
