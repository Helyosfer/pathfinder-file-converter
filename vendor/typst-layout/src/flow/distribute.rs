use typst_library::diag::SourceResult;
use typst_library::engine::Engine;
use typst_library::introspection::Tag;
use typst_library::layout::{
    Abs, Axes, Dir, FixedAlignment, Fr, Frame, FrameItem, PlacementScope, Point, Region,
    Regions, Rel, Size,
};
use typst_utils::Numeric;

use crate::wrap::{self, Area};

use super::compose::{Early, footnote_marks, shows_something};
use super::{
    Child, Composer, FlowMode, FlowResult, LineChild, MultiChild, MultiSpill, PlacedChild,
    SingleChild, Stop, Work, is_full, may_progress,
};

/// Distributes as many children as fit from `composer.work` into the first
/// region and returns the resulting frame.
pub fn distribute(composer: &mut Composer, regions: Regions) -> FlowResult<Frame> {
    let mut distributor = Distributor {
        composer,
        regions,
        items: vec![],
        sticky: None,
        stickable: None,
        areas: vec![],
        stretch: Abs::zero(),
        full: regions.size.y,
    };
    let init = distributor.snapshot();
    let forced = match distributor.run() {
        Ok(()) => distributor.composer.work.done(),
        Err(Stop::Finish(forced)) => forced,
        Err(err) => return Err(err),
    };
    let region = Region::new(regions.size, regions.expand);
    distributor.finalize(region, init, forced)
}

/// State for distribution.
///
/// See [Composer] regarding lifetimes.
struct Distributor<'a, 'b, 'x, 'y, 'z> {
    /// The composer that is used to handle insertions.
    composer: &'z mut Composer<'a, 'b, 'x, 'y>,
    /// Regions which are continuously shrunk as new items are added.
    regions: Regions<'z>,
    /// Already laid out items, not yet aligned.
    items: Vec<Item<'a, 'b>>,
    /// A snapshot which can be restored to migrate a suffix of sticky blocks to
    /// the next region.
    sticky: Option<DistributionSnapshot<'a, 'b>>,
    /// Whether the current group of consecutive sticky blocks are still sticky
    /// and may migrate with the attached frame. This is `None` while we aren't
    /// processing sticky blocks. On the first sticky block, this will become
    /// `Some(true)` if migrating sticky blocks as usual would make a
    /// difference - this is given by `regions.may_progress()`. Otherwise, it
    /// is set to `Some(false)`, which is usually the case when the first
    /// sticky block in the group is at the very top of the page (then,
    /// migrating it would just lead us back to the top of the page, leading
    /// to an infinite loop). In that case, all sticky blocks of the group are
    /// also disabled, until this is reset to `None` on the first non-sticky
    /// frame we find.
    ///
    /// While this behavior of disabling stickiness of sticky blocks at the
    /// very top of the page may seem non-ideal, it is only problematic (that
    /// is, may lead to orphaned sticky blocks / headings) if the combination
    /// of 'sticky blocks + attached frame' doesn't fit in one page, in which
    /// case there is nothing Typst can do to improve the situation, as sticky
    /// blocks are supposed to always be in the same page as the subsequent
    /// frame, but that is impossible in that case, which is thus pathological.
    stickable: Option<bool>,
    /// pathfinder: Areas that text flows around.
    areas: Vec<Area>,
    /// pathfinder: Where the lowest object ends that makes its container taller.
    stretch: Abs,
    /// pathfinder: The initial height of the region.
    full: Abs,
}

/// pathfinder: The part of a block that is on this page, and the rest of it.
type Laid<'a, 'b> = (Frame, Option<MultiSpill<'a, 'b>>);

/// A snapshot of the distribution state.
struct DistributionSnapshot<'a, 'b> {
    work: Work<'a, 'b>,
    items: usize,
}

/// A laid out item in a distribution.
enum Item<'a, 'b> {
    /// An introspection tag.
    Tag(&'a Tag),
    /// Absolute spacing and its weakness level.
    Abs(Abs, u8),
    /// Fractional spacing or a fractional block.
    Fr(Fr, u8, Option<&'b SingleChild<'a>>),
    /// A frame for a laid out line or block.
    Frame(Frame, Axes<FixedAlignment>),
    /// A frame for an absolutely (not floatingly) placed child.
    Placed(Frame, &'b PlacedChild<'a>),
    /// pathfinder: A frame at a fixed position in the region.
    Fixed(Frame, Point),
}

impl Item<'_, '_> {
    /// Whether this item should be migrated to the next region if the region
    /// consists solely of such items.
    fn migratable(&self) -> bool {
        match self {
            Self::Tag(_) => true,
            Self::Frame(frame, _) => {
                frame.size().is_zero()
                    && frame.items().all(|(_, item)| {
                        matches!(item, FrameItem::Link(_, _) | FrameItem::Tag(_))
                    })
            }
            Self::Placed(_, placed) => !placed.float,
            _ => false,
        }
    }
}

impl<'a, 'b> Distributor<'a, 'b, '_, '_, '_> {
    /// Distributes content into the region.
    fn run(&mut self) -> FlowResult<()> {
        // pathfinder: Columns left empty by a page break.
        if self.composer.work.skip > 0 {
            self.composer.work.skip -= 1;
            return Err(Stop::Finish(true));
        }

        // pathfinder: Objects that continue from the previous region.
        for mut rest in std::mem::take(&mut self.composer.work.rests) {
            if rest.frames.is_empty() {
                continue;
            }
            let frame = rest.frames.remove(0);
            self.areas.extend(Area::of(&frame, rest.x, Abs::zero(), rest.alone));
            self.stretch.set_max(frame.height());
            self.items.push(Item::Fixed(frame, Point::with_x(rest.x)));
            if !rest.frames.is_empty() {
                self.composer.work.rests.push(rest);
            }
        }

        if !self.composer.work.rests.is_empty() {
            return Err(Stop::Finish(false));
        }

        // pathfinder: Objects that belong to text further down.
        for i in 0..self.composer.early.len() {
            let early = &self.composer.early[i];
            if early.column != self.composer.column {
                continue;
            }
            let (frame, pos) = (early.frame.clone(), early.pos);
            self.areas.extend(early.areas.iter().copied());
            self.stretch.set_max(pos.y + frame.height());
            self.composer
                .footnotes(&self.regions, &frame, Abs::zero(), true, true)?;
            self.items.push(Item::Fixed(frame, pos));
        }

        // First, handle spill of a breakable block.
        if let Some(spill) = self.composer.work.spill.take() {
            self.skip_areas(Abs::zero(), self.regions.base().x);
            self.multi_spill(spill)?;
        }

        // If spill are taken care of, process children until no space is left
        // or no children are left.
        while let Some(child) = self.composer.work.head() {
            // pathfinder: See `finalize`.
            if self.composer.until == Some(self.composer.work.children.len()) {
                return Err(Stop::Finish(false));
            }
            self.child(child)?;
            self.composer.work.advance();
        }

        // pathfinder: A container is at least as tall as the objects in it.
        if self.composer.config.mode != FlowMode::Root {
            let y = self.y();
            let end = self.stretch;
            if end > y {
                self.regions.size.y -= end - y;
                self.items.push(Item::Abs(end - y, 0));
            }
        }

        Ok(())
    }

