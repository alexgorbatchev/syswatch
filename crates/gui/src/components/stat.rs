//! Values and what they are.

use ely_core::theme::{ActiveTheme as _, TextSize};
use ely_core::typography::Ellipsis;
use gpui::{div, prelude::*, px, App, Div, FontWeight, Hsla, SharedString};

/// A panel's main reading, with its unit or direction beside it.
pub fn headline(
    value: impl Into<SharedString>,
    unit: impl Into<SharedString>,
    color: Hsla,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_none()
        .items_baseline()
        .gap_1p5()
        .whitespace_nowrap()
        .child(
            div()
                .text_size(theme.text_size(TextSize::Xl))
                .font_weight(FontWeight::BOLD)
                .text_color(color)
                .child(value.into()),
        )
        .child(quiet(unit, cx))
}

/// A label over its value.
pub fn stat(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    color: Hsla,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .min_w(px(120.))
        .whitespace_nowrap()
        .child(quiet(label, cx))
        .child(
            div()
                .text_size(theme.text_size(TextSize::Md))
                .font_weight(FontWeight::BOLD)
                .text_color(color)
                .child(value.into()),
        )
}

/// A label and its value on one line.
pub fn pair(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    color: Hsla,
    cx: &App,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_baseline()
        .gap_1p5()
        .whitespace_nowrap()
        .text_size(cx.theme().text_size(TextSize::Xs))
        .child(quiet(label, cx))
        .child(div().text_color(color).child(value.into()))
}

/// Small, secondary text.
pub fn quiet(content: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .whitespace_nowrap()
        .text_size(theme.text_size(TextSize::Xs))
        .text_color(theme.colors.fg_subtle)
        .child(content.into())
}

/// Small, secondary text, cut where it does not fit.
pub fn note(content: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .min_w_0()
        .text_size(theme.text_size(TextSize::Xs))
        .text_color(theme.colors.fg_subtle)
        .child(Ellipsis::new(content))
}

/// A key to a chart's colour.
pub fn swatch(color: Hsla) -> Div {
    div().flex_none().size(px(8.)).rounded(px(2.)).bg(color)
}
