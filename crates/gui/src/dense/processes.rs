//! The process list.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, EventEmitter, FontWeight, Hsla, Pixels,
    Render, ScrollStrategy, SharedString, StyledText, TextRun, UniformListScrollHandle, Window,
};
use gpui_components::{Align, Column, ColumnTree, TreeRow};
use syswatch_core::dense::recent;
use syswatch_core::process_tree::{RowKey, Step, TreeState};
use syswatch_core::procs::{ProcessRow, ProcessTable};
use syswatch_core::tone::Tone;

use super::{zoom_handler, ZoomRequested};
use crate::command::Command;
use crate::components::{dot_graph, line, text, Growth, Panel};
use crate::metrics::{Frame, Layout, Metrics, PanelId};
use crate::monitor::Monitor;
use crate::theme::Theme;
use crate::FONT;

/// Columns after the tree.
const COUNT: usize = 0;
const PID: usize = 1;
const CPU: usize = 2;
const MEMORY: usize = 3;
const RECENT: usize = 5;

/// Details, then the column headers.
const FIXED_LINES: usize = 3;
const MARKER_CELLS: usize = 2;
/// An icon up to two cells wide, and a space.
const ICON_CELLS: usize = 3;
const COUNT_CELLS: usize = 7;
const PID_CELLS: usize = 9;
const CPU_CELLS: usize = 7;
const MEMORY_CELLS: usize = 12;
const RECENT_GAP_CELLS: usize = 2;
const MAX_RECENT_CELLS: usize = 28;

pub struct Processes {
    monitor: Entity<Monitor>,
    tree: TreeState,
    table: Rc<ProcessTable>,
    scroll: UniformListScrollHandle,
    zoom: Option<PanelId>,
}

impl EventEmitter<ZoomRequested> for Processes {}

