//! The process list.

use std::ops::Range;

use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, ClickEvent, Context, Entity, EventEmitter,
    FontWeight, Hsla, Pixels, Render, ScrollStrategy, SharedString, StyledText, TextRun,
    UniformListScrollHandle, Window,
};
use syswatch_core::dense::recent;
use syswatch_core::process_tree::{RowKey, Step, TreeState};
use syswatch_core::procs::{ProcessRow, ProcessTable, Span};
use syswatch_core::tone::Tone;

use super::{zoom_handler, ZoomRequested};
use crate::command::Command;
use crate::components::{dot_graph, line, readout, text, Growth, Panel};
use crate::metrics::{Frame, Layout, Metrics, PanelId};
use crate::monitor::Monitor;
use crate::theme::Theme;
use crate::FONT;

/// Details, then the column headers.
const FIXED_LINES: usize = 3;
const MARKER_CELLS: usize = 2;
const COUNT_CELLS: usize = 7;
const PID_CELLS: usize = 9;
const CPU_CELLS: usize = 7;
const MEMORY_CELLS: usize = 12;
const MAX_RECENT_CELLS: usize = 28;

pub struct Processes {
    monitor: Entity<Monitor>,
    tree: TreeState,
    table: ProcessTable,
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
            table: ProcessTable::default(),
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
            self.table = ProcessTable::navigable(snap, &forest, &mut self.tree);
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

    /// Select a clicked row. A second click opens or closes it.
    fn click(&mut self, key: RowKey, event: &ClickEvent, cx: &mut Context<Self>) {
        self.tree.selected = Some(key);
        self.rebuild(cx);
        if event.click_count() == 2 {
            self.step(Step::Toggle, cx);
        }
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

    fn rows(
        &mut self,
        range: Range<usize>,
        frame: Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let metrics = Metrics::measure(window);
        let theme = cx.global::<Theme>().clone();
        range
            .filter_map(|index| {
                let row = self.table.rows.get(index)?.clone();
                let selected = self.table.selected == Some(index);
                let history = self.recent(&row, frame, &theme, &metrics, cx);
                let key = row.key.clone();
                Some(
                    draw(row, selected, history, frame, &theme, &metrics)
                        .id(index)
                        .when(!selected, |row| row.hover(|style| style.bg(theme.hover)))
                        .on_click(
                            cx.listener(move |this, event, _, cx| {
                                this.click(key.clone(), event, cx)
                            }),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }

    /// A top-level group's CPU history. Deeper rows have none of their own.
    fn recent(
        &self,
        row: &ProcessRow,
        frame: Frame,
        theme: &Theme,
        metrics: &Metrics,
        cx: &App,
    ) -> AnyElement {
        if row.depth > 0 {
            return div().into_any_element();
        }
        let columns = recent_cells(frame);
        let history = &self.monitor.read(cx).history;
        dot_graph(
            recent(history, &row.group, columns),
            theme.inbound.clone(),
            Growth::Up,
            1,
            *metrics,
        )
        .into_any_element()
    }
}

/// Process rows a panel has room for.
fn list_lines(frame: Frame) -> usize {
    frame.rows.saturating_sub(FIXED_LINES)
}

fn recent_cells(frame: Frame) -> usize {
    (frame.columns / 4).min(MAX_RECENT_CELLS)
}

/// A line of the table: the name takes what the fixed columns leave.
fn columns(
    name: AnyElement,
    readouts: [(usize, AnyElement); 4],
    recent: AnyElement,
    frame: Frame,
    metrics: &Metrics,
) -> gpui::Div {
    line(metrics)
        .child(div().flex_1().min_w_0().overflow_hidden().child(name))
        .children(
            readouts
                .into_iter()
                .map(|(cells, readout)| div().flex_none().w(metrics.cells(cells)).child(readout)),
        )
        .child(
            div()
                .flex_none()
                .ml(metrics.cells(2))
                .w(metrics.cells(recent_cells(frame)))
                .child(recent),
        )
}

fn header(frame: Frame, theme: &Theme, metrics: &Metrics) -> impl IntoElement {
    let title = |title: &'static str, cells: usize| {
        (
            cells,
            readout(title, cells, theme.border, metrics).into_any_element(),
        )
    };
    columns(
        text("APPLICATION / PROJECT", theme.border)
            .ml(metrics.cells(MARKER_CELLS))
            .into_any_element(),
        [
            title("PROCS", COUNT_CELLS),
            title("PID", PID_CELLS),
            (
                CPU_CELLS,
                // Rows rank by CPU.
                readout("CPU", CPU_CELLS, theme.accent, metrics)
                    .font_weight(FontWeight::BOLD)
                    .into_any_element(),
            ),
            title("MEM", MEMORY_CELLS),
        ],
        text("RECENT", theme.border).into_any_element(),
        frame,
        metrics,
    )
}

fn draw(
    row: ProcessRow,
    selected: bool,
    recent: AnyElement,
    frame: Frame,
    theme: &Theme,
    metrics: &Metrics,
) -> gpui::Div {
    let color = |tone: Tone| {
        if selected {
            theme.selected_tone(tone)
        } else {
            theme.tone(tone)
        }
    };
    let cell = |content: String, tone: Tone, cells: usize| {
        (
            cells,
            readout(content, cells, color(tone), metrics).into_any_element(),
        )
    };
    let count = match row.count {
        1 => String::new(),
        count => count.to_string(),
    };
    let pid = row.pid.map_or_else(String::new, |pid| pid.to_string());
    let name = div()
        .flex()
        .child(text(if selected { "▶" } else { "" }, theme.accent).w(metrics.cells(MARKER_CELLS)))
        .child(
            div()
                .min_w_0()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(label(&row, color)),
        );
    columns(
        name.into_any_element(),
        [
            cell(count, Tone::Muted, COUNT_CELLS),
            cell(pid, Tone::Muted, PID_CELLS),
            cell(row.cpu.text, row.cpu.tone, CPU_CELLS),
            cell(row.memory.text, row.memory.tone, MEMORY_CELLS),
        ],
        recent,
        frame,
        metrics,
    )
    .when(selected, |row| row.bg(theme.selection))
}

/// Branch lines, icon and label as one run of text, so a long name is
/// shortened as a whole.
fn label(row: &ProcessRow, color: impl Fn(Tone) -> Hsla) -> StyledText {
    let lead = Span {
        text: format!("{}{} ", row.guide, row.icon),
        tone: row.tone(),
    };
    let spans = || std::iter::once(&lead).chain(&row.label);
    let runs = spans()
        .map(|span| TextRun {
            len: span.text.len(),
            font: gpui::font(FONT),
            color: color(span.tone),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    let text: String = spans().map(|span| span.text.as_str()).collect();
    StyledText::new(SharedString::from(text)).with_runs(runs)
}

impl Render for Processes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = Metrics::measure(window);
        let layout = Layout::new(window.viewport_size(), &metrics, self.zoom);
        let frame = layout.frame(PanelId::Procs);
        let on_zoom = zoom_handler(cx);
        let range = self.range(frame, &metrics);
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
            .child(header(frame, theme, &metrics))
            .child(
                uniform_list(
                    "processes",
                    self.table.rows.len(),
                    cx.processor(move |this, range, window, cx| {
                        this.rows(range, frame, window, cx)
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_none()
                // Whole lines only: the frame rarely ends on one.
                .h(metrics.lines(list_lines(frame))),
            )
    }
}
