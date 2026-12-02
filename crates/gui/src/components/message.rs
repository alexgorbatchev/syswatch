//! Sentences in a dialog.

use ely_core::theme::{ActiveTheme as _, TextSize};
use gpui::{
    div, prelude::*, App, FontWeight, HighlightStyle, IntoElement, SharedString, StyledText,
};

/// `text`, wrapped to the dialog.
pub fn message(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    wrapped(text.into(), cx)
}

/// `marked` in bold foreground, then `rest` as in `message`, as one sentence.
pub fn marked_message(marked: String, rest: &str, cx: &App) -> impl IntoElement {
    let bold = HighlightStyle {
        color: Some(cx.theme().colors.fg),
        font_weight: Some(FontWeight::BOLD),
        ..HighlightStyle::default()
    };
    let end = marked.len();
    let text = StyledText::new(format!("{marked} {rest}")).with_highlights([(0..end, bold)]);
    wrapped(text, cx)
}

/// The row settles its width before the text wraps; a dialog's scrolled body
/// would otherwise lay it out on one line.
fn wrapped(text: impl IntoElement, cx: &App) -> impl IntoElement {
    div().flex().w_full().child(
        div()
            .flex_1()
            .min_w_0()
            .text_size(cx.theme().text_size(TextSize::Sm))
            .text_color(cx.theme().colors.fg_muted)
            .child(text),
    )
}
