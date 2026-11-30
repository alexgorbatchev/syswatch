//! The process list.

use std::rc::Rc;

use ely_core::layout::Scrollbar;
use ely_core::menus::{ContextMenu, Menu};
use ely_core::theme::{ActiveTheme as _, Palette, TextSize};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, Axis, Context, Entity, EventEmitter, FontWeight,
    Hsla, Pixels, Point, Render, ScrollHandle, ScrollStrategy, SharedString, StyledText, TextRun,
    UniformListScrollHandle, Window,
};
use gpui_components::{Align, Column, ColumnTree, TreeRow};
use syswatch_core::format;
use syswatch_core::process_tree::{RowKey, Step, TreeState};
use syswatch_core::procs::{branches_below, ProcessRow, ProcessTable, Span, Subject};
use syswatch_core::series::Series;
use syswatch_core::tone::Tone;

use super::details;
use super::row_menu::{self, Allowed, Asked};
use super::section::{self, Glows, Sections};
use crate::command::{Command, View};
use crate::components::{chart, Panel, Trace};
use crate::layout::ROW;
use crate::monitor::Monitor;
use crate::theme::{idle_name, selected_tone, tone, Hue};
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
/// Narrower lists leave out the history.
const ROOM_FOR_RECENT: Pixels = px(900.);

pub struct Processes {
    monitor: Entity<Monitor>,
    tree: TreeState,
    table: Rc<ProcessTable>,
    /// Something changed since the table was made.
    stale: bool,
    scroll: UniformListScrollHandle,
    menu: Option<RowMenu>,
    details: ScrollHandle,
    glows: Glows<RowKey>,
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
        cx.observe(&monitor, |this, _, cx| {
            this.stale = true;
            cx.notify();
        })
        .detach();
        let mut this = Self {
            monitor,
            tree: TreeState::default(),
            table: Rc::default(),
            stale: true,
            scroll: UniformListScrollHandle::new(),
            menu: None,
            details: ScrollHandle::new(),
            glows: Glows::default(),
        };
        this.refresh(cx);
        this
    }

    pub fn table(&self) -> &ProcessTable {
        &self.table
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        self.refresh(cx);
        cx.notify();
    }

    /// Take in what changed since, which only a list that is shown needs.
    fn refresh(&mut self, cx: &App) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let monitor = self.monitor.read(cx);
        if let Some(snap) = monitor.shown() {
            let forest = monitor.forests.get(snap);
            self.table = Rc::new(ProcessTable::navigable(snap, &forest, &mut self.tree));
        }
    }

    /// Apply a selection command and keep the selection in view.
    pub fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        self.refresh(cx);
        let page = self.visible_rows().max(1);
        let step = match command {
            Command::Move(step) => step,
            Command::Extend(step) => {
                self.tree.step_extending(&self.keys(), step);
                self.rebuild(cx);
                return self.reveal();
            }
            Command::PageUp => Step::Previous(page),
            Command::PageDown => Step::Next(page),
            Command::Expand if self.selected().is_some_and(|row| row.expanded) => return,
            Command::Collapse if !self.selected().is_some_and(|row| row.expanded) => return,
            Command::Expand | Command::Collapse => Step::Toggle,
            Command::Menu => return self.open_menu_by_key(cx),
            _ => return,
        };
        self.step(step, cx);
        self.reveal();
    }

    /// Scroll to the selected row.
    fn reveal(&self) {
        if let Some(selected) = self.table.selected {
            self.scroll
                .scroll_to_item(selected, ScrollStrategy::Nearest);
        }
    }

    fn keys(&self) -> Vec<RowKey> {
        self.table.rows.iter().map(|row| row.key.clone()).collect()
    }

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        self.tree.step(&self.keys(), step);
        self.rebuild(cx);
    }

    fn selected(&self) -> Option<&ProcessRow> {
        self.table.rows.get(self.table.selected?)
    }

    fn select(&mut self, row: usize, press: Press, cx: &mut Context<Self>) {
        let Some(key) = self.table.rows.get(row).map(|row| row.key.clone()) else {
            return;
        };
        match press {
            Press::Alone => self.tree.choose(key),
            Press::Stretch => self.tree.extend(&self.keys(), row),
            Press::Along => self.tree.flip(key),
        }
        self.details = ScrollHandle::new();
        self.rebuild(cx);
    }

    fn toggle(&mut self, row: usize, cx: &mut Context<Self>) {
        self.select(row, Press::Alone, cx);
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

    /// Open the menu of the chosen rows on one of them, or of another one.
    fn open_menu(&mut self, row: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.table.chosen.contains(&row) {
            self.select(row, Press::Alone, cx);
        }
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
        ((height - section::OVER) / ROW).floor() as usize
    }

    /// The CPU of the one chosen top-level row up to what is shown.
    fn history(&self, cx: &App) -> Option<Series> {
        let [at] = self.table.chosen[..] else {
            return None;
        };
        let row = self.table.rows.get(at).filter(|row| row.depth == 0)?;
        Some(self.monitor.read(cx).recent(&row.group))
    }

    /// The sections of the rows, lit where the pointer is.
    fn sections(&mut self, window: &Window, cx: &App) -> Sections {
        let (now, table) = (cx.background_executor().now(), &self.table);
        let of = || table.rows.iter().map(|row| row.section.clone());
        let resting = Sections::new(of(), &Glows::<RowKey>::default(), now);
        let find = |key: &RowKey| {
            let row = table.rows.iter().position(|row| &row.key == key)?;
            resting.of(row).cloned()
        };
        self.glows.follow(find, now);
        if self.glows.moving(now) {
            window.request_animation_frame();
        }
        Sections::new(of(), &self.glows, now)
    }

    /// The process hierarchy and its columns.
    fn tree(&mut self, width: Pixels, window: &Window, cx: &mut Context<Self>) -> ColumnTree {
        let sections = Rc::new(self.sections(window, cx));
        let (lines, tints) = (sections.clone(), sections.clone());
        let (hovered, hover) = (self.table.clone(), cx.entity());
        let colors = cx.theme().colors.clone();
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
        let chosen = self.table.chosen.clone();
        ColumnTree::new("processes", rows)
            .title("Name", move |title| {
                // Over the labels, past the chevrons.
                title.pl_2().text_size(small).text_color(quiet)
            })
            .columns(
                columns(width, &colors)
                    .into_iter()
                    .map(|column| column.text_size(small)),
            )
            .label(move |row, _, _| labels.label(row))
            .above(section::OVER, move |row, _, cx| lines.line(row, cx))
            .behind(move |row, _, cx| tints.tint(row, cx))
            .on_hover(move |row, over, _, cx| {
                let key = hovered.rows[row].key.clone();
                let section = sections.of(row).cloned();
                hover.update(cx, |this, cx| {
                    let now = cx.background_executor().now();
                    this.glows.hover(key, over, section, now);
                    cx.notify();
                });
            })
            .cell(move |row, column, _, cx| cells.cell(row, column, cx))
            .selected(self.table.selected)
            .also_selected(move |row| chosen.contains(&row))
            .row_height(ROW)
            .track_scroll(&self.scroll)
            .on_select(move |row, window, cx| {
                let press = Press::of(window, cx);
                select.update(cx, |this, cx| this.select(row, press, cx));
            })
            .on_toggle(move |row, _, _, cx| toggle.update(cx, |this, cx| this.toggle(row, cx)))
            .on_secondary(move |row, at, _, cx| {
                menu.update(cx, |this, cx| this.open_menu(row, at, cx));
            })
            .size_full()
            // Clear of the scrollbar.
            .pr(px(14.))
    }
}

