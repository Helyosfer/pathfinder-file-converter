//! pathfinder: text that flows around placed objects, like in Word.
//!
//! A non-floating `place` whose `clearance` is at least [`UNIT`] reserves its
//! area: `1` is relative to the current position in the flow, `2` to the top of
//! the region, but not above the current position, `3` to the top of the region.
//! `5` and `6` are like `1` and `2`, but the object may break across pages.
//! `7` places nothing and continues on the next page, skipping other columns.
//! `4` places nothing, but moves the flow below all reserved areas that a block
//! of the body's size would touch. The remainder of the clearance holds flags:
//! `1` if no text may be put beside the object, `2` if the object is neither
//! kept on the page nor moved to the next one. What is left, in fours, asks for
//! LibreOffice's rules and is 1 plus a length in tenths of a point: how far down an
//! object with the flag `2` may reach, or else how much of the space below the object
//! doesn't make its container taller. With 10 added to the number, the place counts
//! from the edge of the paper, and what is left in fours is the top margin that was
//! subtracted from it, in hundredths of a point. A metadata element inside of the object
//! can narrow its area: `pf-wrap <side>;<x0> <x1> <y0> <y1>;…`, with `l` or `r`
//! if text may only be on that side and with the rows of its outline.
//!
//! The areas are handed down to the lines of a paragraph through styles. Because
//! the style must exist in the library, `document.keywords` is used, which has no
//! other meaning inside of a page.

use ecow::EcoString;
use typst_library::foundations::{OneOrMultiple, StyleChain, Styles, Value};
use typst_library::introspection::{MetadataElem, Tag};
use typst_library::layout::{Abs, Frame, FrameItem, PlaceElem, Point, Transform};
use typst_library::model::DocumentElem;
use typst_library::visualize::Curve;

pub const UNIT: f64 = 1e6;

/// A reserved area.
#[derive(Debug, Copy, Clone)]
pub struct Area {
    pub x0: Abs,
    pub x1: Abs,
    pub y0: Abs,
    pub y1: Abs,
}

impl Area {
    /// The areas that an object at the given position takes.
    pub fn of(frame: &Frame, x: Abs, y: Abs, alone: bool) -> Vec<Self> {
        let far = Abs::pt(1e5);
        let (width, height) = (frame.width(), frame.height());
        if alone {
            return vec![Self { x0: -far, x1: far, y0: y, y1: y + height }];
        }
        let (side, mut rows) = outline(frame, 0).unwrap_or_default();
        if rows.is_empty() {
            rows.push([Abs::zero(), width, Abs::zero(), height]);
        }
        rows.into_iter()
            .map(|[x0, x1, y0, y1]| Self {
                x0: if side == "r" { -far } else { x + x0 },
                x1: if side == "l" { far } else { x + x1 },
                y0: y + y0,
                // An object that grows with its text doesn't know its height.
                y1: y + if y1 > Abs::pt(5e4) { height } else { y1 },
            })
            .collect()
    }
}

/// Finds the metadata element that describes an object's area.
fn outline(frame: &Frame, depth: usize) -> Option<(EcoString, Vec<[Abs; 4]>)> {
    frame.items().find_map(|(_, item)| match item {
        FrameItem::Group(group) if depth < 4 => outline(&group.frame, depth + 1),
        FrameItem::Tag(Tag::Start(content, _)) => {
            let Value::Str(text) = &content.to_packed::<MetadataElem>()?.value else {
                return None;
            };
            let mut parts = text.strip_prefix("pf-wrap ")?.split(';');
            let side = parts.next()?.into();
            let rows = parts.filter_map(|row| {
                let mut v = row.split(' ').map(|v| v.parse().ok().map(Abs::pt));
                let mut next = || v.next().flatten();
                Some([next()?, next()?, next()?, next()?])
            });
            Some((side, rows.collect()))
        }
        _ => None,
    })
}

/// Whether visible content of a frame at the given place reaches into the areas.
pub fn covers(areas: &[Area], frame: &Frame, at: Point, depth: usize) -> bool {
    frame.items().any(|(pos, item)| {
        let p = at + *pos;
        let (x0, x1, y0, y1) = match item {
            FrameItem::Group(group) if depth < 32 => {
                let p = p + Point::new(group.transform.tx, group.transform.ty);
                return covers(areas, &group.frame, p, depth + 1);
            }
            FrameItem::Text(text) if text.width() > Abs::zero() => {
                (p.x, p.x + text.width(), p.y - text.size * 0.7, p.y + text.size * 0.2)
            }
            FrameItem::Image(_, size, _) => (p.x, p.x + size.x, p.y, p.y + size.y),
            _ => return false,
        };
        areas.iter().any(|a| a.x0 < x1 && a.x1 > x0 && a.y0 < y1 && a.y1 > y0)
    })
}

/// The styles that carry the areas, shifted up by `y`.
pub fn styles(areas: &[Area], y: Abs) -> Option<Styles> {
    let list: Vec<EcoString> = areas
        .iter()
        .filter(|a| a.y1 > y)
        .map(|a| {
            let v = [a.x0, a.x1, a.y0 - y, a.y1 - y].map(|v| v.to_pt());
            ecow::eco_format!("{} {} {} {}", v[0], v[1], v[2], v[3])
        })
        .collect();
    (!list.is_empty())
        .then(|| DocumentElem::keywords.set(OneOrMultiple(list)).wrap().into())
}

