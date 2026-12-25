//! Çalışma sayfasındaki resim, şekil ve grafikler.

use std::collections::HashMap;
use std::fmt::Write;

use roxmltree::Node;

use super::{area, Sheet, SheetRef, Value, Workbook};
use crate::drawing::shape::{group_map, look, outline, text_body, Frame};
use crate::drawing::{chart, emu, load_picture, Kit, Type};
use crate::package::Rel;
use crate::typeset::{pt, works, Images};
use crate::warning::{Warning, Warnings};
use crate::xml::{parse, real, NodeExt};
use crate::OfficeError;

/// Hücre içindeki nokta: sütun, satır ve bunların köşesinden uzaklık.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Corner {
    pub col: u32,
    pub row: u32,
    pub dx: f64,
    pub dy: f64,
    /// Hücreye değil kâğıda bağlı: uzaklık ilk hücreyi aşabilir.
    pub loose: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Span {
    To(Corner),
    Size(f64, f64),
}

/// Sayfaya tutturulmuş çizim. Boyutu sütun ve satırlara bağlı olabildiği için çizilmesi, sayfa
/// planı bittikten sonradır.
pub(crate) struct Anchor<'d> {
    pub from: Corner,
    pub span: Span,
    node: Node<'d, 'd>,
}

pub(crate) struct Part {
    pub text: String,
    pub rels: HashMap<String, Rel>,
}

impl Workbook<'_> {
    pub fn drawings(&self, r: &SheetRef) -> Result<Vec<Part>, OfficeError> {
        let mut out = vec![];
        for rel in self
            .pkg
            .rels(&r.part)?
            .values()
            .filter(|r| r.kind == "drawing" && !r.external)
        {
            if let Some(text) = self.pkg.text(&rel.target)? {
                out.push(Part {
                    text,
                    rels: self.pkg.rels(&rel.target)?,
                });
            }
        }
        Ok(out)
    }
}

/// Gömülü nesnelerin (OLE) önizleme resimleri; yerleri eski VML çizimindedir.
pub(crate) struct Preview {
    /// Şeklin kimliği (`_x0000_s1025`); yeni çizimdeki eşi bununla bulunur.
    pub id: String,
    pub from: Corner,
    pub to: Corner,
    pub target: String,
}

impl Workbook<'_> {
    pub fn previews(&self, r: &SheetRef) -> Result<Vec<Preview>, OfficeError> {
        let mut out = vec![];
        for rel in self
            .pkg
            .rels(&r.part)?
            .values()
            .filter(|r| r.kind == "vmlDrawing" && !r.external)
        {
            let Some(text) = self.pkg.text(&rel.target)? else {
                continue;
            };
            // VML her zaman düzgün XML değildir; okunamıyorsa önizleme gösterilmez.
            let Ok(doc) = parse(&text) else { continue };
            let rels = self.pkg.rels(&rel.target)?;
            for s in doc
                .descendants()
                .filter(|n| n.is_element() && n.local() == "shape")
            {
                let data = s
                    .kid("ClientData")
                    .filter(|d| d.attr("ObjectType") == Some("Pict"));
                let place = data.and_then(|d| d.kid("Anchor")).and_then(|a| a.text());
                let id = s.kid("imagedata").and_then(|i| i.attr("relid"));
                let (Some(place), Some(rel)) = (place, id.and_then(|i| rels.get(i))) else {
                    continue;
                };
                let v: Vec<f64> = place.split(',').filter_map(real).collect();
                let [c0, x0, r0, y0, c1, x1, r1, y1] = v[..] else {
                    continue;
                };
                if rel.external || c0 < 0.0 || r0 < 0.0 || c1 > 16_383.0 || r1 > 1_048_575.0 {
                    continue;
                }
                let at = |c: f64, x: f64, r: f64, y: f64| Corner {
                    col: c as u32,
                    row: r as u32,
                    dx: x * 0.75,
                    dy: y * 0.75,
                    loose: false,
                };
                out.push(Preview {
                    id: s.attr("id").unwrap_or("").to_owned(),
                    from: at(c0, x0, r0, y0),
                    to: at(c1, x1, r1, y1),
                    target: rel.target.clone(),
                });
            }
        }
        Ok(out)
    }

    /// `Sayfa!$B$2:$B$9` hücrelerindeki değerler, sırasıyla.
    pub fn values(
        &self,
        reference: &str,
        known: &mut HashMap<String, Sheet>,
    ) -> Vec<(usize, String)> {
        let Some(bang) = reference.rfind('!') else {
            return vec![];
        };
        let name = reference[..bang]
            .trim_matches(['(', '\''])
            .replace("''", "'");
        let Some(a) = area(reference[bang + 1..].trim_end_matches(')')) else {
            return vec![];
        };
        if !known.contains_key(&name) {
            let sheet = self
                .sheets
                .iter()
                .find(|s| s.name == name)
                .and_then(|s| self.sheet(s, &mut Warnings::default()).ok());
            known.insert(name.clone(), sheet.unwrap_or_default());
        }
        let sheet = &known[&name];
        let wide = (a.right - a.left + 1) as usize;
        let mut out = vec![];
        let from = sheet.rows.partition_point(|r| r.index < a.top);
        for r in sheet.rows[from..]
            .iter()
            .take_while(|r| r.index <= a.bottom)
        {
            for c in r
                .cells
                .iter()
                .filter(|c| (a.left..=a.right).contains(&c.col))
            {
                let v = match &c.value {
                    Value::Number(n) => n.to_string(),
                    Value::Text(t) => t.text.clone(),
                    Value::Bool(b) => u8::from(*b).to_string(),
                    Value::Empty | Value::Error(_) => continue,
                };
                out.push((
                    (r.index - a.top) as usize * wide + (c.col - a.left) as usize,
                    v,
                ));
                if out.len() >= 100_000 {
                    return out;
                }
            }
        }
        out
    }
}