/// How a press on a row chooses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    Alone,
    /// With every row up to where the choice began.
    Stretch,
    /// With the others.
    Along,
}

impl Press {
    pub fn of(window: &Window, cx: &App) -> Self {
        let modifiers = window.modifiers();
        if modifiers.shift {
            Self::Stretch
        } else if modifiers.secondary(cx) {
            Self::Along
        } else {
            Self::Alone
        }
    }
}

/// The icon in its own slot and the label as one run of text, so a long name is
/// shortened as a whole.
pub(super) fn row_label(
    icon: char,
    label: &[Span],
    colors: &Palette,
    color: impl Fn(Tone) -> Hsla,
) -> AnyElement {
    let name = |on| match on {
        Tone::Idle => idle_name(colors),
        on => color(on),
    };
    let runs = label
        .iter()
        .map(|span| TextRun {
            len: span.text.len(),
            font: gpui::font(FONT),
            color: name(span.tone),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    let text: String = label.iter().map(|span| span.text.as_str()).collect();
    let main = label.first().map_or(Tone::Idle, |span| span.tone);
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
    let below = section::OVER + ROW * (row + 1) as f32 + offset.y;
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
        if self.table.chosen.contains(&row) {
            selected_tone(on, &self.colors)
        } else {
            tone(on, &self.colors)
        }
    }

    fn label(&self, at: usize) -> AnyElement {
        let row = &self.table.rows[at];
        row_label(row.icon, &row.label, &self.colors, |on| self.color(at, on))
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
            RECENT => return self.recent(row, self.table.chosen.contains(&at), cx),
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
            Tone::Idle if selected => self.colors.fg_subtle,
            Tone::Idle => self.colors.border_strong,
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
        self.refresh(cx);
        let width = window.viewport_size().width;
        let tree = self.tree(details::list_width(width), window, cx);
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
        let past = self.monitor.read(cx).look().map(|look| look.at);
        let panel = Panel::new(View::Processes.title())
            .icon(View::Processes.icon(), color)
            .note(format!(
                "{} groups · {} processes",
                self.table.groups, self.table.pids
            ))
            .child(div().relative().flex_1().min_h_0().child(tree).child(
                // Beside the rows, not their titles.
                div().absolute().top(ROW).bottom_0().right_0().child(bar),
            ));
        let panel = match past {
            Some(at) => panel.aside(format!("at {}", format::clock(at))),
            None => panel,
        };
        let history = self.history(cx);
        details::with(
            panel,
            &self.table.details,
            history,
            &self.details,
            width,
            cx,
        )
    }
}