/// The styles that end the effect inside of boxes.
pub fn reset() -> Styles {
    DocumentElem::keywords.set(OneOrMultiple(vec![])).wrap().into()
}

/// Reads the areas for a paragraph that starts at `left`.
pub fn areas(styles: StyleChain, left: Abs) -> Vec<Area> {
    styles
        .get_cloned(DocumentElem::keywords)
        .0
        .iter()
        .filter_map(|s| {
            let mut v = s.split(' ').map(|v| v.parse().ok().map(Abs::pt));
            let mut next = || v.next().flatten();
            Some(Area {
                x0: next()? - left,
                x1: next()? - left,
                y0: next()?,
                y1: next()?,
            })
        })
        .collect()
}

/// The rest of an object that breaks across pages.
#[derive(Debug, Clone, Hash)]
pub struct Rest {
    pub frames: Vec<Frame>,
    pub x: Abs,
    pub alone: bool,
}

/// Where a line goes.
#[derive(Debug, Copy, Clone)]
pub struct Slot {
    /// How far the line is moved down.
    pub down: Abs,
    pub x: Abs,
    pub width: Abs,
}

/// Finds the place for a line of height `h` at `y`, in which `need` fits. Word
/// uses any space beside an object and puts a word that is too long below it.
pub fn slot(areas: &[Area], width: Abs, y: Abs, h: Abs, need: Abs) -> Slot {
    let eps = Abs::pt(0.01);
    let mut down = Abs::zero();
    // Every round passes at least one area.
    for _ in 0..=areas.len() {
        let top = y + down;
        let mut hit: Vec<_> = areas
            .iter()
            .filter(|a| a.y0 + eps < top + h && a.y1 > top + eps && a.x1 > Abs::zero() && a.x0 < width)
            .collect();
        if hit.is_empty() {
            break;
        }
        hit.sort_by_key(|a| a.x0);
        let mut best = (Abs::zero(), -eps);
        let mut at = Abs::zero();
        for (x0, x1) in hit.iter().map(|a| (a.x0, a.x1)).chain([(width, width)]) {
            if x0.min(width) - at > best.1 + eps {
                best = (at, x0.min(width) - at);
            }
            at.set_max(x1);
        }
        if best.1 + eps >= need.min(width) && best.1 >= Abs::zero() {
            return Slot { down, x: best.0, width: best.1 };
        }
        down = hit.iter().map(|a| a.y1).min().unwrap_or(top) - y;
    }
    Slot { down, x: Abs::zero(), width }
}

/// Clips a block. The content of a table row with an exact height begins with the metadata
/// element `pf-cut`: only its text ends at the edge of the row, not the objects placed in it.
pub fn clip(frame: &mut Frame, curve: Curve) {
    let cut = frame.items().any(|(_, item)| {
        let FrameItem::Tag(Tag::Start(content, _)) = item else { return false };
        content.to_packed::<MetadataElem>().is_some_and(
            |m| matches!(&m.value, Value::Str(s) if s.as_str() == "pf-cut"),
        )
    });
    if cut && has_objects(frame, 0) {
        *frame = clip_text(frame, &curve, 0);
    } else {
        frame.clip(curve);
    }
}

/// Whether objects are placed somewhere in a frame.
fn has_objects(frame: &Frame, depth: usize) -> bool {
    frame.items().any(|(_, item)| match item {
        FrameItem::Tag(Tag::Start(content, _)) => content.is::<PlaceElem>(),
        FrameItem::Group(group) if depth < 32 => has_objects(&group.frame, depth + 1),
        _ => false,
    })
}

/// The frame with everything clipped but the objects placed in it.
fn clip_text(frame: &Frame, curve: &Curve, depth: usize) -> Frame {
    let mut out = Frame::new(frame.size(), frame.kind());
    if frame.has_baseline() {
        out.set_baseline(frame.baseline());
    }
    // What stands between two objects is clipped as a whole.
    let mut layer = Frame::soft(frame.size());
    let flush = |layer: &mut Frame, out: &mut Frame| {
        if !layer.is_empty() {
            let mut full = std::mem::replace(layer, Frame::soft(frame.size()));
            full.clip(curve.clone());
            out.push_frame(Point::zero(), full);
        }
    };
    let mut object = None;
    for (pos, item) in frame.items() {
        let inside = object.is_some();
        match item {
            FrameItem::Tag(Tag::Start(content, _))
                if !inside && content.is::<PlaceElem>() =>
            {
                object = content.location();
            }
            FrameItem::Tag(Tag::End(location, ..)) if object == Some(*location) => {
                object = None;
            }
            _ => {}
        }
        match item {
            _ if inside || object.is_some() => {
                flush(&mut layer, &mut out);
                out.push(*pos, item.clone());
            }
            FrameItem::Tag(_) if layer.is_empty() => out.push(*pos, item.clone()),
            FrameItem::Group(group)
                if group.clip.is_none()
                    && group.transform == Transform::identity()
                    && has_objects(&group.frame, depth) =>
            {
                flush(&mut layer, &mut out);
                let mut group = group.clone();
                let mut curve = curve.clone();
                curve.translate(-*pos);
                group.frame = clip_text(&group.frame, &curve, depth + 1);
                out.push(*pos, FrameItem::Group(group));
            }
            _ => layer.push(*pos, item.clone()),
        }
    }
    flush(&mut layer, &mut out);
    out
}
