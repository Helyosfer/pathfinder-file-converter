//! Metin belgesindeki tablolar.

use std::fmt::Write as _;
use std::rc::Rc;

use roxmltree::Node;

use super::super::style::{Bag, Scope, Style};
use super::super::{percent, repeat, MAX_DEPTH};
use super::{page_number, Block, Break, Env, Par, Place, Writer};
use crate::drawing::MAX_SIDE;
use crate::xml::{real, NodeExt};
use crate::OfficeError;

/// Word motorunun sınırıyla aynı; yazısı olan fazlası belgeyi reddettirir.
const MAX_COLUMNS: usize = 128;
const MAX_ROWS: usize = 50_000;

/// Yinelenen boş satırlar tek satır sayılmaz ama sınırlanır.
const MAX_REPEAT: usize = 500;
/// Belgede yinelemeyle çoğaltılan en çok hücre: küçük bir dosya belleği doldurmasın.
const MAX_COPIES: usize = 20_000;

struct Row<'a> {
    node: Node<'a, 'a>,
    header: bool,
}

struct Cell<'a> {
    node: Node<'a, 'a>,
    x: usize,
    span: usize,
    tall: usize,
}

fn rows<'a>(n: Node<'a, 'a>, header: bool, out: &mut Vec<Row<'a>>, soft: &mut usize) {
    for c in n.children().filter(Node::is_element) {
        match c.local() {
            "table-row" => {
                let bare = !c.descendants().any(|d| matches!(d.local(), "p" | "h"));
                let max = if bare { MAX_REPEAT } else { MAX_ROWS + 1 };
                for _ in 0..repeat(c, "number-rows-repeated", max) {
                    // Bir fazlası, sığmadığını bildirir.
                    if out.len() <= MAX_ROWS {
                        out.push(Row { node: c, header });
                    }
                }
            }
            "table-header-rows" => rows(c, true, out, soft),
            "table-rows" | "table-row-group" => rows(c, header, out, soft),
            "soft-page-break" => *soft += 1,
            _ => {}
        }
    }
}

fn columns<'a>(n: Node<'a, 'a>, out: &mut Vec<Option<&'a str>>) {
    for c in n.children().filter(Node::is_element) {
        match c.local() {
            "table-column" => {
                for _ in 0..repeat(c, "number-columns-repeated", MAX_COLUMNS) {
                    if out.len() < MAX_COLUMNS {
                        out.push(c.attr("style-name"));
                    }
                }
            }
            "table-header-columns" | "table-columns" | "table-column-group" => columns(c, out),
            _ => {}
        }
    }
}

/// Bir satırın hücrelerindeki üst ve alt boşluk ([`Writer::row_spaces`]).
#[derive(Clone, Copy, Debug)]
enum RowSpace {
    Shared { top: f64, bottom: f64 },
    Apart { last: bool },
}

/// Hücre yalnız iç tablosunu taşıyor: bölünmüş hücre.
fn sub_table(n: Node) -> bool {
    n.kids("table")
        .any(|t| t.attr("is-sub-table") == Some("true"))
}