impl Processes {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        cx.observe(&monitor, |this, _, cx| this.rebuild(cx))
            .detach();
        let mut this = Self {
            monitor,
            tree: TreeState::default(),
            table: Rc::default(),
            scroll: UniformListScrollHandle::new(),
            zoom: None,
        };
        this.rebuild(cx);
        this
    }

    pub fn table(&self) -> &ProcessTable {
        &self.table
    }

    pub fn set_zoom(&mut self, zoom: Option<PanelId>, cx: &mut Context<Self>) {
        self.zoom = zoom;
        cx.notify();
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let monitor = self.monitor.read(cx);
        if let Some(snap) = &monitor.snapshot {
            let forest = monitor.forests.get(snap);
            self.table = Rc::new(ProcessTable::navigable(snap, &forest, &mut self.tree));
        }
        cx.notify();
    }

    /// Apply a selection command and keep the selection in view.
    pub fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        let page = self.visible_rows().max(1);
        let step = match command {
            Command::Move(step) => step,
            Command::PageUp => Step::Previous(page),
            Command::PageDown => Step::Next(page),
            Command::Expand if self.selected().is_some_and(|row| row.expanded) => return,
            Command::Collapse if !self.selected().is_some_and(|row| row.expanded) => return,
            Command::Expand | Command::Collapse => Step::Toggle,
            _ => return,
        };
        self.step(step, cx);
        if let Some(selected) = self.table.selected {
            self.scroll
                .scroll_to_item(selected, ScrollStrategy::Nearest);
        }
    }

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        let keys: Vec<RowKey> = self.table.rows.iter().map(|row| row.key.clone()).collect();
        self.tree.step(&keys, step);
        self.rebuild(cx);
    }

    fn selected(&self) -> Option<&ProcessRow> {
        self.table.rows.get(self.table.selected?)
    }

    fn select(&mut self, row: usize, cx: &mut Context<Self>) {
        self.tree.selected = self.table.rows.get(row).map(|row| row.key.clone());
        self.rebuild(cx);
    }

    fn toggle(&mut self, row: usize, cx: &mut Context<Self>) {
        self.select(row, cx);
        self.step(Step::Toggle, cx);
    }

    /// How tall the list was last drawn.
    pub fn list_height(&self) -> Pixels {
        self.scroll.0.borrow().base_handle.bounds().size.height
    }

    fn visible_rows(&self) -> usize {
        let state = self.scroll.0.borrow();
        let Some(size) = state.last_item_size else {
            return 0;
        };
        let height = state.base_handle.bounds().size.height;
        let item = size.contents.height / self.table.rows.len().max(1) as f32;
        if item > px(0.) {
            (height / item).floor() as usize
        } else {
            0
        }
    }

    /// `1-9 of 66`, from where the list is scrolled.
    fn range(&self, frame: Frame, metrics: &Metrics) -> String {
        let total = self.table.rows.len();
        let visible = list_lines(frame);
        let offset = -self.scroll.0.borrow().base_handle.offset().y;
        let first = (offset / metrics.line).max(0.0).round() as usize;
        let last = (first + visible).min(total);
        let first = last.saturating_sub(visible.min(total));
        format!(
            "{}-{last} of {total}",
            if total == 0 { 0 } else { first + 1 }
        )
    }

    /// The process hierarchy and its columns.
    fn tree(&self, frame: Frame, metrics: Metrics, cx: &mut Context<Self>) -> ColumnTree {
        let theme = cx.global::<Theme>();
        let selected = self.table.selected;
        let painter = Rc::new(Painter {
            table: self.table.clone(),
            monitor: self.monitor.clone(),
            theme: theme.clone(),
            frame,
            metrics,
        });
        let rows: Vec<TreeRow> = self.table.rows.iter().map(tree_row).collect();
        let (accent, quiet) = (theme.accent, theme.border);
        let (labels, cells) = (painter.clone(), painter);
        let (select, toggle) = (cx.entity(), cx.entity());
        ColumnTree::new("processes", rows)
            .title("APPLICATION / PROJECT", move |title| {
                title.text_color(quiet)
            })
            .columns(columns(frame, &metrics, theme))
            .leading(metrics.cells(MARKER_CELLS), move |row, _, _| {
                let marker = if selected == Some(row) { "▶" } else { "" };
                text(marker, accent).into_any_element()
            })
            .label(move |row, _, _| labels.label(row))
            .cell(move |row, column, _, cx| cells.cell(row, column, cx))
            .selected(selected)
            .row_height(metrics.line)
            .track_scroll(&self.scroll)
            .on_select(move |row, _, cx| select.update(cx, |this, cx| this.select(row, cx)))
            .on_toggle(move |row, _, _, cx| toggle.update(cx, |this, cx| this.toggle(row, cx)))
            .text_size(metrics.font_size)
            .w_full()
            // Whole lines only, with the header: the frame rarely ends on one.
            .h(metrics.lines(list_lines(frame) + 1))
    }
}

/// Draws the tree's labels and cells.
struct Painter {
    table: Rc<ProcessTable>,
    monitor: Entity<Monitor>,
    theme: Theme,
    frame: Frame,
    metrics: Metrics,
}

impl Painter {
    fn color(&self, row: usize, tone: Tone) -> Hsla {
        if self.table.selected == Some(row) {
            self.theme.selected_tone(tone)
        } else {
            self.theme.tone(tone)
        }
    }

