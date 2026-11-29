//! Sentences in a dialog.

use ely_core::theme::{ActiveTheme as _, TextSize};
use gpui::{div, prelude::*, App, IntoElement, SharedString};

/// `text`, wrapped to the dialog. The row settles its width before the text
/// wraps; a dialog's scrolled body would otherwise lay it out on one line.
pub fn message(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div().flex().w_full().child(
        div()
            .flex_1()
            .min_w_0()
            .text_size(cx.theme().text_size(TextSize::Sm))
            .text_color(cx.theme().colors.fg_muted)
            .child(text.into()),
    )
}
