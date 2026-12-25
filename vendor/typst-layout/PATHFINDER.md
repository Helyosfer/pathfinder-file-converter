# typst-layout 0.15.1, patched

A copy of [typst-layout](https://crates.io/crates/typst-layout) 0.15.1 (Apache-2.0) with a few
changes that make text flow like in Word. Every change is marked with `pathfinder:` in the source.

- `src/inline/linebreak.rs`: a justified line takes one more word if its spaces shrink by at most a
  quarter and by no more than half of what they would otherwise stretch; a word wider than the line
  is broken between characters; no break after `/`, a break after a hyphen before a digit or a slash and
  at a space before punctuation; links have no special rules.
- `src/inline/linebreak.rs`, `src/inline/line.rs`: a maximum word space of more than 150% (OpenDocument
  files) asks for LibreOffice's rules instead: no break after a hyphen between a letter and a digit or
  at the start of a word; a break between a space and a slash or a number like `.5`; a word wider than
  the line breaks after its last slash; spaces at the end of a paragraph hang into the margin, but
  count for its alignment if they fit.
- `src/wrap.rs`, `src/flow/*`, `src/inline/*`: text flows around objects placed with a special
  `clearance`, along their outline if they tell one; such objects can break across pages. In OpenDocument
  files a line with an object in it looks for a place that is high enough for the object, and the
  `clearance` also tells whether an object may stay below the end of the text area, and how much of the
  space below it doesn't make its container taller. Text in unbreakable blocks flows around objects, too.
  An object placed from the edge of the paper stays there on pages whose header pushes the text down.
  An object that stands where text before its anchor is gets its place first (`Early`), then
  the page is laid out again; if the anchor doesn't stay on the page then, both go to the next one.
- `src/wrap.rs`, `src/flow/block.rs`: a clipped block that begins with the metadata element `pf-cut` (a table row
  with an exact height) cuts its text, but not the objects placed in it.
- `src/flow/collect.rs`, `src/flow/distribute.rs`: a block with a huge top `outset` gets room above it on
  every page that it begins; an empty line ends a group of blocks that are kept together; a sticky block
  that goes on on the next page stays where it begins.
- `src/chain.rs`, `src/flow/block.rs`: text that runs through linked frames, each with columns of its own; text
  that doesn't fit into a frame is not piled up at its lower edge.
- `src/grid/layouter.rs`: a cell in a column narrower than 0.01pt only tells the least height of its
  row. A row whose text doesn't fit on the page breaks although that height isn't reached.
- `src/flow/mod.rs`: columns of equal height on their last page, asked for with a huge gutter; a page
  break inside columns.
- `src/flow/section.rs`, `src/flow/mod.rs`, `src/pages/run.rs`: the pages after a section that begins in the
  middle of a page have its margins, announced by a metadata element.
- `src/flow/collect.rs`, `src/flow/distribute.rs`, `src/grid/rowspans.rs`: a block or a row that must not break but
  is higher than the page breaks anyway.
- `src/flow/collect.rs`: the layout results of a long table with footnotes, which is laid out again for every
  page, are dropped after a few pages.
- `src/grid/rowspans.rs`: rows that are kept with the next one, announced by a metadata element, only need its
  first lines on the same page; if they need more than a page, they start on a new one and break at its end.
- `src/flow/mod.rs` and wherever `may_progress` or `is_full` is asked: moving on to the next region only helps if a
  later one is higher than what is left of this one. The original says yes for every backlog. Rows are measured
  without one but laid out with one, so what is higher than a page was measured here and laid out there: the text
  below it stood outside its row or the paper. For the same reason cells are laid out knowing the height of the
  pages after their row (`last`), and `src/flow/distribute.rs` moves a line that needs room below it to any later
  page that has it, not only to the next one, which a footnote may make lower afterwards.
- `src/grid/layouter.rs`, `src/grid/repeated.rs`, `src/grid/rowspans.rs`: repeated headers never cost a row its place.
  A header higher than a page breaks like other rows. A page where text, a picture or a drawing would overflow below
  the repeated header (`overflows`, `reach`) doesn't get it (`bare`), nor does one with an unbreakable row that only
  fits without it. Unbreakable rows are measured again after a page break: a merged cell may need more room there.
- `src/flow/distribute.rs`, `src/wrap.rs`: blocks that don't fit into their last region, such as a text box, keep their
  full height instead of getting none, which printed them over each other. The area of an object that grows with its
  text ends at its real height.
- `src/flow/distribute.rs`: an object whose `dx` is above 50000 pt counts its place from the text area of the page plus
  100000 pt, not from its column (`across`); all columns that it touches get its areas before their text is laid out.
- `src/flow/distribute.rs`: an object whose anchor moves to the next page together with a kept paragraph isn't
  printed on both; one that counts its place from above a large space before its paragraph doesn't stand above the
  paper at the top of a page.
- `src/flow/compose.rs`: a footnote in a table header appears once, not where the header is repeated.
- `src/flow/distribute.rs`, `src/flow/compose.rs`, `src/grid/rowspans.rs`: footnotes stay on the page of their marks.
  A block that can break gets the height that is left beside its footnotes (`beside_footnotes`) if the marks would
  move on otherwise; a block that must not break moves on if one of its footnotes can't begin on the page;
  blocks that move on with the next paragraph take theirs along. Rows kept together never leave the top of a page.
  With a huge bottom `outset` the footnotes of a block may begin on the page after their marks. What is laid out
  beside footnotes has to show something; otherwise empty pages would follow each other without an end.
- `src/inline/shaping.rs`: no panic for right-to-left text with missing glyphs when kerning is off, nor when
  glyphs of borrowed fonts come out in another order than the text; no-break spaces of Word files are never
  stretched; letter
  widths and the kerning of another font (`ADVANCES`, `KERNING`), asked for with an unknown OpenType feature
  that starts with `pf`; `tracking` also follows the last letter of a piece of text, and a lone space.
- `src/inline/linebreak.rs`: `word_breaks` tells where plain text may be broken.
- `src/inline/tabs.rs` and the inline modules around it: tab stops, asked for with huge spacing amounts and a
  metadata element. A tab gets its width in the line it ends up in; the line may end before it.
- `src/inline/line.rs`, `src/inline/linebreak.rs`: spaces at the end of a paragraph or before a line break
  hang into the margin on slides and where a least word space (`justification-limits`) of more than 70% asks
  for it.
- `src/inline/line.rs`: text of nothing but zero-width spaces gives a line its height only if nothing else does
  (always in OpenDocument files);
  zero-width non-joiners give the least height of a line without other text.
- `src/flow/collect.rs`: a huge paragraph spacing is the space the last line needs below it to stay on the page.
- `src/math/*`: letters take the room they have in another math font (`MATH_LETTERS`); script sizes are cut to
  half points (not on slides); a delimiter grows only when it covers less than 83% of its content
  and carries its scripts at the usual height until then; no slack around inline equations, whose lines keep the font's math leading above the ink; no
  padding beside fractions; display math in a paragraph breaks before its operators.
- For text with the font feature `pptx` (which no font has), PowerPoint's rules apply:
  `src/inline/shaping.rs` rounds letter widths to an eighth of a point; `src/inline/linebreak.rs`
  breaks at every space and after hyphens and dashes, nowhere else. East Asian punctuation keeps its
  full width everywhere, and a comma or full stop hangs into the margin (`src/inline/line.rs`,
  `shaping.rs`, `linebreak.rs`).
- `src/inline/linebreak.rs`: a bullet glued to a word with a word joiner stays beside the start of the
  word when the word is broken.

To update: copy the new release over this folder and apply the marked changes again.
`crates/pf-office/src/docx/layout_tests.rs` checks them, `crates/pf-office/src/pptx/tests.rs` those
for slides and `crates/pf-office/src/odf/text/layout_tests.rs` those for OpenDocument files.
