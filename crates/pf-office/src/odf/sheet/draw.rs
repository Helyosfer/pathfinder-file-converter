//! Hücrelere ya da sayfaya bağlı resim, şekil ve grafikler.

use std::cell::Cell;

use roxmltree::Node;

use super::{Area, Row, Sheet, MAX_COL, MAX_ROW, ROW};
use crate::drawing::slim;
use crate::odf::shape::unlinked;
use crate::odf::style::Styles;
use crate::odf::text::art::{drawings, extent, MARGIN};
use crate::odf::Files;
use crate::typeset::compact;
use crate::warning::{Warning, Warnings};
use crate::xml::{parse, NodeExt};
use crate::{Fonts, OfficeError};
use typst::layout::Frame;

/// Bir sayfada en çok çizim.
const MAX_ARTS: usize = 5_000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Picture,
    Chart,
    Shape,
}

/// Çizimin sayfadaki yeri; punto, A1'in köşesinden.
#[derive(Debug)]
pub(super) struct Placed {
    pub x: f64,
    pub y: f64,
    pub wide: f64,
    /// Kapladığı hücreler: (satır, sütun).
    pub start: (u32, u32),
    pub end: (u32, u32),
    /// Kenarının değdiği ilk hücre.
    pub touch: (u32, u32),
    /// `Sheet::arts` içindeki sırası.
    pub art: usize,
    kind: Kind,
}

impl Placed {
    pub fn shown(&self, pictures: bool, charts: bool, shapes: bool) -> bool {
        match self.kind {
            Kind::Picture => pictures,
            Kind::Chart => charts,
            Kind::Shape => shapes,
        }
    }
}

/// Alanın sol üst köşesi, punto.
pub(super) fn corner(sh: &Sheet, a: &Area) -> (f64, f64) {
    (left_of(sh, a.left), top_of(sh, a.top))
}

fn left_of(sh: &Sheet, col: u32) -> f64 {
    (0..col).map(|i| sh.width(i)).sum::<f64>() / 20.0
}

fn top_of(sh: &Sheet, row: u32) -> f64 {
    sh.tall(0, row) / 20.0
}

fn col_at(sh: &Sheet, x: f64) -> u32 {
    let mut left = x * 20.0;
    for i in 0..MAX_COL {
        left -= sh.width(i);
        if left < 0.0 {
            return i;
        }
    }
    MAX_COL - 1
}

fn row_at(sh: &Sheet, y: f64) -> u32 {
    let mut left = y * 20.0;
    let mut at = 0u32;
    let step = |from: u32, to: u32, h: f64, left: &mut f64| -> Option<u32> {
        if to < from {
            return None;
        }
        let all = f64::from(to - from + 1) * h;
        if *left < all {
            return Some(from + (*left / h).max(0.0) as u32);
        }
        *left -= all;
        None
    };
    for r in &sh.rows {
        let gap = (r.first > at).then(|| step(at, r.first - 1, ROW, &mut left));
        if let Some(i) = gap
            .flatten()
            .or_else(|| step(r.first, r.last, Row::tall(r), &mut left))
        {
            return i;
        }
        at = r.last + 1;
    }
    (f64::from(at) + left / ROW).min(f64::from(MAX_ROW - 1)) as u32
}

/// Sarılmış parçanın içindeki çizim.
fn inner<'a>(root: Node<'a, 'a>) -> Option<Node<'a, 'a>> {
    root.first_element_child().map(unlinked)
}

pub(super) fn arts(sh: &Sheet, warn: &mut Warnings) -> Result<Vec<Placed>, OfficeError> {
    let mut out = vec![];
    if sh.arts.len() > MAX_ARTS {
        warn.add(Warning::Shape);
    }
    for (i, a) in sh.arts.iter().enumerate().take(MAX_ARTS) {
        let doc = parse(&a.code)?;
        let Some(n) = inner(doc.root_element()) else {
            continue;
        };
        let known = matches!(
            n.local(),
            "frame"
                | "g"
                | "rect"
                | "line"
                | "ellipse"
                | "circle"
                | "path"
                | "polygon"
                | "polyline"
                | "custom-shape"
                | "connector"
                | "regular-polygon"
                | "control"
                | "caption"
                | "annotation"
                | "measure"
        );
        if !known {
            // Üç boyutlu şekil gibi çizilemeyenler; formlar ve olaylar zaten görünmez.
            if !matches!(n.local(), "forms" | "event-listeners") {
                warn.add(Warning::Shape);
            }
            continue;
        }
        let kind = match n.local() {
            "frame" if n.kid("image").is_some() && n.kid("object").is_none() => Kind::Picture,
            "frame" if n.kid("object").is_some() => Kind::Chart,
            "frame" if n.kid("text-box").is_none() => Kind::Picture,
            _ => Kind::Shape,
        };
        let b = extent(n).bounds();
        let (x, y) = (left_of(sh, a.col) + b[0], top_of(sh, a.row) + b[1]);
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        let cell = |x: f64, y: f64| (row_at(sh, y.max(0.0)), col_at(sh, x.max(0.0)));
        out.push(Placed {
            x,
            y,
            wide: w,
            start: cell(x, y),
            end: cell(x + (w - 0.1).max(0.0), y + (h - 0.1).max(0.0)),
            touch: cell(x - 0.05, y - 0.05),
            art: i,
            kind,
        });
    }
    Ok(out)
}

/// Çizimlerin görüntüleri, `list` sırasıyla; `MARGIN` kadar boşlukla çevrili.
pub(super) fn frames(
    sh: &Sheet,
    list: &[Placed],
    src: &dyn Files,
    roots: (Node, Option<Node>),
    fonts: &Fonts,
    photos: &Cell<u64>,
    warn: &mut Warnings,
) -> Result<Vec<Frame>, OfficeError> {
    let docs = list
        .iter()
        .map(|p| parse(&sh.arts[p.art].code))
        .collect::<Result<Vec<_>, _>>()?;
    let nodes: Vec<Node> = docs
        .iter()
        .filter_map(|d| inner(d.root_element()))
        .collect();
    if nodes.is_empty() {
        return Ok(vec![]);
    }
    let made = drawings(src, Styles::load(roots.0, roots.1), &nodes)?;
    for w in made.warnings {
        warn.add(w);
    }
    let (doc, more) = slim::within(photos, || crate::docx::compose(&made.data, fonts))?;
    for w in more {
        warn.add(w);
    }
    Ok(doc.pages().iter().map(|p| compact(p).frame).collect())
}

/// Görüntünün, çizimin köşesine göre başladığı yer.
pub(super) const INSET: f64 = MARGIN;
