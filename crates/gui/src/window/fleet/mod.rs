//! Every machine at once: a tile for each, over the work of them all.

mod list;
mod tile;

pub use tile::readings;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, App, Context, Entity, EventEmitter, Pixels, Point, Render, ScrollHandle,
    ScrollStrategy, Subscription, Task, UniformListScrollHandle, Window,
};
use gpui_components::Sections as Headers;
use syswatch_core::fleet::{Key, Machine, State, Subject, Table};
use syswatch_core::order::Order;
use syswatch_core::process_tree::{ForestCache, Step};
use syswatch_core::procs::{self, Offer};
use syswatch_core::signal::Signal;

use crate::command::Command;
use crate::components::scrolled;
use crate::layout::{processes_height, tiles_across, tiles_height, GAP, ROW, TILE};
use crate::monitor::{Monitor, Standing};
use crate::preferences::Preferences;
use crate::window::details;
use crate::window::finder::Finder;
use crate::window::processes::{holds, Press};
use crate::window::section::{self, Glows};
use crate::TICK_MS;
use syswatch_core::order::Held;

/// How long readings wait for those of other machines, however many there are.
const TOGETHER: Duration = Duration::from_millis(TICK_MS);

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
    /// Whether it is on screen. Nothing is put together while it is not.
    active: bool,
    watching: Vec<Subscription>,
    /// How members stood when last told.
    standings: Vec<Standing>,
    rebuilt: Option<Instant>,
    /// Takes in what came since.
    due: Option<Task<()>>,
    forests: HashMap<String, ForestCache>,
    state: State,
    table: Rc<Table>,
    /// The names of the table's machines, and their identities.
    columns: Vec<(String, String)>,
    page: ScrollHandle,
    scroll: UniformListScrollHandle,
    menu: Option<list::RowMenu>,
    details: details::State,
    glows: Glows<Key>,
    /// The pointer is over the list.
    over: bool,
    /// What the rows of each machine rank by while they are not to move.
    held: Option<HashMap<String, Held>>,
    finder: Option<Finder<Key>>,
    preferences: Entity<Preferences>,
    trail: details::Trail<Key>,
    activity_wake: Option<Task<()>>,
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
        cx.observe(&preferences, |this, _, cx| {
            this.sort(cx);
            cx.notify();
        })
        .detach();
        let state = State::sorted(preferences.read(cx).all_hosts_sort().clone());
        Self {
            members: Vec::new(),
            active: false,
            watching: Vec::new(),
            standings: Vec::new(),
            rebuilt: None,
            due: None,
            forests: HashMap::new(),
            state,
            table: Rc::default(),
            columns: Vec::new(),
            page: ScrollHandle::new(),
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
        }
    }

    #[cfg(test)]
    pub fn table(&self) -> &Table {
        &self.table
    }

    /// Show these machines, or be off screen.
    pub(super) fn show(&mut self, members: Option<Vec<Member>>, cx: &mut Context<Self>) {
        self.active = members.is_some();
        if !self.active {
            self.activity_wake = None;
        }
        self.members = members.unwrap_or_default();
        self.watching = self
            .members
            .iter()
            .map(|member| cx.observe(&member.monitor, |this, _, cx| this.changed(cx)))
            .collect();
        self.standings = self.standings_now(cx);
        self.rebuild(cx);
    }

    fn standings_now(&self, cx: &App) -> Vec<Standing> {
        let monitors = self.members.iter().map(|member| member.monitor.read(cx));
        monitors.map(Monitor::standing).collect()
    }

    /// Take in what machines tell. Each tells its readings when it has them, and
    /// those that come soon after others are drawn together.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let standings = self.standings_now(cx);
        if standings != self.standings {
            self.standings = standings;
            return self.rebuild(cx);
        }
        if self.due.is_some() {
            return;
        }
        let executor = cx.background_executor();
        let wait = match self.rebuilt {
            Some(rebuilt) => TOGETHER.saturating_sub(executor.now() - rebuilt),
            None => Duration::ZERO,
        };
        if wait.is_zero() {
            return self.rebuild(cx);
        }
        let timer = executor.timer(wait);
        self.due = Some(cx.spawn(async move |this, cx| {
            timer.await;
            // Nobody is left to show it to once the window is gone.
            let _ = this.update(cx, |this, cx| this.rebuild(cx));
        }));
    }

    /// Do something with the machines that are measured. Tells their names and
    /// identities too.
    fn with_machines<T>(
        &mut self,
        cx: &App,
        then: impl FnOnce(&[Machine<'_>], &mut Self) -> T,
    ) -> (Vec<(String, String)>, T) {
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
                let held = self.held.as_ref().and_then(|held| held.get(&member.id));
                let tiers = held.map_or(monitor.history.tiers(), |held| &held.tiers);
                let used = held.and_then(|held| held.used.clone());
                snaps.push((snap, forest, tiers.clone(), used));
            }
        }
        let machines: Vec<_> = columns
            .iter()
            .zip(&snaps)
            .map(|((name, id), (snap, forest, tiers, used))| Machine {
                id,
                name,
                snap,
                forest,
                tiers,
                held: used.as_deref(),
            })
            .collect();
        let done = then(&machines, self);
        (columns, done)
    }

    /// Whether only rows that were looked for are shown.
    pub(super) fn finds(&self) -> bool {
        self.finder.is_some()
    }

    /// Whether the keys are for what is looked for.
    pub(super) fn has_keys(&self, window: &Window, cx: &App) -> bool {
        let finder = self.finder.as_ref();
        finder.is_some_and(|finder| finder.is_focused(window, cx))
    }

    /// Look for rows, show the one that was found where it is, or show all again.
    pub(super) fn find(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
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
                    this.state.clear();
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    this.rebuild(cx);
                };
                let before = self.state.selected.clone();
                self.finder = Some(Finder::new(before, changed, window, cx));
            }
            (_, None) => return,
            (Command::Reveal, Some(finder)) if !self.table.rows.is_empty() => {
                finder.close(window, cx);
                if let Some(key) = self.state.selected.clone() {
                    self.with_machines(cx, |machines, this| this.state.reveal(machines, &key));
                }
            }
            (_, Some(finder)) => {
                if let Some(before) = finder.close(window, cx) {
                    self.state.choose(before);
                }
            }
        }
        self.rebuild(cx);
        if self.finder.is_none() {
            self.reveal();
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
    fn show_row(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(finder) = self.finder.take() {
            finder.close(window, cx);
        }
        self.state.choose(key.clone());
        self.with_machines(cx, |machines, this| this.state.reveal(machines, key));
        self.rebuild(cx);
        self.reveal();
    }

    /// Show a row that the selected one led to.
    pub(super) fn drill(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(from) = self.state.selected.clone() {
            let name = self.table.details.title.clone();
            self.trail.go(from, name, key.clone());
        }
        self.show_row(&key, window, cx);
    }

    /// Show the row that led to the selected one again.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.state.selected.clone();
        if let Some(from) = now.and_then(|now| self.trail.leave(&now)) {
            self.show_row(&from, window, cx);
        }
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        self.due = None;
        if !self.active {
            return;
        }
        self.rebuilt = Some(cx.background_executor().now());
        let (columns, table) = self.with_machines(cx, |machines, this| {
            let query = this.finder.as_ref();
            let query = query.and_then(|finder| finder.query.as_ref());
            Table::new(machines, query, &mut this.state)
        });
        // What is kept is of one row.
        if !table.details.of_same(&self.table.details) {
            self.details = details::State::default();
        }
        self.table = Rc::new(table);
        self.columns = columns;
        cx.notify();
    }

    /// Have rows in the order people want them in.
    fn sort(&mut self, cx: &mut Context<Self>) {
        let sort = self.preferences.read(cx).all_hosts_sort();
        if &self.state.sort == sort {
            return;
        }
        self.state.sort = sort.clone();
        // They move once.
        self.held = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.rebuild(cx);
    }

    /// Keep rows in their order while they are pointed at or have a menu.
    fn hold(&mut self, window: &Window, cx: &mut Context<Self>) {
        let hold = holds(self.over, window, cx);
        if hold != self.held.is_some() {
            let now = |member: &Member| {
                let monitor = member.monitor.read(cx);
                let snap = monitor.latest().map(|snap| &**snap);
                let (tiers, sort) = (monitor.history.tiers(), self.state.sort.by);
                let held = Held::new(tiers, snap, &monitor.forests, sort);
                (member.id.clone(), held)
            };
            self.held = hold.then(|| self.members.iter().map(now).collect());
            self.rebuild(cx);
        }
    }

    /// Apply a selection command and keep the selection in view.
    pub(super) fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        let page = (((height - section::bar(&self.headers())) / ROW).floor() as usize).max(1);
        let row = self.table.selected.and_then(|at| self.table.rows.get(at));
        let expanded = row.is_some_and(|row| row.expanded);
        let step = match command {
            Command::Move(step) => step,
            Command::Extend(step) => {
                self.state.step(&self.table, step, true);
                self.rebuild(cx);
                return self.reveal();
            }
            Command::Page(size) => size.step(page),
            Command::Expand if !expanded => Step::Toggle,
            Command::Collapse if expanded => Step::Toggle,
            Command::ExpandBranch(expanded) => {
                if let Some(row) = row.filter(|row| row.expandable) {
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

    /// Where rows have headers.
    fn headers(&self) -> Headers {
        section::headers(self.table.rows.iter().map(|row| row.section.is_some()))
    }

    /// Where the details learn more.
    fn source(&self, cx: &Context<Self>) -> details::Source {
        let machines: Vec<_> = self
            .members
            .iter()
            .map(|member| (member.id.clone(), member.monitor.clone()))
            .collect();
        let find = move |id: &str| {
            let found = machines.iter().find(|(machine, _)| machine == id)?;
            Some(found.1.clone())
        };
        let (about, inside) = (find.clone(), find.clone());
        let (held, sort) = (self.held.clone(), self.state.sort.by);
        let this = cx.entity();
        details::Source {
            recent: Rc::new(move |id, key, cx| Some(find(id?)?.read(cx).recent_now(key))),
            about: Rc::new(move |id, key, cx| {
                let monitor = about(id?)?;
                let monitor = monitor.read(cx);
                let snap = monitor.latest()?;
                procs::about(snap, &monitor.forests.get(snap), key)
            }),
            inside: Rc::new(move |id, key, cx| {
                let Some(monitor) = inside(id) else {
                    return Vec::new();
                };
                let monitor = monitor.read(cx);
                let held = held.as_ref().and_then(|held| held.get(id));
                let tiers = held.map_or(monitor.history.tiers(), |held| &held.tiers);
                let order = Order {
                    tiers,
                    sort,
                    held: held.and_then(|held| held.used.as_deref()),
                };
                match monitor.latest() {
                    Some(snap) => procs::inside_of(snap, &monitor.forests.get(snap), order, key),
                    None => Vec::new(),
                }
            }),
            change: Rc::new(move |change, cx| {
                this.update(cx, |this, cx| {
                    change(&mut this.details, &this.table.details, cx);
                    cx.notify();
                });
            }),
            drill: {
                let (this, work) = (cx.entity(), self.state.selected.clone());
                Rc::new(move |id, computer, row, window, cx| {
                    let Some(id) = id.map(str::to_owned) else {
                        return;
                    };
                    let key = match (&work, computer) {
                        (Some(Key::Work(work)), true) => Key::Host(work.clone(), id),
                        _ => Key::Row(id, row.clone()),
                    };
                    this.update(cx, |this, cx| this.drill(key, window, cx));
                })
            },
            back: self.state.selected.as_ref().and_then(|now| {
                let (_, name) = self.trail.back(now)?;
                let this = cx.entity();
                let back = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.back(window, cx));
                };
                Some((name.to_owned().into(), Rc::new(back) as _))
            }),
        }
    }

    /// Scroll to the selected row.
    fn reveal(&self) {
        if let Some(selected) = self.table.selected {
            let place = self.headers().place(selected);
            self.scroll.scroll_to_item(place, ScrollStrategy::Nearest);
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
        self.rebuild(cx);
    }

    fn toggle(&mut self, row: usize, expanded: bool, all: bool, cx: &mut Context<Self>) {
        if let Some(row) = self.table.rows.get(row) {
            let key = row.key.clone();
            self.state.choose(key.clone());
            self.expand(&key, expanded, all, cx);
        }
    }

    fn expand(&mut self, key: &Key, expanded: bool, all: bool, cx: &mut Context<Self>) {
        if all {
            self.with_machines(cx, |machines, this| {
                this.state.expand_branch(machines, key, expanded)
            });
        } else {
            self.state.set_expanded(key, expanded);
        }
        self.rebuild(cx);
    }

    /// What the chosen rows offer.
    fn offer(&self, cx: &App) -> Offer {
        let Some(subject) = &self.table.subject else {
            return Offer::default();
        };
        let chosen = self.table.chosen.iter().map(|at| &self.table.rows[*at]);
        // PIDs and all else are of one machine.
        let known = match subject.on.as_slice() {
            [on] => self.columns.iter().position(|(_, id)| id == &on.id),
            _ => None,
        };
        let mut offer = known
            .and_then(|at| {
                let keys: Vec<_> = chosen
                    .clone()
                    .filter_map(|row| row.own[at].clone())
                    .collect();
                let id = &self.columns[at].1;
                let member = self.members.iter().find(|member| &member.id == id)?;
                let monitor = member.monitor.read(cx);
                let snap = monitor.latest()?;
                Some(procs::offer(snap, &monitor.forests.get(snap), &keys))
            })
            .unwrap_or_default();
        let names = match (subject.rows, &subject.path) {
            (1, Some(path)) => ("Copy Path", path.clone()),
            (1, None) => ("Copy Name", subject.label.clone()),
            _ => {
                let names: Vec<_> = chosen.map(|row| row.text()).collect();
                ("Copy Names", names.join("\n"))
            }
        };
        // As the list calls them.
        offer.copies.splice(..offer.copies.len().min(1), [names]);
        offer
    }

    fn open_menu(&mut self, row: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.table.chosen.contains(&row) {
            self.select(row, Press::Alone, cx);
        }
        let number = self.menu.as_ref().map_or(0, |menu| menu.number) + 1;
        let offer = self.offer(cx);
        self.menu = self.table.subject.clone().map(|subject| list::RowMenu {
            subject,
            offer,
            number,
            at: Some(at),
        });
        cx.notify();
    }
}

impl Render for Fleet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.hold(window, cx);
        let width = window.viewport_size().width;
        let this = cx.entity();
        let tiles: Vec<_> = self
            .members
            .iter()
            .map(|member| tile::tile(member, name(member, cx), &this, cx).h(TILE))
            .collect();
        let height = tiles_height(self.members.len(), width);
        let least = processes_height(width);
        let room = details::Room::of(window, &self.preferences, cx);
        let list = self.list(room, window, cx);
        if room.visible {
            let details = &self.table.details;
            let query = self
                .members
                .iter()
                .find(|member| details.machine.as_ref() == Some(&member.id))
                .and_then(|member| details::sessions::query(details, member.monitor.read(cx)));
            self.details
                .sessions
                .refresh(query, |this| &mut this.details.sessions, cx);
        }
        let (details, state) = (&self.table.details, &self.details);
        let list = details::with(
            list,
            details,
            state,
            || self.source(cx),
            room,
            &self.preferences,
            cx,
        );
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
