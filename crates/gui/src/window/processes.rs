//! The process list.

use std::rc::Rc;

use ely_core::layout::Scrollbar;
use ely_core::menus::{ContextMenu, Menu};
use ely_core::primitives::Tooltip;
use ely_core::theme::{ActiveTheme as _, Palette, TextSize};
use ely_core::typography::Ellipsis;
use gpui::{
    div, point, prelude::*, px, AnyElement, App, Axis, Context, Div, Entity, EventEmitter,
    FontWeight, Hsla, Pixels, Point, Render, ScrollStrategy, SharedString, StyledText, TextRun,
    UniformListScrollHandle, Window,
};
use gpui_components::{Align, Column, ColumnTree, TreeRow};
use syswatch_core::process_tree::{RowKey, Step, TreeState};
use syswatch_core::procs::{branches_below, Details, ProcessRow, ProcessTable, Span, Subject};
use syswatch_core::tone::Tone;

use super::row_menu::{self, Allowed, Asked};
use crate::command::{Command, View};
use crate::components::{chart, Panel, Trace};
use crate::layout::ROW;
use crate::monitor::Monitor;
use crate::theme::{selected_tone, tone, Hue};
use crate::FONT;

/// Columns after the tree.
const COUNT: usize = 0;
const PID: usize = 1;
const CPU: usize = 2;
const MEMORY: usize = 3;
const RECENT: usize = 5;

/// Nerd Font icons differ in width, so each gets the same slot.
const ICON: Pixels = px(18.);
const ICON_GAP: Pixels = px(6.);
const RECENT_WIDTH: Pixels = px(160.);
/// Narrower windows leave out the history.
const ROOM_FOR_RECENT: Pixels = px(900.);

pub struct Processes {
    monitor: Entity<Monitor>,
    tree: TreeState,
    table: Rc<ProcessTable>,
    scroll: UniformListScrollHandle,
    menu: Option<RowMenu>,
}

/// A row's menu: what it was opened on, even when rows move meanwhile.
struct RowMenu {
    subject: Subject,
    /// Counts openings.
    number: u64,
    /// Where it is to open. Told once: a list that comes back on screen would open
    /// its menu again.
    at: Option<Point<Pixels>>,
}

impl RowMenu {
    fn request(&mut self) -> Option<(u64, Point<Pixels>)> {
        Some((self.number, self.at.take()?))
    }
}

impl EventEmitter<Asked> for Processes {}

