//! Hücresinin kenarında kesilen yazının görünmeyen harfleri PDF'e yazılmaz: LibreOffice de yazmaz.
//! Yazılsaydı görünmezlerdi ama kopyalanan yazıda komşu hücreninkiyle karışırlardı. Sayfanın
//! kenarında kesilen yazı bütün kalır (`cutp`).

use typst::foundations::Value;
use typst::introspection::{MetadataElem, Tag};
use typst::layout::{Abs, Frame, FrameItem, Point, Transform};
use typst::text::TextItem;
use typst_layout::Page;

/// Görünen alan: sol, üst, sağ, alt.
#[derive(Clone, Copy)]
struct Window([Abs; 4]);

pub(super) fn trimmed(page: &Page) -> Page {
    Page {
        frame: walk(&page.frame, None, 0),
        ..page.clone()
    }
}

/// Kutunun sayfanın kenarında duran yanları: sol, sağ.
fn page_edges(frame: &Frame, depth: usize) -> Option<(bool, bool)> {
    frame.items().find_map(|(_, item)| match item {
        FrameItem::Tag(Tag::Start(c, _)) => match &c.to_packed::<MetadataElem>()?.value {
            Value::Str(s) => {
                let sides = s.strip_prefix("pf-page ")?;
                Some((sides.contains('l'), sides.contains('r')))
            }
            _ => None,
        },
        FrameItem::Group(g) if depth < 2 && g.clip.is_none() => page_edges(&g.frame, depth + 1),
        _ => None,
    })
}

fn walk(frame: &Frame, window: Option<Window>, depth: usize) -> Frame {
    let mut out = Frame::new(frame.size(), frame.kind());
    if frame.has_baseline() {
        out.set_baseline(frame.baseline());
    }
    for (pos, item) in frame.items() {
        let item = match item {
            FrameItem::Group(g)
                if depth < 16 && (window.is_none() || g.transform == Transform::identity()) =>
            {
                let mut inner = window
                    .map(|Window(w)| [w[0] - pos.x, w[1] - pos.y, w[2] - pos.x, w[3] - pos.y]);
                if g.clip.is_some() {
                    let (left, right) = page_edges(&g.frame, 0).unwrap_or_default();
                    let far = |edge| if edge { Abs::inf() } else { Abs::zero() };
                    let (w, h) = (g.frame.width(), g.frame.height());
                    let own = [-far(left), Abs::zero(), w + far(right), h];
                    let w = inner.unwrap_or(own);
                    inner = Some([
                        w[0].max(own[0]),
                        w[1].max(own[1]),
                        w[2].min(own[2]),
                        w[3].min(own[3]),
                    ]);
                }
                let mut g = g.clone();
                g.frame = walk(&g.frame, inner.map(Window), depth + 1);
                FrameItem::Group(g)
            }
            FrameItem::Text(t) => match window {
                None => item.clone(),
                Some(w) => {
                    if let Some((x, t)) = seen(t, *pos, w) {
                        out.push(Point::new(x, pos.y), FrameItem::Text(t));
                    }
                    continue;
                }
            },
            other => other.clone(),
        };
        out.push(*pos, item);
    }
    out
}

/// Yazının görünen harfleri ve başladığı yer.
fn seen(
    t: &TextItem,
    at: Point,
    Window([left, top, right, bottom]): Window,
) -> Option<(Abs, TextItem)> {
    let m = t.font.metrics();
    if at.y - m.ascender.at(t.size) >= bottom || at.y - m.descender.at(t.size) <= top {
        return None;
    }
    let mut x = at.x;
    let mut from = None;
    let (mut start, mut end) = (x, 0);
    for (i, g) in t.glyphs.iter().enumerate() {
        let next = x + g.x_advance.at(t.size);
        // Birleşen işaretler (genişliği 0) önceki harfindir.
        if next > left && x < right || x == next && from.is_some() && end == i {
            if from.is_none() {
                (from, start) = (Some(i), x);
            }
            end = i + 1;
        }
        x = next;
    }
    let from = from?;
    if from == 0 && end == t.glyphs.len() {
        return Some((at.x, t.clone()));
    }
    let mut glyphs = t.glyphs[from..end].to_vec();
    let lo = glyphs.iter().map(|g| g.range.start).min()?;
    let hi = glyphs.iter().map(|g| g.range.end).max()?;
    let text = t.text.get(usize::from(lo)..usize::from(hi))?;
    for g in &mut glyphs {
        g.range = g.range.start - lo..g.range.end - lo;
    }
    Some((
        start,
        TextItem {
            text: text.into(),
            glyphs,
            ..t.clone()
        },
    ))
}
