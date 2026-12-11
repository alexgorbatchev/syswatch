//! The process list.

use std::rc::Rc;
use std::sync::Arc;

use ely_core::buttons::{ButtonVariant, IconButton};
use ely_core::layout::Scrollbar;
use ely_core::primitives::{lent, IconName};
use ely_core::theme::{ActiveTheme as _, ControlSize, Palette, TextSize};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, Axis, Context, Div, Entity, EventEmitter, Hsla,
    Pixels, Point, Render, ScrollStrategy, SharedString, StyledText, Task, TextRun,
    UniformListScrollHandle, Window,
};
use gpui_components::{Align, Column, ColumnTree, ContextMenu, Menu, Sections as Headers, TreeRow};
use syswatch_core::collect::Snapshot;
use syswatch_core::finder::{fitted, marked};
use syswatch_core::format;
use syswatch_core::order::Sort;
use syswatch_core::panels::RowUse;
use syswatch_core::process_tree::{ForestCache, RowKey, Step, TreeState};
use syswatch_core::procs::{
    self, branches_below, main_tone, Kind, Offer, ProcessRow, ProcessTable, Span, Subject,
};
use syswatch_core::row_history::{look, RowTotals};
use syswatch_core::series::Series;
use syswatch_core::tiers::Tiers;
use syswatch_core::tone::Tone;

use super::finder::{self, Finder};
use super::head::{self, Head};
use super::process_activity::{self, Tint};
use super::row_menu::{self, Allowed, Asked};
use super::section::{self, Glows, Sections};
use super::{details, ending};
use crate::command::{Command, View};
use crate::components::{chart, glyph, Panel, Trace};
use crate::layout::{GAP, PANEL_PADDING, ROW};
use crate::monitor::Monitor;
use crate::preferences::Preferences;
use crate::theme::{idle_name, selected_tone, tone, Hue};
use crate::FONT;

/// Nerd Font icons differ in width, so each gets the same slot.
const ICON: Pixels = px(18.);
const ICON_SIZE: Pixels = px(12.);
const ICON_GAP: Pixels = px(6.);
/// What is beside a name in its column.
const BESIDE_NAME: Pixels = px(77.);
/// How wide the font's characters are, as a share of its size.
pub(super) const ADVANCE: f32 = 0.6;
/// Narrower lists leave out the bandwidth lines first, then all lines, then bandwidth readouts.
const ROOM_FOR_ALL_LINES: Pixels = px(960.);
const ROOM_FOR_LINES: Pixels = px(828.);
const ROOM_FOR_IO: Pixels = px(720.);

/// As wide as its title where rows are sorted by it.
pub(super) const AGE: f32 = 52.;

/// What a column after the tree shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Count,
    Age,
    Cpu,
    CpuLine,
    Memory,
    MemoryLine,
    Network,
    NetworkLine,
    Disk,
    DiskLine,
    /// Clear of the scrollbar.
    End,
}

pub struct Processes {
    monitor: Entity<Monitor>,
    tree: TreeState,
    table: Rc<ProcessTable>,
    /// Something changed since the table was made.
    stale: bool,
    /// The processes it was made of.
    look: Option<u64>,
    /// What is open or selected is other than it was made with.
    changed: bool,
    scroll: UniformListScrollHandle,
    menu: Option<RowMenu>,
    details: details::State,
    glows: Glows<RowKey>,
    /// The pointer is over the list.
    over: bool,
    /// What rows rank by while they are not to move.
    held: Option<Held>,
    finder: Option<Finder<RowKey>>,
    preferences: Entity<Preferences>,
    trail: details::Trail<RowKey>,
    activity_wake: Option<Task<()>>,
}

/// What rows are in the order of while they are not to move.
#[derive(Clone)]
pub(super) struct Held {
    pub tiers: Arc<Tiers>,
    /// What rows used, where they are sorted by that.
    pub used: Option<Arc<RowTotals>>,
}

impl Held {
    /// What they are in the order of now.
    pub fn new(
        tiers: &Arc<Tiers>,
        snap: Option<&Snapshot>,
        forests: &ForestCache,
        sort: Sort,
    ) -> Self {
        let snap =
            snap.filter(|_| matches!(sort, Sort::Cpu | Sort::Memory | Sort::Network | Sort::Disk));
        let used = snap.map(|snap| RowTotals::of(snap, &forests.get(snap)));
        Self {
            tiers: tiers.clone(),
            used: used.map(Arc::new),
        }
    }
}

