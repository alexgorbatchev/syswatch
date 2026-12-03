//! The rows in the chosen row, with what repeats folded.

use std::rc::Rc;

use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, IconSize, Palette, Radius, TextSize};
use gpui::{div, prelude::*, px, AnyElement, App, ClickEvent, Div, Pixels, Stateful, Window};
use gpui_components::{Align, Column, ColumnTree, TreeRow};
use syswatch_core::folds::{left_out, Folded, Piece};
use syswatch_core::format;
use syswatch_core::procs::{Details, ProcessRow};
use syswatch_core::tone::Tone;

use super::tiles::INSET;
use super::tip::{of_chain, of_row};
use super::{column, rows_thumb, Source, State};
use crate::layout::ROW;
use crate::theme::{name_color, tone};
use crate::window::processes::{name_run, row_icon};

/// As wide as `100%`, since names end a little before it.
const CPU: Pixels = px(28.);
/// As wide as `365d`.
const AGE: Pixels = px(28.);
/// Between it and CPU.
const APART: Pixels = px(8.);
/// Names that would get less than this have no age beside them.
const ROOM_FOR_AGE: Pixels = px(120.);
/// As wide as `1022.8 MB`, and clear of CPU.
pub(super) const MEMORY: Pixels = px(68.);
/// Numbers end where those of the tiles do.
const END: Pixels = INSET;
/// The icon and its gap, right padding, CPU, memory and end inset.
pub(super) const BESIDE_NAME: Pixels = px(24. + 8. + 28. + 68. + 11.);
const INDENT: Pixels = px(16.);
/// How wide a character of a name is.
const ADVANCE: f32 = 7.3;

/// A row as it is shown.
#[derive(Clone)]
struct Line {
    folded: Folded,
    /// The computer it is on, where the details are of several.
    machine: Option<String>,
    /// It stands for that computer, which has this name.
    computer: Option<String>,
}

/// The rows to show. A row on several computers has a row for each, closed at first,
/// with that computer's own tree under it. Only the trees of opened ones are made.
fn lines(details: &Details, state: &State, source: &Source, cx: &App) -> Vec<Line> {
    if details.machines.is_empty() {
        let line = |folded| Line {
            folded,
            machine: None,
            computer: None,
        };
        let folds = state.folds(&None);
        return folds.rows(&details.tree).into_iter().map(line).collect();
    }
    let mut lines = Vec::new();
    for part in &details.machines {
        let machine = Some(part.id.clone());
        let tree = match state.open.contains(&part.id) {
            true => (source.inside)(&part.id, &part.row.key, cx),
            false => Vec::new(),
        };
        lines.push(Line {
            folded: Folded {
                row: ProcessRow {
                    expanded: !tree.is_empty(),
                    ..part.row.clone()
                },
                depth: 0,
                through: Vec::new(),
                unfolded: false,
                workers: None,
                worker: false,
            },
            machine: machine.clone(),
            computer: Some(part.name.clone()),
        });
        let rows = state.folds(&machine).rows(&tree);
        lines.extend(rows.into_iter().map(|mut folded| {
            folded.depth += 1;
            Line {
                folded,
                machine: machine.clone(),
                computer: None,
            }
        }));
    }
    lines
}

fn tree_row(line: &Line) -> TreeRow {
    let folded = &line.folded;
    // The list has the same rows, and computers have the same rows as each other.
    let key = match (&line.machine, &line.computer) {
        (Some(id), Some(_)) => format!("computer {id}"),
        (Some(id), None) => format!("inside {id} {:?}", folded.whole().key),
        (None, _) => format!("inside {:?}", folded.whole().key),
    };
    match folded.row.expandable {
        true => TreeRow::branch(key, folded.text(), folded.depth, folded.row.expanded),
        false => TreeRow::leaf(key, folded.text(), folded.depth),
    }
}

fn number(text: impl Into<gpui::SharedString>, on: Tone, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .whitespace_nowrap()
        .text_size(theme.text_size(TextSize::Xs))
        .text_color(tone(on, &theme.colors))
        .child(text.into())
}

