//! The processes of several machines in one table.
//!
//! Groups that are the same on several machines share a row, with a row for each
//! machine under it, and that machine's own tree under that. CPU is each
//! machine's share of itself, so it is told per machine and never summed.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use crate::collect::{ProcTick, Snapshot};
use crate::finder::{self, Query, Text};
use crate::format;
use crate::order::{HostSort, Order, Sort};
use crate::process_activity::ActivityKey;
use crate::process_tree::choice::Choice;
use crate::process_tree::rank::{is_repository, Rank, Section};
use crate::process_tree::{
    display_path, name_order, system_only, Forest, GroupKey, GroupMode, RowKey, Step, Totals, Tree,
    TreeGroup, TreeRow, TreeState,
};
use crate::procs::{self, rate_span, Details, Items, Kind, Part, ProcessRow, Span, Used};
use crate::row_history::RowTotals;
use crate::signal::Target;
use crate::tiers::{Tier, Tiers};
use crate::tone::Tone;

const HOST: char = '\u{f233}';

/// A machine in the table.
pub struct Machine<'a> {
    /// Tells it from the others, whatever it is called.
    pub id: &'a str,
    pub name: &'a str,
    pub snap: &'a Snapshot,
    pub forest: &'a Forest,
    /// How much each of its rows takes.
    pub tiers: &'a Tiers,
    /// What they used when they were last allowed to move.
    pub held: Option<&'a RowTotals>,
}

impl Machine<'_> {
    fn order(&self, sort: Sort) -> Order<'_> {
        Order {
            tiers: self.tiers,
            sort,
            held: self.held,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    /// A group, wherever it runs.
    Work(GroupKey),
    /// A group on one machine.
    Host(GroupKey, String),
    /// A row of one machine's tree.
    Row(String, RowKey),
}

impl Key {
    /// The machine a row is of, when it is of one.
    pub fn machine(&self) -> Option<&str> {
        match self {
            Self::Work(_) => None,
            Self::Host(_, id) | Self::Row(id, _) => Some(id),
        }
    }
}

/// What one machine uses for a row.
#[derive(Debug, Clone, PartialEq)]
pub struct Share {
    pub text: String,
    pub tone: Tone,
    /// Whole-machine CPU, where it is known.
    pub cpu: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: Key,
    collapsed_from: Option<ActivityKey>,
    pub depth: usize,
    pub icon: char,
    pub label: Vec<Span>,
    pub count: usize,
    /// CPU on each machine, in the order of the machines; `None` where it does
    /// not run.
    pub cpu: Vec<Option<Share>>,
    /// The row of each machine's own tree, in the same order.
    pub own: Vec<Option<RowKey>>,
    /// How long the oldest of its processes has run, where that is known.
    pub age: Option<Duration>,
    pub memory: Span,
    pub expandable: bool,
    pub expanded: bool,
    /// Set where it ranks apart from the top-level rows before it.
    pub section: Option<Section>,
    /// The places of the label's characters that were looked for.
    pub marks: Vec<usize>,
}

impl Row {
    /// The live tint for the row, using each contributing machine once.
    pub fn visit_activity<'a>(
        &self,
        mut home: impl FnMut(usize) -> Option<&'a str>,
        mut visit: impl FnMut(usize, ActivityKey),
    ) {
        for (at, row) in self.own.iter().enumerate() {
            let key = match (row, &self.key) {
                (Some(row), _) => self.collapsed_from.unwrap_or_else(|| ActivityKey::of(row)),
                // The group can still be visible on another machine while this one cools.
                (None, Key::Work(group)) => match work_activity_key(group, || home(at)) {
                    Some(key) => key,
                    None => continue,
                },
                _ => continue,
            };
            visit(at, key);
        }
    }

    pub fn activity<'a>(
        &self,
        home: impl FnMut(usize) -> Option<&'a str>,
        mut strength: impl FnMut(usize, ActivityKey) -> f32,
    ) -> f32 {
        let mut total = 0.;
        self.visit_activity(home, |at, key| {
            total += strength(at, key);
        });
        total.clamp(-1., 1.)
    }

    /// The whole label as one string.
    pub fn text(&self) -> String {
        self.label.iter().map(Span::as_str).collect()
    }

    /// The label's main tone.
    pub fn tone(&self) -> Tone {
        procs::main_tone(&self.label)
    }

    /// The machine it uses most of, and how much.
    pub fn busiest(&self) -> Option<(usize, &Share)> {
        let used = self.cpu.iter().enumerate();
        used.filter_map(|(at, share)| Some((at, share.as_ref()?)))
            // The first of equals.
            .reduce(|most, next| match next.1.cpu > most.1.cpu {
                true => next,
                false => most,
            })
    }
}