    /// Processes a single child.
    ///
    /// - Returns `Ok(())` if the child was successfully processed.
    /// - Returns `Err(Stop::Finish)` if a region break should be triggered.
    /// - Returns `Err(Stop::Relayout(_))` if the region needs to be relayouted
    ///   due to an insertion (float/footnote).
    /// - Returns `Err(Stop::Error(_))` if there was a fatal error.
    fn child(&mut self, child: &'b Child<'a>) -> FlowResult<()> {
        match child {
            Child::Tag(tag) => self.tag(tag),
            Child::Rel(amount, weakness) => self.rel(*amount, *weakness),
            Child::Fr(fr, weakness) => self.fr(*fr, *weakness),
            Child::Line(line) => self.line(line)?,
            Child::Single(single) => self.single(single)?,
            Child::Multi(multi) => self.multi(multi)?,
            Child::Placed(placed) => self.placed(placed)?,
            Child::Flush => self.flush()?,
            Child::Break(weak) => self.break_(*weak)?,
        }
        Ok(())
    }

    /// pathfinder: The current position in the region.
    fn y(&self) -> Abs {
        self.items
            .iter()
            .map(|item| match item {
                Item::Abs(v, _) => *v,
                Item::Frame(frame, _) => frame.height(),
                _ => Abs::zero(),
            })
            .sum()
    }

    /// pathfinder: Moves the flow below the areas that a block would touch.
    fn skip_areas(&mut self, x: Abs, width: Abs) {
        let y = self.y();
        let mut to = y;
        while let Some(a) = self.areas.iter().find(|a| {
            a.y0 < to + Abs::pt(1.0) && a.y1 > to && a.x0 < x + width && a.x1 > x
        }) {
            to = a.y1;
        }
        if to > y {
            self.regions.size.y -= to - y;
            self.items.push(Item::Abs(to - y, 0));
        }
    }

    /// pathfinder: Whether text that was already laid out stands in the areas.
    fn covers_text(&self, areas: &[Area]) -> bool {
        let width = self.regions.base().x;
        let mut y = Abs::zero();
        for item in &self.items {
            match item {
                Item::Abs(v, _) => y += *v,
                Item::Frame(frame, align) => {
                    let x = align.x.position(width - frame.width());
                    if wrap::covers(areas, frame, Point::new(x, y), 0) {
                        return true;
                    }
                    y += frame.height();
                }
                _ => {}
            }
        }
        false
    }

    /// pathfinder: Where a column begins in the text area.
    fn column_start(&self, column: usize) -> Abs {
        let columns = &self.composer.config.columns;
        let before = if columns.dir == Dir::LTR {
            column
        } else {
            (columns.count - 1).saturating_sub(column)
        };
        (columns.width + columns.gutter) * before as f64
    }

    /// pathfinder: An object whose place counts from the text area of the page, not from
    /// its column, tells so with a huge `dx`. Returns its place in this column.
    fn across(&self, x: Abs) -> Option<Abs> {
        let start = self.column_start(self.composer.column);
        (x > Abs::pt(5e4)).then(|| x - Abs::pt(1e5) - start)
    }