fn age(row: &ProcessRow, cx: &App) -> Div {
    let text = row.age.map(format::short_age).unwrap_or_default();
    number(text, Tone::Muted, cx)
}

pub(super) fn cpu(row: &ProcessRow, cx: &App) -> Div {
    let on = match row.cpu.tone {
        // Only load worth noticing is coloured.
        Tone::Good => row.tone(),
        on => on,
    };
    number(row.cpu.text.clone(), on, cx)
}

pub(super) fn memory(row: &ProcessRow, cx: &App) -> Div {
    number(row.memory.text.clone(), row.memory.tone, cx)
}

/// `room` is what a name gets before it is indented.
pub(super) fn tree(
    details: &Details,
    state: &State,
    source: &Source,
    room: Pixels,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let (colors, small) = (theme.colors.clone(), theme.text_size(TextSize::Xs));
    let lines = Rc::new(lines(details, state, source, cx));
    let readout = |title: &'static str, width: Pixels| {
        Column::new(title, width)
            .align(Align::End)
            .text_color(colors.fg_subtle)
            .text_size(small)
    };
    let title = match details.machines.is_empty() {
        true => "Inside",
        false => "Runs on",
    };
    let quiet = colors.fg_subtle;
    let room = if lines
        .iter()
        .any(|line| line.folded.row.expandable || line.folded.depth > 0)
    {
        room - INDENT - px(4.)
    } else {
        room
    };
    let aged = room - AGE - APART >= ROOM_FOR_AGE;
    let (room, cpu_width) = match aged {
        true => (room - AGE - APART, CPU + APART),
        false => (room, CPU),
    };
    let labels = Rc::new(Labels {
        machine: details.machine.clone(),
        source: source.clone(),
        room,
        colors: colors.clone(),
    });
    let (labelled, cells, toggled) = (lines.clone(), lines.clone(), lines.clone());
    let (toggle, drill, drilled) = (labels.clone(), labels.clone(), lines.clone());
    let tree = ColumnTree::new("inside", lines.iter().map(tree_row).collect::<Vec<_>>())
        .flush_start()
        .title(title, move |title| title.text_size(small).text_color(quiet))
        .columns(aged.then(|| readout("Age", AGE)).into_iter().chain([
            readout("CPU", cpu_width),
            readout("Memory", MEMORY),
            readout("", END),
        ]))
        .label(move |at, _, cx| labels.label(&labelled[at], at, cx))
        .cell(move |at, column, _, cx| {
            let whole = cells[at].folded.whole();
            match column + usize::from(!aged) {
                0 => age(whole, cx).debug_selector(move || format!("inside-age-{at}")),
                1 => cpu(whole, cx),
                2 => memory(whole, cx),
                _ => div(),
            }
            .into_any_element()
        })
        .row_height(ROW)
        .track_scroll(&state.tree)
        .on_toggle(move |at, expanded, window, cx| {
            let all = window.modifiers().secondary(cx);
            toggle.toggle(&toggled[at], expanded, all, cx);
        })
        .activates_branches(true)
        .on_activate(move |at, window, cx| drill.drill(&drilled[at], window, cx))
        .size_full();
    column().child(
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(tree)
            .child(rows_thumb(&state.tree)),
    )
}

/// What labels show, and tell when pointed at or pressed.
struct Labels {
    /// The machine the details are of, among several.
    machine: Option<String>,
    source: Source,
    room: Pixels,
    colors: Palette,
}

impl Labels {
    /// Open or close a row: a computer's tree, or a branch of one.
    fn toggle(&self, line: &Line, expanded: bool, all: bool, cx: &mut App) {
        let (machine, key) = (line.machine.clone(), line.folded.row.key.clone());
        let computer = line.computer.is_some();
        (self.source.change)(
            &|state, details, cx| {
                if computer {
                    if let Some(id) = machine.as_ref() {
                        state.open_computer(id.clone());
                    }
                } else if !all {
                    state.folds_mut(machine.clone()).toggle(key.clone());
                }
                if all {
                    let root = (!computer).then_some(&key);
                    let remote;
                    let tree = if let Some(id) = machine.as_ref() {
                        let Some(part) = details.machines.iter().find(|part| &part.id == id) else {
                            return;
                        };
                        remote = (self.source.inside)(id, &part.row.key, cx);
                        &remote
                    } else {
                        &details.tree
                    };
                    state
                        .folds_mut(machine.clone())
                        .expand_branch(tree, root, expanded);
                }
            },
            cx,
        );
    }

