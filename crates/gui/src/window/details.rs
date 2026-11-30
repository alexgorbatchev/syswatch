//! What the chosen rows are, beside the list they are in.

use std::collections::HashSet;
use std::rc::Rc;

use ely_core::buttons::CopyButton;
use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, IconSize, Palette, Radius, TextSize};
use ely_core::typography::Ellipsis;
use gpui::{
    div, prelude::*, px, AnyElement, AnyView, App, Context, Div, FontWeight, Hsla, Pixels, Render,
    ScrollHandle, SharedString, UniformListScrollHandle, Window,
};
use gpui_components::{Align, Column, ColumnTree, TreeRow};
use syswatch_core::panels::RowUse;
use syswatch_core::process_tree::RowKey;
use syswatch_core::procs::{Details, Fact, Items, List, Part, ProcessRow, Used};
use syswatch_core::series::Series;
use syswatch_core::tone::Tone;

use super::processes::row_label;
use crate::components::{chart, glyph, quiet, scrolled, Panel, Trace};
use crate::layout::{DETAILS_BELOW, GAP, ROW, SIDEBAR};
use crate::theme::{tone, Hue};

/// The row's icon and the box it is in.
const ICON: Pixels = px(32.);
const CHART: Pixels = px(48.);
/// Where there is less height.
const LOW: Pixels = px(26.);
/// Between the parts.
const APART: Pixels = px(12.);
/// Clear of the scrollbar.
const CLEAR: Pixels = px(14.);
/// A fact's line.
const FACT: Pixels = px(24.);
/// What tells more of something pointed at.
const TIP: Pixels = px(360.);
/// The heading and the charts, beside what is in the row.
const SUMMARY: Pixels = px(330.);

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
    /// Branches of the tree that were closed.
    closed: HashSet<RowKey>,
}

impl State {
    pub fn toggle(&mut self, key: RowKey) {
        if !self.closed.remove(&key) {
            self.closed.insert(key);
        }
    }

    /// The rows of a tree that no closed branch hides, as they are shown.
    fn shown(&self, tree: &[ProcessRow]) -> Vec<ProcessRow> {
        let mut hidden = usize::MAX;
        let mut shown = Vec::new();
        for row in tree {
            if row.depth > hidden {
                continue;
            }
            let closed = row.expandable && self.closed.contains(&row.key);
            hidden = if closed { row.depth } else { usize::MAX };
            shown.push(ProcessRow {
                expanded: row.expandable && !closed,
                ..row.clone()
            });
        }
        shown
    }
}

/// What a row used, by its machine among several.
type Recent = Rc<dyn Fn(Option<&str>, &RowKey, &App) -> Option<RowUse>>;
type About = Rc<dyn Fn(&RowKey, &App) -> Option<Details>>;
type Toggle = Rc<dyn Fn(&RowKey, &mut App)>;

/// Where details learn more of a row.
pub(super) struct Source {
    pub recent: Recent,
    pub about: About,
    pub toggle: Toggle,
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
    let history = match &details.key {
        Some(key) => (source.recent)(details.machine.as_deref(), key, cx),
        None => None,
    };
    let height = if beside(width) { CHART } else { LOW };
    let summary = column().gap(APART).child(heading(details, cx)).child(usage(
        &details.used,
        history.as_ref(),
        height,
        cx,
    ));
    let contents = contents(details, state, &source, cx);
    let space = div().flex().size_full().gap(GAP);
    let panel = Panel::new("Details").icon(IconName::Info, cx.theme().colors.fg_muted);
    match beside(width) {
        true => space.child(list.flex_1().h_full()).child(
            panel
                .flex_none()
                .w(SIDEBAR)
                .h_full()
                .child(summary.flex_none())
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
                        .child(summary.flex_none().w(SUMMARY))
                        .child(contents.flex_1().min_w_0().h_full()),
                ),
            ),
    }
}

fn column() -> Div {
    div().flex().flex_col()
}

/// What is in the row: its machines, its tree, or all there is to a process.
fn contents(details: &Details, state: &State, source: &Source, cx: &App) -> Div {
    let small = cx.theme().text_size(TextSize::Xs);
    let scroll = |content: Div| {
        let content = content.gap(APART).pr(CLEAR).text_size(small);
        column()
            .pt_1()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(scrolled("details", &state.page, content)),
            )
    };
    if !details.machines.is_empty() {
        let parts = details
            .machines
            .iter()
            .map(|part| machine(part, source, cx));
        return scroll(column().children(parts));
    }
    if details.tree.is_empty() {
        return scroll(facts(details, cx));
    }
    column()
        .pt_1()
        .child(tree(details, state, source, cx).flex_1().min_h_0())
}

