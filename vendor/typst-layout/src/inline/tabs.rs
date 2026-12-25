//! pathfinder: Tab stops, laid out as Word does.
//!
//! A tab is horizontal spacing with an amount from [`MARK`] on; what it may draw
//! (leaders, an underline) follows it as boxes with fractional widths from
//! [`MARK`] on. The paragraph's stops arrive as a metadata element:
//!
//! `pf-tabs <page> <left> <room> <step> <flags>;<at><kind><lead>;…`

use typst_library::foundations::{Packed, StyleChain, Value};
use typst_library::introspection::{Locator, MetadataElem, Tag};
use typst_library::layout::{Abs, BoxElem, Dir, RepeatElem};

use super::line::{ItemEntry, Items};
use super::*;

/// Spacing amounts from here on are tabs: + 0 goes to the next stop, + 1 and + 2
/// put what follows at the end and in the middle of the line, + 3 comes from a
/// list label and may be followed by a line break.
pub const MARK: f64 = 9_000_000.0;

/// A tab, and what it draws depending on the stop it reaches.
#[derive(Debug)]
pub struct TabItem<'a> {
    pub kind: u8,
    pub leads: Vec<(u8, &'a Packed<BoxElem>, Locator<'a>, StyleChain<'a>)>,
}

impl TabItem<'_> {
    /// The character that stands for the tab in the paragraph's text.
    pub fn textual(&self) -> &'static str {
        if self.kind == 3 { " " } else { "\t" }
    }
}

/// The index of a mark, if `amount` is one.
pub fn mark(amount: f64) -> Option<u8> {
    (MARK..MARK + 32.0).contains(&amount).then(|| (amount - MARK).round() as u8)
}

#[derive(Debug, Copy, Clone, PartialEq)]
enum Kind {
    Left,
    Center,
    Right,
    Decimal,
}

#[derive(Debug, Copy, Clone)]
struct Stop {
    at: Abs,
    kind: Kind,
    lead: u8,
    /// Whether it is one of the paragraph's own stops, not one of the grid.
    own: bool,
}

/// The tab stops of a paragraph. All positions are measured from the edge of the
/// text area, not from the paragraph's indent.
#[derive(Debug, Clone)]
pub struct Stops {
    /// The distance of the text area from the edge of the page.
    page: Abs,
    /// Where the paragraph's lines start.
    left: Abs,
    /// The width of the text area.
    room: Abs,
    /// The distance of the default stops.
    step: Abs,
    /// A tab that reaches no stop takes no space instead of ending the line.
    still: bool,
    /// The same, but only for the paragraph's own stops.
    past: bool,
    list: Vec<Stop>,
}

impl Stops {
    /// The stops of a paragraph that doesn't tell.
    pub fn plain(room: Abs) -> Self {
        Self {
            page: Abs::zero(),
            left: Abs::zero(),
            room,
            step: Abs::pt(36.0),
            still: false,
            past: false,
            list: vec![],
        }
    }

    /// Reads the stops from the paragraph's metadata.
    pub fn read(tag: &Tag) -> Option<Self> {
        let Tag::Start(content, _) = tag else { return None };
        let Value::Str(text) = &content.to_packed::<MetadataElem>()?.value else {
            return None;
        };
        let mut parts = text.strip_prefix("pf-tabs ")?.split(';');
        let mut head = parts.next()?.split(' ');
        let mut next = || head.next()?.parse().ok().map(Abs::pt);
        let (page, left, room, step) = (next()?, next()?, next()?, next()?);
        let flags = head.next().unwrap_or("");
        let list = parts
            .filter_map(|p| {
                let split = p.find(|c: char| c.is_ascii_alphabetic())?;
                let mut rest = p[split..].chars();
                Some(Stop {
                    at: Abs::pt(p[..split].parse().ok()?),
                    kind: match rest.next()? {
                        'c' => Kind::Center,
                        'r' => Kind::Right,
                        'd' => Kind::Decimal,
                        _ => Kind::Left,
                    },
                    lead: rest.as_str().parse().unwrap_or(0),
                    own: true,
                })
            })
            .collect();
        Some(Self {
            page,
            left,
            room,
            step: step.max(Abs::pt(1.0)),
            still: flags.contains('s'),
            past: flags.contains('p'),
            list,
        })
    }

    /// The first stop behind `x`. A stop exactly at `x` isn't behind it.
    fn next(&self, x: Abs) -> Stop {
        let eps = Abs::pt(0.05);
        self.list.iter().find(|s| s.at > x + eps).copied().unwrap_or_else(|| {
            let n = ((x + eps) / self.step).floor() + 1.0;
            Stop { at: self.step * n, kind: Kind::Left, lead: 0, own: false }
        })
    }