    /// pathfinder: Places an object that text flows around; see [`wrap`].
    fn reserve(&mut self, placed: &'b PlacedChild<'a>) -> FlowResult<()> {
        let kind = (placed.clearance.to_pt() / wrap::UNIT).floor();
        let flags = (placed.clearance.to_pt() - kind * wrap::UNIT).round() as i64;
        // Whether the place counts from the edge of the paper. The object tells the
        // top margin that it was calculated with; the page may have another one.
        let paper = kind >= 10.0;
        let kind = kind % 10.0;
        let shift = match self.composer.work.top.filter(|_| paper) {
            Some(top) => Abs::pt((flags >> 2) as f64 / 100.0) - top,
            None => Abs::zero(),
        };
        let alone = flags & 1 != 0;
        // Whether the object stays exactly where it was put.
        let exact = kind == 3.0 || flags & 2 != 0;
        // LibreOffice's rules: how far down an exact object may reach, or else the
        // space below the object that doesn't make its container taller.
        let libre = flags >> 2 > 0 && !paper;
        let reach = if libre {
            Abs::pt(((flags >> 2) - 1) as f64 / 10.0)
        } else {
            Abs::zero()
        };
        let id = std::ptr::from_ref(placed) as usize;
        let mut known = false;
        for early in self.composer.early.iter_mut().filter(|e| e.id == id) {
            (early.reached, known) = (true, true);
        }
        if known {
            return Ok(());
        }
        let frame = placed.layout(self.composer.engine, self.regions.base())?;
        let mut delta = placed.delta.zip_map(self.regions.base(), Rel::relative_to);
        let across = self.across(delta.x);
        delta.x = across.unwrap_or(delta.x);
        let y = self.y();

        if kind == 7.0 {
            if self.regions.may_break() {
                let count = self.composer.config.columns.count;
                self.composer.work.skip = count - self.composer.column % count - 1;
                self.composer.work.advance();
                return Err(Stop::Finish(true));
            }
            return Ok(());
        }
        if kind == 4.0 {
            self.skip_areas(delta.x, frame.width());
            return Ok(());
        }

        // The place of an object counts from above the space before its paragraph, in Word
        // also at the top of a page, where this space is gone. After a large space the
        // object would stand above the paper; then it begins with the paragraph.
        let lost = matches!(kind as i64, 1 | 5)
            && y.is_zero()
            && delta.y + frame.height() < Abs::pt(-30.0);
        let shift = if lost { shift + self.composer.work.gap } else { shift };
        let at = delta.y + shift;
        let mut top = match kind as i64 {
            1 | 5 => y + at,
            // At the start of the page, it may also stand above the text.
            2 | 6 if !paper || y > Abs::zero() => y.max(at),
            _ => at,
        };
        let mut frame = frame;
        if kind == 6.0
            && y > at + Abs::pt(1.0)
            && self.full.is_finite()
            && y + frame.height() > self.full
            && frame.height() <= self.full
            && may_progress(&self.regions)
            && self.items.iter().any(|i| matches!(i, Item::Frame(..)))
        {
            // The text is already behind the place of the object and there is no
            // room for it: it takes that place on the next page.
            return Err(Stop::Finish(false));
        }
        if kind >= 5.0
            && self.full.is_finite()
            && self.regions.may_break()
        {
            // Break the object across the pages.
            let regions = Regions {
                size: Size::new(self.regions.size.x, (self.full - top).max(Abs::zero())),
                expand: Axes::splat(false),
                ..self.regions
            };
            let mut frames =
                placed.layout_split(self.composer.engine, regions)?.into_frames();
            let first = frames.remove(0);
            if frames.is_empty() {
                frame = first;
            } else if (first.is_empty() || first.height() < Abs::pt(1.0))
                && self.items.iter().any(|i| matches!(i, Item::Frame(..)))
            {
                // Not even the start fits: everything goes to the next page.
                return Err(Stop::Finish(false));
            } else {
                // In Word, the text goes on beside the last part.
                self.composer.footnotes(
                    &self.regions,
                    &first,
                    Abs::zero(),
                    true,
                    true,
                )?;
                self.flush_tags();
                self.items.push(Item::Fixed(first, Point::new(delta.x, top)));
                self.composer.work.rests.push(wrap::Rest { frames, x: delta.x, alone });
                self.composer.work.advance();
                self.sticky = None;
                return Err(Stop::Finish(false));
            }
        } else if kind == 1.0
            && (!exact || libre && alone)
            && self.full.is_finite()
            && top + frame.height()
                > if exact { self.full.max(reach) } else { self.full } + Abs::pt(1.0)
            && frame.height() <= self.full
            && may_progress(&self.regions)
            && self.items.iter().any(|i| matches!(i, Item::Frame(..)))
        {
            // The object and its paragraph go to the next page.
            return Err(Stop::Finish(false));
        } else if self.full.is_finite() && (!exact || libre && kind != 3.0) {
            // An object doesn't reach below the end of the page.
            let end = if exact { self.full.max(reach) } else { self.full };
            top = top.min(end - frame.height()).max(Abs::zero().min(top));
        }

        // Text before the anchor makes way for the object, too. The object stays where
        // it was found, even if its anchor moves on to the next column.
        let areas = Area::of(&frame, delta.x, top, alone);

        // If its place counts from the page, it may stand in other columns, too. All of
        // them make way for it; the page is laid out again.
        let count = self.composer.config.columns.count;
        if across.is_some()
            && count > 1
            && !self.composer.refused.contains(&id)
            && self.composer.early.len() < 32
        {
            let own = self.composer.column;
            let width = self.composer.config.columns.width;
            let start = delta.x + self.column_start(own);
            let early = |column: usize, frame: Frame, x: Abs, pos: Point| Early {
                id,
                column,
                pos,
                areas: if x + Abs::pt(1.0) < width && x + frame.width() > Abs::pt(1.0) {
                    Area::of(&frame, x, top, alone)
                } else {
                    vec![]
                },
                frame,
                reached: true,
            };
            let others: Vec<Early> = (0..count)
                .filter(|column| *column != own)
                .map(|column| {
                    let x = start - self.column_start(column);
                    let mut other = early(column, frame.clone(), x, Point::zero());
                    other.frame = Frame::soft(Size::zero());
                    other
                })
                .filter(|other| !other.areas.is_empty())
                .collect();
            if !others.is_empty() {
                let pos = Point::new(delta.x, top);
                let mine = early(own, frame, delta.x, pos);
                self.composer.early.extend(others);
                self.composer.early.push(mine);
                return Err(Stop::Relayout(PlacementScope::Parent));
            }
        }

        if (flags & 2 == 0 || libre) && self.covers_text(&areas) {
            if !self.composer.refused.contains(&id) && self.composer.early.len() < 32 {
                self.composer.early.push(Early {
                    id,
                    column: self.composer.column,
                    frame,
                    pos: Point::new(delta.x, top),
                    areas,
                    reached: true,
                });
                return Err(Stop::Relayout(PlacementScope::Parent));
            }
            if may_progress(&self.regions) {
                return Err(Stop::Finish(false));
            }
        }

        // The object moves to the next page together with the paragraph.
        if (!exact || libre && kind == 1.0)
            && self.sticky.is_none()
            && *self.stickable.get_or_insert_with(|| may_progress(&self.regions))
            && self.items.iter().any(|i| matches!(i, Item::Frame(..)))
        {
            self.sticky = Some(self.snapshot());
        }

        // An object that leaves no space on the page for the paragraph it belongs
        // to doesn't displace any text.
        let base = self.regions.base();
        let line = Abs::pt(8.0);
        let below = wrap::slot(&areas, base.x, y, line, Abs::zero()).down;
        if exact || libre || !self.full.is_finite() || y + below + line < self.full {
            self.areas.extend(areas);
        }
        if flags & 2 == 0 {
            self.stretch.set_max(top + frame.height() - reach);
        }
        self.composer
            .footnotes(&self.regions, &frame, Abs::zero(), true, true)?;
        self.flush_tags();

        // The final position is relative to the flow or the region.
        let offset = match placed.align_y.unwrap_or_default() {
            Some(_) => top - delta.y,
            None => top - y - delta.y,
        };
        let mut outer = Frame::soft(Size::new(frame.width(), Abs::zero()));
        outer.push_frame(Point::with_y(offset), frame);
        self.items.push(Item::Placed(outer, placed));
        Ok(())
    }