impl Processes {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        cx.observe(&monitor, |this, _, cx| this.rebuild(cx))
            .detach();
        let mut this = Self {
            monitor,
            tree: TreeState::default(),
            table: Rc::default(),
            scroll: UniformListScrollHandle::new(),
            menu: None,
        };
        this.rebuild(cx);
        this
    }

    pub fn table(&self) -> &ProcessTable {
        &self.table
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let monitor = self.monitor.read(cx);
        if let Some(snap) = monitor.shown() {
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
            Command::Menu => return self.open_menu_by_key(cx),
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

    /// Open or close a branch, or it and every branch under it.
    pub(super) fn expand(
        &mut self,
        key: &RowKey,
        expanded: bool,
        all: bool,
        cx: &mut Context<Self>,
    ) {
        let monitor = self.monitor.read(cx);
        let Some(snap) = monitor.shown() else {
            return;
        };
        let below = match all {
            true => branches_below(snap, &monitor.forests.get(snap), key),
            false => Vec::new(),
        };
        self.tree.set_expanded(key, below, expanded);
        self.rebuild(cx);
    }

    /// Select a row and open its menu.
    fn open_menu(&mut self, row: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.select(row, cx);
        let number = self.menu.as_ref().map_or(0, |menu| menu.number) + 1;
        self.menu = self.table.subject.clone().map(|subject| RowMenu {
            subject,
            number,
            at: Some(at),
        });
        cx.notify();
    }

    /// Open the selected row's menu under its label.
    fn open_menu_by_key(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.table.selected else {
            return;
        };
        self.scroll
            .scroll_to_item(selected, ScrollStrategy::Nearest);
        let at = key_menu_place(selected, &self.scroll);
        self.open_menu(selected, at, cx);
    }

    fn menu(&self, cx: &mut Context<Self>) -> Menu {
        let Some(menu) = &self.menu else {
            return Menu::new();
        };
        let monitor = self.monitor.read(cx);
        let allowed = Allowed {
            files: monitor.status().is_none(),
            // What was there then may be something else now.
            end: monitor.is_live() && monitor.look().is_none(),
        };
        row_menu::menu(&menu.subject, allowed, &cx.entity())
    }

    fn visible_rows(&self) -> usize {
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        (height / ROW).floor() as usize
    }

    /// The process hierarchy and its columns.
    fn tree(&self, width: Pixels, cx: &mut Context<Self>) -> ColumnTree {
        let colors = &cx.theme().colors;
        let quiet = colors.fg_subtle;
        let painter = Rc::new(Painter {
            table: self.table.clone(),
            monitor: self.monitor.clone(),
            colors: colors.clone(),
        });
        let rows: Vec<TreeRow> = self.table.rows.iter().map(tree_row).collect();
        let small = cx.theme().text_size(TextSize::Xs);
        let (labels, cells) = (painter.clone(), painter);
        let (select, toggle, menu) = (cx.entity(), cx.entity(), cx.entity());
        ColumnTree::new("processes", rows)
            .title("Name", move |title| {
                // Over the labels, past the chevrons.
                title.pl_2().text_size(small).text_color(quiet)
            })
            .columns(
                columns(width, colors)
                    .into_iter()
                    .map(|column| column.text_size(small)),
            )
            .label(move |row, _, _| labels.label(row))
            .cell(move |row, column, _, cx| cells.cell(row, column, cx))
            .selected(self.table.selected)
            .row_height(ROW)
            .track_scroll(&self.scroll)
            .on_select(move |row, _, cx| select.update(cx, |this, cx| this.select(row, cx)))
            .on_toggle(move |row, _, _, cx| toggle.update(cx, |this, cx| this.toggle(row, cx)))
            .on_secondary(move |row, at, _, cx| {
                menu.update(cx, |this, cx| this.open_menu(row, at, cx));
            })
            .size_full()
            // Clear of the scrollbar.
            .pr(px(14.))
    }
}

/// What the selected row is made of.
pub(super) fn details(details: &Details, cx: &App) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let line = |id: &'static str, content: &str, color: Hsla| {
        let content = SharedString::from(content.to_owned());
        div()
            .id(id)
            .min_w_0()
            .text_color(color)
            .child(Ellipsis::new(content.clone()))
            .when(!content.is_empty(), |line| {
                line.tooltip(Tooltip::text(content))
            })
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .pt_2()
        .border_t_1()
        .border_color(colors.border)
        .text_size(theme.text_size(TextSize::Sm))
        .child(line("details-summary", &details.summary, colors.fg))
        .child(line("details-context", &details.context, colors.fg_subtle))
}

