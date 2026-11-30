//! What the chosen rows are, beside the list they are in.

mod facts;
mod tiles;
mod tip;
mod tree;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ely_core::layout::Scrollbar;
use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, IconSize, TextSize};
use gpui::{
    div, prelude::*, px, App, Axis, Div, FontWeight, Pixels, ScrollHandle, UniformListScrollHandle,
};
use syswatch_core::folds::Folds;
use syswatch_core::panels::RowUse;
use syswatch_core::process_tree::RowKey;
use syswatch_core::procs::{Details, ProcessRow};

use crate::components::{glyph, quiet, Panel};
use crate::layout::{DETAILS_BELOW, GAP, PANEL_PADDING, ROW, SIDEBAR};
use facts::{all_known, known};
use tiles::{meters, tiles, HIGH, LOW};
use tip::tip;

/// Between the parts.
const APART: Pixels = px(12.);
/// The heading and the tiles, beside what is in the row, also where there is little
/// room.
const SUMMARY: Pixels = px(330.);
const NARROW_SUMMARY: Pixels = px(280.);
const NARROW: Pixels = px(800.);
/// Icons are wider than their size.
const ICON: Pixels = px(20.);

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

/// What details keep while they are of the same row.
#[derive(Default)]
pub(super) struct State {
    page: ScrollHandle,
    tree: UniformListScrollHandle,
    /// What was opened, closed and unfolded, by machine where it is of several.
    folds: HashMap<Option<String>, Folds>,
    /// Computers of a row on several whose trees are shown.
    open: HashSet<String>,
}

impl State {
    fn folds(&self, machine: &Option<String>) -> Folds {
        self.folds.get(machine).cloned().unwrap_or_default()
    }

    fn folds_mut(&mut self, machine: Option<String>) -> &mut Folds {
        self.folds.entry(machine).or_default()
    }

    /// Show the tree of a computer, or hide it again.
    fn open_computer(&mut self, id: String) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
    }
}

type Recent = Rc<dyn Fn(Option<&str>, &RowKey, &App) -> Option<RowUse>>;
type About = Rc<dyn Fn(Option<&str>, &RowKey, &App) -> Option<Details>>;
type Inside = Rc<dyn Fn(&str, &RowKey, &App) -> Vec<ProcessRow>>;
type Change = Rc<dyn Fn(&dyn Fn(&mut State), &mut App)>;

/// Where details learn more of a row, by its machine among several.
#[derive(Clone)]
pub(super) struct Source {
    /// What it used over time.
    pub recent: Recent,
    pub about: About,
    /// The rows in it, all branches open. Asked only of computers that are opened, as
    /// it takes their whole tree.
    pub inside: Inside,
    /// Changes what details keep.
    pub change: Change,
}

/// `list` with its details.
pub(super) fn with(
    list: Panel,
    details: &Details,
    state: &State,
    source: Source,
    width: Pixels,
    cx: &App,
) -> Div {
    let contents = match details.machines.is_empty() && details.tree.is_empty() {
        true => all_known(details, state, cx),
        false => tree::tree(details, state, &source, name_room(width), cx),
    };
    let tiles = |height| tiles(meters(details, &source, cx), height, cx);
    let panel = Panel::new("Details").headless();
    let space = div().flex().size_full().gap(GAP);
    match beside(width) {
        true => space.child(list.flex_1().h_full()).child(
            panel
                .flex_none()
                .w(SIDEBAR)
                .h_full()
                .child(heading(details, cx))
                .child(tiles(LOW).flex_none())
                .child(contents.flex_1().min_h_0()),
        ),
        false => space
            .flex_col()
            .child(list.flex_1().w_full().min_h_0())
            .child(
                panel.flex_none().w_full().h(DETAILS_BELOW).child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(APART)
                        .child(
                            column()
                                .flex_none()
                                .w(summary(width))
                                .gap_2()
                                .child(heading(details, cx))
                                .child(tiles(HIGH)),
                        )
                        .child(contents.flex_1().min_w_0().h_full()),
                ),
            ),
    }
}

fn summary(width: Pixels) -> Pixels {
    match width < NARROW {
        true => NARROW_SUMMARY,
        false => SUMMARY,
    }
}

/// What a name gets in the tree of a window this wide, before it is indented.
fn name_room(width: Pixels) -> Pixels {
    let panel = match beside(width) {
        true => SIDEBAR,
        false => width - GAP * 2. - summary(width) - APART,
    };
    panel - PANEL_PADDING * 2. - tree::BESIDE_NAME
}

fn column() -> Div {
    div().flex().flex_col()
}

/// Text on one line, cut at its start where it does not fit.
pub(super) fn cut_at_start(text: &str) -> Div {
    div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .child(text.to_owned())
}

/// A thumb in the panel's margin, beside what scrolls, from `top` down.
fn thumb(bar: Scrollbar, top: Pixels) -> Div {
    div()
        .absolute()
        .top(top)
        .bottom_0()
        .right(-PANEL_PADDING)
        .child(bar)
}

/// The row's icon, its name and what sort of thing it is.
fn heading(details: &Details, cx: &App) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let more = Rc::new(details.without_programs());
    let kind = div()
        .id("details-kind")
        .debug_selector(|| "details-kind".into())
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .child(quiet(details.kind.name(), cx))
        .child(
            Icon::new(IconName::Info)
                .size(IconSize::Xs)
                .color(colors.fg_subtle),
        )
        .tooltip(tip(move |cx| {
            column()
                .gap_2()
                .child(div().child(more.meaning()))
                // A process shows its own.
                .when(!more.tree.is_empty() || !more.machines.is_empty(), |tip| {
                    tip.child(known(&more, cx))
                })
        }));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .children(details.icon.map(|icon| {
            div()
                .debug_selector(|| "details-icon".into())
                .flex()
                .flex_none()
                .justify_center()
                .w(ICON)
                .ml(px(-2.))
                .child(glyph(icon, px(14.), colors.fg_muted, cx))
        }))
        .child(
            div().flex_1().min_w_0().child(
                cut_at_start(&details.title)
                    .debug_selector(|| "details-title".into())
                    .font_weight(FontWeight::BOLD),
            ),
        )
        // Nothing may be selected.
        .children(
            (!details.title.is_empty()).then(|| kind.text_size(theme.text_size(TextSize::Xs))),
        )
}

/// A thumb of a list's own rows, under their titles.
fn rows_thumb(scroll: &UniformListScrollHandle) -> Div {
    let state = scroll.0.borrow();
    let bar = Scrollbar::new("inside-bar", &state.base_handle, Axis::Vertical);
    thumb(bar, ROW)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_inside_gets_more_of_a_narrow_window() {
        assert!(summary(NARROW - px(1.)) < summary(NARROW));
        assert!(name_room(NARROW - px(1.)) > name_room(NARROW));
    }
}