    /// Where the grid of leaders starts for a line position.
    pub fn grid(&self, x: Abs) -> Abs {
        self.page + self.left + x
    }
}

/// How the tabs change the line.
#[derive(Debug, Clone)]
pub struct Placed {
    /// The line may go into the paragraph's end indent by this much.
    pub spill: Abs,
    /// A tab reaches no stop: the line has to end before it.
    pub over: bool,
    /// The items behind the last tab. Only their spaces are adjusted when the
    /// line is justified.
    pub free: Range,
}

impl Default for Placed {
    fn default() -> Self {
        Self { spill: Abs::zero(), over: false, free: 0..usize::MAX }
    }
}

impl Placed {
    /// The width that a line of the given width needs to fit.
    pub fn need(&self, width: Abs) -> Abs {
        if self.over { Abs::inf() } else { width - self.spill }
    }
}

/// Gives the tabs of a line their widths.
///
/// The line starts `shift` behind the paragraph's edge and is `width` wide.
pub fn place<'a>(
    p: &'a Preparation<'a>,
    items: &mut Items<'a>,
    shift: Abs,
    width: Abs,
) -> Placed {
    let mut out = Placed::default();
    let Some(stops) = &p.tabs else { return out };
    let count = items.len();
    let rtl = p.config.dir == Dir::RTL;
    let at = |k: usize| if rtl { count - 1 - k } else { k };

    let end = stops.left + shift + width;
    let mut x = stops.left + shift;
    let mut empty = true;
    for k in 0..count {
        let tab = match &items[at(k)].1 {
            ItemEntry::Ref(item) => match *item {
                Item::Tab(tab) => Some(tab),
                _ => None,
            },
            ItemEntry::Box(_) => None,
        };
        let Some(tab) = tab else {
            let item = &*items[at(k)].1;
            x += item.natural_width();
            empty &= matches!(item, Item::Absolute(..)) || item.natural_width().is_zero();
            continue;
        };
        // The text up to the next tab is what the stop aligns.
        let rest = || {
            (k + 1..count)
                .map(|k| &*items[at(k)].1)
                .take_while(|item| !matches!(item, Item::Tab(_)))
        };
        let after = || rest().map(Item::natural_width).sum::<Abs>();
        let mut lead = 0;
        let gap = match tab.kind {
            1 => end - x - after(),
            2 => (end - x) / 2.0 - after() / 2.0,
            _ => {
                let stop = stops.next(x);
                lead = stop.lead;
                match stop.kind {
                    Kind::Left if stop.at > stops.room + Abs::pt(0.5) => {
                        // Behind the text area there is no stop to reach.
                        if stop.lead != 0 {
                            end - x
                        } else {
                            let free = stops.still || stops.past && stop.own;
                            out.over |= !free && !empty;
                            Abs::zero()
                        }
                    }
                    Kind::Left => {
                        // It may be in the end indent; the line goes on there.
                        if stop.at > end && shift.is_zero() {
                            out.spill = stops.room - end;
                        }
                        stop.at - x
                    }
                    // The other stops aren't left of the end of the line.
                    Kind::Right => stop.at.min(end) - x - after(),
                    Kind::Decimal => stop.at.min(end) - x - before_point(rest()),
                    Kind::Center => {
                        let after = after();
                        (stop.at - x - after / 2.0).min(end - x - after)
                    }
                }
            }
        }
        .max(Abs::zero());
        x += gap;
        empty = false;
        out.free = if rtl { 0..count - 1 - k } else { k + 1..count };
        // An underline is drawn whatever the stop says.
        let lead = [9, lead].into_iter().filter(|l| *l != 0);
        let lead = lead
            .filter_map(|l| tab.leads.iter().position(|(n, ..)| *n == l))
            .next();
        items[at(k)].1 = Item::Gap(tab, gap, lead).into();
    }
    out
}

/// The width of the text before the decimal point, or of all of it.
fn before_point<'b, 'a: 'b>(items: impl Iterator<Item = &'b Item<'a>>) -> Abs {
    let mut sum = Abs::zero();
    for item in items {
        let Item::Text(shaped) = item else {
            sum += item.natural_width();
            continue;
        };
        for glyph in shaped.glyphs.iter() {
            if matches!(glyph.c, '.' | ',') {
                return sum;
            }
            sum += glyph.x_advance.at(glyph.size);
        }
    }
    sum
}

/// The body that a leader repeats.
pub fn repeated<'b>(
    elem: &'b Packed<BoxElem>,
    styles: StyleChain<'b>,
) -> Option<&'b Packed<RepeatElem>> {
    elem.body.get_ref(styles).as_ref()?.to_packed::<RepeatElem>()
}