impl<'a> Writer<'a> {
    pub(super) fn table(
        &mut self,
        t: Node<'a, 'a>,
        env: &mut Env<'a>,
        out: &mut Vec<Block<'a>>,
        depth: usize,
    ) -> Result<(), OfficeError> {
        if depth > MAX_DEPTH {
            return Err(OfficeError::Decode);
        }
        self.opens = false;
        let style = self
            .st
            .resolve("table", t.attr("style-name").unwrap_or(""), env.scope);
        let brk = self.starts_page(
            &style.own,
            style.master,
            page_number(style.own.get("page-number")),
            env,
            out,
        )?;
        self.lost_picture(&style);
        // Sayfaya tutturulmuş çizim, tablo bitince değil bu sayfada yerini alır.
        let drawings = self.page_drawings(env);
        if !drawings.is_empty() {
            let mut p = Par::spacer(1.0);
            for d in drawings {
                p.body += &self.drawing(d, env, None)?;
            }
            out.push(Block::Par(p));
        }
        if brk == Break::Column {
            let mut p = Par::spacer(1.0);
            p.body.push_str("<w:r><w:br w:type=\"column\"/></w:r>");
            out.push(Block::Par(p));
        }
        let own = &style.own;
        let mut names = vec![];
        columns(t, &mut names);
        let mut list = vec![];
        let mut soft = 0;
        rows(t, false, &mut list, &mut soft);
        for _ in 0..soft {
            self.page_break();
        }
        if list.len() > MAX_ROWS {
            return Err(OfficeError::TooLarge);
        }

        // Hücreler: örtülü olanlar atlanır, birleşmeler satır satır izlenir.
        let mut grid: Vec<Vec<Cell>> = vec![];
        let mut open = [0usize; MAX_COLUMNS];
        let mut starts = [false; MAX_COLUMNS];
        let mut count = names.len();
        let mut last: Option<Node> = None;
        for r in &list {
            let mut line = vec![];
            let mut x = 0;
            let again = last.replace(r.node) == Some(r.node);
            for c in r.node.children().filter(Node::is_element) {
                let n = repeat(c, "number-columns-repeated", MAX_COLUMNS + 1);
                match c.local() {
                    "table-cell" => {
                        let span = repeat(c, "number-columns-spanned", MAX_COLUMNS);
                        let tall = repeat(c, "number-rows-spanned", MAX_ROWS);
                        for i in 0..n {
                            if x + span <= MAX_COLUMNS {
                                line.push(Cell {
                                    node: c,
                                    x,
                                    span,
                                    tall,
                                });
                                self.copies += usize::from(again || i > 0);
                            } else if c.has_children() {
                                // Yazısı olan sütun sessizce atılmaz.
                                return Err(OfficeError::TooLarge);
                            }
                            // Birleşmenin örttüğü sütunlar ayrıca `covered-table-cell` yazılır.
                            x += 1;
                        }
                    }
                    "covered-table-cell" => x += n,
                    _ => {}
                }
            }
            count = count.max(line.last().map_or(0, |c| c.x + c.span));
            grid.push(line);
            if self.copies > MAX_COPIES {
                return Err(OfficeError::TooLarge);
            }
        }
        if count == 0 || grid.is_empty() {
            return Ok(());
        }
        // Yinelenen başlık, içinden aşağı süren birleşmeyi de kapsar; tablo başlıktan ibaretse
        // yineleme yoktur.
        let mut heads = list.iter().take_while(|r| r.header).count();
        let mut y = 0;
        while y < heads {
            let reach = grid[y].iter().map(|c| y + c.tall).max().unwrap_or(0);
            heads = heads.max(reach.min(grid.len()));
            y += 1;
        }
        for (y, r) in list.iter_mut().enumerate() {
            r.header = y < heads && heads < grid.len();
        }
        let apart = own.is("border-model", "separating");
        let spaces = self.row_spaces(&grid, apart, env.scope);
        let mut widths = self.widths(&names, count, own, env);
        // Sağdan sola tabloda ilk sütun sağdadır; hücrelerin sol ve sağı da yer değiştirir.
        let rtl = super::from_right(own.get("writing-mode"), env.rtl);
        if rtl {
            widths.reverse();
            for line in &mut grid {
                for c in line.iter_mut() {
                    c.x = count.saturating_sub(c.x + c.span);
                }
                line.sort_by_key(|c| c.x);
            }
        }
        let total: f64 = widths.iter().sum();
        let [mt, _, mb, ml] = own.sides("margin");
        let gap = std::mem::take(&mut self.gap);
        let above = if self.set.add_spacing {
            mt + gap
        } else {
            mt.max(gap)
        };
        let top = out.is_empty() || brk.page();
        if above > 0.0 && (self.set.top_space || !top) {
            super::space_after(out, above, self.set.add_spacing);
        }

        let align = own.get("align").unwrap_or("margins");
        let mut xml = String::from(if own.is("may-break-between-rows", "false") {
            "<w:tbl><w:tblPr pfWhole=\"1\">"
        } else {
            "<w:tbl><w:tblPr>"
        });
        let _ = write!(
            xml,
            "<w:tblW w:w=\"{:.1}\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/>",
            total * 20.0
        );
        match align {
            "center" => xml.push_str("<w:jc w:val=\"center\"/>"),
            "right" => xml.push_str("<w:jc w:val=\"right\"/>"),
            _ => {
                let _ = write!(
                    xml,
                    "<w:tblInd w:w=\"{:.1}\" w:type=\"dxa\"/>",
                    (ml + env.shift[0]) * 20.0
                );
            }
        }
        xml.push_str("<w:tblCellMar><w:top w:w=\"0\"/><w:left w:w=\"0\"/><w:bottom w:w=\"0\"/><w:right w:w=\"0\"/></w:tblCellMar></w:tblPr><w:tblGrid>");
        for w in &widths {
            let _ = write!(xml, "<w:gridCol w:w=\"{:.1}\"/>", w * 20.0);
        }
        xml.push_str("</w:tblGrid>");

        let together = own.is("keep-with-next", "always");
        let mut page = brk == Break::Page;
        for (y, (r, line)) in list.iter().zip(&grid).enumerate() {
            let rs = self.st.resolve(
                "table-row",
                r.node.attr("style-name").unwrap_or(""),
                env.scope,
            );
            // En az yükseklik üst kenarlığı kapsar; ayara göre üstüne kenarlık ve iç boşluk eklenir.
            let more = if self.set.bare_rows {
                line.iter()
                    .map(|c| {
                        let n = c.node.attr("style-name").unwrap_or("");
                        let s = self.st.resolve("table-cell", n, env.scope);
                        let pad = s.own.sides("padding");
                        let rule = s.own.borders()[0].as_ref().map_or(0.0, |b| b.width);
                        pad[0] + pad[2] + rule
                    })
                    .fold(0.0, f64::max)
            } else {
                0.0
            };
            xml.push_str("<w:tr><w:trPr>");
            if let Some(h) = rs.own.len("row-height") {
                let _ = write!(
                    xml,
                    "<w:trHeight w:val=\"{:.1}\" w:hRule=\"exact\"/>",
                    h.max(1.0) * 20.0
                );
            } else if let Some(h) = rs.own.len("min-row-height") {
                let _ = write!(
                    xml,
                    "<w:trHeight w:val=\"{:.1}\" w:hRule=\"atLeast\"/>",
                    (h + more).max(0.0) * 20.0
                );
            }
            if rs.own.is("keep-together", "always") {
                xml.push_str("<w:cantSplit/>");
            }
            if r.header {
                xml.push_str("<w:tblHeader/>");
            }
            xml.push_str("</w:trPr>");
            let mut x = 0;
            let mut cells = line.iter().peekable();
            while x < count {
                if open[x] > 0 {
                    // Yukarıdan süren birleşme.
                    let from = x;
                    while x < count && open[x] > 0 && (x == from || !starts[x]) {
                        open[x] -= 1;
                        x += 1;
                    }
                    let _ = write!(
                        xml,
                        "<w:tc><w:tcPr><w:gridSpan w:val=\"{}\"/><w:vMerge/></w:tcPr><w:p/></w:tc>",
                        x - from
                    );
                    continue;
                }
                while cells.next_if(|c| c.x < x).is_some() {}
                let Some(c) = cells.next_if(|c| c.x == x) else {
                    xml.push_str("<w:tc><w:tcPr/><w:p/></w:tc>");
                    x += 1;
                    continue;
                };
                // Üstteki birleşmeyle çakışan genişlik (bozuk dosya) kesilir.
                let free = open[x..count].iter().take_while(|o| **o == 0).count();
                let span = c.span.min(free).max(1);
                let tall = c.tall.min(grid.len() - y);
                if tall > 1 {
                    for (i, o) in open[x..x + span].iter_mut().enumerate() {
                        *o = tall - 1;
                        starts[x + i] = i == 0;
                    }
                }
                let wide: f64 = widths[x..x + span].iter().sum();
                let first = x == 0;
                let keep = first && together;
                self.cell(
                    c.node,
                    (span, tall),
                    wide,
                    (&style, &rs),
                    spaces[y],
                    (std::mem::take(&mut page), keep),
                    rtl,
                    env,
                    &mut xml,
                    depth,
                )?;
                x += span;
            }
            xml.push_str("</w:tr>");
        }
        xml.push_str("</w:tbl>");
        out.push(Block::Table(xml));
        self.gap = mb.max(0.0);
        Ok(())
    }

