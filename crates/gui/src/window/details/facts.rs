//! All that is known of a row.

use ely_core::buttons::CopyButton;
use ely_core::layout::Scrollbar;
use ely_core::theme::{ActiveTheme as _, TextSize};
use ely_core::typography::Ellipsis;
use gpui::{div, prelude::*, px, AnyElement, App, Axis, Div, FontWeight, Pixels, SharedString};
use syswatch_core::procs::{Details, Fact, Items, List};

use super::tiles::{well, INSET};
use super::{column, cut_at_start, thumb, State, APART};
use crate::components::quiet;
use crate::layout::LINE as LINE_OF_TEXT;

/// A line of a command.
const WRAPPED: Pixels = px(16.);
/// A fact's line.
const LINE: Pixels = px(24.);
/// The most characters of a fact told in half the width.
const SHORT: usize = 22;

/// All there is to a row that has nothing in it, scrolling where it does not fit. As
/// wide as what is over it: the thumb is in the panel's margin.
pub(super) fn all_known(details: &Details, state: &State, cx: &App) -> Div {
    let bar = Scrollbar::new("details-bar", &state.page, Axis::Vertical);
    div()
        .relative()
        .pt_1()
        .child(
            div()
                .id("details")
                .size_full()
                .overflow_x_hidden()
                .overflow_y_scroll()
                .track_scroll(&state.page)
                .child(
                    column()
                        .gap(APART)
                        .children(
                            details
                                .command()
                                .map(|text| command(text, div().child(text.to_owned()), cx)),
                        )
                        .child(known(&details.clone().without_command(), cx)),
                ),
        )
        .child(thumb(bar, px(0.)))
}

/// A command line and a button that copies it.
fn command(text: &str, shown: Div, cx: &App) -> Div {
    let theme = cx.theme();
    column()
        .debug_selector(|| "details-command".into())
        .gap_1()
        .text_size(theme.text_size(TextSize::Xs))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(LINE_OF_TEXT)
                .font_weight(FontWeight::BOLD)
                .text_color(theme.colors.fg_muted)
                .child("Command")
                // Its sign ends where what is under it does.
                .child(
                    div()
                        .mr(px(-6.))
                        .child(CopyButton::new("copy-command", text.to_owned())),
                ),
        )
        .child(well(cx).child(shown.line_height(WRAPPED)))
}

/// The same over a tree, of which so many lines are in view.
pub(super) fn command_of_tree(text: &str, state: &State, lines: usize, cx: &App) -> Div {
    let bar = Scrollbar::new("command-bar", &state.command, Axis::Vertical);
    let scrolled = div()
        .id("command")
        .max_h(WRAPPED * lines as f32)
        .overflow_y_scroll()
        .track_scroll(&state.command)
        .child(text.to_owned());
    let shown = div()
        .relative()
        .child(scrolled)
        .child(div().absolute().top_0().bottom_0().right(-INSET).child(bar));
    command(text, shown, cx).flex_none()
}

/// Facts in two columns, those that are too long on lines of their own, and then where
/// the row is and what it runs.
pub(super) fn known(details: &Details, cx: &App) -> Div {
    let long = |fact: &&Fact| fact.label.len() + fact.value.chars().count() > SHORT;
    let (whole, short): (Vec<&Fact>, Vec<&Fact>) = details.facts.iter().partition(long);
    let (first, second) = short.split_at(short.len().div_ceil(2));
    // Ruled off while more follow under them.
    let facts = |facts: &[&Fact], more: bool| {
        let last = facts.len().saturating_sub(1);
        let drawn = facts.iter().enumerate();
        column()
            .flex_1()
            .min_w_0()
            .children(drawn.map(|(at, found)| fact(found, at < last || more, cx)))
    };
    let more = !whole.is_empty();
    column()
        .gap(APART)
        .text_size(cx.theme().text_size(TextSize::Xs))
        .child(
            column()
                .child(
                    div()
                        .flex()
                        .gap_4()
                        .child(facts(first, more || first.len() > second.len()))
                        .child(facts(second, more)),
                )
                .child(facts(&whole, false)),
        )
        .children(details.lists.iter().map(|found| list(found, cx)))
}

fn fact(fact: &Fact, ruled: bool, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .min_h(LINE)
        .when(ruled, |fact| fact.border_b_1().border_color(colors.border))
        .child(quiet(fact.label, cx).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_right()
                .child(cut_at_start(&fact.value)),
        )
        .into_any_element()
}

/// What a path ends with, and where that is.
fn split(path: &str) -> (&str, Option<&str>) {
    match path.rsplit_once('/') {
        Some((_, "")) | None => (path, None),
        Some(("", name)) => (name, Some("/")),
        Some((place, name)) => (name, Some(place)),
    }
}

fn list(list: &List, cx: &App) -> AnyElement {
    let items = list.items.iter().enumerate().map(|(at, item)| {
        let id = SharedString::from(format!("{}-{at}", list.label));
        match list.of {
            Items::Names => div().child(Ellipsis::new(item.clone())),
            Items::Command => copied(id, item, well(cx).child(item.clone())),
            Items::Paths => {
                let (name, place) = split(item);
                let place =
                    place.map(|place| cut_at_start(place).text_color(cx.theme().colors.fg_subtle));
                let path = column()
                    .child(Ellipsis::new(name.to_owned()))
                    .children(place);
                copied(id, item, path)
            }
        }
    });
    column()
        .gap_1()
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(cx.theme().colors.fg_muted)
                .child(list.label),
        )
        .children(items)
        .children((list.more > 0).then(|| quiet(format!("and {} more", list.more), cx)))
        .into_any_element()
}

/// Text with a button, shown under the pointer, that copies it.
fn copied(id: SharedString, text: &str, shown: Div) -> Div {
    div()
        .group(id.clone())
        .relative()
        .child(shown.w_full())
        .child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .invisible()
                .group_hover(id.clone(), |button| button.visible())
                .child(CopyButton::new(id, text.to_owned())),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_split_before_what_they_end_with() {
        assert_eq!(split("/usr/bin/zsh"), ("zsh", Some("/usr/bin")));
        assert_eq!(split("~/src"), ("src", Some("~")));
        assert_eq!(split("/tmp"), ("tmp", Some("/")));
        for whole in ["~", "/", "/odd/", "name"] {
            assert_eq!(split(whole), (whole, None));
        }
    }
}
