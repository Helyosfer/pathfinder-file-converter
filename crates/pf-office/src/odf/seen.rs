//! Düzen sınamaları için: sayfalara basılan yazıların yeri.

use std::sync::LazyLock;

use typst::layout::{Frame, FrameItem, Point};
use typst::text::FontWeight;
use typst::visualize::Geometry;

use crate::typeset::PagedDocument;
use crate::Fonts;

pub(super) static FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::bundled);

/// Sayfa (1'den), x, taban çizgisi, yazı, kalın mı.
pub(super) type Line = (usize, f64, f64, String, bool);

pub(super) fn pieces(doc: &PagedDocument) -> Vec<Line> {
    fn walk(f: &Frame, at: Point, page: usize, out: &mut Vec<Line>) {
        for (pos, item) in f.items() {
            let pos = at + *pos;
            match item {
                FrameItem::Group(g) => {
                    let mut p = pos;
                    p.x += g.transform.tx;
                    p.y += g.transform.ty;
                    walk(&g.frame, p, page, out);
                }
                FrameItem::Text(t) => {
                    let bold = t.font.font().info().variant.weight > FontWeight::MEDIUM;
                    out.push((page, pos.x.to_pt(), pos.y.to_pt(), t.text.to_string(), bold));
                }
                _ => {}
            }
        }
    }
    let mut raw = vec![];
    for (i, p) in doc.pages().iter().enumerate() {
        walk(&p.frame, Point::zero(), i + 1, &mut raw);
    }
    for l in &mut raw {
        l.3 = l.3.replace('\u{200b}', "");
    }
    raw.retain(|l| !l.3.trim().is_empty());
    raw
}

/// İlk sayfada kesilmeden görünen yazılar ve boyalı şekillerin görünen yükseklikleri.
pub(crate) fn uncut(doc: &PagedDocument) -> (Vec<String>, Vec<f64>) {
    fn walk(f: &Frame, y: f64, end: f64, out: &mut (Vec<String>, Vec<f64>)) {
        for (pos, item) in f.items() {
            let y = y + pos.y.to_pt();
            match item {
                FrameItem::Group(g) => {
                    let clip = g.clip.as_ref().map(|c| y + c.bbox(None).max.y.to_pt());
                    let end = end.min(clip.unwrap_or(f64::MAX));
                    walk(&g.frame, y + g.transform.ty.to_pt(), end, out);
                }
                FrameItem::Text(t) if y - t.size.to_pt() * 0.35 < end => {
                    out.0.push(t.text.to_string());
                }
                FrameItem::Shape(s, _) if s.fill.is_some() => {
                    let tall = match &s.geometry {
                        Geometry::Rect(size) => size.y.to_pt(),
                        Geometry::Curve(c) => c.bbox(None).max.y.to_pt(),
                        Geometry::Line(_) => continue,
                    };
                    out.1.push((y + tall).min(end) - y);
                }
                _ => {}
            }
        }
    }
    let mut out = (vec![], vec![]);
    walk(&doc.pages()[0].frame, 0.0, f64::MAX, &mut out);
    out.0.retain(|t| !t.trim().is_empty());
    out
}

pub(super) fn find<'a>(l: &'a [Line], text: &str) -> &'a Line {
    l.iter()
        .find(|l| l.3.contains(text))
        .unwrap_or_else(|| panic!("{text:?} yok: {l:?}"))
}

pub(super) fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.3
}
