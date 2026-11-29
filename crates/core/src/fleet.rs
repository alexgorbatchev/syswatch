//! The processes of several machines in one table.
//!
//! Groups that are the same on several machines share a row, with a row for each
//! machine under it, and that machine's own tree under that. CPU is each
//! machine's share of itself, so it is told per machine and never summed.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::collect::Snapshot;
use crate::format;
use crate::process_tree::{
    name_order, system_only, Forest, GroupKey, GroupMode, Metric, RowKey, Step, Totals, Tree,
    TreeGroup, TreeRow, TreeState,
};
use crate::procs::{self, Details, Span};
use crate::tone::Tone;

const HOST: char = '\u{f233}';

/// A machine in the table.
pub struct Machine<'a> {
    /// Tells it from the others, whatever it is called.
    pub id: &'a str,
    pub name: &'a str,
    pub snap: &'a Snapshot,
    pub forest: &'a Forest,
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
    pub depth: usize,
    pub icon: char,
    pub label: Vec<Span>,
    pub count: usize,
    /// CPU on each machine, in the order of the machines; `None` where it does
    /// not run.
    pub cpu: Vec<Option<Share>>,
    pub memory: Span,
    pub expandable: bool,
    pub expanded: bool,
}

impl Row {
    /// The whole label as one string.
    pub fn text(&self) -> String {
        self.label.iter().map(|span| span.text.as_str()).collect()
    }

    /// The label's main tone.
    pub fn tone(&self) -> Tone {
        self.label.first().map_or(Tone::Muted, |span| span.tone)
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

/// Selection and expansion over the table.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub selected: Option<Key>,
    work: HashSet<GroupKey>,
    hosts: HashSet<(GroupKey, String)>,
    trees: HashMap<String, TreeState>,
    /// The rows shown before, to stay near one that is gone.
    previous: Vec<Key>,
}

impl State {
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

    pub fn step(&mut self, table: &Table, step: Step) {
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
        self.selected = Some(table.rows[index].key.clone());
    }

    /// Where the selection is now, or the row nearest to where it was.
    fn reconcile(&mut self, rows: &[Row]) -> Option<usize> {
        let find = |key: &Key| rows.iter().position(|row| &row.key == key);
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
        self.selected = selected.map(|at| rows[at].key.clone());
        self.previous = rows.iter().map(|row| row.key.clone()).collect();
        selected
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    /// The selected row's.
    pub details: Details,
    /// Top-level rows.
    pub work: usize,
    pub pids: usize,
}

/// A group on the machines it runs on.
struct Work<'a> {
    key: GroupKey,
    label: String,
    icon: char,
    /// Each machine's number and its own group.
    on: Vec<(usize, &'a TreeGroup<'a>)>,
}

/// What tells that groups of two machines are the same. Directories are by how
/// they are written, as homes differ.
fn same(group: &TreeGroup<'_>) -> GroupKey {
    match &group.key {
        GroupKey::Directory { .. } => GroupKey::Directory {
            path: group.label.clone(),
        },
        key => key.clone(),
    }
}

impl Work<'_> {
    fn busiest(&self) -> Option<f32> {
        let shares = self.on.iter().filter_map(|(_, group)| group.totals.cpu_pct);
        shares.reduce(f32::max)
    }

    /// Larger for busier, in the steps rows rank by.
    fn band(&self) -> f64 {
        let totals = Totals {
            cpu_pct: self.busiest(),
            ..Totals::default()
        };
        Metric::Cpu.band(&totals)
    }

    fn system(&self) -> bool {
        self.on.iter().all(|(_, group)| system_only(&group.members))
    }
}

fn share(totals: &Totals) -> Share {
    let (text, tone) = match totals.cpu_pct {
        Some(pct) => (format!("{pct:.0}%"), Tone::cpu(pct)),
        None => ("n/a".into(), Tone::Muted),
    };
    Share {
        text,
        tone,
        cpu: totals.cpu_pct,
    }
}

fn memory(bytes: u64) -> Span {
    Span {
        text: format::bytes(bytes),
        tone: Tone::memory(bytes),
    }
}