/// The row's icon and name, and what sort of thing it is.
fn heading(details: &Details, cx: &App) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let kind = details.kind;
    let more = Rc::new(details.clone());
    div()
        .flex()
        .items_center()
        .gap_2p5()
        .children(details.icon.map(|icon| {
            div()
                .debug_selector(|| "details-icon".into())
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(ICON)
                .rounded(theme.radius(Radius::Md))
                .border_1()
                .border_color(colors.border)
                .bg(colors.sunken)
                .child(glyph(icon, px(16.), colors.fg_muted, cx))
        }))
        .child(
            column()
                .flex_1()
                .min_w_0()
                .child(
                    cut_at_start(&details.title)
                        .debug_selector(|| "details-title".into())
                        .text_size(theme.text_size(TextSize::Md))
                        .font_weight(FontWeight::BOLD),
                )
                .child(
                    div()
                        .id("details-kind")
                        .debug_selector(|| "details-kind".into())
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .child(quiet(kind.name(), cx))
                        .child(
                            Icon::new(IconName::Info)
                                .size(IconSize::Xs)
                                .color(colors.fg_subtle),
                        )
                        .tooltip(tip(move |cx| {
                            let meaning = div().child(kind.meaning());
                            column()
                                .gap_2()
                                .child(meaning)
                                // A process shows its own.
                                .when(!more.tree.is_empty(), |tip| tip.child(facts(&more, cx)))
                        })),
                ),
        )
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

/// A part's title over it.
fn titled(title: &'static str, cx: &App) -> Div {
    column().child(
        div()
            .font_weight(FontWeight::BOLD)
            .text_color(cx.theme().colors.fg_muted)
            .child(title),
    )
}

/// Something set into the panel.
fn well(cx: &App) -> Div {
    let theme = cx.theme();
    column()
        .px_2p5()
        .py_2()
        .rounded(theme.radius(Radius::Md))
        .border_1()
        .border_color(theme.colors.border)
        .bg(theme.colors.sunken)
}

/// A row's use of something over time, where it is known.
fn line(series: Option<&Series>, height: Pixels, color: Hsla, colors: &Palette) -> Div {
    let traces = series.map(|series| Trace::up(series.clone(), color));
    div()
        .w_full()
        .h(height)
        .child(chart(traces, Some(colors.border)))
}

/// How much is used now and was before, side by side.
fn usage(used: &[Used], history: Option<&RowUse>, height: Pixels, cx: &App) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let tiles = used.iter().map(|used| {
        let label = used.label;
        let (series, hue) = match label {
            "Memory" => (history.map(|history| &history.memory), Hue::Memory),
            _ => (history.map(|history| &history.cpu), Hue::Cpu),
        };
        well(cx)
            .debug_selector(move || format!("details-{label}"))
            .flex_1()
            .min_w_0()
            .gap_1()
            .text_size(theme.text_size(TextSize::Xs))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap_2()
                    .child(quiet(label, cx).flex_none())
                    .child(
                        div()
                            .min_w_0()
                            .text_color(colors.fg_subtle)
                            .child(Ellipsis::new(used.of.clone())),
                    ),
            )
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(theme.text_size(TextSize::Lg))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tone(used.tone, colors))
                    .child(used.value.clone()),
            )
            // Several machines share none.
            .children(series.map(|series| line(Some(series), height, hue.color(colors), colors)))
    });
    div().flex().gap_2().children(tiles)
}

/// All that is known of a row.
fn facts(details: &Details, cx: &App) -> Div {
    let last = details.facts.len().saturating_sub(1);
    let facts = details.facts.iter().enumerate();
    let facts = facts.map(|(at, found)| fact(found, at == last, cx));
    column()
        .gap(APART)
        .text_size(cx.theme().text_size(TextSize::Xs))
        .child(column().children(facts))
        .children(details.lists.iter().map(|found| list(found, cx)))
}

fn fact(fact: &Fact, last: bool, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .min_h(FACT)
        .when(!last, |fact| fact.border_b_1().border_color(colors.border))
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

/// The row's use of one of several machines.
fn machine(part: &Part, source: &Source, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let color = match part.tone {
        Tone::Good => colors.fg,
        on => tone(on, colors),
    };
    let history = (source.recent)(Some(&part.id), &part.key, cx);
    let beside = match part.count {
        1 => format!("{}, 1 process", part.memory),
        count => format!("{}, {count} processes", part.memory),
    };
    let half = |series: Option<&Series>, hue: Hue| {
        div()
            .flex_1()
            .min_w_0()
            .child(line(series, LOW, hue.color(colors), colors))
    };
    well(cx)
        .gap_1()
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Ellipsis::new(part.name.clone())),
                )
                .child(div().flex_none().text_color(color).child(part.cpu.clone())),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(half(history.as_ref().map(|history| &history.cpu), Hue::Cpu))
                .child(half(
                    history.as_ref().map(|history| &history.memory),
                    Hue::Memory,
                )),
        )
        .child(quiet(beside, cx))
}

