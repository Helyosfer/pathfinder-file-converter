use typst_library::introspection::SplitLocator;
use typst_library::layout::Frame;
use typst_utils::Numeric;

use super::*;

/// Turns the selected lines into frames.
#[typst_macros::time]
pub fn finalize(
    engine: &mut Engine,
    p: &Preparation,
    lines: &[Line],
    region: Size,
    expand: bool,
    locator: &mut SplitLocator<'_>,
) -> SourceResult<Fragment> {
    // Determine the resulting width: Full width of the region if we should
    // expand or there's fractional spacing, fit-to-width otherwise.
    let width = if !region.x.is_finite()
        || (!expand && lines.iter().all(|line| line.fr().is_zero()))
    {
        region.x.min(
            p.config.hanging_indent
                + lines.iter().map(|line| line.width).max().unwrap_or_default(),
        )
    } else {
        region.x
    };

    // Stack the lines into one frame per region.
    let mut frames = Vec::with_capacity(lines.len());
    for line in lines {
        // pathfinder: A frame without width moves the next line down; it is
        // turned into spacing by the flow.
        if let Some(slot) = line.slot.filter(|s| s.down > Abs::zero()) {
            frames.push(Frame::soft(Size::with_y(slot.down)));
        }
        frames.push(commit(engine, p, line, width, region.y, locator)?);
    }
    Ok(Fragment::frames(frames))
}
