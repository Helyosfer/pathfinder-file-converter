//! pathfinder: Sections that begin in the middle of a page. The pages after the
//! one on which such a section begins have its top and bottom margins; if it
//! begins at the very top of a page, that page has them, too.
//!
//! A section is announced by a metadata element in the page's flow:
//! `pf-section <top> <bottom> <height>`, with the height that is left for text.

use typst_library::foundations::Value;
use typst_library::introspection::{MetadataElem, Tag};
use typst_library::layout::{Abs, Frame, FrameItem};

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Section {
    pub top: Abs,
    pub bottom: Abs,
    pub height: Abs,
}

/// Reads the section that a tag announces.
pub fn read(tag: &Tag) -> Option<Section> {
    let Tag::Start(content, _) = tag else { return None };
    let Value::Str(text) = &content.to_packed::<MetadataElem>()?.value else {
        return None;
    };
    let mut v = text.strip_prefix("pf-section ")?.split(' ').map(|v| v.parse().ok());
    let mut next = || v.next().flatten().map(Abs::pt);
    Some(Section { top: next()?, bottom: next()?, height: next()? })
}

/// The section that begins at the top of the page and the last one on it.
pub fn on_page(frame: &Frame) -> (Option<Section>, Option<Section>) {
    fn walk(frame: &Frame, y: Abs, depth: usize, out: &mut Vec<(Abs, Section)>) {
        for (pos, item) in frame.items() {
            match item {
                FrameItem::Group(group) if depth < 4 => {
                    walk(&group.frame, y + pos.y, depth + 1, out)
                }
                FrameItem::Tag(tag) => {
                    out.extend(read(tag).map(|section| (y + pos.y, section)))
                }
                _ => {}
            }
        }
    }
    let mut found = vec![];
    walk(frame, Abs::zero(), 0, &mut found);
    let top = found.iter().rev().find(|(y, _)| *y < Abs::pt(0.5)).map(|f| f.1);
    (top, found.last().map(|f| f.1))
}
