//! The pieces panels are built from.

mod dots;
mod meter;
mod panel;
mod plot;

pub use dots::{dot_graph, Growth};
pub use meter::meter;
pub use panel::{Panel, ZoomHandler};
pub use plot::{plot, rule, AxisLabel, Place};

use gpui::{div, prelude::*, Div, Hsla, SharedString};

use crate::metrics::Metrics;

/// One line of text.
pub fn text(content: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .flex_none()
        .whitespace_nowrap()
        .text_color(color)
        .child(content.into())
}

/// A right-aligned readout in a fixed field, so labels beside it hold still
/// while the value changes width.
pub fn readout(
    content: impl Into<SharedString>,
    cells: usize,
    color: Hsla,
    metrics: &Metrics,
) -> Div {
    text(content, color).w(metrics.cells(cells)).text_right()
}

/// One row of the character grid, with a cell of space at each end.
pub fn line(metrics: &Metrics) -> Div {
    div()
        .flex()
        .flex_none()
        .w_full()
        .h(metrics.line)
        .items_center()
        .overflow_hidden()
}
