//! Typst's layout engine.

// pathfinder: linked frames, flow around objects.
mod chain;
mod wrap;
mod document;
mod flow;
mod grid;
mod image;
mod inline;
mod introspect;
mod lists;
mod math;
mod modifiers;
mod pad;
mod pages;
mod repeat;
mod rules;
mod shapes;
mod stack;
mod transforms;

pub use self::document::{Page, PagedDocument};
pub use self::flow::{layout_fragment, layout_frame};
// pathfinder: used by the Office engine.
pub use self::inline::{ADVANCES, KERNING, word_breaks};
pub use self::introspect::PagedIntrospector;
// pathfinder: used by the Office engine.
pub use self::math::MATH_LETTERS;
pub use self::pages::{layout_document, layout_document_for_bundle};
pub use self::rules::register;