    /// Processes a tag.
    fn tag(&mut self, tag: &'a Tag) {
        // pathfinder: The pages after this one may have another height.
        if self.composer.config.mode == FlowMode::Root
            && let Some(section) = super::section::read(tag)
        {
            self.regions.backlog = &[];
            self.regions.last = Some(section.height);
        }
        self.composer.work.tags.push(tag);
    }

    /// Generate items for pending tags.
    fn flush_tags(&mut self) {
        if !self.composer.work.tags.is_empty() {
            let tags = &mut self.composer.work.tags;
            self.items.extend(tags.iter().copied().map(Item::Tag));
            tags.clear();
        }
    }

    /// Processes relative spacing.
    fn rel(&mut self, amount: Rel<Abs>, weakness: u8) {
        let amount = amount.relative_to(self.regions.base().y);
        self.composer.work.gap = if weakness > 0 { amount } else { Abs::zero() };
        if weakness > 0 && !self.keep_weak_rel_spacing(amount, weakness) {
            return;
        }

        self.regions.size.y -= amount;
        self.items.push(Item::Abs(amount, weakness));
    }

    /// Processes fractional spacing.
    fn fr(&mut self, fr: Fr, weakness: u8) {
        if weakness > 0 && !self.keep_weak_fr_spacing(fr, weakness) {
            return;
        }

        // If we decided to keep the fr spacing, it's safe to trim previous
        // spacing as no stronger fr spacing can exist.
        self.trim_spacing();

        self.items.push(Item::Fr(fr, weakness, None));
    }

    /// Decides whether to keep weak spacing based on previous items. If there
    /// is a preceding weak spacing, it might be patched in place.
    fn keep_weak_rel_spacing(&mut self, amount: Abs, weakness: u8) -> bool {
        for item in self.items.iter_mut().rev() {
            match *item {
                // When previous weak relative spacing exists that's at most as
                // weak, we reuse the old item, set it to the maximum of both,
                // and discard the new item.
                Item::Abs(prev_amount, prev_weakness @ 1..) => {
                    if weakness <= prev_weakness
                        && (weakness < prev_weakness || amount > prev_amount)
                    {
                        self.regions.size.y -= amount - prev_amount;
                        *item = Item::Abs(amount, weakness);
                    }
                    return false;
                }
                // These are "peeked beyond" for spacing collapsing purposes.
                Item::Tag(_) | Item::Abs(_, 0) | Item::Placed(..) | Item::Fixed(..) => {}
                // Any kind of fractional spacing destructs weak relative
                // spacing.
                Item::Fr(.., None) => return false,
                // These naturally support the spacing.
                Item::Frame(..) | Item::Fr(.., Some(_)) => return true,
            }
        }
        false
    }

    /// Decides whether to keep weak fractional spacing based on previous items.
    /// If there is a preceding weak spacing, it might be patched in place.
    fn keep_weak_fr_spacing(&mut self, fr: Fr, weakness: u8) -> bool {
        for item in self.items.iter_mut().rev() {
            match *item {
                // When previous weak fr spacing exists that's at most as weak,
                // we reuse the old item, set it to the maximum of both, and
                // discard the new item.
                Item::Fr(prev_fr, prev_weakness @ 1.., None) => {
                    if weakness <= prev_weakness
                        && (weakness < prev_weakness || fr > prev_fr)
                    {
                        *item = Item::Fr(fr, weakness, None);
                    }
                    return false;
                }
                // These are "peeked beyond" for spacing collapsing purposes.
                // Weak absolute spacing, in particular, will be trimmed once
                // we push the fractional spacing.
                Item::Tag(_) | Item::Abs(..) | Item::Placed(..) | Item::Fixed(..) => {}
                // For weak + strong fr spacing, we keep both, same as for
                // weak + strong rel spacing.
                Item::Fr(.., None) => return true,
                // These naturally support the spacing.
                Item::Frame(..) | Item::Fr(.., Some(_)) => return true,
            }
        }
        false
    }

