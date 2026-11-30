//! Values and what they are.

use ely_core::theme::{ActiveTheme as _, TextSize};
use ely_core::typography::Ellipsis;
use gpui::{div, prelude::*, px, App, Div, FontWeight, Hsla, Pixels, SharedString};

/// What sizes are told in.
const REM: Pixels = px(16.);

/// How far text of a size stands over the end of a line as tall as any.
fn baseline(size: Pixels, cx: &App) -> Pixels {
    let text = cx.text_system();
    let font = text.resolve_font(&gpui::font(crate::FONT));
    let (up, down) = (text.ascent(font, size), text.descent(font, size).abs());
    down - (up + down) / 2.
}

/// A panel's main reading, with its unit or direction beside it.
pub fn headline(
    value: impl Into<SharedString>,
    unit: impl Into<SharedString>,
    color: Hsla,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let size = |size: TextSize| theme.text_size(size).to_pixels(REM);
    let raised = baseline(size(TextSize::Xs), cx) - baseline(size(TextSize::Xl), cx);
    div()
        .flex()
        .flex_none()
        .items_start()
        .gap_1p5()
        .whitespace_nowrap()
        .child(
            div()
                .text_size(theme.text_size(TextSize::Xl))
                .font_weight(FontWeight::BOLD)
                .text_color(color)
                .child(value.into()),
        )
        .child(quiet(unit, cx).relative().top(raised))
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
