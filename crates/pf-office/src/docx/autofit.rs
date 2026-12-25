//! Tablonun sütun genişlikleri. Word kendiliğinden genişleyen tabloyu içeriğine göre dizer: her
//! sütun en uzun sözcüğü kadar dar, hiç bölünmemiş satırı kadar geniş olabilir; arada kalan yer bu
//! ikisinin farkı oranında dağıtılır.

use std::rc::Rc;

use roxmltree::Node;

use super::body::{flatten, Env, Writer};
use super::field::computed;
use super::style::{twips, ParaProps, RunProps, Tab};
use crate::drawing::emu;
use crate::typeset::{fit_font, map_font};
use crate::xml::NodeExt;

/// Hücrenin ya da sütunun istediği genişlik; hücre boşluğu içindedir.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Want {
    /// En uzun bölünmez parça.
    pub min: f64,
    /// Satırlar hiç bölünmeden.
    pub max: f64,
    /// Sığmayan tabloda bile korunan kısım: hücre boşluğu ve resim.
    pub floor: f64,
    /// Yazı tipi bizde yok; genişlikler yaklaşıktır.
    pub rough: bool,
}

impl Want {
    pub fn widen(&mut self, o: Want) {
        self.min = self.min.max(o.min);
        self.max = self.max.max(o.max);
        self.floor = self.floor.max(o.floor);
        self.rough |= o.rough;
    }
}

/// Bir hücrenin sütun hesabına girenleri.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ask {
    pub x: usize,
    pub span: usize,
    pub want: Want,
    /// `w:tcW`.
    pub stated: Option<f64>,
}

/// Tablonun kaplayacağı genişlik.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Goal {
    /// İçeriği kadar, ama bundan geniş değil.
    UpTo(f64),
    /// Yazılı genişlik ve sayfadaki yer.
    Exactly(f64, f64),
}

/// Sütunların en az ve en çok genişliği.
pub(crate) fn columns(count: usize, asks: &[Ask]) -> Vec<Want> {
    let mut w = vec![Want::default(); count];
    let mut stated = vec![None::<f64>; count];
    for a in asks.iter().filter(|a| a.span == 1) {
        w[a.x].widen(a.want);
        if let Some(v) = a.stated {
            stated[a.x] = Some(stated[a.x].map_or(v, |o: f64| o.max(v)));
        }
    }
    // Yazılı genişlik en çok genişliktir; yalnız bazı sütunlarda yazılıysa o sütun kıpırdamaz.
    let all = stated.iter().all(Option::is_some);
    for (w, s) in w.iter_mut().zip(&stated) {
        if let Some(s) = s {
            w.max = s.max(w.min);
            if !all {
                w.min = w.max;
            }
        }
    }
    let mut wide: Vec<&Ask> = asks.iter().filter(|a| a.span > 1).collect();
    wide.sort_by_key(|a| (a.span, a.x));
    for a in wide {
        let cols = &mut w[a.x..a.x + a.span];
        let max: f64 = cols.iter().map(|c| c.max).sum();
        // Birleşik hücrenin sığmayan kısmı sütunlara en çok genişlikleri oranında dağılır.
        let share = |c: &Want| {
            if max > 0.0 {
                c.max / max
            } else {
                1.0 / a.span as f64
            }
        };
        let shares: Vec<f64> = cols.iter().map(share).collect();
        let more = |need: f64, have: f64| (need - have).max(0.0);
        let min = more(a.want.min, cols.iter().map(|c| c.min).sum());
        let floor = more(a.want.floor, cols.iter().map(|c| c.floor).sum());
        let max = more(a.stated.unwrap_or(a.want.max).max(a.want.min), max);
        for (c, k) in cols.iter_mut().zip(shares) {
            c.min += min * k;
            c.floor += floor * k;
            c.max = (c.max + max * k).max(c.min);
        }
    }
    w
}