fn corner(n: Node) -> Option<Corner> {
    let num = |k: &str| n.kid(k).and_then(|c| c.text());
    Some(Corner {
        col: num("col")?.trim().parse().ok().filter(|c| *c < 16_384)?,
        row: num("row")?.trim().parse().ok().filter(|r| *r < 1_048_576)?,
        dx: emu(num("colOff")).unwrap_or(0.0),
        dy: emu(num("rowOff")).unwrap_or(0.0),
        loose: false,
    })
}

/// Gömülü nesnenin yeni çizimdeki gizli eşi: VML'deki yer kaydedenin ekran pikseliyle, buradaki
/// kesin ölçüyledir.
pub(crate) fn twin(root: Node, id: &str) -> Option<(Corner, Corner)> {
    let own = root
        .descendants()
        .find(|n| n.local() == "compatExt" && n.attr("spid") == Some(id))?;
    let a = own.ancestors().find(|n| n.local() == "twoCellAnchor")?;
    Some((
        a.kid("from").and_then(corner)?,
        a.kid("to").and_then(corner)?,
    ))
}

pub(crate) fn anchors<'d>(root: Node<'d, 'd>) -> Vec<Anchor<'d>> {
    let size = |n: Node| {
        let e = n.kid("ext")?;
        Some(Span::Size(
            emu(e.attr("cx"))?.clamp(0.0, 5000.0),
            emu(e.attr("cy"))?.clamp(0.0, 5000.0),
        ))
    };
    let mut out = vec![];
    for a in root.children().filter(Node::is_element) {
        let (from, span) = match a.local() {
            "twoCellAnchor" => (
                a.kid("from").and_then(corner),
                a.kid("to").and_then(corner).map(Span::To),
            ),
            "oneCellAnchor" => (a.kid("from").and_then(corner), size(a)),
            "absoluteAnchor" => {
                let p = a.kid("pos");
                let get = |k: &str| emu(p.and_then(|p| p.attr(k))).unwrap_or(0.0);
                (
                    Some(Corner {
                        dx: get("x"),
                        dy: get("y"),
                        loose: true,
                        ..Default::default()
                    }),
                    size(a),
                )
            }
            _ => continue,
        };
        let (Some(from), Some(span)) = (from, span) else {
            continue;
        };
        out.extend(a.children().filter(Node::is_element).filter_map(|n| {
            // Yeni biçimin yanında eskisi de yazılır; ilki alınır.
            let n = if n.local() == "AlternateContent" {
                n.kid("Choice").and_then(|c| c.first_element_child())?
            } else {
                n
            };
            let known = matches!(n.local(), "pic" | "sp" | "cxnSp" | "graphicFrame" | "grpSp");
            (known && !hidden(n)).then_some(Anchor {
                from,
                span,
                node: n,
            })
        }));
    }
    out
}