/// The icon in its own slot and the label as one run of text, so a long name is
/// shortened as a whole.
pub(super) fn row_label(icon: char, label: &[Span], color: impl Fn(Tone) -> Hsla) -> AnyElement {
    let runs = label
        .iter()
        .map(|span| TextRun {
            len: span.text.len(),
            font: gpui::font(FONT),
            color: color(span.tone),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    let text: String = label.iter().map(|span| span.text.as_str()).collect();
    let main = label.first().map_or(Tone::Muted, |span| span.tone);
    div()
        .flex()
        .child(
            div()
                .flex_none()
                .w(ICON)
                .mr(ICON_GAP)
                .text_center()
                .text_color(color(main))
                .child(icon.to_string()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(StyledText::new(SharedString::from(text)).with_runs(runs)),
        )
        .into_any_element()
}

/// Where a row's menu opens by key: under its label.
pub(super) fn key_menu_place(row: usize, scroll: &UniformListScrollHandle) -> Point<Pixels> {
    let list = &scroll.0.borrow().base_handle;
    let (bounds, offset) = (list.bounds(), list.offset());
    let below = ROW * (row + 1) as f32 + offset.y;
    let y = below.clamp(ROW, bounds.size.height.max(ROW));
    bounds.origin + point(ICON + ICON_GAP, y)
}

/// Draws the tree's labels and cells.
struct Painter {
    table: Rc<ProcessTable>,
    monitor: Entity<Monitor>,
    colors: Palette,
}

impl Painter {
    fn color(&self, row: usize, on: Tone) -> Hsla {
        if self.table.selected == Some(row) {
            selected_tone(on, &self.colors)
        } else {
            tone(on, &self.colors)
        }
    }

    fn label(&self, at: usize) -> AnyElement {
        let row = &self.table.rows[at];
        row_label(row.icon, &row.label, |on| self.color(at, on))
    }

    fn cell(&self, at: usize, column: usize, cx: &App) -> AnyElement {
        let row = &self.table.rows[at];
        let (content, on) = match column {
            COUNT if row.count == 1 => return div().into_any_element(),
            COUNT => (row.count.to_string(), Tone::Muted),
            PID => (
                row.pid.map_or_else(String::new, |pid| pid.to_string()),
                Tone::Muted,
            ),
            // Only load worth noticing is coloured.
            CPU if row.cpu.tone == Tone::Good => (row.cpu.text.clone(), row.tone()),
            CPU => (row.cpu.text.clone(), row.cpu.tone),
            MEMORY => (row.memory.text.clone(), row.memory.tone),
            RECENT => return self.recent(row, self.table.selected == Some(at), cx),
            _ => return div().into_any_element(),
        };
        div()
            .whitespace_nowrap()
            .text_color(self.color(at, on))
            .child(content)
            .into_any_element()
    }

    /// A top-level group's CPU history. Deeper rows have none of their own.
    fn recent(&self, row: &ProcessRow, selected: bool, cx: &App) -> AnyElement {
        if row.depth > 0 {
            return div().into_any_element();
        }
        let samples = self.monitor.read(cx).recent(&row.group);
        // Idle groups stay quiet, as their labels do.
        let color = match row.tone() {
            Tone::Muted if selected => self.colors.fg_subtle,
            Tone::Muted => self.colors.border_strong,
            _ => Hue::Cpu.color(&self.colors),
        };
        div()
            .w_full()
            .h(ROW - px(8.))
            .child(chart([Trace::up(samples, color)], None))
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

/// The columns after the tree, in cell order.
fn columns(width: Pixels, colors: &Palette) -> Vec<Column> {
    let readout = |title: &'static str, width: f32| {
        Column::new(title, px(width))
            .align(Align::End)
            .text_color(colors.fg_subtle)
    };
    let mut columns = vec![
        readout("Processes", 84.),
        readout("PID", 84.),
        // Rows rank by CPU.
        readout("CPU", 72.)
            .text_color(colors.fg)
            .font_weight(FontWeight::BOLD),
        readout("Memory", 100.),
        readout("", 24.),
    ];
    if width >= ROOM_FOR_RECENT {
        columns.push(Column::new("CPU history", RECENT_WIDTH).text_color(colors.fg_subtle));
    }
    columns
}

impl Render for Processes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = self.tree(window.viewport_size().width, cx);
        let request = self.menu.as_mut().and_then(RowMenu::request);
        let tree = ContextMenu::new("row-menu", self.menu(cx))
            .manual(request)
            .size_full()
            .child(tree);
        let bar = {
            let state = self.scroll.0.borrow();
            Scrollbar::new("processes-bar", &state.base_handle, Axis::Vertical)
        };
        let color = cx.theme().colors.fg_muted;
        Panel::new(View::Processes.title())
            .icon(View::Processes.icon(), color)
            .note(format!(
                "{} groups · {} processes",
                self.table.groups, self.table.pids
            ))
            .size_full()
            .child(div().relative().flex_1().min_h_0().child(tree).child(
                // Beside the rows, not their titles.
                div().absolute().top(ROW).bottom_0().right_0().child(bar),
            ))
            .child(details(&self.table.details, cx))
    }
}