impl Table {
    /// The rows `state` shows, which is updated to match what is drawn.
    pub fn new(machines: &[Machine<'_>], state: &mut State) -> Self {
        let trees: Vec<_> = machines
            .iter()
            .map(|machine| {
                Tree::new(
                    machine.snap,
                    machine.forest,
                    GroupMode::Project,
                    Metric::Cpu,
                )
            })
            .collect();
        let groups: Vec<_> = trees.iter().map(|tree| tree.groups(None)).collect();
        let works = combine(&groups);
        let mut rows = Vec::new();
        for work in &works {
            let mut shares = vec![None; machines.len()];
            for (at, group) in &work.on {
                shares[*at] = Some(share(&group.totals));
            }
            let key = Key::Work(work.key.clone());
            let expanded = state.is_expanded(&key);
            let mut label = vec![Span {
                text: work.label.clone(),
                tone: Tone::label(work.busiest()),
            }];
            if work.system() {
                label.push(Span {
                    text: " [system]".into(),
                    tone: Tone::Muted,
                });
            }
            rows.push(Row {
                key,
                depth: 0,
                icon: work.icon,
                label,
                count: work.on.iter().map(|(_, group)| group.members.len()).sum(),
                cpu: shares,
                memory: memory(work.on.iter().map(|(_, group)| group.totals.mem_rss).sum()),
                expandable: true,
                expanded,
            });
            if expanded {
                for (at, group) in &work.on {
                    on_machine(&mut rows, work, (*at, machines), &trees[*at], group, state);
                }
            }
        }
        let selected = state.reconcile(&rows);
        Self {
            details: selected
                .map(|at| details(&rows[at], machines, &trees, &works))
                .unwrap_or_default(),
            selected,
            work: works.len(),
            pids: machines
                .iter()
                .map(|machine| machine.snap.procs.len())
                .sum(),
            rows,
        }
    }
}

/// The groups of every machine, the same ones together, in the order of rows.
fn combine<'a>(groups: &'a [Vec<TreeGroup<'a>>]) -> Vec<Work<'a>> {
    let mut works: BTreeMap<GroupKey, Work<'a>> = BTreeMap::new();
    for (at, group) in groups
        .iter()
        .enumerate()
        .flat_map(|(at, groups)| groups.iter().map(move |group| (at, group)))
    {
        let key = same(group);
        works
            .entry(key.clone())
            .or_insert_with(|| Work {
                key,
                label: group.label.clone(),
                icon: group.icon,
                on: Vec::new(),
            })
            .on
            .push((at, group));
    }
    let mut works: Vec<_> = works.into_values().collect();
    works.sort_by(|a, b| {
        let repository = |work: &Work<'_>| matches!(work.key, GroupKey::Project { .. });
        a.system()
            .cmp(&b.system())
            .then_with(|| b.band().total_cmp(&a.band()))
            .then_with(|| repository(b).cmp(&repository(a)))
            .then_with(|| name_order(&a.label, &b.label))
            .then_with(|| a.key.cmp(&b.key))
    });
    for work in &mut works {
        let used = |group: &TreeGroup<'_>| Metric::Cpu.band(&group.totals);
        // In the order of the machines, the busiest first.
        work.on
            .sort_by(|(_, a), (_, b)| used(b).total_cmp(&used(a)));
    }
    works
}

/// A machine's row and its own tree under it.
fn on_machine(
    rows: &mut Vec<Row>,
    work: &Work<'_>,
    (at, machines): (usize, &[Machine<'_>]),
    tree: &Tree<'_, '_>,
    group: &TreeGroup<'_>,
    state: &State,
) {
    let machine = &machines[at];
    let only = |share: Share| {
        let mut shares = vec![None; machines.len()];
        shares[at] = Some(share);
        shares
    };
    let key = Key::Host(work.key.clone(), machine.id.to_owned());
    let expanded = state.is_expanded(&key);
    let mut label = vec![Span {
        text: machine.name.to_owned(),
        tone: Tone::label(group.totals.cpu_pct),
    }];
    label.extend(whereabouts(group, machine.snap).map(|place| Span {
        text: format!("  {place}"),
        tone: Tone::Muted,
    }));
    rows.push(Row {
        key,
        depth: 1,
        icon: HOST,
        label,
        count: group.members.len(),
        cpu: only(share(&group.totals)),
        memory: memory(group.totals.mem_rss),
        expandable: true,
        expanded,
    });
    if !expanded {
        return;
    }
    let own = RowKey::Group(group.key.clone());
    let mut tree_state = state.trees.get(machine.id).cloned().unwrap_or_default();
    tree_state.expanded.insert(own.clone());
    let is_expanded = |key: &RowKey| tree_state.expanded.contains(key);
    for row in tree.rows(std::slice::from_ref(group), &tree_state) {
        // The machine's row stands for the group, unless it is one process.
        let deeper = match row.depth {
            0 if row.key == own => continue,
            0 => 2,
            depth => depth + 1,
        };
        let expandable = row.process.is_none();
        rows.push(Row {
            depth: deeper,
            icon: row.icon,
            label: procs::label(&row),
            count: row.count,
            cpu: only(share(&row.totals)),
            memory: memory(row.totals.mem_rss),
            expandable,
            expanded: expandable && is_expanded(&row.key),
            key: Key::Row(machine.id.to_owned(), row.key),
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
            .map(|path| crate::process_tree::display_path(path, snap.host.home.as_deref())),
        several => Some(format!("{several} checkouts")),
    }
}

fn details(
    row: &Row,
    machines: &[Machine<'_>],
    trees: &[Tree<'_, '_>],
    works: &[Work<'_>],
) -> Details {
    let processes = match row.count {
        1 => "1 process".to_owned(),
        count => format!("{count} processes"),
    };
    let label = &row.label[0].text;
    match &row.key {
        Key::Work(key) => {
            let on = works.iter().filter(|work| &work.key == key);
            let names: Vec<_> = on
                .flat_map(|work| &work.on)
                .map(|(at, _)| machines[*at].name)
                .collect();
            Details {
                summary: format!("{label} · {processes}"),
                context: format!("on {}", names.join(", ")),
            }
        }
        Key::Host(key, id) => {
            let work = works.iter().find(|work| &work.key == key);
            let group = work.and_then(|work| {
                let (_, group) = work.on.iter().find(|(at, _)| machines[*at].id == id)?;
                Some((work, group))
            });
            let Some((work, group)) = group else {
                return Details::default();
            };
            let home = machines
                .iter()
                .find(|machine| machine.id == id)
                .and_then(|machine| machine.snap.host.home.as_deref());
            Details {
                summary: format!("{} on {label} · {processes}", work.label),
                ..procs::details(
                    &TreeRow {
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
                    home,
                )
            }
        }
        Key::Row(id, key) => {
            let Some(at) = machines.iter().position(|machine| machine.id == id) else {
                return Details::default();
            };
            let snap = machines[at].snap;
            let groups = trees[at].groups(None);
            let found = trees[at]
                .expanded_rows(&groups)
                .into_iter()
                .find(|row| &row.key == key)
                .map(|row| procs::details(&row, snap.host.home.as_deref()));
            let details = found.unwrap_or_default();
            Details {
                summary: format!("{} · {}", machines[at].name, details.summary),
                ..details
            }
        }
    }
}

#[cfg(test)]
mod tests;
