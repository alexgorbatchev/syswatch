//! Where a list's rows rank apart from those before them.

use ely_core::theme::{ActiveTheme as _, Palette, TextSize};
use gpui::{div, prelude::*, px, AnyElement, App, Pixels};
use gpui_components::Column;
use syswatch_core::procs::Section;

/// Past a row's chevron, where its name begins.
const NAME: Pixels = px(30.);
/// How far a section's line reaches over its first row, with its title.
pub(super) const OVER: Pixels = px(7.);
/// Beside a title.
const SPACE: Pixels = px(8.);

/// How far from its end a row's names do.
pub(super) fn past_names(columns: &[Column]) -> Pixels {
    let wide = |all, column: &Column| all + column.width();
    columns.iter().fold(px(0.), wide)
}

/// The line over the first row of a section, with the section's title in it where
/// the names end, `after` from its own end. Sections of one CPU band are divided
/// less than bands are.
pub(super) fn line(section: &Section, at: usize, after: Pixels, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let colors: &Palette = &theme.colors;
    let (color, from) = match section.within {
        true => (colors.border, NAME),
        false => (colors.border_strong, px(0.)),
    };
    let stroke = || div().h(px(1.)).bg(color);
    div()
        .debug_selector(move || format!("section-{at}"))
        .ml(from)
        .h(OVER * 2.)
        .flex()
        .items_center()
        .child(stroke().flex_1())
        .child(
            div()
                .debug_selector(move || format!("section-title-{at}"))
                .flex_none()
                .px(SPACE)
                .whitespace_nowrap()
                .line_height(OVER * 2.)
                .text_size(theme.text_size(TextSize::Xs))
                .text_color(colors.fg_subtle)
                .child(section.title.clone()),
        )
        .child(stroke().flex_none().w(after))
        .into_any_element()
}