fn work_activity_key<'a>(
    group: &GroupKey,
    home: impl FnOnce() -> Option<&'a str>,
) -> Option<ActivityKey> {
    let group = match group {
        GroupKey::Directory { path } if path == "~" => GroupKey::Directory {
            path: home()?.into(),
        },
        GroupKey::Directory { path } if path.starts_with("~/") => GroupKey::Directory {
            path: std::path::Path::new(home()?)
                .join(&path[2..])
                .to_str()?
                .into(),
        },
        group => group.clone(),
    };
    Some(ActivityKey::of(&RowKey::Group(group)))
}

/// Selection and expansion over the table.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub selected: Option<Key>,
    /// The rows chosen along with the selected one.
    also: Vec<Key>,
    /// Where a stretch of chosen rows begins.
    anchor: Option<Key>,
    work: HashSet<GroupKey>,
    hosts: HashSet<(GroupKey, String)>,
    trees: HashMap<String, TreeState>,
    /// The rows shown before, to stay near one that is gone.
    previous: Vec<Key>,
    pub sort: HostSort,
}

impl State {
    pub fn sorted(sort: HostSort) -> Self {
        Self {
            sort,
            ..Self::default()
        }
    }

    fn is_expanded(&self, key: &Key) -> bool {
        match key {
            Key::Work(group) => self.work.contains(group),
            Key::Host(group, id) => self.hosts.contains(&(group.clone(), id.clone())),
            Key::Row(id, row) => self
                .trees
                .get(id)
                .is_some_and(|tree| tree.expanded.contains(row)),
        }
    }

    pub fn set_expanded(&mut self, key: &Key, expanded: bool) {
        fn set<T: std::hash::Hash + Eq>(keys: &mut HashSet<T>, key: T, expanded: bool) {
            match expanded {
                true => keys.insert(key),
                false => keys.remove(&key),
            };
        }
        match key.clone() {
            Key::Work(group) => set(&mut self.work, group, expanded),
            Key::Host(group, id) => set(&mut self.hosts, (group, id), expanded),
            Key::Row(id, row) => set(
                &mut self.trees.entry(id).or_default().expanded,
                row,
                expanded,
            ),
        }
    }

    /// Open or close a branch and its descendants, including those hidden by a closed host.
    pub fn expand_branch(&mut self, machines: &[Machine<'_>], key: &Key, expanded: bool) {
        self.set_expanded(key, expanded);
        for machine in machines {
            if key.machine().is_some_and(|id| machine.id != id) {
                continue;
            }
            match key {
                Key::Row(_, row) => {
                    let below = procs::branches_below(machine.snap, machine.forest, row);
                    self.trees
                        .entry(machine.id.to_owned())
                        .or_default()
                        .set_expanded(row, below, expanded);
                }
                Key::Work(work) | Key::Host(work, _) => {
                    let tree = Tree::new(machine.snap, machine.forest, GroupMode::Project);
                    for group in tree
                        .groups(None)
                        .into_iter()
                        .filter(|group| &same(group, machine.snap.host.home.as_deref()) == work)
                    {
                        self.set_expanded(
                            &Key::Host(work.clone(), machine.id.to_owned()),
                            expanded,
                        );
                        let state = self.trees.entry(machine.id.to_owned()).or_default();
                        for row in tree.expanded_rows(std::slice::from_ref(&group)) {
                            if row.depth > 0 && row.process.is_none() {
                                state.set_expanded(&row.key, Vec::new(), expanded);
                            }
                        }
                    }
                }
            }
        }
    }

    fn choice(&mut self) -> Choice<'_, Key> {
        Choice {
            selected: &mut self.selected,
            also: &mut self.also,
            anchor: &mut self.anchor,
        }
    }

    /// Choose one row.
    pub fn choose(&mut self, key: Key) {
        self.choice().one(key);
    }