    /// Trims trailing weak spacing from the items.
    fn trim_spacing(&mut self) {
        for (i, item) in self.items.iter().enumerate().rev() {
            match *item {
                Item::Abs(amount, 1..) => {
                    self.regions.size.y += amount;
                    self.items.remove(i);
                    break;
                }
                Item::Fr(_, 1.., None) => {
                    self.items.remove(i);
                    break;
                }
                Item::Tag(_) | Item::Abs(..) | Item::Placed(..) | Item::Fixed(..) => {}
                Item::Frame(..) | Item::Fr(..) => break,
            }
        }
    }

    /// The amount of trailing weak spacing.
    fn weak_spacing(&mut self) -> Abs {
        for item in self.items.iter().rev() {
            match *item {
                Item::Abs(amount, 1..) => return amount,
                Item::Tag(_) | Item::Abs(..) | Item::Placed(..) | Item::Fixed(..) => {}
                Item::Frame(..) | Item::Fr(..) => break,
            }
        }
        Abs::zero()
    }

    /// Processes a line of a paragraph.
    fn line(&mut self, line: &'b LineChild) -> FlowResult<()> {
        // If the line doesn't fit and a followup region may improve things,
        // finish the region.
        if !self.regions.size.y.fits(line.frame.height()) && may_progress(&self.regions) {
            return Err(Stop::Finish(false));
        }

        // If the line's need, which includes its own height and that of
        // following lines grouped by widow/orphan prevention, does not fit into
        // the current region, but does fit into the next region, finish the
        // region.
        // pathfinder: Into any later one. The next one gets lower if a footnote goes there;
        // the line would then stay here, on a page that is already finished. It never
        // leaves the top of a page, which may be lower for the same reason.
        let mut later = self.regions.backlog.iter().copied().chain(self.regions.last);
        if !self.regions.size.y.fits(line.need)
            && self.regions.size.y + Abs::pt(0.1) < self.regions.full
            && later.any(|height| height.fits(line.need))
        {
            return Err(Stop::Finish(false));
        }

        self.frame(line.frame.clone(), line.align, false, false)
    }

    /// pathfinder: Whether the next block is the first one of the region.
    fn first(&self) -> bool {
        !self
            .items
            .iter()
            .any(|i| matches!(i, Item::Frame(f, _) if !f.height().is_zero()))
    }

    /// pathfinder: The room above the next block: none if it isn't the first one.
    fn room(&self, wanted: Abs) -> Abs {
        if self.first() && wanted < self.regions.size.y { wanted } else { Abs::zero() }
    }

    /// pathfinder: Lays out a block that can break together with its footnotes. They make
    /// the page lower. Rows that then don't fit anymore, or that have to stay with such
    /// rows, would move on without the footnotes. In that case, the block only gets the
    /// height that is left beside the footnotes, or that ends before the first of these rows.
    fn beside_footnotes(
        &mut self,
        (id, waits): (usize, bool),
        mut regions: Regions,
        layout: impl Fn(&mut Engine, Regions) -> SourceResult<Laid<'a, 'b>>,
    ) -> FlowResult<Laid<'a, 'b>> {
        // At the start of a page, rows win nothing by moving on: the next page
        // wouldn't be higher with their footnotes on it.
        let first = self.first();
        if first && self.composer.has_footnotes() {
            regions.full.set_min(regions.size.y);
        }
        let lower = |engine: &mut Engine, height: Abs| {
            let mut less = regions;
            less.size.y = height;
            if first {
                less.full = height;
            }
            layout(engine, less)
        };

        // The footnotes have got their places since the height was found.
        if let Some((_, height)) = self.composer.fitted.filter(|(of, _)| *of == id)
            && regions.size.y.fits(height)
        {
            let laid = lower(self.composer.engine, height)?;
            if self.composer.try_footnotes(&regions, &laid.0, true)?.is_none() {
                return Ok(laid);
            }
        }

        let usual = layout(self.composer.engine, regions)?;
        let mut laid = usual.clone();
        let mut height = regions.size.y;
        for step in 0..8 {
            let Some(trial) = self.composer.try_footnotes(&regions, &laid.0, true)? else {
                return Ok(laid);
            };
            let marks = footnote_marks(&laid.0);
            let at = |loc| marks.iter().find(|(_, l)| *l == loc).map(|(y, _)| *y);
            let waiting = trial.waiting.filter(|_| !waits).and_then(at);
            let left = regions.size.y - trial.height;
            if waiting.is_none() && left.fits(laid.0.height()) {
                if step > 0 {
                    self.composer.fitted = Some((id, height));
                }
                return Ok(laid);
            }

            // What stays if all of these footnotes get their places?
            let mut beside = None;
            if left > Abs::zero() {
                beside = Some(lower(self.composer.engine, left)?);
            }
            let kept = beside.as_ref().map_or(vec![], |(f, _)| footnote_marks(f));
            let gone = trial
                .placed
                .iter()
                .filter(|loc| kept.iter().all(|(_, l)| l != *loc))
                .find_map(|loc| at(*loc));
            if step == 0 && gone.is_none() && waiting.is_none() {
                return Ok(usual);
            }
            let end = match (gone, waiting) {
                (Some(y), _) => y.max(left),
                (None, Some(y)) => y.min(left),
                (None, None) => left,
            };
            if end >= height {
                break;
            }
            height = end;
            laid = match beside {
                Some(laid) if end == left => laid,
                _ if end > Abs::zero() => lower(self.composer.engine, end)?,
                _ => break,
            };
            // An empty page would follow another.
            if !shows_something(&laid.0) {
                break;
            }
        }

        // Nothing fits beside its footnotes. On a new page it might, but if this is one,
        // the footnotes have to go on on the next page.
        if first { Ok(usual) } else { Err(Stop::Finish(false)) }
    }

