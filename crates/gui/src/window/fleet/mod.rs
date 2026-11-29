//! Every machine at once: a tile for each, over the work of them all.

mod list;
mod tile;

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, prelude::*, Context, Entity, EventEmitter, Pixels, Point, Render, ScrollHandle,
    ScrollStrategy, Subscription, UniformListScrollHandle, Window,
};
use syswatch_core::fleet::{Key, Machine, State, Subject, Table};
use syswatch_core::process_tree::{ForestCache, Step};
use syswatch_core::signal::Signal;

use crate::command::Command;
use crate::components::scrolled;
use crate::layout::{processes_height, tiles_across, tiles_height, CARD_SAMPLES, GAP, ROW, TILE};
use crate::monitor::Monitor;
use crate::preferences::Preferences;
use crate::window::details;
use crate::window::processes::Press;

/// A machine shown.
#[derive(Clone)]
pub(super) struct Member {
    /// The host's name, empty for this machine.
    pub id: String,
    pub monitor: Entity<Monitor>,
}

/// What people ask of machines here.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Asked {
    Show(String),
    Connect(String),
    End {
        signal: Signal,
        subject: Box<Subject>,
    },
}

pub struct Fleet {
    members: Vec<Member>,
    preferences: Entity<Preferences>,
    /// Whether it is on screen. Nothing is put together while it is not.
    active: bool,
    watching: Vec<Subscription>,
    forests: HashMap<String, ForestCache>,
    state: State,
    table: Rc<Table>,
    /// The names of the table's machines, and their identities.
    columns: Vec<(String, String)>,
    page: ScrollHandle,
    scroll: UniformListScrollHandle,
    menu: Option<list::RowMenu>,
    details: ScrollHandle,
}

impl EventEmitter<Asked> for Fleet {}

/// What a machine is called.
fn name(member: &Member, cx: &gpui::App) -> String {
    let latest = member.monitor.read(cx).latest();
    match (member.id.as_str(), latest) {
        ("", Some(snap)) => snap.host.hostname.clone(),
        ("", None) => "This Computer".to_owned(),
        (host, _) => host.to_owned(),
    }
}

impl Fleet {
    pub fn new(preferences: Entity<Preferences>, cx: &mut Context<Self>) -> Self {
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        Self {
            members: Vec::new(),
            preferences,
            active: false,
            watching: Vec::new(),
            forests: HashMap::new(),
            state: State::default(),
            table: Rc::default(),
            columns: Vec::new(),
            page: ScrollHandle::new(),
            scroll: UniformListScrollHandle::new(),
            menu: None,
            details: ScrollHandle::new(),
        }
    }

    #[cfg(test)]
    pub fn table(&self) -> &Table {
        &self.table
    }

    /// Show these machines, or be off screen.
    pub(super) fn show(&mut self, members: Option<Vec<Member>>, cx: &mut Context<Self>) {
        self.active = members.is_some();
        self.members = members.unwrap_or_default();
        self.watching = self
            .members
            .iter()
            .map(|member| cx.observe(&member.monitor, |this, _, cx| this.rebuild(cx)))
            .collect();
        self.rebuild(cx);
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            return;
        }
        let mut columns = Vec::new();
        let mut snaps = Vec::new();
        for member in &self.members {
            let monitor = member.monitor.read(cx);
            // Old readings are nobody's work now.
            if let (Some(snap), true) = (monitor.latest().cloned(), monitor.is_live()) {
                let forest = self
                    .forests
                    .entry(member.id.clone())
                    .or_default()
                    .get(&snap);
                columns.push((name(member, cx), member.id.clone()));
                snaps.push((snap, forest));
            }
        }
        let machines: Vec<_> = columns
            .iter()
            .zip(&snaps)
            .map(|((name, id), (snap, forest))| Machine {
                id,
                name,
                snap,
                forest,
            })
            .collect();
        self.table = Rc::new(Table::new(&machines, &mut self.state));
        self.columns = columns;
        cx.notify();
    }

    /// Apply a selection command and keep the selection in view.
    pub(super) fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        let page = ((height / ROW).floor() as usize).max(1);
        let row = self.table.selected.and_then(|at| self.table.rows.get(at));
        let expanded = row.is_some_and(|row| row.expanded);
        let step = match command {
            Command::Move(step) => step,
            Command::Extend(step) => {
                self.state.step(&self.table, step, true);
                self.rebuild(cx);
                return self.reveal();
            }
            Command::PageUp => Step::Previous(page),
            Command::PageDown => Step::Next(page),
            Command::Expand if !expanded => Step::Toggle,
            Command::Collapse if expanded => Step::Toggle,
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

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        self.state.step(&self.table, step, false);
        self.rebuild(cx);
    }

    fn select(&mut self, row: usize, press: Press, cx: &mut Context<Self>) {
        let Some(key) = self.table.rows.get(row).map(|row| row.key.clone()) else {
            return;
        };
        match press {
            Press::Alone => self.state.choose(key),
            Press::Stretch => self.state.extend(&self.table, row),
            Press::Along => self.state.flip(key),
        }
        self.details = ScrollHandle::new();
        self.rebuild(cx);
    }

    fn toggle(&mut self, row: usize, cx: &mut Context<Self>) {
        self.select(row, Press::Alone, cx);
        self.step(Step::Toggle, cx);
    }

    fn expand(&mut self, key: &Key, expanded: bool, cx: &mut Context<Self>) {
        self.state.set_expanded(key, expanded);
        self.rebuild(cx);
    }

    fn open_menu(&mut self, row: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.table.chosen.contains(&row) {
            self.select(row, Press::Alone, cx);
        }
        let number = self.menu.as_ref().map_or(0, |menu| menu.number) + 1;
        self.menu = self.table.subject.clone().map(|subject| list::RowMenu {
            subject,
            number,
            at: Some(at),
        });
        cx.notify();
    }
}

impl Render for Fleet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        let samples = self.preferences.read(cx).range().samples(CARD_SAMPLES);
        let this = cx.entity();
        let tiles: Vec<_> = self
            .members
            .iter()
            .map(|member| tile::tile(member, name(member, cx), samples, &this, cx).h(TILE))
            .collect();
        let height = tiles_height(self.members.len(), width);
        let least = processes_height(width);
        let list = self.list(details::list_width(width), window, cx);
        let list = details::with(list, &self.table.details, &self.details, width, cx);
        let content = div()
            .flex()
            .flex_col()
            .h_full()
            .min_h(height + least + GAP * 3.)
            .p(GAP)
            .gap(GAP)
            .child(
                div()
                    .grid()
                    .flex_none()
                    .w_full()
                    .grid_cols(tiles_across(self.members.len(), width) as u16)
                    .gap(GAP)
                    .children(tiles),
            )
            .child(div().flex_1().w_full().min_h(least).child(list));
        scrolled("all-hosts", &self.page, content)
    }
}
