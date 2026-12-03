//! The pieces views are built from.

mod bars;
mod chart;
mod glyph;
mod marked;
mod message;
mod meter;
mod panel;
mod plot;
mod scrolled;
mod stat;

pub use bars::bars;
pub use chart::{chart, detail, set_style, style, Growth, Trace};
pub use glyph::glyph;
pub use marked::marked;
pub use message::{marked_message, message};
pub use meter::meter;
pub use panel::Panel;
pub use plot::{plot, Marks, OnPlace, OnPoint};
pub use scrolled::scrolled;
pub use stat::{headline, note, pair, quiet, stat, swatch};