    /// Processes an unbreakable block.
    fn single(&mut self, single: &'b SingleChild<'a>) -> FlowResult<()> {
        // Lay out the block.
        // pathfinder: Text also flows around objects in an unbreakable block.
        let around = if self.areas.is_empty() || single.fr.is_some() {
            None
        } else {
            wrap::styles(&self.areas, self.y())
        };
        let frame = single.layout(
            self.composer.engine,
            Region::new(self.regions.base(), self.regions.expand),
            around.as_ref(),
        )?;

        // Handle fractionally sized blocks.
        if let Some(fr) = single.fr {
            self.composer
                .footnotes(&self.regions, &frame, Abs::zero(), false, true)?;
            self.flush_tags();
            self.items.push(Item::Fr(fr, 0, Some(single)));
            return Ok(());
        }

        // pathfinder: Room above the first block of a page.
        let frame = lowered(frame, self.room(single.room));

        // pathfinder: A block higher than the page breaks where it stands; the rest of
        // it would be lost below the page. (The frame itself is never higher.)
        if frame.height() + Abs::pt(0.1) >= self.regions.base().y
            && (self.regions.last.is_some() || !self.regions.backlog.is_empty())
            && let Some(multi) = single.spare.as_deref()
            && goes_below(&frame, frame.height())
        {
            return self.multi(multi);
        }

        // If the block doesn't fit and a followup region may improve things,
        // finish the region.
        if !self.regions.size.y.fits(frame.height()) && may_progress(&self.regions) {
            return Err(Stop::Finish(false));
        }

        // pathfinder: Nor does it fit if one of its footnotes can't begin on this page.
        if !self.first()
            && let Some(trial) =
                self.composer.try_footnotes(&self.regions, &frame, false)?
            && trial.waiting.is_some()
        {
            return Err(Stop::Finish(false));
        }

        self.frame(frame, single.align, single.sticky, false)
    }

    /// Processes a breakable block.
    fn multi(&mut self, multi: &'b MultiChild<'a>) -> FlowResult<()> {
        // Skip directly if the region is already (over)full. `line` and
        // `single` implicitly do this through their `fits` checks.
        if is_full(&self.regions) {
            return Err(Stop::Finish(false));
        }

        // Lay out the block.
        // Nothing fits anymore if the rest of the page is occupied.
        let y = self.y();
        if may_progress(&self.regions)
            && self.areas.iter().any(|a| {
                a.x1 - a.x0 > Abs::pt(1e5) && a.y0 <= y && a.y1 + Abs::pt(1.0) > self.full
            })
        {
            return Err(Stop::Finish(false));
        }
        let around = if self.areas.is_empty() {
            None
        } else {
            wrap::styles(&self.areas, self.y())
        };
        // pathfinder: Room above the first block of a page.
        let mut room = self.room(multi.room);
        let mut regions = self.regions;
        regions.size.y -= room;
        let layout = |engine: &mut Engine, regions: Regions| {
            multi.layout(engine, regions, around.clone())
        };
        let key = multi.key();
        let (mut frame, mut spill) = self.beside_footnotes(key, regions, layout)?;
        if !room.is_zero() && frame.is_empty() && spill.is_some() {
            room = Abs::zero();
            (frame, spill) = self.beside_footnotes(key, self.regions, layout)?;
        }

        // pathfinder: What doesn't fit into the last region hangs out of it. Its blocks
        // had no height left and were printed over each other.
        if !regions.may_break()
            && regions.size.y.is_finite()
            && goes_below(&frame, frame.height())
        {
            regions.size.y = Abs::inf();
            (frame, spill) = layout(self.composer.engine, regions)?;
        }
        let frame = lowered(frame, room);
        if frame.is_empty()
            && spill.as_ref().is_some_and(|s| s.exist_non_empty_frame)
            && may_progress(&self.regions)
        {
            // If the first frame is empty, but there are non-empty frames in
            // the spill, the whole child should be put in the next region to
            // avoid any invisible orphans at the end of this region.
            return Err(Stop::Finish(false));
        }

        // pathfinder: A block that goes on on the next page has nothing to stay
        // with on this one.
        let sticky = multi.sticky && spill.is_none();
        self.frame(frame, multi.align, sticky, true)?;

        // If the block didn't fully fit into the current region, save it into
        // the `spill` and finish the region.
        if let Some(spill) = spill {
            self.composer.work.spill = Some(spill);
            self.composer.work.advance();
            return Err(Stop::Finish(false));
        }

        Ok(())
    }

    /// Processes spillover from a breakable block.
    fn multi_spill(&mut self, spill: MultiSpill<'a, 'b>) -> FlowResult<()> {
        // Skip directly if the region is already (over)full.
        if is_full(&self.regions) {
            self.composer.work.spill = Some(spill);
            return Err(Stop::Finish(false));
        }

        // Lay out the spilled remains.
        let align = spill.align();
        // pathfinder: Room above the first block of a page.
        let mut room = self.room(spill.room());
        let mut regions = self.regions;
        regions.size.y -= room;
        let layout =
            |engine: &mut Engine, regions: Regions| spill.clone().layout(engine, regions);
        let key = spill.key();
        let (mut frame, mut rest) = self.beside_footnotes(key, regions, layout)?;
        if !room.is_zero() && frame.is_empty() && rest.is_some() {
            room = Abs::zero();
            (frame, rest) = self.beside_footnotes(key, self.regions, layout)?;
        }
        let frame = lowered(frame, room);
        self.frame(frame, align, false, true)?;

        // If there's still more, save it into the `spill` and finish the
        // region.
        if let Some(spill) = rest {
            self.composer.work.spill = Some(spill);
            return Err(Stop::Finish(false));
        }

        Ok(())
    }

