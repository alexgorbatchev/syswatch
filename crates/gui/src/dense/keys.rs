//! The key list.

use gpui::{div, prelude::*, px, FontWeight, IntoElement};

use crate::command::KEYS;
use crate::components::text;
use crate::metrics::Metrics;
use crate::theme::Theme;

const KEY_CELLS: usize = 16;
const SCRIM: f32 = 0.8;

pub(super) fn overlay(theme: &Theme, metrics: &Metrics) -> impl IntoElement {
    let rows = KEYS.iter().map(|(key, action)| {
        div()
            .flex()
            .child(
                text(*key, theme.accent)
                    .w(metrics.cells(KEY_CELLS))
                    .font_weight(FontWeight::BOLD),
            )
            .child(text(*action, theme.primary))
    });
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        // Dimming what is underneath keeps its half-covered text from competing.
        .bg(theme.background.opacity(SCRIM))
        .child(
            div()
                .occlude()
                .flex()
                .flex_col()
                .px(metrics.cells(3))
                .py(metrics.line)
                .bg(theme.background)
                .border_1()
                .rounded(px(5.))
                .border_color(theme.accent)
                .children(rows),
        )
}