    /// Satırların üst boşluğu (kenarlıkla) ve alt boşluğu. Kenarlıklar ortaksa LibreOffice bunları
    /// satırın bütün hücrelerinde eşitler ve üst satırın alt çizgisini de sayar; ayrıysa her hücre
    /// kendininkini kullanır (`None`).
    fn row_spaces(&self, grid: &[Vec<Cell<'a>>], apart: bool, scope: Scope) -> Vec<RowSpace> {
        let mut out = vec![];
        // Satırda biten hücrelerin alt çizgisi; birleşmiş hücre son satırında sayılır.
        let mut below = vec![0f64; grid.len()];
        for (y, line) in grid.iter().enumerate() {
            let (mut own, mut dist, mut bottom) = (0f64, 0f64, 0f64);
            for c in line {
                let name = c.node.attr("style-name").unwrap_or("");
                let s = self.st.resolve("table-cell", name, scope);
                if sub_table(c.node) {
                    continue;
                }
                let pad = s.own.sides("padding");
                let [top, _, end, _] = s.own.borders().map(|b| b.map_or(0.0, |b| b.width));
                own = own.max(top + pad[0]);
                dist = dist.max(pad[0]);
                bottom = bottom.max(pad[2]);
                let last = (y + c.tall - 1).min(grid.len() - 1);
                below[last] = below[last].max(end);
            }
            let above = if y > 0 { below[y - 1] } else { 0.0 };
            out.push(if apart {
                RowSpace::Apart {
                    last: y + 1 == grid.len(),
                }
            } else {
                RowSpace::Shared {
                    top: own.max(above + dist),
                    bottom,
                }
            });
        }
        out
    }

    /// Sütun genişlikleri, punto. Yazılı genişlikler oran sayılır; toplam, tablonun genişliğidir.
    fn widths(
        &self,
        names: &[Option<&'a str>],
        count: usize,
        own: &Bag<'a>,
        env: &Env<'a>,
    ) -> Vec<f64> {
        let mut abs = vec![0.0; count];
        let mut rel = vec![0.0; count];
        for (i, n) in names.iter().enumerate().take(count) {
            let s = self.st.resolve("table-column", n.unwrap_or(""), env.scope);
            abs[i] = s.own.len("column-width").unwrap_or(0.0).max(0.0);
            rel[i] = s
                .own
                .get("rel-column-width")
                .and_then(|v| real(v.trim_end_matches('*')))
                .unwrap_or(0.0)
                .max(0.0);
        }
        let [_, mr, _, ml] = own.sides("margin");
        let room = (env.width - env.shift[0] - env.shift[1]).max(12.0);
        let sum: f64 = abs.iter().sum();
        let stated = own.len("width").filter(|w| *w > 1.0);
        let total = match own.get("rel-width").and_then(percent) {
            Some(p) if p > 0.0 => room * p.min(1.5),
            _ if own.get("align").is_none_or(|a| a == "margins") => {
                // Kenarlar arasını dolduran tablo.
                let full = room - ml - mr;
                if full > 12.0 {
                    full
                } else {
                    stated.unwrap_or(room)
                }
            }
            _ => stated.unwrap_or(if sum > 0.0 { sum } else { room }),
        }
        .clamp(6.0, MAX_SIDE);
        let base = if abs.iter().all(|w| *w > 0.0) {
            abs
        } else if rel.iter().all(|w| *w > 0.0) {
            rel
        } else {
            // Genişliği yazılmamış sütunlar kalanı paylaşır.
            let known: f64 = abs.iter().sum();
            let missing = abs.iter().filter(|w| **w == 0.0).count() as f64;
            let each = ((total - known) / missing).max(total / count as f64 / 4.0);
            abs.iter()
                .map(|w| if *w > 0.0 { *w } else { each })
                .collect()
        };
        let sum: f64 = base.iter().sum();
        base.iter().map(|w| (w / sum * total).max(0.5)).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(
        &mut self,
        n: Node<'a, 'a>,
        (span, tall): (usize, usize),
        wide: f64,
        (table, row): (&Rc<Style<'a>>, &Rc<Style<'a>>),
        space: RowSpace,
        (page, keep): (bool, bool),
        rtl: bool,
        env: &Env<'a>,
        xml: &mut String,
        depth: usize,
    ) -> Result<(), OfficeError> {
        let s = self
            .st
            .resolve("table-cell", n.attr("style-name").unwrap_or(""), env.scope);
        self.lost_picture(&s);
        let mut pad = s.own.sides("padding");
        let mut lines = s.own.borders();
        if sub_table(n) {
            pad = [0.0; 4];
            lines = [None, None, None, None];
        } else {
            let rule = |i: usize| lines[i].as_ref().map_or(0.0, |b| b.width);
            match space {
                // Word motoru üst çizgiyi kendisi ekler.
                RowSpace::Shared { top, bottom } => {
                    pad[0] = (top - rule(0)).max(0.0);
                    pad[2] = bottom;
                }
                RowSpace::Apart { last: false } => pad[2] += rule(2),
                RowSpace::Apart { last: true } => {}
            }
        }
        if rtl {
            pad.swap(1, 3);
            lines.swap(1, 3);
        }
        xml.push_str("<w:tc><w:tcPr>");
        let _ = write!(
            xml,
            "<w:tcW w:w=\"{:.1}\" w:type=\"dxa\"/><w:gridSpan w:val=\"{span}\"/>",
            wide * 20.0
        );
        if tall > 1 {
            xml.push_str("<w:vMerge w:val=\"restart\"/>");
        }
        if lines.iter().any(Option::is_some) {
            xml.push_str("<w:tcBorders>");
            for (b, side) in lines.iter().zip(["top", "right", "bottom", "left"]) {
                if let Some(b) = b {
                    *xml += &b.word(side, 0.0);
                }
            }
            xml.push_str("</w:tcBorders>");
        }
        let fill = s
            .own
            .color("background-color")
            .or_else(|| row.own.color("background-color"))
            .or_else(|| table.own.color("background-color"));
        if let Some(c) = &fill {
            let _ = write!(xml, "<w:shd w:val=\"clear\" w:fill=\"{c}\"/>");
        }
        let _ = write!(
            xml,
            "<w:tcMar><w:top w:w=\"{:.1}\"/><w:left w:w=\"{:.1}\"/><w:bottom w:w=\"{:.1}\"/><w:right w:w=\"{:.1}\"/></w:tcMar>",
            pad[0] * 20.0,
            pad[3] * 20.0,
            pad[2] * 20.0,
            pad[1] * 20.0
        );
        match s.own.get("vertical-align") {
            Some("middle") => xml.push_str("<w:vAlign w:val=\"center\"/>"),
            Some("bottom") => xml.push_str("<w:vAlign w:val=\"bottom\"/>"),
            _ => {}
        }
        match s.own.get("writing-mode") {
            Some("bt-lr") => xml.push_str("<w:textDirection w:val=\"btLr\"/>"),
            Some("tb-rl" | "tb" | "tb-rl90") => {
                xml.push_str("<w:textDirection w:val=\"tbRl\"/>");
            }
            _ => {}
        }
        xml.push_str("</w:tcPr>");
        let inner = Env {
            place: Place::Cell,
            width: (wide - pad[1] - pad[3]).max(6.0),
            list: None,
            shift: [0.0; 2],
            rtl: super::from_right(s.own.get("writing-mode"), rtl),
            back: fill.or_else(|| env.back.clone()),
            ..env.clone()
        };
        let gap = std::mem::take(&mut self.gap);
        let mut blocks = vec![];
        self.blocks(n, &inner, &mut blocks, depth + 1)?;
        self.gap = gap;
        if let Some(Block::Par(p)) = blocks.last_mut() {
            if !self.set.cell_space && p.before >= 0.0 {
                p.after = 0.0;
            }
        }
        if let Some(Block::Par(p)) = blocks.first_mut() {
            if page {
                p.props.push_str("<w:pageBreakBefore/>");
            }
        }
        // Satır bölünürken paragrafın "bölünme" ve "dul satır" ayarlarına bakılmaz (ölçülmüş).
        for (i, b) in blocks.iter_mut().enumerate() {
            let Block::Par(p) = b else { continue };
            p.props
                .push_str("<w:widowControl w:val=\"0\"/><w:keepLines w:val=\"0\"/>");
            if keep && i == 0 {
                p.props.push_str("<w:keepNext/>");
            } else if !self.set.keep_rows {
                p.props.push_str("<w:keepNext w:val=\"0\"/>");
            }
        }
        if !matches!(blocks.last(), Some(Block::Par(_))) {
            blocks.push(Block::Par(Par {
                before: -1.0,
                ..Default::default()
            }));
        }
        *xml += &super::join(blocks);
        xml.push_str("</w:tc>");
        Ok(())
    }
}
