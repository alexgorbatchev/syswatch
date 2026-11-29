//! The pieces views are built from.

mod bars;
mod chart;
mod meter;
mod panel;
mod scrolled;
mod stat;

pub use bars::bars;
pub use chart::{chart, Growth, Trace};
pub use meter::meter;
pub use panel::Panel;
pub use scrolled::scrolled;
pub use stat::{headline, note, pair, quiet, stat, swatch};
