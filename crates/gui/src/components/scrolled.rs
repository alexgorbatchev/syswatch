//! Content that may be taller than its space.

use ely_core::layout::Scrollbar;
use gpui::{div, prelude::*, Axis, Div, IntoElement, ScrollHandle};

/// `content` filling its container, scrolling where it does not fit.
pub fn scrolled(id: &'static str, scroll: &ScrollHandle, content: impl IntoElement) -> Div {
    div()
        .relative()
        .size_full()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_x_hidden()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(content),
        )
        .child(Scrollbar::new((id, 0usize), scroll, Axis::Vertical))
}