fn hidden(n: Node) -> bool {
    n.children()
        .find_map(|c| c.kid("cNvPr"))
        .is_some_and(|c| matches!(c.attr("hidden"), Some("1" | "true")))
}

/// Çizimin çapasındaki yeri. Hücrelere bağlı çapada, çeyreğe yakın dönüşte alan dönmüş çizimin
/// kapladığı yerdir: kendi eni ve boyu tersinedir.
fn seat(own: Frame, cells: bool, w: f64, h: f64) -> Frame {
    let turned = (45.0..135.0).contains(&own.turn.rem_euclid(180.0));
    let (w, h, x, y) = if turned && cells {
        (h, w, (w - h) / 2.0, (h - w) / 2.0)
    } else {
        (w, h, 0.0, 0.0)
    };
    Frame { x, y, w, h, ..own }
}

pub(crate) struct Artist<'a, 'b, 'r, 'w> {
    pub wb: &'a Workbook<'b>,
    /// Her grafiği, dizgi motorunun kabul ettiğini ayrıca sınayarak çiz.
    pub careful: bool,
    pub kit: Kit<'a>,
    pub rels: &'r HashMap<String, Rel>,
    pub images: &'w mut Images,
    pub names: &'w mut HashMap<String, Option<String>>,
    pub warn: &'w mut Warnings,
}

impl Artist<'_, '_, '_, '_> {
    /// Çizimin kodu; köşesi sıfır noktasında, boyutu `w`×`h`.
    pub fn draw(&mut self, a: &Anchor, w: f64, h: f64) -> Result<String, OfficeError> {
        let xfrm = a
            .node
            .kid("spPr")
            .or_else(|| a.node.kid("grpSpPr"))
            .and_then(|p| p.kid("xfrm"));
        let own = xfrm.and_then(Frame::read).unwrap_or_default();
        self.item(a.node, seat(own, matches!(a.span, Span::To(_)), w, h), 0)
    }

    fn item(&mut self, n: Node, f: Frame, depth: usize) -> Result<String, OfficeError> {
        if depth > 16 {
            return Ok(String::new());
        }
        if hidden(n) {
            return Ok(String::new());
        }
        let body = match n.local() {
            "pic" => {
                let l = look(n, self.kit);
                let picture = self.picture(n, f)?;
                format!(
                    "{picture}{}",
                    if l.line.is_some() {
                        outline(n, f, &l).0
                    } else {
                        String::new()
                    }
                )
            }
            "sp" | "cxnSp" => {
                let l = look(n, self.kit);
                let (mut code, known) = outline(n, f, &l);
                if !known {
                    self.warn.add(Warning::Shape);
                }
                let base = Type {
                    size: 11.0,
                    bold: false,
                    italic: false,
                    color: l.text.map_or("000000".into(), |c| c.0),
                    family: self.kit.palette.font.clone(),
                };
                if let Some(t) = n
                    .kid("txBody")
                    .and_then(|t| text_body(t, f, &base, self.kit))
                {
                    code += &t;
                }
                code
            }
            "graphicFrame" => self.graphic(n, f)?,
            "grpSp" => {
                let x = n.kid("grpSpPr").and_then(|p| p.kid("xfrm"));
                let map = group_map(
                    x,
                    Frame {
                        x: 0.0,
                        y: 0.0,
                        ..f
                    },
                );
                let mut out = String::new();
                for k in n.children().filter(Node::is_element) {
                    let x = k
                        .kid("spPr")
                        .or_else(|| k.kid("grpSpPr"))
                        .and_then(|p| p.kid("xfrm"))
                        .or_else(|| k.kid("xfrm"));
                    if let Some(f) = x.and_then(Frame::read) {
                        out += &self.item(k, map(f), depth + 1)?;
                    }
                }
                out
            }
            _ => return Ok(String::new()),
        };
        Ok(f.place(&body))
    }