    /// Choose every row of `table` from where the choice began to `row`.
    pub fn extend(&mut self, table: &Table, row: usize) {
        let keys: Vec<_> = table.rows.iter().map(|row| row.key.clone()).collect();
        self.choice().extend(&keys, row);
    }

    /// Choose nothing, so that the first row is.
    pub fn clear(&mut self) {
        self.selected = None;
        self.also.clear();
        self.previous.clear();
    }

    /// Open what a row is in.
    pub fn reveal(&mut self, machines: &[Machine<'_>], key: &Key) {
        let (id, row) = match key {
            Key::Work(_) => return,
            Key::Host(work, _) => {
                self.work.insert(work.clone());
                return;
            }
            Key::Row(id, row) => (id, row),
        };
        let Some(machine) = machines.iter().find(|machine| machine.id == id) else {
            return;
        };
        let over = procs::branches_over(machine.snap, machine.forest, row);
        let groups = Tree::new(machine.snap, machine.forest, GroupMode::Project).groups(None);
        let group = groups.iter().find(|group| match over.first() {
            Some(outer) => outer == &RowKey::Group(group.key.clone()),
            // One process, which stands for its group.
            None => group
                .members
                .iter()
                .any(|process| row == &RowKey::Process(process.pid, process.start_time)),
        });
        let Some(group) = group else {
            return;
        };
        let work = same(group, machine.snap.host.home.as_deref());
        self.work.insert(work.clone());
        self.hosts.insert((work, id.clone()));
        let tree = self.trees.entry(id.clone()).or_default();
        tree.expanded.extend(over.into_iter().skip(1));
    }

    /// Add a row to the chosen ones, or leave it out.
    pub fn flip(&mut self, key: Key) {
        self.choice().flip(key);
    }

    fn is_chosen(&self, key: &Key) -> bool {
        self.selected.as_ref() == Some(key) || self.also.contains(key)
    }

    /// Move, with every row on the way chosen where `extend` is set.
    pub fn step(&mut self, table: &Table, step: Step, extend: bool) {
        let Some(last) = table.rows.len().checked_sub(1) else {
            return;
        };
        let current = table.selected.unwrap_or(0).min(last);
        let index = match step {
            Step::Previous(n) => current.saturating_sub(n),
            Step::Next(n) => current.saturating_add(n).min(last),
            Step::First => 0,
            Step::Last => last,
            Step::Toggle => {
                let row = &table.rows[current];
                if row.expandable {
                    self.set_expanded(&row.key, !row.expanded);
                }
                current
            }
        };
        match extend {
            true => self.extend(table, index),
            false => self.choose(table.rows[index].key.clone()),
        }
    }

    /// Where the selection is now, or the row nearest to where it was.
    fn reconcile(&mut self, rows: &[Drawn<'_>]) -> Option<usize> {
        let find = |key: &Key| rows.iter().position(|drawn| &drawn.row.key == key);
        let nearby = || {
            let at = self
                .previous
                .iter()
                .position(|key| Some(key) == self.selected.as_ref())?;
            let after = self.previous[at + 1..].iter();
            let before = self.previous[..at].iter().rev();
            after.chain(before).find_map(find)
        };
        let selected = self
            .selected
            .as_ref()
            .and_then(find)
            .or_else(nearby)
            .or_else(|| (!rows.is_empty()).then_some(0));
        self.selected = selected.map(|at| rows[at].row.key.clone());
        self.previous = rows.iter().map(|drawn| drawn.row.key.clone()).collect();
        self.also
            .retain(|key| self.previous.contains(key) && Some(key) != self.selected.as_ref());
        selected
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    /// Every chosen row, the selected one among them.
    pub chosen: Vec<usize>,
    /// The chosen rows'.
    pub details: Details,
    pub subject: Option<Subject>,
    /// Top-level rows.
    pub work: usize,
    pub pids: usize,
    /// How many processes were searched.
    pub of: Option<usize>,
}

/// What can be done with the chosen rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    /// The selected row.
    pub row: Row,
    /// The path that the row is, where it is one.
    pub path: Option<String>,
    /// The rows it stands for.
    pub rows: usize,
    pub label: String,
    /// The processes on each machine, by its identity and name.
    pub on: Vec<On>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct On {
    pub id: String,
    pub name: String,
    pub targets: Vec<Target>,
}

/// A row, with what it stands for.
struct Drawn<'a> {
    row: Row,
    /// What the row is called, without what else its label tells.
    name: String,
    /// Each process and the number of its machine.
    of: Vec<(usize, &'a ProcTick)>,
    /// The row of its machine's own tree.
    own: Option<(usize, TreeRow<'a>)>,
    /// The group of that machine that has it.
    group: Option<&'a TreeGroup<'a>>,
    /// The machines it is on, with the group each has of it.
    parts: Vec<(usize, &'a TreeGroup<'a>)>,
}

/// A group on the machines it runs on.
struct Work<'a> {
    key: GroupKey,
    label: String,
    icon: char,
    /// Each machine's number and its own group.
    on: Vec<(usize, &'a TreeGroup<'a>)>,
    /// The highest there is on a machine.
    tier: Tier,
}

/// What tells that groups of two machines are the same. Directories are by how
/// they are written, as homes differ.
fn same(group: &TreeGroup<'_>, home: Option<&str>) -> GroupKey {
    match &group.key {
        GroupKey::Directory { path } => GroupKey::Directory {
            path: display_path(path, home),
        },
        key => key.clone(),
    }
}

impl<'a> Work<'a> {
    /// Each process and the number of its machine.
    fn members(&self) -> Vec<(usize, &'a ProcTick)> {
        let mut members = Vec::new();
        for (at, group) in &self.on {
            members.extend(group.members.iter().map(|process| (*at, *process)));
        }
        members
    }

    fn busiest(&self) -> Option<f32> {
        let shares = self.on.iter().filter_map(|(_, group)| group.totals.cpu_pct);
        shares.reduce(f32::max)
    }

    fn rank(&self) -> Rank {
        Rank {
            system: self.system(),
            tier: self.tier,
            repository: is_repository(&self.key),
        }
    }

    /// How much there is of what rows are sorted by.
    fn amount(&self, machines: &[Machine<'_>], sort: &HostSort) -> Option<u64> {
        let of = self.on.iter().map(|(at, group)| {
            let machine = &machines[*at];
            let order = machine.order(sort.by);
            (
                *at,
                order.group(machine.snap, &group.key, &group.totals).amount,
            )
        });
        amount(of, machines, sort)
    }

    /// By the clock of each machine.
    fn age(&self, machines: &[Machine<'_>]) -> Option<Duration> {
        let of = |(at, group): &(usize, &TreeGroup<'_>)| group.totals.age(machines[*at].snap);
        self.on.iter().filter_map(of).max()
    }

    fn system(&self) -> bool {
        self.on.iter().all(|(_, group)| system_only(&group.members))
    }
}

fn share(totals: &Totals) -> Share {
    let (text, tone) = match totals.cpu_pct {
        Some(pct) => (format!("{pct:.0}%"), Tone::cpu_whole(pct)),
        None => ("n/a".into(), Tone::Muted),
    };
    Share {
        text,
        tone,
        cpu: totals.cpu_pct,
    }
}

fn memory(bytes: u64) -> Span {
    Span::new(format::bytes(bytes), Tone::memory(bytes))
}

impl Drawn<'_> {
    /// How much each machine has of what rows are sorted by.
    fn amounts(&self, machines: &[Machine<'_>], sort: Sort) -> Vec<(usize, u64)> {
        let of = |at: usize, key: &RowKey, totals: &Totals| {
            let machine = &machines[at];
            (
                at,
                machine.order(sort).row(machine.snap, key, totals).amount,
            )
        };
        match &self.own {
            Some((at, row)) => vec![of(*at, &row.key, &row.totals)],
            None => self
                .parts
                .iter()
                .map(|(at, group)| of(*at, &RowKey::Group(group.key.clone()), &group.totals))
                .collect(),
        }
    }
}

impl Table {
    /// The rows `state` shows, which is updated to match what is drawn, or those that
    /// `query` finds, the best first.
    pub fn new(machines: &[Machine<'_>], query: Option<&Query>, state: &mut State) -> Self {
        let trees: Vec<_> = machines
            .iter()
            .map(|machine| {
                let order = machine.order(state.sort.by);
                Tree::new(machine.snap, machine.forest, GroupMode::Project).ordered(order)
            })
            .collect();
        let groups: Vec<_> = trees.iter().map(|tree| tree.groups(None)).collect();
        let sort = state.sort.clone();
        let works = combine(&groups, machines, &sort);
        let mut rows = Vec::new();
        let mut before = None;
        for work in &works {
            let rank = work.rank();
            let mut shares = vec![None; machines.len()];
            let mut own = vec![None; machines.len()];
            for (at, group) in &work.on {
                shares[*at] = Some(share(&group.totals));
                own[*at] = Some(RowKey::Group(group.key.clone()));
            }
            let key = Key::Work(work.key.clone());
            let expanded = query.is_some() || state.is_expanded(&key);
            let mut label = vec![Span::new(work.label.clone(), Tone::label(work.busiest()))];
            if work.system() {
                label.push(Span::new(" [system]", Tone::Muted));
            }
            rows.push(Drawn {
                row: Row {
                    key,
                    collapsed_from: None,
                    depth: 0,
                    icon: work.icon,
                    label,
                    count: work.on.iter().map(|(_, group)| group.members.len()).sum(),
                    cpu: shares,
                    own,
                    age: work.age(machines),
                    memory: memory(work.on.iter().map(|(_, group)| group.totals.mem_rss).sum()),
                    expandable: true,
                    expanded,
                    // Without a CPU share there is nothing to rank by yet.
                    section: work
                        .busiest()
                        .filter(|_| sort.by == Sort::Tiers)
                        .and_then(|_| Section::between(before.replace(rank), rank)),
                    marks: Vec::new(),
                },
                name: work.label.clone(),
                of: work.members(),
                own: None,
                group: None,
                parts: {
                    let mut parts = work.on.clone();
                    parts.sort_by_key(|(at, _)| *at);
                    parts
                },
            });
            if expanded {
                for (at, group) in &work.on {
                    let state = query.is_none().then_some(&*state);
                    on_machine(&mut rows, work, (*at, machines), &trees[*at], group, state);
                }
            }
        }
        let pids = machines
            .iter()
            .map(|machine| machine.snap.procs.len())
            .sum();
        if let Some(query) = query {
            rows = found(query, rows, machines, &sort);
        }
        let selected = state.reconcile(&rows);
        let chosen: Vec<usize> = (0..rows.len())
            .filter(|at| state.is_chosen(&rows[*at].row.key))
            .collect();
        let picked: Vec<_> = chosen.iter().map(|at| &rows[*at]).collect();
        Self {
            details: match (selected, picked.len()) {
                (Some(at), 0 | 1) => details(&rows[at], machines, &trees),
                (Some(_), _) => several(&picked, machines),
                (None, _) => Details::default(),
            },
            subject: selected.map(|at| subject(&rows[at], &picked, machines)),
            selected,
            chosen,
            work: works.len(),
            pids,
            rows: rows.into_iter().map(|drawn| drawn.row).collect(),
            of: query.map(|_| pids),
        }
    }
}

/// How much there is of a row of what it is sorted by, given what each machine has of
/// it. Nothing where the machine that tells has none of it.
fn amount(
    of: impl Iterator<Item = (usize, u64)>,
    machines: &[Machine<'_>],
    sort: &HostSort,
) -> Option<u64> {
    match (sort.by, &sort.host) {
        (Sort::Tiers, _) => None,
        (Sort::Memory | Sort::Network | Sort::Disk, _) => {
            of.map(|(_, amount)| amount).reduce(|a, b| a + b)
        }
        (Sort::Cpu, Some(host)) if machines.iter().any(|machine| machine.id == host) => {
            let mut of = of.filter(|(at, _)| machines[*at].id == host);
            of.next().map(|(_, amount)| amount)
        }
        // Also where that machine is not measured.
        (Sort::Cpu | Sort::Age, _) => of.map(|(_, amount)| amount).max(),
    }
}

fn tier(machine: &Machine<'_>, group: &TreeGroup<'_>) -> Tier {
    machine.tiers.group(machine.snap, &group.key, &group.totals)
}

/// The rows that are found, one after the other.
fn found<'a>(
    query: &Query,
    rows: Vec<Drawn<'a>>,
    machines: &[Machine<'_>],
    sort: &HostSort,
) -> Vec<Drawn<'a>> {
    let names = rows
        .iter()
        .map(|drawn| (drawn.row.depth, drawn.name.as_str()));
    let within = finder::within(names);
    let texts = rows
        .iter()
        .zip(within)
        .enumerate()
        .filter_map(|(at, (drawn, within))| {
            let process = drawn.own.as_ref()?.1.process?;
            Some((
                at,
                Text {
                    within,
                    label: drawn.row.label.clone(),
                    pid: Some(process.pid),
                    command: Some(process.cmd.clone()),
                },
            ))
        });
    let mut hits = query.find(texts);
    let mut rows: Vec<_> = rows.into_iter().map(Some).collect();
    // What rows are sorted by tells more than how well they match.
    hits.sort_by_cached_key(|hit| {
        let of = rows[hit.at]
            .iter()
            .flat_map(|drawn| drawn.amounts(machines, sort.by));
        Reverse(amount(of, machines, sort))
    });
    hits.into_iter()
        .filter_map(|hit| {
            let mut drawn = rows[hit.at].take()?;
            let row = &mut drawn.row;
            (row.label, row.marks, row.depth) = (hit.label, hit.marks, 0);
            (row.expandable, row.expanded, row.section) = (false, false, None);
            Some(drawn)
        })
        .collect()
}

/// The groups of every machine, the same ones together, in the order of rows.
fn combine<'a>(
    groups: &'a [Vec<TreeGroup<'a>>],
    machines: &[Machine<'_>],
    sort: &HostSort,
) -> Vec<Work<'a>> {
    let mut works: BTreeMap<GroupKey, Work<'a>> = BTreeMap::new();
    for (at, group) in groups
        .iter()
        .enumerate()
        .flat_map(|(at, groups)| groups.iter().map(move |group| (at, group)))
    {
        let key = same(group, machines[at].snap.host.home.as_deref());
        let work = works.entry(key.clone()).or_insert_with(|| Work {
            key,
            label: group.label.clone(),
            icon: group.icon,
            on: Vec::new(),
            tier: Tier::default(),
        });
        if let (true, GroupKey::Directory { path }) = (work.label != group.label, &work.key) {
            // They share no more than that.
            work.label = path.clone();
        }
        work.on.push((at, group));
        work.tier = work.tier.max(tier(&machines[at], group));
    }
    let mut works: Vec<_> = works.into_values().collect();
    works.sort_by(|a, b| {
        let amount = |work: &Work<'_>| Reverse(work.amount(machines, sort));
        amount(a)
            .cmp(&amount(b))
            .then_with(|| a.rank().compare(b.rank()))
            .then_with(|| name_order(&a.label, &b.label))
            .then_with(|| a.key.cmp(&b.key))
    });
    for work in &mut works {
        // In the order of the machines, the busiest first.
        work.on.sort_by_key(|(at, group)| {
            let machine = &machines[*at];
            let weight = machine
                .order(sort.by)
                .group(machine.snap, &group.key, &group.totals);
            Reverse((weight.amount, weight.tier))
        });
    }
    works
}

/// A machine's row and its own tree under it.
fn on_machine<'a>(
    rows: &mut Vec<Drawn<'a>>,
    work: &Work<'_>,
    (at, machines): (usize, &[Machine<'_>]),
    tree: &Tree<'a, '_>,
    group: &'a TreeGroup<'a>,
    // Every branch is open without one.
    state: Option<&State>,
) {
    let machine = &machines[at];
    let only = |totals: &Totals, key: &RowKey| {
        let mut shares = vec![None; machines.len()];
        let mut own = vec![None; machines.len()];
        shares[at] = Some(share(totals));
        own[at] = Some(key.clone());
        (shares, own)
    };
    let key = Key::Host(work.key.clone(), machine.id.to_owned());
    let expanded = state.is_none_or(|state| state.is_expanded(&key));
    let mut label = vec![Span::new(
        machine.name.to_owned(),
        Tone::label(group.totals.cpu_pct),
    )];
    label.extend(
        whereabouts(group, machine.snap).map(|place| Span::new(format!("  {place}"), Tone::Muted)),
    );
    let (cpu, own) = only(&group.totals, &RowKey::Group(group.key.clone()));
    rows.push(Drawn {
        row: Row {
            key,
            collapsed_from: None,
            depth: 1,
            icon: HOST,
            label,
            count: group.members.len(),
            cpu,
            own,
            age: group.totals.age(machine.snap),
            memory: memory(group.totals.mem_rss),
            expandable: true,
            expanded,
            section: None,
            marks: Vec::new(),
        },
        name: machine.name.to_owned(),
        of: group.members.iter().map(|process| (at, *process)).collect(),
        own: Some((
            at,
            TreeRow {
                collapsed_from: None,
                key: RowKey::Group(group.key.clone()),
                label: group.label.clone(),
                icon: group.icon,
                depth: 0,
                totals: group.totals,
                count: group.members.len(),
                process: None,
                owner: None,
                members: group.members.clone(),
                group: group.key.clone(),
            },
        )),
        group: Some(group),
        parts: Vec::new(),
    });
    if !expanded {
        return;
    }
    let own = RowKey::Group(group.key.clone());
    let mut tree_state = match state {
        Some(state) => state.trees.get(machine.id).cloned().unwrap_or_default(),
        None => TreeState::default(),
    };
    tree_state.expanded.insert(own.clone());
    let is_expanded = |key: &RowKey| state.is_none() || tree_state.expanded.contains(key);
    let group_alone = std::slice::from_ref(group);
    let found = match state {
        Some(_) => tree.rows(group_alone, &tree_state),
        None => tree.expanded_rows(group_alone),
    };
    for row in found {
        // The machine's row stands for the group, unless it is one process.
        let deeper = match row.depth {
            0 if row.key == own => continue,
            0 => 2,
            depth => depth + 1,
        };
        let expandable = row.process.is_none();
        let (cpu, own) = only(&row.totals, &row.key);
        rows.push(Drawn {
            row: Row {
                depth: deeper,
                collapsed_from: row.collapsed_from,
                icon: row.icon,
                label: procs::label(&row),
                count: row.count,
                cpu,
                own,
                age: row.totals.age(machine.snap),
                memory: memory(row.totals.mem_rss),
                expandable,
                expanded: expandable && is_expanded(&row.key),
                section: None,
                marks: Vec::new(),
                key: Key::Row(machine.id.to_owned(), row.key.clone()),
            },
            name: row.label.clone(),
            of: row.members.iter().map(|process| (at, *process)).collect(),
            own: Some((at, row)),
            group: Some(group),
            parts: Vec::new(),
        });
    }
}

/// The checkout a repository is in on a machine, or how many it is in.
fn whereabouts(group: &TreeGroup<'_>, snap: &Snapshot) -> Option<String> {
    let checkouts: std::collections::BTreeSet<_> = group
        .members
        .iter()
        .filter(|_| matches!(group.key, GroupKey::Project { .. }))
        .filter_map(|process| Some(process.project.as_ref()?.checkout.as_str()))
        .collect();
    match checkouts.len() {
        0 => None,
        1 => checkouts
            .first()
            .map(|path| display_path(path, snap.host.home.as_deref())),
        several => Some(format!("{several} checkouts")),
    }
}

/// What a machine uses of a row.
fn part(
    at: usize,
    group: &TreeGroup<'_>,
    of: &[(usize, &ProcTick)],
    machines: &[Machine<'_>],
) -> Option<Part> {
    let mine = || of.iter().filter(|(on, _)| *on == at).map(|(_, p)| *p);
    let count = mine().count();
    if count == 0 {
        return None;
    }
    let totals = Totals::of(machines[at].snap, mine());
    let share = share(&totals);
    Some(Part {
        id: machines[at].id.to_owned(),
        name: machines[at].name.to_owned(),
        row: ProcessRow {
            key: RowKey::Group(group.key.clone()),
            collapsed_from: None,
            group: group.key.clone(),
            depth: 0,
            icon: HOST,
            label: vec![Span::new(
                machines[at].name.to_owned(),
                Tone::label(totals.cpu_pct),
            )],
            count,
            pid: None,
            cpu: Span::new(share.text, share.tone),
            age: totals.age(machines[at].snap),
            memory: memory(totals.mem_rss),
            network: {
                let total = totals.net_rx_rate.unwrap_or(0.0).max(0.0)
                    + totals.net_tx_rate.unwrap_or(0.0).max(0.0);
                rate_span(total)
            },
            disk: {
                let total = totals.io_read_rate.max(0.0) + totals.io_write_rate.max(0.0);
                rate_span(total)
            },
            // One process has nothing in it.
            expandable: count > 1,
            expanded: false,
            section: None,
            marks: Vec::new(),
        },
        share: totals.cpu_pct,
        bytes: totals.mem_rss,
    })
}

/// The processes of rows, each once though one row may hold another.
fn once<'a>(rows: &[&Drawn<'a>]) -> Vec<(usize, &'a ProcTick)> {
    let mut seen = HashSet::new();
    rows.iter()
        .flat_map(|drawn| drawn.of.iter().copied())
        .filter(|(at, process)| seen.insert((*at, process.pid, process.start_time)))
        .collect()
}

/// What is used on each machine, and by how many processes in all.
fn together(
    title: String,
    kind: Kind,
    of: &[(usize, &ProcTick)],
    machines: &[Machine<'_>],
) -> Details {
    let mut details = Details {
        title,
        kind,
        ..Details::default()
    };
    details.add("Processes", of.len().to_string());
    let resident = of.iter().map(|(_, process)| process.mem_rss).sum();
    // The machines' CPU is not added up.
    details.used.push(Used {
        label: "Memory",
        value: format::bytes(resident),
        of: "in all".into(),
        tone: Tone::Primary,
    });
    let age = |(at, process): &(usize, &ProcTick)| process.age(machines[*at].snap);
    details.add_ages(of.iter().filter_map(age));
    details
}

fn several(rows: &[&Drawn<'_>], machines: &[Machine<'_>]) -> Details {
    let title = format!("{} rows", rows.len());
    let mut details = together(title, Kind::Selected, &once(rows), machines);
    details.add_list(
        "Rows",
        Items::Names,
        rows.iter().map(|drawn| drawn.name.clone()),
    );
    details
}

fn details(drawn: &Drawn<'_>, machines: &[Machine<'_>], trees: &[Tree<'_, '_>]) -> Details {
    let label = &drawn.name;
    let Some((at, row)) = &drawn.own else {
        let kind = match &drawn.row.key {
            Key::Work(GroupKey::Project { .. }) => Kind::Repository,
            Key::Work(GroupKey::Directory { .. }) => Kind::Folder,
            Key::Work(GroupKey::WorkloadProject(_)) => Kind::WorkloadProject,
            Key::Work(GroupKey::Workload(_)) => Kind::Workload,
            Key::Work(GroupKey::Docker) => Kind::Containers,
            _ => Kind::Application,
        };
        let mut details = together(label.clone(), kind, &drawn.of, machines);
        details.icon = Some(drawn.row.icon);
        let parts = drawn.parts.iter();
        details.machines = parts
            .filter_map(|(at, group)| part(*at, group, &drawn.of, machines))
            .collect();
        // The CPU of one of them, as shares are not added up.
        if let Some(part) = details.busiest().map(|at| &details.machines[at]) {
            let cpu = Used {
                label: "CPU",
                value: part.row.cpu.text.clone().into_owned(),
                of: part.name.clone(),
                tone: part.row.cpu.tone,
            };
            details.used.insert(0, cpu);
        }
        return details;
    };
    let machine = &machines[*at];
    let mut details = procs::details(row, machine.snap);
    let on = procs::Fact {
        label: "Computer",
        value: machine.name.to_owned(),
    };
    details.facts.insert(0, on);
    details.machine = Some(machine.id.to_owned());
    details.tree = procs::inside(&trees[*at], drawn.group, &row.key);
    details
}

fn subject(drawn: &Drawn<'_>, rows: &[&Drawn<'_>], machines: &[Machine<'_>]) -> Subject {
    let row = &drawn.row;
    let of = once(rows);
    let on = machines.iter().enumerate().filter_map(|(at, machine)| {
        let mine = of.iter().filter(|(on, _)| *on == at);
        let targets: Vec<_> = mine.map(|(_, process)| procs::target(process)).collect();
        (!targets.is_empty()).then(|| On {
            id: machine.id.to_owned(),
            name: machine.name.to_owned(),
            targets,
        })
    });
    Subject {
        label: match rows.len() {
            0 | 1 => drawn.name.clone(),
            several => format!("{several} rows"),
        },
        path: match &row.key {
            Key::Work(GroupKey::Directory { path }) => Some(path.clone()),
            Key::Row(_, key) => key.path().map(str::to_owned),
            _ => None,
        },
        rows: rows.len().max(1),
        on: on.collect(),
        row: row.clone(),
    }
}

#[cfg(test)]
mod tests;