    /// The icon in its own slot, since icons differ in width, and the label as
    /// one run of text, so a long name is shortened as a whole.
    fn label(&self, at: usize) -> AnyElement {
        let row = &self.table.rows[at];
        let runs = row
            .label
            .iter()
            .map(|span| TextRun {
                len: span.text.len(),
                font: gpui::font(FONT),
                color: self.color(at, span.tone),
                background_color: None,
                underline: None,
                strikethrough: None,
            })
            .collect();
        div()
            .flex()
            .child(
                text(row.icon.to_string(), self.color(at, row.tone()))
                    .w(self.metrics.cells(ICON_CELLS)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(StyledText::new(SharedString::from(row.text())).with_runs(runs)),
            )
            .into_any_element()
    }

    fn cell(&self, at: usize, column: usize, cx: &App) -> AnyElement {
        let row = &self.table.rows[at];
        let (content, tone) = match column {
            COUNT if row.count == 1 => return div().into_any_element(),
            COUNT => (row.count.to_string(), Tone::Muted),
            PID => (
                row.pid.map_or_else(String::new, |pid| pid.to_string()),
                Tone::Muted,
            ),
            CPU => (row.cpu.text.clone(), row.cpu.tone),
            MEMORY => (row.memory.text.clone(), row.memory.tone),
            RECENT => return self.recent(row, cx),
            _ => return div().into_any_element(),
        };
        text(content, self.color(at, tone)).into_any_element()
    }

    /// A top-level group's CPU history. Deeper rows have none of their own.
    fn recent(&self, row: &ProcessRow, cx: &App) -> AnyElement {
        if row.depth > 0 {
            return div().into_any_element();
        }
        let history = &self.monitor.read(cx).history;
        let samples = recent(history, &row.group, recent_cells(self.frame));
        dot_graph(
            samples,
            self.theme.inbound.clone(),
            Growth::Up,
            1,
            self.metrics,
        )
        .into_any_element()
    }
}

fn tree_row(row: &ProcessRow) -> TreeRow {
    let key = format!("{:?}", row.key);
    if row.expandable {
        TreeRow::branch(key, row.text(), row.depth, row.expanded)
    } else {
        TreeRow::leaf(key, row.text(), row.depth)
    }
}

/// Process rows a panel has room for.
fn list_lines(frame: Frame) -> usize {
    frame.rows.saturating_sub(FIXED_LINES)
}

fn recent_cells(frame: Frame) -> usize {
    (frame.columns / 4).min(MAX_RECENT_CELLS)
}

/// The columns after the tree, in cell order.
fn columns(frame: Frame, metrics: &Metrics, theme: &Theme) -> [Column; 6] {
    let readout = |title: &'static str, cells: usize| {
        Column::new(title, metrics.cells(cells))
            .align(Align::End)
            .text_color(theme.border)
    };
    [
        readout("PROCS", COUNT_CELLS),
        readout("PID", PID_CELLS),
        // Rows rank by CPU.
        readout("CPU", CPU_CELLS)
            .text_color(theme.accent)
            .font_weight(FontWeight::BOLD),
        readout("MEM", MEMORY_CELLS),
        readout("", RECENT_GAP_CELLS),
        Column::new("RECENT", metrics.cells(recent_cells(frame))).text_color(theme.border),
    ]
}

impl Render for Processes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = Metrics::measure(window);
        let layout = Layout::new(window.viewport_size(), &metrics, self.zoom);
        let frame = layout.frame(PanelId::Procs);
        let on_zoom = zoom_handler(cx);
        let range = self.range(frame, &metrics);
        let tree = self.tree(frame, metrics, cx);
        let theme = cx.global::<Theme>();
        let details = &self.table.details;
        let detail = |content: &str, color| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(color)
                .child(SharedString::from(content.to_owned()))
        };
        Panel::new(PanelId::Procs, frame, metrics)
            .on_zoom(on_zoom)
            .subtitle(format!(
                "{} groups · {} PIDs",
                self.table.groups, self.table.pids
            ))
            .right("project · system last · ↓ cpu", None)
            .hints([
                ("q", "quit"),
                ("↑↓", "select"),
                ("↵", "expand"),
                if self.zoom.is_some() {
                    ("esc", "back")
                } else {
                    ("1-6", "zoom")
                },
                ("?", "keys"),
            ])
            .footer(range)
            .child(
                line(&metrics)
                    .child(text("↳", theme.accent).w(metrics.cells(MARKER_CELLS)))
                    .child(detail(&details.summary, theme.primary)),
            )
            .child(
                line(&metrics)
                    .child(div().flex_none().w(metrics.cells(MARKER_CELLS)))
                    .child(detail(&details.context, theme.muted)),
            )
            .child(tree)
    }
}