/// Sütunları istenen genişliğe dağıtır.
pub(crate) fn distribute(w: &[Want], goal: Goal) -> Vec<f64> {
    let sum = |f: fn(&Want) -> f64| w.iter().map(f).sum::<f64>();
    let (floor, min, max) = (sum(|c| c.floor), sum(|c| c.min), sum(|c| c.max));
    let goal = match goal {
        Goal::UpTo(room) => max.min(room),
        // En uzun sözcükler sığmıyorsa tablo, sayfada yer oldukça genişler.
        Goal::Exactly(v, room) => v.max(min.min(room)),
    };
    let between = |a: f64, b: f64, k: f64| a + (b - a) * k;
    w.iter()
        .map(|c| {
            if goal >= max {
                if max > 0.0 {
                    c.max * goal / max
                } else {
                    goal / w.len() as f64
                }
            } else if goal >= min {
                between(c.min, c.max, (goal - min) / (max - min))
            } else if goal > floor && min > floor {
                between(c.floor, c.min, (goal - floor) / (min - floor))
            } else {
                c.min * goal / min
            }
        })
        .collect()
}

/// Paragrafın satırlara bölünmemiş yazısı: harfler ve genişlikleri.
#[derive(Default)]
struct Text {
    text: String,
    widths: Vec<f64>,
    /// En geniş satır içi nesne.
    object: f64,
    rough: bool,
    /// Alan kodları: `separate`ten önce yazı değildir.
    fields: Vec<(String, bool, bool)>,
}

impl Text {
    fn push(&mut self, c: char, width: f64) {
        self.text.push(c);
        self.widths.push(width);
    }

    fn hidden(&self) -> bool {
        self.fields.iter().any(|f| !f.1 || f.2)
    }
}

impl Writer<'_, '_> {
    /// Hücre içeriğinin istediği genişlik.
    pub(crate) fn want(&mut self, cell: Node, env: &Env, pad: [f64; 4]) -> Want {
        let side = pad[1] + pad[3];
        let mut nodes = vec![];
        flatten(cell, &mut nodes);
        let mut out = self.content_want(&nodes, env);
        let unbroken = cell.kid("tcPr").and_then(|p| p.flag("noWrap")) == Some(true);
        if unbroken {
            out.min = out.max;
        }
        Want {
            min: out.min + side,
            max: out.max.max(out.min) + side,
            floor: out.floor + side,
            rough: out.rough,
        }
    }

    /// Alt alta duran paragrafların ve tabloların en geniş isteği.
    pub(super) fn content_want(&mut self, nodes: &[Node], env: &Env) -> Want {
        let mut out = Want::default();
        for n in nodes {
            out.widen(if n.local() == "tbl" {
                self.table_want(*n, env)
            } else {
                self.paragraph_want(*n, env)
            });
        }
        out
    }

    /// Hücrenin içindeki tablo: sütunlarının toplamı ve dış çizgisi.
    fn table_want(&mut self, t: Node, env: &Env) -> Want {
        super::table::want(self, t, env)
    }

    fn paragraph_want(&mut self, p: Node, env: &Env) -> Want {
        let (pp, base, list) = self.resolve(p, env);
        let mut t = Text::default();
        self.gather(p, &base, &mut t, 0);
        let (left, right) = (pp.left.unwrap_or(0.0), pp.right.unwrap_or(0.0));
        let first = pp.first.unwrap_or(0.0);
        // Liste etiketi asılı girintinin içindedir; değilse bir sekme kadar yer tutar.
        let start = match (list, first < 0.0) {
            (true, true) => left,
            (true, false) => left + first + 18.0,
            _ => left + first,
        };
        let mut out = Want {
            floor: t.object,
            rough: t.rough,
            ..Default::default()
        };
        let mut from = 0;
        let mut at = 0;
        let mut line = start;
        let chars: Vec<char> = t.text.chars().collect();
        // Satır sonundaki boşluk genişlik istemez.
        let extent = |from: usize, to: usize| {
            let end = chars[from..to]
                .iter()
                .rposition(|c| !c.is_whitespace())
                .map_or(from, |i| from + i + 1);
            t.widths[from..end].iter().sum::<f64>()
        };
        let mut row = |from: usize, to: usize, begin: f64| {
            let mut x = begin;
            for part in chars[from..to].split_inclusive(|c| *c == '\t') {
                let a = part.as_ptr() as usize;
                let i = (a - chars.as_ptr() as usize) / size_of::<char>();
                x += extent(i, i + part.len());
                if part.last() == Some(&'\t') {
                    x = self.next_stop(&pp.tabs, x);
                }
            }
            out.max = out.max.max(x + right);
        };
        for (i, c) in chars.iter().enumerate() {
            if *c == '\n' {
                row(from, i, line);
                from = i + 1;
                line = left;
            }
        }
        row(from, chars.len(), line);
        // Bayt yeri → harf sırası.
        let mut bytes = 0;
        let mut index = 0;
        for end in typst_layout::word_breaks(&t.text) {
            while bytes < end {
                bytes += chars[index].len_utf8();
                index += 1;
            }
            let indent = if at == 0 { start.max(0.0) } else { left };
            out.min = out.min.max(extent(at, index) + indent.max(0.0) + right);
            at = index;
        }
        out
    }