    /// Processes an in-flow frame, generated from a line or block.
    fn frame(
        &mut self,
        frame: Frame,
        align: Axes<FixedAlignment>,
        sticky: bool,
        breakable: bool,
    ) -> FlowResult<()> {
        if sticky {
            // If the frame is sticky and we haven't remembered a preceding
            // sticky element, make a checkpoint which we can restore should we
            // end on this sticky element.
            //
            // The first sticky block within consecutive sticky blocks
            // determines whether this group of sticky blocks has stickiness
            // disabled or not.
            //
            // The criteria used here is: if migrating this group of sticky
            // blocks together with the "attached" block can't improve the lack
            // of space, since we're at the start of the region, then we don't
            // do so, and stickiness is disabled (at least, for this region).
            // Otherwise, migration is allowed.
            //
            // Note that, since the whole region is checked, this ensures sticky
            // blocks at the top of a block - but not necessarily of the page -
            // can still be migrated.
            if self.sticky.is_none()
                && *self.stickable.get_or_insert_with(|| may_progress(&self.regions))
            {
                self.sticky = Some(self.snapshot());
            }
        } else if !frame.is_empty() || !frame.height().is_zero() {
            // pathfinder: An empty line is content, too.
            // If the frame isn't sticky, we can forget a previous snapshot. We
            // interrupt a group of sticky blocks, if there was one, so we reset
            // the saved stickable check for the next group of sticky blocks.
            self.sticky = None;
            self.stickable = None;
        }

        // Handle footnotes.
        self.composer.footnotes(
            &self.regions,
            &frame,
            frame.height(),
            breakable,
            true,
        )?;

        // Push an item for the frame.
        self.composer.work.gap = Abs::zero();
        self.regions.size.y -= frame.height();
        self.flush_tags();
        self.items.push(Item::Frame(frame, align));
        Ok(())
    }

    /// Processes an absolutely or floatingly placed child.
    fn placed(&mut self, placed: &'b PlacedChild<'a>) -> FlowResult<()> {
        if !placed.float && placed.clearance >= Abs::pt(wrap::UNIT) {
            self.reserve(placed)?;
        } else if placed.float {
            // If the element is floatingly placed, let the composer handle it.
            // It might require relayout because the area available for
            // distribution shrinks. We make the spacing occupied by weak
            // spacing temporarily available again because it can collapse if it
            // ends up at a break due to the float.
            let weak_spacing = self.weak_spacing();
            self.regions.size.y += weak_spacing;
            self.composer.float(
                placed,
                &self.regions,
                self.items.iter().any(|item| matches!(item, Item::Frame(..))),
                true,
            )?;
            self.regions.size.y -= weak_spacing;
        } else {
            let frame = placed.layout(self.composer.engine, self.regions.base())?;
            self.composer
                .footnotes(&self.regions, &frame, Abs::zero(), true, true)?;
            self.flush_tags();
            self.items.push(Item::Placed(frame, placed));
        }
        Ok(())
    }

    /// Processes a float flush.
    fn flush(&mut self) -> FlowResult<()> {
        // If there are still pending floats, finish the region instead of
        // adding more content to it.
        if !self.composer.work.floats.is_empty() {
            return Err(Stop::Finish(false));
        }
        Ok(())
    }

    /// Processes a column break.
    fn break_(&mut self, weak: bool) -> FlowResult<()> {
        // If there is a region to break into, break into it.
        if (!weak || !self.items.is_empty())
            && (!self.regions.backlog.is_empty() || self.regions.last.is_some())
        {
            self.composer.work.advance();
            return Err(Stop::Finish(true));
        }
        Ok(())
    }