/// Columns of the details' tree.
const CPU: usize = 0;

/// The rows in the row, as the list has them.
fn tree(details: &Details, state: &State, source: &Source, cx: &App) -> ColumnTree {
    let theme = cx.theme();
    let (colors, small) = (theme.colors.clone(), theme.text_size(TextSize::Xs));
    let rows = Rc::new(state.shown(&details.tree));
    let machine = details.machine.clone();
    let drawn = rows.iter().map(|row| {
        // The list has the same rows.
        let key = format!("inside {:?}", row.key);
        match row.expandable {
            true => TreeRow::branch(key, row.text(), row.depth, row.expanded),
            false => TreeRow::leaf(key, row.text(), row.depth),
        }
    });
    let readout = |title: &'static str, width: f32| {
        Column::new(title, px(width))
            .align(Align::End)
            .text_color(colors.fg_subtle)
            .text_size(small)
    };
    let quiet = colors.fg_subtle;
    let (labels, cells, toggled) = (rows.clone(), rows.clone(), rows.clone());
    let (about, recent, toggle) = (
        source.about.clone(),
        source.recent.clone(),
        source.toggle.clone(),
    );
    let painted = colors.clone();
    ColumnTree::new("inside", drawn.collect::<Vec<_>>())
        .title("Inside", move |title| {
            title.pl_2().text_size(small).text_color(quiet)
        })
        .columns([readout("CPU", 44.), readout("Memory", 80.)])
        .label(move |at, _, cx| {
            let row = &labels[at];
            let (key, about) = (row.key.clone(), about.clone());
            let (machine, recent) = (machine.clone(), recent.clone());
            div()
                .id(("inside", at))
                .child(row_label(row.icon, &row.label, &painted, cx, |on| {
                    tone(on, &painted)
                }))
                .tooltip(move |window, cx| {
                    let found = about(&key, cx);
                    let used = recent(machine.as_deref(), &key, cx);
                    tip(move |cx| match &found {
                        Some(found) => column()
                            .gap_2()
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .child(found.title.clone()),
                            )
                            .child(usage(&found.used, used.as_ref(), CHART, cx))
                            .child(facts(found, cx)),
                        None => column().child("It has ended."),
                    })(window, cx)
                })
                .into_any_element()
        })
        .cell(move |at, column, _, cx| {
            let row = &cells[at];
            let colors = &cx.theme().colors;
            let (text, on) = match column {
                CPU if row.cpu.tone == Tone::Good => (&row.cpu.text, row.tone()),
                CPU => (&row.cpu.text, row.cpu.tone),
                _ => (&row.memory.text, row.memory.tone),
            };
            div()
                .whitespace_nowrap()
                .text_size(cx.theme().text_size(TextSize::Xs))
                .text_color(tone(on, colors))
                .child(text.clone())
                .into_any_element()
        })
        .row_height(ROW)
        .track_scroll(&state.tree)
        .on_toggle(move |at, _, _, cx| toggle(&toggled[at].key, cx))
        .w_full()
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
    titled(list.label, cx)
        .gap_1()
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

/// Tells more of something pointed at.
struct Tip(Rc<dyn Fn(&App) -> Div>);

fn tip(content: impl Fn(&App) -> Div + 'static) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let content: Rc<dyn Fn(&App) -> Div> = Rc::new(content);
    move |_, cx| {
        let content = content.clone();
        cx.new(|_| Tip(content)).into()
    }
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let colors = &theme.colors;
        // Clear of the pointer.
        div().pt_2().pl_2().child(
            div()
                .debug_selector(|| "tip".into())
                .w(TIP)
                .p_3()
                .rounded(theme.radius(Radius::Md))
                .border_1()
                .border_color(colors.border_strong)
                .bg(colors.overlay)
                // It is drawn outside of what has the window's font.
                .font_family(theme.font_family.clone())
                .text_color(colors.fg)
                .text_size(theme.text_size(TextSize::Xs))
                .shadow_lg()
                .child((self.0)(cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn tooltips_have_the_font_of_the_app(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| crate::init(cx).expect("the app"));
        let (seen, found) = std::sync::mpsc::channel();
        cx.add_window(move |_, _| {
            Tip(Rc::new(move |_| {
                let seen = seen.clone();
                let text = gpui::canvas(
                    move |_, window, _| seen.send(window.text_style().font_family),
                    |_, _, _, _| (),
                );
                div().child(text)
            }))
        });
        cx.run_until_parked();
        assert_eq!(found.recv().expect("a tooltip"), crate::FONT);
    }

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
