//! What the chosen rows are, beside the list they are in.

use ely_core::primitives::IconName;
use ely_core::theme::{ActiveTheme as _, TextSize};
use gpui::{div, prelude::*, px, AnyElement, App, Div, FontWeight, Pixels, ScrollHandle};
use syswatch_core::procs::{Details, Fact, List};

use crate::components::{quiet, scrolled, Panel};
use crate::layout::{DETAILS_BELOW, GAP, SIDEBAR};

/// The widest label, so values line up.
const LABEL: Pixels = px(96.);

/// Whether a window this wide has the details beside a list, not under it.
pub(super) fn beside(width: Pixels) -> bool {
    width >= crate::layout::ROOM_FOR_SIDEBAR
}

/// The width a list gets in a window this wide.
pub(super) fn list_width(width: Pixels) -> Pixels {
    match beside(width) {
        true => width - SIDEBAR - GAP,
        false => width,
    }
}

/// `list` with its details.
pub(super) fn with(
    list: Panel,
    details: &Details,
    scroll: &ScrollHandle,
    width: Pixels,
    cx: &App,
) -> Div {
    let panel = panel(details, scroll, cx);
    let space = div().flex().size_full().gap(GAP);
    match beside(width) {
        true => space
            .child(list.flex_1().h_full())
            .child(panel.flex_none().w(SIDEBAR).h_full()),
        false => space
            .flex_col()
            .child(list.flex_1().w_full().min_h_0())
            .child(panel.flex_none().w_full().h(DETAILS_BELOW)),
    }
}

fn panel(details: &Details, scroll: &ScrollHandle, cx: &App) -> Panel {
    let theme = cx.theme();
    let content = div()
        .flex()
        .flex_col()
        .gap_3()
        // Clear of the scrollbar.
        .pr_2()
        .text_size(theme.text_size(TextSize::Xs))
        .child(
            div()
                .text_size(theme.text_size(TextSize::Sm))
                .font_weight(FontWeight::BOLD)
                .child(details.title.clone()),
        )
        .children((!details.facts.is_empty()).then(|| {
            let facts = details.facts.iter().map(|found| fact(found, cx));
            div().flex().flex_col().gap_1().children(facts)
        }))
        .children(details.lists.iter().map(|found| list(found, cx)));
    Panel::new("Details")
        .icon(IconName::Info, theme.colors.fg_muted)
        .note(details.kind.clone())
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(scrolled("details", scroll, content)),
        )
}

/// Text that breaks anywhere rather than be cut.
fn wrapped(text: &str) -> Div {
    div().flex_1().min_w_0().child(text.to_owned())
}

fn fact(fact: &Fact, cx: &App) -> AnyElement {
    div()
        .flex()
        .gap_2()
        .child(quiet(fact.label, cx).flex_none().w(LABEL))
        .child(wrapped(&fact.value))
        .into_any_element()
}

fn list(list: &List, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(quiet(list.label, cx))
        .children(
            list.items
                .iter()
                .map(|item| div().flex().child(wrapped(item))),
        )
        .into_any_element()
}