/// A row's menu: what it was opened on, even when rows move meanwhile.
struct RowMenu {
    subject: Subject,
    offer: Offer,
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
    pub fn new(
        monitor: Entity<Monitor>,
        preferences: Entity<Preferences>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&monitor, |this, _, cx| {
            this.stale = true;
            cx.notify();
        })
        .detach();
        cx.observe(&preferences, |this, _, cx| {
            this.sort(cx);
            cx.notify();
        })
        .detach();
        let mut tree = TreeState::default();
        tree.sorting.sort = preferences.read(cx).sort();
        tree.hide_system = true;
        let mut this = Self {
            monitor,
            tree,
            table: Rc::default(),
            stale: true,
            look: None,
            changed: true,
            scroll: UniformListScrollHandle::new(),
            menu: None,
            details: details::State::default(),
            glows: Glows::default(),
            over: false,
            held: None,
            finder: None,
            preferences,
            trail: details::Trail::default(),
            activity_wake: None,
        };
        this.refresh(cx);
        this
    }

    pub fn table(&self) -> &ProcessTable {
        &self.table
    }

    fn system_toggle(&self, cx: &mut Context<Self>) -> Div {
        let (label, variant) = if self.tree.hide_system {
            ("Show system processes", ButtonVariant::Subtle)
        } else {
            ("Hide system processes", ButtonVariant::Ghost)
        };
        div()
            .debug_selector(|| "process-system-toggle".into())
            .child(
                IconButton::new("process-system-toggle", IconName::Filter)
                    .size(ControlSize::Sm)
                    .variant(variant)
                    .tooltip(label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tree.hide_system = !this.tree.hide_system;
                        this.rebuild(cx);
                        this.reveal();
                    })),
            )
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        (self.stale, self.changed) = (true, true);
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
            let look = look(snap);
            // How long a process has run for changes by itself.
            let same = self.look == Some(look) && self.table.details.kind != Kind::Process;
            if same && !std::mem::take(&mut self.changed) {
                return;
            }
            (self.look, self.changed) = (Some(look), false);
            let forest = monitor.forests.get(snap);
            // What is past does not move.
            let held = self.held.as_ref().filter(|_| monitor.look().is_none());
            self.tree.sorting.held = held.and_then(|held| held.used.clone());
            let tiers = held.map_or(monitor.tiers(), |held| &held.tiers);
            let query = self
                .finder
                .as_ref()
                .and_then(|finder| finder.query.as_ref());
            let table = match query {
                Some(query) => ProcessTable::found(snap, &forest, tiers, query, &mut self.tree),
                None => ProcessTable::navigable(snap, &forest, tiers, &mut self.tree),
            };
            // What is kept is of one row.
            if !table.details.of_same(&self.table.details) {
                self.details = details::State::default();
            }
            self.table = Rc::new(table);
        }
    }

    /// Keep rows in their order while they are pointed at or have a menu.
    fn hold(&mut self, window: &Window, cx: &App) {
        let hold = holds(self.over, window, cx);
        if hold != self.held.is_some() {
            let monitor = self.monitor.read(cx);
            let sort = self.tree.sorting.sort;
            let now = || {
                Held::new(
                    monitor.tiers(),
                    monitor.latest().map(|snap| &**snap),
                    &monitor.forests,
                    sort,
                )
            };
            self.held = hold.then(now);
            (self.stale, self.changed) = (true, true);
        }
    }

    /// Have rows in the order people want them in.
    fn sort(&mut self, cx: &mut Context<Self>) {
        let sort = self.preferences.read(cx).sort();
        if self.tree.sorting.sort == sort {
            return;
        }
        self.tree.sorting.sort = sort;
        // They move once.
        self.held = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.rebuild(cx);
    }

    /// A title that sorts rows.
    fn head(&self, by: Sort, title: &'static str, cx: &App) -> Head {
        let preferences = self.preferences.clone();
        let sorted = preferences.read(cx).sort() == by;
        // The order there is without a press, also once there was one.
        let to = if sorted { Sort::Tiers } else { by };
        Head {
            id: title.into(),
            title: title.into(),
            sorted: sorted && by != Sort::Tiers,
            tip: match by {
                Sort::Tiers => "Default order".into(),
                _ => head::told(title, sorted),
            },
            press: Rc::new(move |cx| {
                preferences.update(cx, |preferences, cx| preferences.set_sort(to, cx));
            }),
        }
    }

    /// Whether only rows that were looked for are shown.
    pub fn finds(&self) -> bool {
        self.finder.is_some()
    }

    /// Whether the keys are for what is looked for.
    pub fn has_keys(&self, window: &Window, cx: &App) -> bool {
        let finder = self.finder.as_ref();
        finder.is_some_and(|finder| finder.is_focused(window, cx))
    }

    /// Look for rows, show the one that was found where it is, or show all again.
    pub fn find(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match (command, self.finder.take()) {
            (Command::Find, Some(finder)) => {
                finder.focus(window, cx);
                self.finder = Some(finder);
            }
            (Command::Find, None) => {
                let changed = |this: &mut Self, query, cx: &mut Context<Self>| {
                    if let Some(finder) = &mut this.finder {
                        finder.query = query;
                    }
                    // The best is the first.
                    this.tree.clear_selection();
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    this.rebuild(cx);
                };
                let before = self.tree.selected.clone();
                self.finder = Some(Finder::new(before, changed, window, cx));
            }
            (_, None) => return,
            (Command::Reveal, Some(finder)) if !self.table.rows.is_empty() => {
                finder.close(window, cx);
                self.open_branches_over(cx);
            }
            (_, Some(finder)) => {
                if let Some(before) = finder.close(window, cx) {
                    self.tree.choose(before);
                }
            }
        }
        self.rebuild(cx);
        if self.finder.is_none() {
            self.reveal();
        }
    }

    /// Open what the selected row is in.
    fn open_branches_over(&mut self, cx: &App) {
        let monitor = self.monitor.read(cx);
        if let (Some(key), Some(snap)) = (&self.tree.selected, monitor.shown()) {
            let over = procs::branches_over(snap, &monitor.forests.get(snap), key);
            self.tree.expanded.extend(over);
        }
    }

    /// Look for rows with this name.
    pub(super) fn look_for(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.find(Command::Find, window, cx);
        if let Some(finder) = &self.finder {
            finder.look_for(name, cx);
        }
    }

    /// Show a row where it is in the tree.
    fn show_row(&mut self, key: &RowKey, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(finder) = self.finder.take() {
            finder.close(window, cx);
        }
        self.tree.choose(key.clone());
        self.open_branches_over(cx);
        self.rebuild(cx);
        self.reveal();
    }

    /// Show a row that the selected one led to.
    pub(super) fn drill(&mut self, key: &RowKey, window: &mut Window, cx: &mut Context<Self>) {
        let monitor = self.monitor.read(cx);
        let known = |snap: &Rc<Snapshot>| procs::about(snap, &monitor.forests.get(snap), key);
        // It may have ended.
        if monitor.shown().and_then(known).is_none() {
            return;
        }
        if let Some(from) = self.tree.selected.clone() {
            let name = self.table.details.title.clone();
            self.trail.go(from, name, key.clone());
        }
        self.show_row(key, window, cx);
    }

    /// Show the row that led to the selected one again.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.tree.selected.clone();
        if let Some(from) = now.and_then(|now| self.trail.leave(&now)) {
            self.show_row(&from, window, cx);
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
            Command::Page(size) => size.step(page),
            Command::Expand if self.selected().is_some_and(|row| row.expanded) => return,
            Command::Collapse if !self.selected().is_some_and(|row| row.expanded) => return,
            Command::Expand | Command::Collapse => Step::Toggle,
            Command::ExpandBranch(expanded) => {
                if let Some(row) = self.selected().filter(|row| row.expandable) {
                    self.expand(&row.key.clone(), expanded, true, cx);
                    self.reveal();
                }
                return;
            }
            Command::Menu => return self.open_menu_by_key(cx),
            _ => return,
        };
        self.step(step, cx);
        self.reveal();
    }

    /// Scroll to the selected row.
    fn reveal(&self) {
        if let Some(selected) = self.table.selected {
            let place = self.headers().place(selected);
            self.scroll.scroll_to_item(place, ScrollStrategy::Nearest);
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
        self.rebuild(cx);
    }

    fn toggle(&mut self, row: usize, expanded: bool, all: bool, cx: &mut Context<Self>) {
        if let Some(row) = self.table.rows.get(row) {
            let key = row.key.clone();
            self.tree.choose(key.clone());
            self.expand(&key, expanded, all, cx);
        }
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
        let monitor = self.monitor.read(cx);
        let keys: Vec<_> = self
            .table
            .chosen
            .iter()
            .map(|at| self.table.rows[*at].key.clone())
            .collect();
        let offer = monitor
            .shown()
            .map(|snap| procs::offer(snap, &monitor.forests.get(snap), &keys));
        self.menu = self.table.subject.clone().map(|subject| RowMenu {
            subject,
            offer: offer.unwrap_or_default(),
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
        let headers = self.headers();
        let place = headers.place(selected);
        self.scroll.scroll_to_item(place, ScrollStrategy::Nearest);
        let at = key_menu_place(selected, &headers, &self.scroll);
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
        row_menu::menu(&menu.subject, &menu.offer, allowed, &cx.entity(), cx)
    }

    fn visible_rows(&self) -> usize {
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        ((height - section::bar(&self.headers())) / ROW).floor() as usize
    }

    /// Where the details learn more.
    fn source(&self, cx: &Context<Self>) -> details::Source {
        let (recent, about) = (self.monitor.clone(), self.monitor.clone());
        let this = cx.entity();
        details::Source {
            recent: Rc::new(move |_, key, cx| Some(recent.read(cx).recent(key))),
            about: Rc::new(move |_, key, cx| {
                let monitor = about.read(cx);
                let snap = monitor.shown()?;
                procs::about(snap, &monitor.forests.get(snap), key)
            }),
            // There is one computer.
            inside: Rc::new(|_, _, _| Vec::new()),
            change: Rc::new(move |change, cx| {
                this.update(cx, |this, cx| {
                    change(&mut this.details, &this.table.details, cx);
                    cx.notify();
                });
            }),
            drill: {
                let this = cx.entity();
                Rc::new(move |_, _, key, window, cx| {
                    this.update(cx, |this, cx| this.drill(key, window, cx));
                })
            },
            back: self.tree.selected.as_ref().and_then(|now| {
                let (_, name) = self.trail.back(now)?;
                let this = cx.entity();
                let back = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.back(window, cx));
                };
                Some((name.to_owned().into(), Rc::new(back) as _))
            }),
        }
    }

    /// Where rows have headers.
    fn headers(&self) -> Headers {
        section::headers(self.table.rows.iter().map(|row| row.section.is_some()))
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
        let headers = self.headers();
        let now = cx.background_executor().now();
        let (activity, next_wake) = {
            let monitor = self.monitor.read(cx);
            let active = monitor
                .look()
                .is_none()
                .then(|| monitor.activity())
                .flatten();
            let tint = active.is_some().then(|| Tint::new(cx));
            let delay = (!cx.reduce_motion())
                .then_some(active)
                .flatten()
                .and_then(|activity| {
                    let visible = process_activity::visible_rows(
                        &self.scroll,
                        &headers,
                        self.table.rows.len(),
                    );
                    self.table.rows[visible]
                        .iter()
                        .filter_map(|row| activity.pulse(row.activity_key())?.next_step(now))
                        .min()
                });
            (tint, delay)
        };
        self.activity_wake = process_activity::wake(next_wake, cx);
        let (hovered, hover) = (self.table.clone(), cx.entity());
        let (titled, title_hover) = (self.table.clone(), cx.entity());
        let bar = section::bar(&headers);
        let colors = cx.theme().colors.clone();
        let quiet = colors.fg_subtle;
        let [name, age, cpu, memory, network, disk] = [
            self.head(Sort::Tiers, "Name", cx),
            self.head(Sort::Age, "Age", cx),
            self.head(Sort::Cpu, "CPU", cx),
            self.head(Sort::Memory, "Memory", cx),
            self.head(Sort::Network, "Network", cx),
            self.head(Sort::Disk, "Disk", cx),
        ];
        let all_charts = width >= ROOM_FOR_ALL_LINES;
        let charts = width >= ROOM_FOR_LINES;
        let io = width >= ROOM_FOR_IO;
        let mut columns = columns(width, &colors);
        let theme = cx.theme();
        let size = theme.text_size(TextSize::Sm).to_pixels(window.rem_size());
        let mut depth = 0;
        let rows: Vec<TreeRow> = self
            .table
            .rows
            .iter()
            .map(|row| {
                depth = depth.max(row.depth);
                tree_row(row)
            })
            .collect();
        let indent = theme.tree_indent().to_pixels(window.rem_size()) * depth as f32;
        if charts {
            // Finder names also show where each process was found.
            let name_chars = if self.table.of.is_some() { 36. } else { 12. };
            let needed = indent + size * ADVANCE * name_chars;
            fit_charts(&mut columns, width, needed, size, &colors);
        }
        for (cell, _, column) in &mut columns {
            let (head, measurement) = match (*cell, charts, all_charts) {
                (Cell::Age, _, _) => (age.clone(), head::AGE),
                (Cell::Cpu, false, _) | (Cell::CpuLine, true, _) => (cpu.clone(), head::CPU),
                (Cell::Memory, false, _) | (Cell::MemoryLine, true, _) => {
                    (memory.clone(), head::MEMORY)
                }
                (Cell::Network, _, false) | (Cell::NetworkLine, _, true) if io => {
                    (network.clone(), head::NETWORK)
                }
                (Cell::Disk, _, false) | (Cell::DiskLine, _, true) if io => {
                    (disk.clone(), head::DISK)
                }
                _ => continue,
            };
            *column = column.clone().head(move |_, cx| head.draw(measurement, cx));
        }
        let room = characters(width, columns.iter().map(|(_, width, _)| *width), size);
        let rules = Rc::new(head::ColumnRules::new(
            columns
                .iter()
                .map(|(cell, width, _)| (*width, cell.divided())),
        ));
        let painter = Rc::new(Painter {
            room,
            table: self.table.clone(),
            monitor: self.monitor.clone(),
            cells: columns
                .iter()
                .map(|(cell, width, _)| (*cell, *width))
                .collect(),
            charts,
            all_charts,
            colors: colors.clone(),
            activity,
        });
        let small = cx.theme().text_size(TextSize::Xs);
        let (labels, backgrounds, cells) = (painter.clone(), painter.clone(), painter);
        let (select, toggle, menu) = (cx.entity(), cx.entity(), cx.entity());
        let chosen = self.table.chosen.clone();
        ColumnTree::new("processes", rows)
            .title("", {
                let name = name.draw(head::NAME, cx);
                // Over the labels, past the chevrons.
                move |title| {
                    title
                        .flex()
                        .pl_2()
                        .text_size(small)
                        .text_color(quiet)
                        .child(name)
                }
            })
            .columns(
                columns
                    .into_iter()
                    .map(|(.., column)| column.text_size(small)),
            )
            .label(move |row, _, cx| labels.label(row, cx))
            .sections(headers, bar, move |row, held, _, cx| {
                let (key, section) = (titled.rows[row].key.clone(), lines.of(row).cloned());
                let this = title_hover.clone();
                let hover = move |over, cx: &mut App| {
                    this.update(cx, |this, cx| {
                        let now = cx.background_executor().now();
                        let place = (key.clone(), true);
                        this.glows.hover(place, over, section.clone(), now);
                        cx.notify();
                    });
                };
                lines.header(row, held, rules.clone(), hover, cx)
            })
            .behind(move |row, _, cx| {
                let section = tints.tint(row, cx);
                let level = backgrounds.activity(row, cx);
                process_activity::background(row, level, section, cx)
            })
            .on_hover(move |row, over, _, cx| {
                let key = hovered.rows[row].key.clone();
                let section = sections.of(row).cloned();
                hover.update(cx, |this, cx| {
                    let now = cx.background_executor().now();
                    this.glows.hover((key, false), over, section, now);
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
            .on_toggle(move |row, expanded, window, cx| {
                let all = window.modifiers().secondary(cx);
                toggle.update(cx, |this, cx| this.toggle(row, expanded, all, cx));
            })
            .on_secondary(move |row, at, _, cx| {
                menu.update(cx, |this, cx| this.open_menu(row, at, cx));
            })
            .size_full()
            // Clear of the scrollbar.
            .pr(px(14.))
    }
}

/// Whether rows are to stay where they are: the pointer is over them, or one has an
/// open menu.
pub(super) fn holds(over: bool, window: &Window, cx: &App) -> bool {
    over || lent(window, cx)
}

pub(super) fn process_counts(groups: usize, pids: usize) -> String {
    let group = if groups == 1 { "group" } else { "groups" };
    let process = if pids == 1 { "process" } else { "processes" };
    format!("{groups} {group} · {pids} {process}")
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
    (label, marks, room): (&[Span], &[usize], usize),
    colors: &Palette,
    cx: &App,
    color: impl Fn(Tone) -> Hsla,
) -> Div {
    let name = |on| match on {
        Tone::Idle => idle_name(colors),
        on => color(on),
    };
    let main = main_tone(label);
    div().flex().child(icon_slot(icon, color(main), cx)).child(
        match marks.is_empty() {
            true => name_run(label, name),
            false => {
                let (label, marks) = fitted(label, marks, room);
                marked_run(&marked(&label, &marks), name, colors)
            }
        }
        .min_w_0()
        .overflow_hidden()
        // What tells names apart is at their ends.
        .text_ellipsis_start(),
    )
}

/// The characters of a name there is room for beside columns that wide, in a list that is
/// in a window, or in as much of one as it gets, `width` wide.
pub(super) fn characters(
    width: Pixels,
    columns: impl Iterator<Item = Pixels>,
    size: Pixels,
) -> usize {
    let columns = columns.fold(px(0.), |all, width| all + width);
    let room = width - (GAP + PANEL_PADDING) * 2. - columns - BESIDE_NAME;
    (room / (size * ADVANCE)).max(0.) as usize
}

/// A row's icon in its own slot.
fn icon_slot(icon: char, color: Hsla, cx: &App) -> Div {
    div()
        .flex_none()
        .flex()
        .justify_center()
        .w(ICON)
        .mr(ICON_GAP)
        .child(glyph(icon, ICON_SIZE, color, cx))
}

/// The icon of a row that is not chosen.
pub(super) fn row_icon(icon: char, on: Tone, colors: &Palette, cx: &App) -> Div {
    icon_slot(icon, tone(on, colors), cx)
}

/// Names as one run of text on one line.
pub fn name_run(label: &[Span], color: impl Fn(Tone) -> Hsla) -> Div {
    let parts = label.iter().map(|span| (span, color(span.tone), None));
    run(parts.collect())
}

/// The same, with a solid highlight behind the characters that matched.
fn marked_run(parts: &[(Span, bool)], color: impl Fn(Tone) -> Hsla, colors: &Palette) -> Div {
    let parts = parts.iter().map(|(span, marked)| match marked {
        true => (span, colors.on_accent, Some(colors.accent)),
        false => (span, color(span.tone), None),
    });
    run(parts.collect())
}

fn run(parts: Vec<(&Span, Hsla, Option<Hsla>)>) -> Div {
    let runs = parts
        .iter()
        .map(|(span, color, background)| TextRun {
            len: span.text.len(),
            font: match background.is_some() {
                true => gpui::font(FONT).bold(),
                false => gpui::font(FONT),
            },
            color: *color,
            background_color: *background,
            underline: None,
            strikethrough: None,
        })
        .collect();
    let text: String = parts.iter().map(|(span, ..)| span.as_str()).collect();
    div()
        .whitespace_nowrap()
        .child(StyledText::new(SharedString::from(text)).with_runs(runs))
}

/// Where a row's menu opens by key: under its label.
pub(super) fn key_menu_place(
    row: usize,
    headers: &Headers,
    scroll: &UniformListScrollHandle,
) -> Point<Pixels> {
    let list = &scroll.0.borrow().base_handle;
    let (bounds, offset) = (list.bounds(), list.offset());
    let rows = ROW * (headers.place(row) + 1) as f32;
    let below = section::bar(headers) + rows + offset.y;
    let y = below.clamp(ROW, bounds.size.height.max(ROW));
    bounds.origin + point(ICON + ICON_GAP, y)
}

impl Cell {
    fn divided(self) -> bool {
        matches!(
            self,
            Self::Age | Self::Cpu | Self::Memory | Self::Network | Self::Disk
        )
    }

    /// What is written there.
    fn text(self, row: &ProcessRow) -> Option<(SharedString, Tone)> {
        let share = |span: &Span| (SharedString::from(span.text.clone()), span.tone);
        Some(match self {
            Self::Count => (row.count.to_string().into(), Tone::Muted),
            Self::Age => (row.age.map(format::short_age)?.into(), Tone::Muted),
            // Only load worth noticing is coloured.
            Self::Cpu if row.cpu.tone == Tone::Good => (row.cpu.text.clone().into(), row.tone()),
            Self::Cpu => share(&row.cpu),
            Self::Memory => share(&row.memory),
            Self::Network => share(&row.network),
            Self::Disk => share(&row.disk),
            Self::CpuLine | Self::MemoryLine | Self::NetworkLine | Self::DiskLine | Self::End => {
                return None
            }
        })
    }
}

/// Draws the tree's labels and cells.
struct Painter {
    table: Rc<ProcessTable>,
    /// The characters there is room for in a name.
    room: usize,
    monitor: Entity<Monitor>,
    cells: Vec<(Cell, Pixels)>,
    charts: bool,
    all_charts: bool,
    colors: Palette,
    activity: Option<Tint>,
}

impl Painter {
    fn activity(&self, row: usize, cx: &App) -> f32 {
        let Some(tint) = &self.activity else {
            return 0.;
        };
        self.monitor.read(cx).activity().map_or(0., |activity| {
            tint.strength(activity, self.table.rows[row].activity_key())
        })
    }

    fn color(&self, row: usize, on: Tone) -> Hsla {
        if self.table.chosen.contains(&row) {
            selected_tone(on, &self.colors)
        } else {
            tone(on, &self.colors)
        }
    }

    fn label(&self, at: usize, cx: &App) -> AnyElement {
        let row = &self.table.rows[at];
        let label = (&*row.label, &*row.marks, self.room);
        let monitor = self.monitor.read(cx);
        let termination = (monitor.look().is_none() && !row.expanded)
            .then(|| monitor.termination(&row.key))
            .flatten();
        row_label(row.icon, label, &self.colors, cx, |on| self.color(at, on))
            .children(termination.map(|state| ending::mark(state, |tone| self.color(at, tone), cx)))
            .into_any_element()
    }

    fn cell(&self, at: usize, column: usize, cx: &App) -> AnyElement {
        let row = &self.table.rows[at];
        let (cell, width) = self.cells[column];
        let body = match cell.text(row) {
            Some((content, on)) => {
                #[cfg(test)]
                let content = div()
                    .debug_selector(|| format!("process-value-{cell:?}-{at}"))
                    .child(content);
                div()
                    .whitespace_nowrap()
                    .text_color(self.color(at, on))
                    .child(content)
            }
            None if matches!(cell, Cell::Age | Cell::End) => div(),
            None => return self.line(at, cell, cx),
        };
        if cell.divided() {
            let charted = match cell {
                Cell::Cpu | Cell::Memory => self.charts,
                Cell::Network | Cell::Disk => self.all_charts,
                _ => false,
            };
            head::readout(body, width, self.colors.border, charted)
                .debug_selector(|| format!("process-rule-{cell:?}-{at}"))
                .into_any_element()
        } else {
            body.into_any_element()
        }
    }

    /// What a row used over time.
    fn line(&self, at: usize, cell: Cell, cx: &App) -> AnyElement {
        let row = &self.table.rows[at];
        let monitor = self.monitor.read(cx);
        let history = monitor.charts();
        let emphasis = if self.table.chosen.contains(&at) {
            1.
        } else {
            self.activity(at, cx).abs()
        };
        match cell {
            Cell::NetworkLine => {
                let (down, up) = RowUse::network(history, &row.key);
                row_duplex(down, up, Hue::Down, Hue::Up, emphasis, &self.colors)
            }
            Cell::DiskLine => {
                let (read, write) = RowUse::disk(history, &row.key);
                row_duplex(read, write, Hue::Read, Hue::Write, emphasis, &self.colors)
            }
            Cell::MemoryLine => {
                let total = monitor.shown().map_or(0, |snap| snap.mem.total_bytes);
                let series = RowUse::memory(history, &row.key, total);
                row_line(series, row.memory.tone, Hue::Memory, emphasis, &self.colors)
            }
            _ => row_line(
                RowUse::cpu(history, &row.key),
                row.tone(),
                Hue::Cpu,
                emphasis,
                &self.colors,
            ),
        }
    }
}

/// What a row used over time.
pub(super) fn row_line(
    series: Series,
    on: Tone,
    hue: Hue,
    emphasis: f32,
    colors: &Palette,
) -> AnyElement {
    // What uses little stays quiet, as its label does.
    let color = match on {
        Tone::Idle | Tone::Muted => colors
            .border_strong
            .blend(colors.fg_subtle.opacity(emphasis)),
        _ => hue.color(colors),
    };
    div()
        .w_full()
        .pl_1p5()
        .pr(head::CHART_END)
        .h(ROW - px(8.))
        .child(chart([Trace::up(series, color)], None))
        .into_any_element()
}

/// Two directions of a flow (download/upload or read/write) mirrored on one line.
fn row_duplex(
    up: Series,
    down: Series,
    up_hue: Hue,
    down_hue: Hue,
    emphasis: f32,
    colors: &Palette,
) -> AnyElement {
    let quiet = colors
        .border_strong
        .blend(colors.fg_subtle.opacity(emphasis));
    if up.values.is_empty() && down.values.is_empty() {
        return div()
            .flex_1()
            .ml_1p5()
            .mr(head::CHART_END)
            .h(px(1.))
            .bg(quiet)
            .into_any_element();
    }
    let up_color = if up.peak > 0.0 {
        up_hue.color(colors)
    } else {
        quiet
    };
    let down_color = if down.peak > 0.0 {
        down_hue.color(colors)
    } else {
        quiet
    };
    div()
        .w_full()
        .pl_1p5()
        .pr(head::CHART_END)
        .h(ROW - px(12.))
        .child(chart(
            [Trace::up(up, up_color), Trace::down(down, down_color)],
            None,
        ))
        .into_any_element()
}

fn tree_row(row: &ProcessRow) -> TreeRow {
    let key = format!("{:?}", row.key);
    if row.expandable {
        TreeRow::branch(key, row.text(), row.depth, row.expanded)
    } else {
        TreeRow::leaf(key, row.text(), row.depth)
    }
}

/// The columns after the tree, and what they show.
fn columns(width: Pixels, colors: &Palette) -> Vec<(Cell, Pixels, Column)> {
    let readout = |cell: Cell, width: Pixels| {
        let divided = cell.divided();
        let width = width + if divided { head::RULE } else { px(0.) };
        let column = Column::new("", width)
            .align(Align::End)
            .text_color(colors.fg_subtle);
        let column = if divided {
            head::divided(column, width, colors.border)
        } else {
            column
        };
        (cell, width, column)
    };
    let all_lines = width >= ROOM_FOR_ALL_LINES;
    let lines = width >= ROOM_FOR_LINES;
    let io = width >= ROOM_FOR_IO;
    let line_width = if all_lines { px(82.) } else { px(116.) };
    let line = |cell| (cell, line_width, head::chart(line_width, colors.fg_subtle));
    let (cell, count, heading) = readout(Cell::Count, px(78.));
    let (cpu, memory) = if lines {
        (head::CPU_WITH_CHART, head::MEMORY_WITH_CHART)
    } else {
        (px(64.), px(96.))
    };
    let rate_width = if all_lines {
        head::RATE_WITH_CHART
    } else {
        px(96.)
    };
    let mut columns = vec![
        (cell, count, heading.head(|_, cx| head::count(cx))),
        readout(Cell::Age, px(AGE)),
        readout(Cell::Cpu, cpu),
    ];
    columns.extend(lines.then(|| line(Cell::CpuLine)));
    columns.push(readout(Cell::Memory, memory));
    columns.extend(lines.then(|| line(Cell::MemoryLine)));
    if io {
        columns.push(readout(Cell::Network, rate_width));
        columns.extend(all_lines.then(|| line(Cell::NetworkLine)));
        columns.push(readout(Cell::Disk, rate_width));
        columns.extend(all_lines.then(|| line(Cell::DiskLine)));
    }
    columns.push(readout(Cell::End, px(10.)));
    columns
}

/// Give names room by narrowing charts and keeping the readouts.
fn fit_charts(
    columns: &mut [(Cell, Pixels, Column)],
    width: Pixels,
    needed: Pixels,
    size: Pixels,
    colors: &Palette,
) {
    let room = characters(width, columns.iter().map(|(_, width, _)| *width), size);
    let missing = needed - size * ADVANCE * room as f32;
    if missing <= px(0.) {
        return;
    }
    let reserve = columns
        .iter()
        .filter_map(|(cell, width, _)| Some(*width - minimum_chart_width(*cell)?))
        .fold(px(0.), |total, width| total + width);
    let share = (missing / reserve).min(1.);
    for (cell, width, column) in columns {
        if let Some(minimum) = minimum_chart_width(*cell) {
            *width -= (*width - minimum) * share;
            *column = head::chart(*width, colors.fg_subtle);
        }
    }
}

/// The metric title, information icon and sort arrow still fit above the line.
fn minimum_chart_width(cell: Cell) -> Option<Pixels> {
    match cell {
        Cell::CpuLine => Some(px(58.)),
        Cell::MemoryLine => Some(px(72.)),
        Cell::NetworkLine => Some(px(74.)),
        Cell::DiskLine => Some(px(52.)),
        _ => None,
    }
}

impl Render for Processes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.hold(window, cx);
        self.refresh(cx);
        let room = details::Room::of(window, &self.preferences, cx);
        if room.visible {
            let query = details::sessions::Query::of(&self.table.details, self.monitor.read(cx));
            self.details
                .sessions
                .refresh(query, |this| &mut this.details.sessions, cx);
        }
        let tree = self.tree(room.list(), window, cx);
        let request = self.menu.as_mut().and_then(RowMenu::request);
        let tree = ContextMenu::new("row-menu", self.menu(cx))
            .manual(request)
            .size_full()
            .child(tree);
        let over = cx.listener(|this, over: &bool, _, cx| {
            this.over = *over;
            cx.notify();
        });
        let tree = div()
            .id("processes-held")
            .size_full()
            .on_hover(over)
            .child(tree);
        let bar = {
            let state = self.scroll.0.borrow();
            Scrollbar::new("processes-bar", &state.base_handle, Axis::Vertical)
        };
        let color = cx.theme().colors.fg_muted;
        let past = self.monitor.read(cx).look().map(|look| look.at);
        let controls = div()
            .flex()
            .items_center()
            .gap_1()
            .child(finder::field(self.finder.as_ref(), cx))
            .child(self.system_toggle(cx));
        let panel = Panel::new(View::Processes.title())
            .icon(View::Processes.icon(), color)
            .note(match self.table.of {
                Some(all) => finder::count(self.table.rows.len(), all),
                None => process_counts(self.table.groups, self.table.pids),
            })
            .trailing(room.toolbar(controls, &self.preferences))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(tree)
                    .child(
                        // Beside the rows, not their titles.
                        div().absolute().top(ROW).bottom_0().right_0().child(bar),
                    )
                    .children(
                        self.table
                            .rows
                            .is_empty()
                            .then_some(self.table.of)
                            .flatten()
                            .map(|_| finder::none(cx)),
                    ),
            );
        let panel = match past {
            Some(at) => panel.aside(format!("at {}", format::clock(at))),
            None => panel,
        };
        let (details, state) = (&self.table.details, &self.details);
        details::with(
            panel,
            details,
            state,
            || self.source(cx),
            room,
            &self.preferences,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use syswatch_core::collect::{ProcTick, Snapshot};

    use super::*;

    #[test]
    fn deep_rows_gain_name_space_without_losing_readouts_or_charts() {
        let width = px(1000.);
        let size = px(13.);
        let colors = Palette::dark(false);
        let mut adjusted = columns(width, &colors);
        let name_room = |columns: &[(Cell, Pixels, Column)]| {
            characters(width, columns.iter().map(|c| c.1), size)
        };
        let shallow = name_room(&adjusted);

        fit_charts(
            &mut adjusted,
            width,
            px(128.) + size * ADVANCE * 12.,
            size,
            &colors,
        );

        assert!(name_room(&adjusted) >= shallow + 9);
        for ((cell, before, _), (_, after, _)) in columns(width, &colors).iter().zip(&adjusted) {
            if let Some(minimum) = minimum_chart_width(*cell) {
                assert!(minimum <= *after && after < before);
            } else {
                assert_eq!(after, before);
            }
        }
    }

    #[test]
    fn rows_tell_how_many_processes_they_are_and_their_age() {
        let process = |pid| ProcTick {
            pid,
            name: format!("tool{pid}"),
            cwd: Some(format!("/work/{pid}")),
            ..ProcTick::default()
        };
        let mut snap = Snapshot {
            procs: vec![process(1), process(2)],
            t: std::time::UNIX_EPOCH + std::time::Duration::from_secs(9_000),
            ..Snapshot::default()
        };
        snap.procs[1].start_time = Some(snap.t - std::time::Duration::from_secs(7_300));
        let rows = ProcessTable::expanded(&snap).rows;
        let count = |row: &ProcessRow| Cell::Count.text(row).map(|(text, _)| text);
        let alone = rows.iter().find(|row| row.pid.is_some()).unwrap();
        assert_eq!(count(alone).as_deref(), Some("1"));
        let all = rows.iter().find(|row| row.count == 2).unwrap();
        assert_eq!(count(all).as_deref(), Some("2"));
        // And how old the oldest of them is.
        let age = |row: &ProcessRow| Cell::Age.text(row).map(|(text, _)| text);
        assert_eq!(age(all).as_deref(), Some("2h"));
        assert_eq!(age(alone), None, "not known");
    }
}