    /// Show the row instead of the one it is in.
    fn drill(&self, line: &Line, window: &mut Window, cx: &mut App) {
        let machine = line.machine.as_ref().or(self.machine.as_ref());
        let computer = line.computer.is_some();
        let key = &line.folded.row.key;
        (self.source.drill)(machine.map(String::as_str), computer, key, window, cx);
    }

    /// Shows programs that each started the next one by one, or as one again.
    fn unfold(&self, line: &Line) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let (change, machine) = (self.source.change.clone(), line.machine.clone());
        let first = line.folded.whole().key.clone();
        move |_, _, cx| {
            // Its own press, not the row's.
            cx.stop_propagation();
            change(
                &|state, _, _| state.folds_mut(machine.clone()).unfold(first.clone()),
                cx,
            );
        }
    }

    fn label(&self, line: &Line, at: usize, cx: &App) -> AnyElement {
        let colors = &self.colors;
        let folded = &line.folded;
        let room = self.room - INDENT * folded.depth as f32;
        let characters = (room / px(ADVANCE)).max(0.) as usize;
        let pieces = folded.label(characters);
        let left_out = left_out(&pieces);
        // One piece is cut, at its start: what is first, or the last name after those
        // left out.
        let cut = match pieces.first() {
            Some(Piece::LeftOut(_)) => pieces.len() - 1,
            _ => 0,
        };
        let drawn = pieces.iter().enumerate().map(|(index, piece)| match piece {
            Piece::Names(spans) if index == cut => name_run(spans, |on| name_color(on, colors))
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis_start()
                .into_any_element(),
            Piece::Names(spans) => name_run(spans, |on| name_color(on, colors))
                .flex_none()
                .into_any_element(),
            Piece::LeftOut(count) => button((at, index), colors, cx)
                .child(format!("+{count}"))
                .on_click(self.unfold(line))
                .into_any_element(),
        });
        // The first of programs shown one by one folds them again, and a row that
        // names every one it stands for shows them one by one.
        let sign = match folded.unfolded {
            true => Some(IconName::Minimize2),
            false if folded.through.is_empty() || left_out => None,
            false => Some(IconName::Maximize2),
        };
        let fold = sign.map(|sign| {
            let icon = Icon::new(sign).size(IconSize::Xs).color(colors.fg_subtle);
            button((at, FOLD), colors, cx)
                // No wider than it is tall.
                .px(px(1.))
                .child(icon)
                .on_click(self.unfold(line))
        });
        let row = div()
            .id(("inside", at))
            .debug_selector(move || format!("inside-label-{at}"))
            .flex()
            .items_center()
            .child(row_icon(folded.row.icon, folded.row.tone(), colors, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap_1()
                    .children(drawn)
                    .children(fold),
            );
        let machine = line.machine.clone().or_else(|| self.machine.clone());
        match folded.through.is_empty() {
            true => row
                .tooltip(of_row(
                    folded.row.key.clone(),
                    machine,
                    line.computer.clone(),
                    &self.source,
                ))
                .into_any_element(),
            false => row.tooltip(of_chain(folded.clone())).into_any_element(),
        }
    }
}

/// The place of a button after the names.
const FOLD: usize = 63;

/// Stands for names left out, and shows them one by one; or folds them again.
fn button((at, piece): (usize, usize), colors: &Palette, cx: &App) -> Stateful<Div> {
    let (hover, strong) = (colors.hover, colors.border_strong);
    div()
        .id(("fold", at * (FOLD + 1) + piece))
        .debug_selector(move || format!("fold-{at}"))
        .flex()
        .flex_none()
        .items_center()
        .h(px(16.))
        .px(px(4.))
        .rounded(cx.theme().radius(Radius::Sm))
        .border_1()
        .border_color(strong)
        .text_size(px(10.))
        .text_color(colors.fg_muted)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
}
