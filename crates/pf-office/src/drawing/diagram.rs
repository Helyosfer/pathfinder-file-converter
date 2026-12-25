//! SmartArt. Office son çizimi `drawing*.xml` bölümünde saklar; o çizilir. Bölüm yoksa yazılar alt
//! alta listelenir ve eksiklik bildirilir.

use std::collections::HashMap;
use std::fmt::Write;

use roxmltree::Node;

use super::color::{fill, line, Fill};
use super::paint::Painter;
use super::shape::{draw, geometry, Frame, Look};
use super::text::{Space, SET};
use crate::package::Rel;
use crate::typeset::pt;
use crate::warning::Warning;
use crate::xml::{kids_of, parse, NodeExt};

impl Painter<'_, '_> {
    /// `dgm:relIds`.
    pub fn diagram(&mut self, r: Node, f: Frame, depth: usize) -> String {
        let data = r
            .attr("dm")
            .and_then(|i| self.rels.get(i))
            .filter(|r| !r.external)
            .cloned();
        let text = data.as_ref().and_then(|d| self.text(&d.target));
        let model = text.as_deref().and_then(|t| parse(t).ok());
        let model = model.as_ref().map(|d| d.root_element());
        if let Some(part) = self.stored(model, data.as_ref()) {
            if let Some(code) = self.drawn(&part, depth) {
                return self.behind(model, f) + &code;
            }
        }
        self.warn.add(Warning::Diagram);
        model.map_or(String::new(), |m| self.listed(m, f))
    }

    /// Çizimin arkasındaki dolgu ve çerçeve.
    fn behind(&self, model: Option<Node>, f: Frame) -> String {
        let p = self.kit.palette;
        let fill = model
            .and_then(|m| m.kid("bg"))
            .map_or(Fill::None, |b| fill(b, p, None));
        let line = model
            .and_then(|m| m.kid("whole")?.kid("ln"))
            .and_then(|l| line(Some(l), p, None));
        let (g, _) = geometry(None, f);
        let look = Look {
            fill,
            line,
            text: None,
        };
        draw(&g, f, Some("rect"), &look)
    }

    /// Kayıtlı çizimin bölümü: veri modeli ilişki numarasını söyler.
    fn stored(&self, model: Option<Node>, data: Option<&Rel>) -> Option<Rel> {
        let named = model
            .and_then(|m| m.find("dataModelExt"))
            .and_then(|e| e.attr("relId"))
            .and_then(|i| self.rels.get(i));
        let mut all: Vec<&Rel> = self
            .rels
            .values()
            .filter(|r| r.kind == "diagramDrawing" && !r.external)
            .collect();
        all.sort_by(|a, b| a.target.cmp(&b.target));
        // Numara yoksa dosya adındaki sayıya bakılır (`data3.xml` → `drawing3.xml`).
        let digits = |t: &str| {
            t.rsplit('/')
                .next()
                .unwrap_or("")
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
        };
        let twin = data.and_then(|d| all.iter().find(|r| digits(&r.target) == digits(&d.target)));
        named
            .filter(|r| r.kind == "diagramDrawing" && !r.external)
            .or(twin.copied())
            .or(if all.len() == 1 {
                all.first().copied()
            } else {
                None
            })
            .cloned()
    }

    fn drawn(&mut self, part: &Rel, depth: usize) -> Option<String> {
        let text = self.text(&part.target)?;
        let doc = parse(&text).ok()?;
        let tree = doc.root_element().kid("spTree")?;
        let rels = self.pkg.rels(&part.target).unwrap_or_default();
        let mut inner = self.inner(&rels);
        inner.diagram = true;
        let code = inner.tree(tree, depth + 1);
        let left = inner.leave();
        self.rejoin(left);
        (!code.is_empty()).then_some(code)
    }