    fn next_stop(&self, tabs: &[Tab], x: f64) -> f64 {
        let own = tabs
            .iter()
            .filter(|t| t.kind != "bar" && t.at > x + 0.5)
            .map(|t| t.at)
            .min_by(f64::total_cmp);
        own.unwrap_or_else(|| (((x + 0.5) / self.tab_step).floor() + 1.0) * self.tab_step)
    }

    fn gather(&mut self, n: Node, base: &RunProps, out: &mut Text, depth: usize) {
        if depth > 24 {
            return;
        }
        for c in n.children().filter(Node::is_element) {
            match c.local() {
                "r" => {
                    let mut r = base.clone();
                    self.run_props(c.kid("rPr"), &mut r);
                    self.gather_run(c, &r, out, depth + 1);
                }
                "del" | "moveFrom" | "pPr" => {}
                "fldSimple" if computed(c.attr("instr").unwrap_or("")).is_some() => {
                    self.letters("1", base, out);
                }
                "t" => self.letters(c.text().unwrap_or(""), base, out),
                "AlternateContent" => {
                    if let Some(x) = super::body::choice(c) {
                        self.gather(x, base, out, depth + 1);
                    }
                }
                _ => self.gather(c, base, out, depth + 1),
            }
        }
    }

    fn gather_run(&mut self, n: Node, r: &RunProps, out: &mut Text, depth: usize) {
        if depth > 24 {
            return;
        }
        for c in n.children().filter(Node::is_element) {
            match c.local() {
                "fldChar" => match c.attr("fldCharType") {
                    Some("begin") if out.fields.len() < 64 => {
                        out.fields
                            .push((String::new(), self.unclosed.contains(&c.id()), false));
                    }
                    Some("separate") => {
                        if let Some(f) = out.fields.last_mut() {
                            f.1 = true;
                            f.2 = computed(&f.0).is_some();
                        }
                    }
                    Some("end") => {
                        let known = out.fields.pop().is_some_and(|f| computed(&f.0).is_some());
                        if known && !out.hidden() {
                            self.letters("1", r, out);
                        }
                    }
                    _ => {}
                },
                "instrText" => {
                    if let Some(f) = out.fields.last_mut().filter(|f| !f.1) {
                        f.0.push_str(c.text().unwrap_or(""));
                    }
                }
                _ if out.hidden() || r.vanish == Some(true) => {}
                "t" => {
                    let t = c.text().unwrap_or("");
                    let keep = c.attr("space") == Some("preserve");
                    self.letters(if keep { t } else { t.trim() }, r, out);
                }
                "tab" | "ptab" => out.push('\t', 0.0),
                "br" | "cr" => {
                    if !matches!(c.attr("type"), Some("page" | "column")) {
                        out.push('\n', 0.0);
                    }
                }
                "noBreakHyphen" => self.letters("\u{2011}", r, out),
                "sym" => self.letters("\u{2022}", r, out),
                "drawing" => {
                    for i in c.kids("inline") {
                        let w = emu(i.kid("extent").and_then(|e| e.attr("cx"))).unwrap_or(0.0);
                        out.object = out.object.max(w.clamp(0.0, 3000.0));
                        out.push('\u{fffc}', w.clamp(0.0, 3000.0));
                    }
                }
                "pict" | "object" => {
                    for w in c.children().filter_map(|s| super::picture::flow_width(s)) {
                        out.object = out.object.max(w);
                        out.push('\u{fffc}', w);
                    }
                }
                "AlternateContent" => {
                    if let Some(x) = c.kid("Choice").or_else(|| c.kid("Fallback")) {
                        self.gather_run(x, r, out, depth + 1);
                    }
                }
                "ruby" => {
                    if let Some(b) = c.kid("rubyBase") {
                        self.gather(b, r, out, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    /// Yazıyı harf harf ölçer.
    fn letters(&self, t: &str, r: &RunProps, out: &mut Text) {
        let (t, r) = super::symbol::symbols(t, r);
        if r.drawn.is_some() {
            return self.measure(&t, &r, out);
        }
        for (t, r, _) in self.by_font(&t, &r) {
            self.measure(&t, &r, out);
        }
    }

    fn measure(&self, t: &str, r: &RunProps, out: &mut Text) {
        let wanted = r.font.as_deref().unwrap_or("Times New Roman");
        let bold = r.bold == Some(true);
        let (family, same) = map_font(wanted, self.fonts);
        out.rough |= !same && crate::faces::face(wanted, r.bold == Some(true), false).is_none();
        let size = super::body::raised(r.vert.as_deref(), r.size.unwrap_or(10.0)).0;
        let drawn = r.drawn.map(str::to_owned);
        let face = (drawn.is_none() && !self.fonts.has(wanted))
            .then(|| crate::faces::face(wanted, bold, r.italic == Some(true)))
            .flatten();
        let extra = r.spacing.unwrap_or(0.0)
            + if face.is_none() && drawn.is_none() {
                fit_font(wanted, bold, self.fonts) * size
            } else {
                0.0
            };
        let family = drawn.unwrap_or(family);
        let caps = r.caps == Some(true);
        let small = !caps && r.small_caps == Some(true);
        let mut put = |c: char, size: f64| {
            let known = if r.wide {
                Some(1.0)
            } else {
                face.and_then(|f| crate::faces::advance(f, c))
            };
            let w = known
                .unwrap_or_else(|| self.fonts.width(&family, bold, c.encode_utf8(&mut [0; 4])));
            out.push(c, w * size + extra);
        };
        for c in t.chars().map(|c| if c == '\n' { ' ' } else { c }) {
            if caps || (small && c.is_lowercase()) {
                let size = if small { size * 0.8 } else { size };
                c.to_uppercase().for_each(|c| put(c, size));
            } else {
                put(c, size);
            }
        }
    }

    /// Paragrafın kendi, stil ve liste ayarları; son değer liste satırı olup olmadığıdır.
    pub(crate) fn resolve(&mut self, p: Node, env: &Env) -> (ParaProps, RunProps, bool) {
        let ppr = p.kid("pPr");
        let id = self.style_of(p);
        let style = self.style_props(id.as_deref());
        let direct = ParaProps::read(ppr);
        let level = self.level_of(&direct, &style.0);
        let list = level
            .as_ref()
            .and_then(|(i, l)| self.numbering.level(i, *l))
            .cloned();
        let mut pp = env.para.clone();
        let mut base = env.run.clone();
        let mut own = style.clone();
        if let Some(t) = &env.table {
            pp.over(&t.0);
            base.level(&t.1);
            if self.weak_normal {
                let normal = self.style_props(self.styles.default_para.clone().as_deref());
                let own = Rc::make_mut(&mut own);
                if t.1.size.is_some() && own.1.size == Some(12.0) && normal.1.size == own.1.size {
                    own.1.size = None;
                }
                let left = |a: &Option<String>| matches!(a.as_deref(), Some("left" | "start"));
                if t.0.align.is_some() && left(&own.0.align) && left(&normal.0.align) {
                    own.0.align = None;
                }
            }
        }
        base.level(&own.1);
        pp.over(&own.0);
        if let Some(l) = &list {
            // Doğrudan yazılmış girinti yoksa listenin girintisi geçerlidir.
            pp.over(&l.para);
            if direct.num_id.is_none() {
                pp.left = style.0.left.or(pp.left);
                pp.first = style.0.first.or(pp.first);
            }
        }
        pp.over(&direct);
        (pp, base, list.is_some())
    }
}

/// Hücrenin yazılı genişliği; yüzde tablonun genişliğine göredir.
pub(crate) fn stated(cell: Node, table: Option<f64>) -> Option<f64> {
    let w = cell.kid("tcPr")?.kid("tcW")?;
    let v = match w.attr("type") {
        Some("dxa") => twips(w.attr("w"))?,
        Some("pct") => percent(w)? * table?,
        _ => return None,
    };
    (v > 0.0).then_some(v)
}

/// `w:type="pct"` genişliğinin oranı.
pub(crate) fn percent(w: Node) -> Option<f64> {
    if w.attr("type") != Some("pct") {
        return None;
    }
    let v = w.attr("w")?;
    let k = match v.strip_suffix('%') {
        Some(p) => crate::xml::real(p)? / 100.0,
        None => crate::xml::real(v)? / 5000.0,
    };
    (k > 0.0).then_some(k.min(10.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(x: usize, span: usize, min: f64, max: f64) -> Ask {
        Ask {
            x,
            span,
            want: Want {
                min,
                max,
                floor: 10.8,
                rough: false,
            },
            stated: None,
        }
    }

    fn near(a: &[f64], b: &[f64]) {
        assert!(
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.5),
            "{a:?} {b:?}"
        );
    }

    /// Word 365'in çizdiği genişlikler (docx4j'nin düzen takımı: table-width, table-span,
    /// table-indent-compat15, table-grid-vs-tcw).
    #[test]
    fn columns_as_word_draws_them() {
        let three = [
            ask(0, 1, 34.8, 34.8),
            ask(1, 1, 50.13, 103.44),
            ask(2, 1, 65.44, 1021.85),
        ];
        let w = columns(3, &three);
        near(
            &distribute(&w, Goal::Exactly(225.68, 451.35)),
            &[34.8, 54.1, 136.6],
        );
        near(&distribute(&w, Goal::UpTo(451.35)), &[34.8, 66.0, 350.5]);
        let spans = [
            ask(0, 2, 62.13, 631.64),
            ask(0, 1, 30.13, 30.13),
            ask(1, 1, 67.44, 561.69),
            ask(2, 1, 34.78, 34.78),
            ask(1, 2, 68.43, 605.57),
        ];
        near(
            &distribute(&columns(3, &spans), Goal::UpTo(451.35)),
            &[31.3, 384.9, 34.8],
        );
        let short = [ask(0, 1, 39.46, 73.45), ask(1, 1, 39.46, 80.13)];
        near(
            &distribute(&columns(2, &short), Goal::Exactly(400.0, 451.35)),
            &[191.4, 208.6],
        );
        let mut wide = [
            ask(0, 1, 42.46, 181.4),
            ask(1, 1, 42.46, 181.4),
            ask(2, 1, 42.46, 181.4),
        ];
        for (a, v) in wide.iter_mut().zip([140.0, 220.0, 222.2]) {
            a.stated = Some(v);
        }
        near(
            &distribute(&columns(3, &wide), Goal::UpTo(451.35)),
            &[111.9, 168.8, 170.5],
        );
    }

    /// En uzun sözcükler de sığmıyorsa hücre boşluğu korunur, yazıya kalan yer paylaşılır.
    #[test]
    fn a_table_that_cannot_fit_is_squeezed() {
        let t = [ask(0, 1, 110.8, 200.0), ask(1, 1, 60.8, 100.0)];
        near(
            &distribute(&columns(2, &t), Goal::UpTo(96.6)),
            &[60.8, 35.8],
        );
    }
}
