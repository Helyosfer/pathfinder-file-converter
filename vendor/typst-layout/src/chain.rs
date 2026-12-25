//! pathfinder: The text of linked frames (OpenDocument).
//!
//! A block whose body begins with the metadata element
//! `pf-chain <id> <index> <columns> <gap> <align>;<height>;<height>…`
//! shows one piece of a text that runs through several frames: `index` is the
//! frame's place among the heights, each of which is the room for text in one
//! frame. All blocks of a chain have the same body and lay it out in the same
//! way, so that the work is done once. What is left at the end stays in the last
//! frame and may reach below it. A single frame is a chain of its own (`-` as id):
//! its text is laid out as if there were room for it, instead of being piled up
//! at its lower edge. `align` tells how much of the spare room of such a frame
//! is above the text. A last height of `auto` is a frame that grows with its text.

use typst_library::diag::SourceResult;
use typst_library::engine::Engine;
use typst_library::foundations::{Content, SequenceElem, StyleChain, Value};
use typst_library::introspection::{Location, Locator, MetadataElem};
use typst_library::layout::{
    Abs, Axes, Frame, FrameItem, Point, Region, Regions, Size, Transform,
};
use typst_utils::hash128;

/// Which piece of the text a block shows.
#[derive(Debug, Clone, PartialEq, Hash)]
pub struct Chain {
    id: Option<u64>,
    index: usize,
    columns: usize,
    gap: Abs,
    /// In thousandths.
    align: i64,
    heights: Vec<Abs>,
    grows: bool,
}

/// Reads the chain that a block's body announces, and the text behind it.
pub fn read(body: &Content) -> Option<(Chain, Content)> {
    let all = &body.to_packed::<SequenceElem>()?.children;
    let Value::Str(text) = &all.first()?.to_packed::<MetadataElem>()?.value else {
        return None;
    };
    let mut parts = text.strip_prefix("pf-chain ")?.split(';');
    let mut head = parts.next()?.split(' ');
    let id = head.next()?.parse().ok();
    let mut next = || head.next()?.parse::<f64>().ok().filter(|v| v.is_finite());
    let (index, columns) = (next()? as usize, (next()? as usize).clamp(1, 20));
    let (gap, align) = (Abs::pt(next()?), (next()? * 1e3) as i64);
    let mut grows = false;
    let mut heights = vec![];
    for h in parts {
        grows = h == "auto";
        heights.push(if grows { Abs::inf() } else { Abs::pt(h.parse().ok()?) });
    }
    if index >= heights.len() {
        return None;
    }
    let chain = Chain { id, index, columns, gap, align, heights, grows };
    Some((chain, Content::sequence(all[1..].iter().cloned())))
}

impl Chain {
    pub fn layout(
        &self,
        text: &Content,
        engine: &mut Engine,
        locator: Locator,
        styles: StyleChain,
        region: Region,
    ) -> SourceResult<Frame> {
        let n = self.columns;
        let spare = region.size.x - self.gap * (n as f64 - 1.0);
        let width = (spare / n as f64).max(Abs::pt(1.0));
        // The same text in the same place for every frame of the chain.
        let locator = match self.id {
            Some(id) => {
                Locator::synthesize(Location::new(hash128(&("pf-chain", id))))
            }
            None => locator,
        };
        let mut rooms: Vec<Abs> =
            self.heights.iter().flat_map(|h| std::iter::repeat_n(*h, n)).collect();
        let last = rooms.len() - n;
        let mut lay = |rooms: &[Abs]| {
            crate::layout_fragment(
                engine,
                text,
                locator.relayout(),
                styles,
                Regions {
                    size: Size::new(width, rooms[0]),
                    expand: Axes::new(true, false),
                    full: rooms[0],
                    backlog: &rooms[1..],
                    last: None,
                },
            )
        };
        // A frame that grows is as high as its columns need to be.
        if self.grows && n > 1 {
            let mut low = Abs::zero();
            let mut high = lay(&rooms)?
                .into_frames()
                .get(last)
                .map_or(Abs::zero(), |f| f.height());
            while high - low > Abs::pt(1.0) {
                let mid = (low + high) / 2.0;
                rooms[last..].fill(mid);
                // One more room tells whether something was left.
                rooms.push(Abs::inf());
                let fits = lay(&rooms)?.len() < rooms.len();
                rooms.pop();
                if fits { high = mid } else { low = mid }
            }
            rooms[last..].fill(high);
        }
        let end = rooms.len() - 1;
        if !self.grows || n > 1 {
            rooms[end] = Abs::inf();
        }
        let mut pieces = lay(&rooms)?.into_frames();
        let from = self.index * n;
        let own: Vec<Frame> =
            pieces.drain(from.min(pieces.len())..).take(n).collect();
        let tall = own.iter().map(|f| f.height()).max().unwrap_or_default();
        let room = if region.expand.y { region.size.y } else { tall };
        let down = (room - tall).max(Abs::zero()) * (self.align as f64 / 1e3);
        let mut out = Frame::soft(Size::new(region.size.x, room));
        for (i, frame) in own.into_iter().enumerate() {
            let x = (width + self.gap) * i as f64;
            let end = if region.expand.y { room } else { Abs::inf() };
            out.push_frame(Point::new(x, down), drop_unseen(&frame, end, 0));
        }
        Ok(out)
    }
}

/// Removes text that begins below `end`: nobody sees it, but it could be copied.
fn drop_unseen(frame: &Frame, end: Abs, depth: usize) -> Frame {
    if frame.height() <= end || depth > 12 {
        return frame.clone();
    }
    let mut out = Frame::new(frame.size(), frame.kind());
    if frame.has_baseline() {
        out.set_baseline(frame.baseline());
    }
    for (pos, item) in frame.items() {
        let item = match item {
            FrameItem::Group(group) if group.transform == Transform::identity() => {
                let mut group = group.clone();
                group.frame = drop_unseen(&group.frame, end - pos.y, depth + 1);
                FrameItem::Group(group)
            }
            FrameItem::Text(text)
                if pos.y - text.font.metrics().ascender.at(text.size) >= end =>
            {
                continue;
            }
            FrameItem::Link(..) if pos.y >= end => continue,
            other => other.clone(),
        };
        out.push(*pos, item);
    }
    out
}
