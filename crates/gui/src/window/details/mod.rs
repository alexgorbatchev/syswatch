//! What the chosen rows are, beside the list they are in.

mod facts;
mod tiles;
mod tip;
mod tree;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ely_core::layout::{resize_edge, Scrollbar};
use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, IconSize, TextSize};
use gpui::{
    div, prelude::*, px, App, Axis, CursorStyle, Div, DragMoveEvent, EmptyView, Entity, FontWeight,
    Pixels, ScrollHandle, UniformListScrollHandle, Window,
};
use syswatch_core::folds::Folds;
use syswatch_core::panels::RowUse;
use syswatch_core::process_tree::RowKey;
use syswatch_core::procs::{Details, ProcessRow};

use crate::components::{glyph, quiet, Panel};
use crate::layout::{self, DETAILS_BELOW, GAP, PANEL_PADDING, ROW};
use crate::preferences::Preferences;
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

/// What a list and its details get of a window.
#[derive(Debug, Clone, Copy)]
pub(super) struct Room {
    window: Pixels,
    /// The details, where they are beside the list.
    sidebar: Option<Pixels>,
}

impl Room {
    pub fn of(window: &Window, preferences: &Entity<Preferences>, cx: &App) -> Self {
        let wanted = preferences.read(cx).details_width();
        Self::new(window.viewport_size().width, wanted)
    }

    fn new(window: Pixels, wanted: Pixels) -> Self {
        let sidebar = beside(window).then(|| layout::sidebar(wanted, window));
        Self { window, sidebar }
    }

    /// The width of the list, with what is around it.
    pub fn list(self) -> Pixels {
        match self.sidebar {
            Some(sidebar) => self.window - sidebar - GAP,
            None => self.window,
        }
    }

    fn summary(self) -> Pixels {
        match self.window < NARROW {
            true => NARROW_SUMMARY,
            false => SUMMARY,
        }
    }

    /// What a name gets in the tree, before it is indented.
    fn name(self) -> Pixels {
        let panel = match self.sidebar {
            Some(sidebar) => sidebar,
            None => self.window - GAP * 2. - self.summary() - APART,
        };
        panel - PANEL_PADDING * 2. - tree::BESIDE_NAME
    }
}

/// The details' edge being dragged.
#[derive(Default)]
struct Resize {
    /// Where the pointer holds it.
    held: Cell<Pixels>,
}

/// Between a list and its details, whose width it changes.
fn edge(cx: &App) -> impl IntoElement {
    resize_edge("details-edge", Axis::Horizontal, cx)
        .debug_selector(|| "details-edge".into())
        // All that is between them.
        .w(GAP)
        .on_drag(Resize::default(), |edge, held, _, cx| {
            edge.held.set(held.x);
            cx.new(|_| EmptyView)
        })
}

/// Follow the pointer that drags the edge.
fn resize(
    preferences: Entity<Preferences>,
) -> impl Fn(&DragMoveEvent<Resize>, &mut Window, &mut App) {
    move |event, window, cx| {
        let edge = event.event.position.x - event.drag(cx).held.get();
        let wanted = event.bounds.right() - edge - GAP;
        // What the window has no room for is not kept either.
        let width = layout::sidebar(wanted, window.viewport_size().width);
        preferences.update(cx, |preferences, cx| {
            preferences.set_details_width(width, cx);
        });
        cx.set_active_drag_cursor_style(CursorStyle::ResizeLeftRight, window);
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
    room: Room,
    preferences: &Entity<Preferences>,
    cx: &App,
) -> Div {
    let contents = match details.machines.is_empty() && details.tree.is_empty() {
        true => all_known(details, state, cx),
        false => tree::tree(details, state, &source, room.name(), cx),
    };
    let tiles = |height| tiles(meters(details, &source, cx), height, cx);
    let panel = Panel::new("Details").headless();
    let space = div().flex().size_full();
    match room.sidebar {
        Some(sidebar) => space
            .on_drag_move(resize(preferences.clone()))
            .child(list.flex_1().min_w_0().h_full())
            .child(edge(cx))
            .child(
                panel
                    .flex_none()
                    .w(sidebar)
                    .h_full()
                    .child(heading(details, cx))
                    .child(tiles(LOW).flex_none())
                    .child(contents.flex_1().min_h_0()),
            ),
        None => space
            .gap(GAP)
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
                                .w(room.summary())
                                .gap_2()
                                .child(heading(details, cx))
                                .child(tiles(HIGH)),
                        )
                        .child(contents.flex_1().min_w_0().h_full()),
                ),
            ),
    }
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
        let [narrow, wide] = [px(1.), px(0.)].map(|less| Room::new(NARROW - less, px(360.)));
        assert!(narrow.summary() < wide.summary());
        assert!(narrow.name() > wide.name());
    }

    #[test]
    fn a_wider_panel_has_more_room_for_names_than_the_list() {
        let room = |wanted| Room::new(px(1400.), px(wanted));
        let (narrow, wide) = (room(360.), room(460.));
        assert_eq!(narrow.list() - wide.list(), px(100.));
        assert_eq!(wide.name() - narrow.name(), px(100.));
        assert_eq!(Room::new(px(900.), px(460.)).list(), px(900.), "under it");
    }
}