    /// Çizimi olmayan SmartArt'ın yazıları, ağaç sırasıyla madde madde. Sığmıyorsa küçülür; şeklinin
    /// üstünde okunan beyaz yazı burada zemine göre seçilir.
    fn listed(&mut self, model: Node, f: Frame) -> String {
        let room = |at: f64, long: f64, page: f64| (page - at).min(long).max(36.0);
        let (w, h) = self.page.map_or((f.w, f.h), |(w, h)| {
            let (x, y) = (self.origin.0 + f.x, self.origin.1 + f.y);
            (room(x, f.w, w), room(y, f.h, h))
        });
        let mut levels = (*self.styles.other).clone();
        for l in &mut levels.0 {
            l.1.size = Some(14.0);
            l.0.after = Some(Space::Points(4.0));
        }
        let mut out = String::new();
        let before = std::mem::replace(&mut self.listing, true);
        for (p, depth) in points(model) {
            let Some(t) = p.kid("t").filter(|t| super::text::has_text(*t)) else {
                continue;
            };
            let left = (depth as f64 * 14.0).min(w / 2.0);
            let (code, _) = self.paragraphs(t, &levels, (1.0, 0.0), w - left, false, false);
            let _ = write!(out, "#pad(left: {})[{code}]#v(4pt)", pt(left));
        }
        self.listing = before;
        if out.is_empty() {
            return out;
        }
        // Yer sınırsızdır: motor sığmayan satırları üst üste koyar.
        format!(
            "#place(top + left, context {{ let body = block(width: {})[{SET}{out}]; let k = calc.min(100%, {} / measure(body).height * 100%); scale(x: k, y: k, origin: top + left, block(height: 10000pt, body)) }})",
            pt(w),
            pt(h)
        )
    }
}

/// Yazı taşıyan noktalar ve ağaçtaki derinlikleri: üst nokta, sonra altındakiler. Ağaçta olmayanlar
/// sondadır.
fn points<'x>(model: Node<'x, 'x>) -> Vec<(Node<'x, 'x>, usize)> {
    const MOST: usize = 2_000;
    let all: Vec<Node> = kids_of(model.kid("ptLst"), "pt").take(MOST).collect();
    // Bağlantı ve sunum noktaları yazı taşımaz.
    let real = |p: &Node| matches!(p.attr("type"), None | Some("node" | "asst"));
    let mut under: HashMap<&str, Vec<(i64, &str)>> = HashMap::new();
    for c in kids_of(model.kid("cxnLst"), "cxn").take(4 * MOST) {
        if let (None | Some("parOf"), Some(a), Some(b)) =
            (c.attr("type"), c.attr("srcId"), c.attr("destId"))
        {
            let order = c.attr("srcOrd").and_then(|o| o.parse().ok()).unwrap_or(0);
            under.entry(a).or_default().push((order, b));
        }
    }
    under.values_mut().for_each(|v| v.sort_by_key(|k| k.0));
    let mut left: HashMap<&str, Node> = all
        .iter()
        .filter_map(|p| Some((p.attr("modelId")?, *p)))
        .collect();
    let roots = all.iter().filter(|p| p.attr("type") == Some("doc"));
    let mut open: Vec<(&str, usize)> = roots
        .filter_map(|p| Some((p.attr("modelId")?, 0)))
        .collect();
    let mut out = vec![];
    while let Some((id, depth)) = open.pop() {
        // Her noktaya bir kez uğranır; kendine dönen ağaç da biter.
        let Some(p) = left.remove(id) else { continue };
        if real(&p) {
            out.push((p, depth.saturating_sub(1)));
        }
        let kids = under.get(id).into_iter().flatten().rev();
        open.extend(kids.map(|k| (k.1, depth + 1)));
    }
    let seen: Vec<_> = out.iter().map(|o| o.0.id()).collect();
    out.extend(
        all.iter()
            .filter(|p| real(p) && !seen.contains(&p.id()))
            .map(|p| (*p, 0)),
    );
    out
}