    fn picture(&mut self, n: Node, f: Frame) -> Result<String, OfficeError> {
        let Some(blip) = n.find("blip") else {
            return Ok(String::new());
        };
        let rel = blip.attr("embed").and_then(|id| self.rels.get(id));
        let Some(rel) = rel.filter(|r| !r.external) else {
            self.warn.add(Warning::ExternalImage);
            return Ok(String::new());
        };
        let Some(name) = load_picture(&self.wb.pkg, &rel.target, self.images, self.names)? else {
            self.warn.add(Warning::UnsupportedImage);
            return Ok(String::new());
        };
        let crop = n.find("srcRect").map_or([0.0; 4], |r| {
            ["l", "t", "r", "b"].map(|k| {
                r.attr(k)
                    .and_then(real)
                    .unwrap_or(0.0)
                    .clamp(-95_000.0, 95_000.0)
                    / 1e5
            })
        });
        let [l, t, r, b] = crop;
        let (fw, fh) = (f.w / (1.0 - l - r).max(0.01), f.h / (1.0 - t - b).max(0.01));
        Ok(format!(
            "#place(top + left, box(width: {}, height: {}, clip: true, place(top + left, dx: {}, dy: {}, image(\"{name}\", width: {}, height: {}, fit: \"stretch\"))))",
            pt(f.w), pt(f.h), pt(-fw * l), pt(-fh * t), pt(fw), pt(fh)
        ))
    }

    fn graphic(&mut self, n: Node, f: Frame) -> Result<String, OfficeError> {
        let mut out = String::new();
        for c in n
            .find("graphicData")
            .into_iter()
            .flat_map(|d| d.children())
            .filter(Node::is_element)
        {
            if c.local() != "chart" {
                self.warn.add(Warning::Diagram);
                continue;
            }
            let part = c
                .attr("id")
                .and_then(|id| self.rels.get(id))
                .filter(|r| !r.external);
            let text = match part {
                Some(r) => self.wb.pkg.text(&r.target)?,
                None => None,
            };
            let code = match &text {
                Some(t) => chart::chart(parse(t)?.root_element(), f.w, f.h, self.kit),
                None => None,
            };
            let sound = |c: &String| !self.careful || works(c.clone(), self.kit.fonts, self.images);
            match code.filter(sound) {
                Some(c) => {
                    let _ = write!(out, "#place(top + left)[{c}]");
                }
                None => self.warn.add(Warning::Chart),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_embedded_object_finds_its_exact_place() {
        let at = |c: u32, x: u32| {
            format!("<col>{c}</col><colOff>{x}</colOff><row>1</row><rowOff>12700</rowOff>")
        };
        let xml = format!(
            r#"<wsDr><AlternateContent><Choice><twoCellAnchor><from>{}</from><to>{}</to><sp><cNvPr hidden="1"><compatExt spid="_x0000_s1025"/></cNvPr></sp></twoCellAnchor></Choice></AlternateContent></wsDr>"#,
            at(1, 0),
            at(4, 381_000)
        );
        let doc = parse(&xml).unwrap();
        let (from, to) = twin(doc.root_element(), "_x0000_s1025").unwrap();
        assert_eq!((from.col, from.dx, from.dy), (1, 0.0, 1.0));
        assert_eq!((to.col, to.dx), (4, 30.0));
        assert!(twin(doc.root_element(), "_x0000_s1026").is_none());
    }

    #[test]
    fn a_quarter_turn_swaps_the_sides() {
        let own = |turn| Frame {
            turn,
            ..Default::default()
        };
        let at = |f: Frame| (f.x, f.y, f.w, f.h);
        assert_eq!(
            at(seat(own(90.0), true, 100.0, 20.0)),
            (40.0, -40.0, 20.0, 100.0)
        );
        assert_eq!(
            at(seat(own(-90.0), true, 100.0, 20.0)),
            (40.0, -40.0, 20.0, 100.0)
        );
        assert_eq!(
            at(seat(own(180.0), true, 100.0, 20.0)),
            (0.0, 0.0, 100.0, 20.0)
        );
        assert_eq!(
            at(seat(own(90.0), false, 100.0, 20.0)),
            (0.0, 0.0, 100.0, 20.0)
        );
    }
}