    /// Arranges the produced items into an output frame.
    ///
    /// This performs alignment and resolves fractional spacing and blocks.
    fn finalize(
        mut self,
        region: Region,
        init: DistributionSnapshot<'a, 'b>,
        forced: bool,
    ) -> FlowResult<Frame> {
        if forced {
            // If this is the very end of the flow, flush pending tags.
            self.flush_tags();
        } else if !self.items.is_empty() && self.items.iter().all(Item::migratable) {
            // Restore the initial state of all items are migratable.
            self.restore(init);
        } else {
            // If we ended on a sticky block, but are not yet at the end of
            // the flow, restore the saved checkpoint to move the sticky
            // suffix to the next region.
            if let Some(snapshot) = self.sticky.take() {
                // pathfinder: The footnotes of the suffix go with it: the page is laid
                // out again, up to there. At the start of a page, it stays.
                let (before, after) = self.items.split_at(snapshot.items);
                let left = after.iter().any(|item| match item {
                    Item::Frame(f, _) | Item::Placed(f, _) | Item::Fixed(f, _) => {
                        self.composer.shows_footnote_of(f)
                    }
                    _ => false,
                });
                let until = snapshot.work.children.len();
                if !left || self.composer.until.is_some_and(|other| until <= other) {
                    self.restore(snapshot)
                } else if before
                    .iter()
                    .any(|i| matches!(i, Item::Frame(f, _) if !f.height().is_zero()))
                {
                    self.composer.until = Some(until);
                    self.composer.afresh = true;
                    return Err(Stop::Relayout(PlacementScope::Column));
                }
            }
        }

        self.trim_spacing();

        let mut frs = Fr::zero();
        let mut used = Size::zero();
        let mut has_fr_child = false;

        // Determine the amount of used space and the sum of fractionals.
        for item in &self.items {
            match item {
                Item::Abs(v, _) => used.y += *v,
                Item::Fr(v, _, child) => {
                    frs += *v;
                    has_fr_child |= child.is_some();
                }
                Item::Frame(frame, _) => {
                    used.y += frame.height();
                    used.x.set_max(frame.width());
                }
                Item::Tag(_) | Item::Placed(..) | Item::Fixed(..) => {}
            }
        }

        // When we have fractional spacing, occupy the remaining space with it.
        let mut fr_space = Abs::zero();
        if frs.get() > 0.0 && region.size.y.is_finite() {
            fr_space = region.size.y - used.y;
            used.y = region.size.y;
        }

        // Lay out fractionally sized blocks.
        let mut fr_frames = vec![];
        if has_fr_child {
            for item in &self.items {
                let Item::Fr(v, _, Some(single)) = item else { continue };
                let length = v.share(frs, fr_space);
                let pod = Region::new(Size::new(region.size.x, length), region.expand);
                let frame = single.layout(self.composer.engine, pod, None)?;
                used.x.set_max(frame.width());
                fr_frames.push(frame);
            }
        }

        // Also consider the width of insertions for alignment.
        if !region.expand.x {
            used.x.set_max(self.composer.insertion_width());
        }

        // Determine the region's size.
        let size = region.expand.select(region.size, used.min(region.size));
        let free = size.y - used.y;

        let mut output = Frame::soft(size);
        let mut ruler = FixedAlignment::Start;
        let mut offset = Abs::zero();
        let mut fr_frames = fr_frames.into_iter();

        // Position all items.
        let start = self.column_start(self.composer.column);
        let mut baseline_set = false;
        for item in self.items {
            match item {
                Item::Tag(tag) => {
                    let y = offset + ruler.position(free);
                    let pos = Point::with_y(y);
                    output.push(pos, FrameItem::Tag(tag.clone()));
                }
                Item::Abs(v, _) => {
                    offset += v;
                }
                Item::Fr(v, _, single) => {
                    let length = v.share(frs, fr_space);
                    if let Some(single) = single {
                        let frame = fr_frames.next().unwrap();
                        let x = single.align.x.position(size.x - frame.width());
                        let pos = Point::new(x, offset);
                        output.push_frame(pos, frame);
                    }
                    offset += length;
                }
                Item::Frame(frame, align) => {
                    ruler = ruler.max(align.y);

                    let x = align.x.position(size.x - frame.width());
                    let y = offset + ruler.position(free);
                    let pos = Point::new(x, y);
                    offset += frame.height();

                    // The baseline of the whole region will be the set to the
                    // baseline of the first in-flow frame. For example, of the
                    // first paragraph, if there is more than one. But also,
                    // inside the paragraph itself, this will be the first line
                    // (since each line is laid out as a separate frame).
                    if !baseline_set {
                        if frame.has_baseline() {
                            output.set_baseline(y + frame.baseline());
                        }
                        baseline_set = true;
                    }

                    output.push_frame(pos, frame);
                }
                Item::Fixed(frame, pos) => output.push_frame(pos, frame),
                Item::Placed(frame, placed) => {
                    let x = placed.align_x.position(size.x - frame.width());
                    let y = match placed.align_y.unwrap_or_default() {
                        Some(align) => align.position(size.y - frame.height()),
                        _ => offset + ruler.position(free),
                    };

                    // pathfinder: See `across`.
                    let mut delta = placed.delta.zip_map(size, Rel::relative_to).to_point();
                    if delta.x > Abs::pt(5e4) {
                        delta.x -= Abs::pt(1e5) + start;
                    }
                    let pos = Point::new(x, y) + delta;

                    output.push_frame(pos, frame);
                }
            }
        }

        Ok(output)
    }

    /// Create a snapshot of the work and items.
    fn snapshot(&self) -> DistributionSnapshot<'a, 'b> {
        DistributionSnapshot {
            work: self.composer.work.clone(),
            items: self.items.len(),
        }
    }

    /// Restore a snapshot of the work and items.
    fn restore(&mut self, snapshot: DistributionSnapshot<'a, 'b>) {
        *self.composer.work = snapshot.work;
        self.items.truncate(snapshot.items);
        // pathfinder: An object whose anchor moves on isn't reached on this page. It would
        // be printed on both.
        let left = &self.composer.work.children;
        for early in self.composer.early.iter_mut().filter(|e| e.reached) {
            early.reached = !left.iter().any(|child| match child {
                Child::Placed(placed) => std::ptr::from_ref(&**placed) as usize == early.id,
                _ => false,
            });
        }
    }
}

/// pathfinder: Moves the content of a frame down and makes the frame taller by
/// as much.
fn lowered(mut frame: Frame, room: Abs) -> Frame {
    if !room.is_zero() {
        let size = frame.size() + Size::with_y(room);
        frame.resize(size, Axes::new(FixedAlignment::Start, FixedAlignment::End));
    }
    frame
}

/// pathfinder: Whether text stands below the given height.
fn goes_below(frame: &Frame, height: Abs) -> bool {
    frame.items().any(|(pos, item)| {
        let left = height - pos.y;
        match item {
            FrameItem::Group(g) => goes_below(&g.frame, left),
            FrameItem::Text(_) => left < Abs::zero(),
            _ => false,
        }
    })
}
