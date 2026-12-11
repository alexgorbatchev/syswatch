//! The process table every frontend draws, as display-ready rows.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::time::Duration;

use crate::collect::{ProcTick, Snapshot};
use crate::finder::{self, Query, Text};
use crate::format;
use crate::order::{Order, Sort};
use crate::process_activity::ActivityKey;
use crate::process_tree::rank::Rank;
use crate::process_tree::{
    self, system_only, Forest, GroupKey, GroupMode, RowKey, Totals, Tree, TreeGroup, TreeRow,
    TreeState,
};
use crate::signal::Target;
use crate::tiers::Tiers;
use crate::tone::Tone;

pub use crate::process_tree::rank::Section;

const FOLDER: char = '\u{f07b}';
const FOLDER_OPEN: char = '\u{f07c}';

/// Text and how prominently to show it.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: Cow<'static, str>,
    pub tone: Tone,
}

impl Span {
    pub(crate) fn new(text: impl Into<Cow<'static, str>>, tone: Tone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

pub(crate) fn cpu_span(pct: Option<f32>) -> Span {
    pct.map_or(Span::new("n/a", Tone::Muted), |pct| {
        Span::new(format!("{pct:.0}%"), Tone::cpu_whole(pct))
    })
}

pub(crate) fn rate_span(total: f64) -> Span {
    if total < 0.5 {
        Span::new("0 B/s", Tone::Muted)
    } else {
        Span::new(format::rate(total), Tone::rate(total))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessRow {
    pub key: RowKey,
    /// The original group identity when a single process represents the group.
    pub collapsed_from: Option<ActivityKey>,
    pub group: GroupKey,
    pub depth: usize,
    pub icon: char,
    /// The label, then quieter annotations.
    pub label: Vec<Span>,
    /// Processes in the row. Frontends leave one blank.
    pub count: usize,
    /// Only leaves have a PID.
    pub pid: Option<u32>,
    /// How long the oldest of its processes has run, where that is known.
    pub age: Option<Duration>,
    pub cpu: Span,
    pub memory: Span,
    pub network: Span,
    pub disk: Span,
    pub expandable: bool,
    pub expanded: bool,
    /// Set where it ranks apart from the top-level rows before it.
    pub section: Option<Section>,
    /// The places of the label's characters that were looked for.
    pub marks: Vec<usize>,
}

/// The tone of what a label is of, whatever quieter stands around it.
pub fn main_tone(label: &[Span]) -> Tone {
    let tones = || label.iter().map(|span| span.tone);
    let main = tones().find(|tone| *tone != Tone::Muted);
    main.or(tones().next()).unwrap_or(Tone::Idle)
}

impl ProcessRow {
    pub fn activity_key(&self) -> ActivityKey {
        self.collapsed_from
            .unwrap_or_else(|| ActivityKey::of(&self.key))
    }

    /// The whole label as one string.
    pub fn text(&self) -> String {
        self.label.iter().map(Span::as_str).collect()
    }

    /// The label's main tone.
    pub fn tone(&self) -> Tone {
        main_tone(&self.label)
    }
}

/// One thing known about a row.
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    pub label: &'static str,
    pub value: String,
}

/// What sort of thing a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    Repository,
    Checkout,
    Folder,
    WorkloadProject,
    Workload,
    Application,
    Containers,
    Container,
    #[default]
    Process,
    /// Several rows.
    Selected,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Repository => "Repository",
            Self::Checkout => "Checkout",
            Self::Folder => "Folder",
            Self::WorkloadProject => "Workload project",
            Self::Workload => "Workload",
            Self::Application => "Application",
            Self::Containers => "Containers",
            Self::Container => "Container",
            Self::Process => "Process",
            Self::Selected => "Selected",
        }
    }

    /// What that is, for people.
    pub fn meaning(self) -> &'static str {
        match self {
            Self::Repository => {
                "A Git repository: every checkout of it on this computer, with all that \
                 works in them."
            }
            Self::Checkout => {
                "One working copy of a Git repository, a clone or a worktree, with all that \
                 works in it. A repository can have several."
            }
            Self::Folder => "All that works in a folder and in those in it.",
            Self::WorkloadProject => {
                "Running workloads that a launcher labels with this project name."
            }
            Self::Workload => "A running job or task identified by its launcher.",
            Self::Application => "One program and the helpers it started.",
            Self::Containers => "Every Docker container.",
            Self::Container => "One container, with the processes in it.",
            Self::Process => "One process.",
            Self::Selected => "All the rows you selected, each process counted once.",
        }
    }
}

/// How much of a resource is used.
#[derive(Debug, Clone, PartialEq)]
pub struct Used {
    pub label: &'static str,
    pub value: String,
    /// All there is of it, where that is known.
    pub of: String,
    pub tone: Tone,
}

/// What one of several machines uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// The machine's identity.
    pub id: String,
    pub name: String,
    /// A row for the machine, with what is used there and the key of the row there.
    pub row: ProcessRow,
    /// Whole-machine CPU, where it is known, and resident memory.
    pub(crate) share: Option<f32>,
    pub(crate) bytes: u64,
}

/// What the items of a list are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Items {
    Names,
    Paths,
    /// A command line, whole.
    Command,
}

/// Several of a kind.
#[derive(Debug, Clone, PartialEq)]
pub struct List {
    pub label: &'static str,
    pub of: Items,
    pub items: Vec<String>,
    /// How many are left out.
    pub more: usize,
}

/// What the selected rows are and use. What is not known is left out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    pub title: String,
    /// The row's.
    pub icon: Option<char>,
    pub kind: Kind,
    /// The row, where it is one of a machine's tree.
    pub key: Option<RowKey>,
    /// The machine that has it, among several.
    pub machine: Option<String>,
    pub used: Vec<Used>,
    pub facts: Vec<Fact>,
    pub machines: Vec<Part>,
    pub lists: Vec<List>,
    /// The rows in it, all branches open, the outermost at no depth.
    pub tree: Vec<ProcessRow>,
}

impl Details {
    /// Whether it is of the same rows as another.
    pub fn of_same(&self, other: &Self) -> bool {
        (&self.key, &self.machine, &self.title) == (&other.key, &other.machine, &other.title)
    }

    /// What is known by a label.
    pub fn fact(&self, label: &str) -> Option<&str> {
        let found = self.facts.iter().find(|fact| fact.label == label)?;
        Some(&found.value)
    }

    /// How much is used of what a label names.
    pub fn used(&self, label: &str) -> Option<&str> {
        let found = self.used.iter().find(|used| used.label == label)?;
        Some(&found.value)
    }

    /// What is listed under a label.
    pub fn list(&self, label: &str) -> &[String] {
        let found = self.lists.iter().find(|list| list.label == label);
        found.map_or(&[], |list| &list.items)
    }

    /// What sort of thing it is, for people.
    pub fn meaning(&self) -> String {
        match self.machines.len() {
            0 => self.kind.meaning().into(),
            count => format!(
                "{} on {count} computers. Computers differ, so their CPU is not added up: \
                 each has its own share.",
                self.kind.name()
            ),
        }
    }

    /// The machine it uses most CPU of, the first of equals.
    pub fn busiest(&self) -> Option<usize> {
        self.most(|part| f64::from(part.share.unwrap_or_default()))
    }

    /// The machine it uses most memory of, the first of equals.
    pub fn largest(&self) -> Option<usize> {
        self.most(|part| part.bytes as f64)
    }

    fn most(&self, of: impl Fn(&Part) -> f64) -> Option<usize> {
        let parts = self.machines.iter().enumerate();
        let most = parts.reduce(|most, next| match of(next.1) > of(most.1) {
            true => next,
            false => most,
        });
        most.map(|(at, _)| at)
    }

    /// The command line of the process it is, or that started what it is.
    pub fn command(&self) -> Option<&str> {
        self.list(COMMAND).first().map(String::as_str)
    }

    /// Without that.
    pub fn without_command(mut self) -> Self {
        self.lists.retain(|list| list.label != COMMAND);
        self
    }

    /// All of it as lines of text.
    pub fn text(&self) -> String {
        let mut lines = vec![format!("{} ({})", self.title, self.kind.name())];
        for used in &self.used {
            let of = [&used.value, &used.of];
            let told: Vec<_> = of.into_iter().filter(|text| !text.is_empty()).collect();
            let told: Vec<_> = told.into_iter().map(String::as_str).collect();
            lines.push(format!("{}: {}", used.label, told.join(" ")));
        }
        let facts = self.facts.iter();
        lines.extend(facts.map(|fact| format!("{}: {}", fact.label, fact.value)));
        for list in &self.lists {
            lines.extend(
                list.items
                    .iter()
                    .map(|item| format!("{}: {item}", list.label)),
            );
        }
        lines.join("\n")
    }

    /// Without the programs of the rows in it, which tell theirs themselves.
    pub fn without_programs(&self) -> Self {
        let mut known = self.clone();
        if !known.tree.is_empty() || !known.machines.is_empty() {
            known.lists.retain(|list| list.label != PROGRAMS);
        }
        known
    }

    pub(crate) fn add(&mut self, label: &'static str, value: impl Into<String>) {
        let value = value.into();
        if !value.is_empty() {
            self.facts.push(Fact { label, value });
        }
    }

    /// How long its processes have run.
    pub(crate) fn add_ages(&mut self, ages: impl IntoIterator<Item = Duration>) {
        let ages: Vec<_> = ages.into_iter().collect();
        let told = |age: Option<&Duration>| age.copied().map(format::age).unwrap_or_default();
        let (oldest, newest) = (told(ages.iter().max()), told(ages.iter().min()));
        if ages.len() < 2 {
            return self.add("Running for", oldest);
        }
        self.add("Oldest process", oldest);
        self.add("Newest process", newest);
    }

    pub(crate) fn add_list(
        &mut self,
        label: &'static str,
        of: Items,
        items: impl IntoIterator<Item = String>,
    ) {
        let mut items: Vec<_> = items.into_iter().collect();
        let mut more = items.len().saturating_sub(LISTED);
        // To say that there is one more takes as much space.
        if more == 1 {
            more = 0;
        }
        items.truncate(items.len() - more);
        if !items.is_empty() {
            self.lists.push(List {
                label,
                of,
                items,
                more,
            });
        }
    }
}

const PROGRAMS: &str = "Programs";
const COMMAND: &str = "Command";
/// Items of a list told one by one.
const LISTED: usize = 12;

/// What can be done with the chosen rows: the processes they stand for and what
/// they run.
#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    pub key: RowKey,
    pub label: String,
    /// The rows it stands for.
    pub rows: usize,
    /// Its processes when it was shown, each once.
    pub targets: Vec<Target>,
    /// The one executable its processes run, while it is still on disk.
    pub executable: Option<String>,
    /// The directory it works in or stands for.
    pub folder: Option<String>,
    /// Whether it opens, and whether it is open.
    pub open: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProcessTable {
    pub rows: Vec<ProcessRow>,
    /// The row the tree state selects, once it has one.
    pub selected: Option<usize>,
    /// Every chosen row, the selected one among them.
    pub chosen: Vec<usize>,
    pub details: Details,
    /// The chosen rows'.
    pub subject: Option<Subject>,
    pub groups: usize,
    pub pids: usize,
    /// How many processes were searched.
    pub of: Option<usize>,
}

impl ProcessTable {
    /// The rows `state` shows. The selection is kept on the same process as
    /// rows move, and `state` is updated to match what was drawn.
    pub fn navigable(
        snap: &Snapshot,
        forest: &Forest,
        tiers: &Tiers,
        state: &mut TreeState,
    ) -> Self {
        let sorting = state.sorting.clone();
        let tree = Tree::new(snap, forest, GroupMode::Project).ordered(sorting.order(tiers));
        let groups = tree.visible_groups(None, state.hide_system);
        let rows = tree.rows(&groups, state);
        let shown = present(&tree, &rows, |key| state.expanded.contains(key));
        let outer = outer(&rows);
        Self::of(&tree, &groups, (&rows, &outer), shown, state, snap)
    }

    /// The processes that `query` finds, the best first, regardless of expansion.
    pub fn found(
        snap: &Snapshot,
        forest: &Forest,
        tiers: &Tiers,
        query: &Query,
        state: &mut TreeState,
    ) -> Self {
        let sorting = state.sorting.clone();
        let tree = Tree::new(snap, forest, GroupMode::Project).ordered(sorting.order(tiers));
        let groups = tree.visible_groups(None, state.hide_system);
        let all = tree.expanded_rows(&groups);
        let within = finder::within(all.iter().map(|row| (row.depth, row.label.as_str())));
        let texts = all
            .iter()
            .zip(within)
            .enumerate()
            .filter_map(|(at, (row, within))| {
                let process = row.process?;
                Some((
                    at,
                    Text {
                        within,
                        label: label(row),
                        pid: Some(process.pid),
                        command: Some(process.cmd.clone()),
                    },
                ))
            });
        let mut hits = query.find(texts);
        // What rows are sorted by tells more than how well they match.
        hits.sort_by_key(|hit| {
            let row = &all[hit.at];
            Reverse(tree.order().row(snap, &row.key, &row.totals).amount)
        });
        let outer = outer(&all);
        let outer: Vec<_> = hits.iter().map(|hit| outer[hit.at]).collect();
        let rows: Vec<_> = hits
            .iter()
            .map(|hit| TreeRow {
                depth: 0,
                ..all[hit.at].clone()
            })
            .collect();
        let mut shown = present(&tree, &rows, |_| false);
        for (row, hit) in shown.iter_mut().zip(hits) {
            (row.label, row.marks) = (hit.label, hit.marks);
            // They are one after the other, whatever is in them.
            row.expandable = false;
            row.section = None;
        }
        let mut table = Self::of(&tree, &groups, (&rows, &outer), shown, state, snap);
        table.of = Some(table.pids);
        table
    }

    /// `shown` stand for `rows`, each of which is in the group with its number in
    /// `outer`.
    fn of(
        tree: &Tree<'_, '_>,
        groups: &[TreeGroup<'_>],
        (rows, outer): (&[TreeRow<'_>], &[usize]),
        shown: Vec<ProcessRow>,
        state: &mut TreeState,
        snap: &Snapshot,
    ) -> Self {
        state.apply(state.reconcile(rows));
        let selected = (!rows.is_empty()).then(|| state.selected_index(rows));
        let chosen: Vec<usize> = (0..rows.len())
            .filter(|at| state.is_chosen(&rows[*at].key))
            .collect();
        let of = |at: &[usize]| at.iter().map(|at| &rows[*at]).collect::<Vec<_>>();
        let group = |at: usize| groups.get(outer[at]);
        Self {
            details: match (selected, chosen.len()) {
                (Some(index), 0 | 1) => Details {
                    tree: inside(tree, group(index), &rows[index].key),
                    ..details(&rows[index], snap)
                },
                (Some(_), _) => Details {
                    tree: outermost(rows, &chosen)
                        .into_iter()
                        .flat_map(|at| with(tree, group(at), &rows[at].key))
                        .collect(),
                    ..several(&of(&chosen), snap)
                },
                (None, _) => Details::default(),
            },
            subject: match (selected, chosen.len()) {
                (Some(index), 0 | 1) => {
                    let mut subject = subject(&rows[index], state);
                    if !shown[index].expandable {
                        subject.open = None;
                    }
                    Some(subject)
                }
                (Some(index), _) => Some(subjects(&rows[index].key, &of(&chosen))),
                (None, _) => None,
            },
            chosen,
            rows: shown,
            selected,
            groups: groups.len(),
            pids: groups.iter().map(|group| group.members.len()).sum(),
            of: None,
        }
    }

    /// Every row of the tree, with every branch open.
    pub fn expanded(snap: &Snapshot) -> Self {
        let forest = Forest::new(snap);
        let tree = Tree::new(snap, &forest, GroupMode::Project);
        let groups = tree.groups(None);
        Self {
            rows: present(&tree, &tree.expanded_rows(&groups), |_| true),
            groups: groups.len(),
            pids: snap.procs.len(),
            ..Self::default()
        }
    }
}

/// The number of the top-level row that each row is in.
fn outer(rows: &[TreeRow<'_>]) -> Vec<usize> {
    let mut top = 0;
    rows.iter()
        .map(|row| {
            top += usize::from(row.depth == 0);
            top - 1
        })
        .collect()
}

/// The branches that a row is in, the outermost first.
pub fn branches_over(snap: &Snapshot, forest: &Forest, key: &RowKey) -> Vec<RowKey> {
    let tree = Tree::new(snap, forest, GroupMode::Project);
    let mut over: Vec<RowKey> = Vec::new();
    for row in tree.expanded_rows(&tree.groups(None)) {
        over.truncate(row.depth);
        if &row.key == key {
            return over;
        }
        over.push(row.key);
    }
    Vec::new()
}

/// Those of the chosen rows that are in no other.
fn outermost(rows: &[TreeRow<'_>], chosen: &[usize]) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    for &at in chosen {
        let within = found.last().is_some_and(|&outer| {
            let between = &rows[outer + 1..=at];
            between.iter().all(|row| row.depth > rows[outer].depth)
        });
        if !within {
            found.push(at);
        }
    }
    found
}

/// A row of a group and those in it, all branches open, the row at no depth.
fn with(tree: &Tree<'_, '_>, group: Option<&TreeGroup<'_>>, key: &RowKey) -> Vec<ProcessRow> {
    let Some(group) = group else {
        return Vec::new();
    };
    let rows = tree.expanded_rows(std::slice::from_ref(group));
    let Some(at) = rows.iter().position(|row| &row.key == key) else {
        return Vec::new();
    };
    let depth = rows[at].depth;
    let below = rows[at + 1..].iter().take_while(|row| row.depth > depth);
    let end = at + 1 + below.count();
    let mut found = present(tree, &rows[at..end], |_| true);
    for row in &mut found {
        row.depth -= depth;
        row.section = None;
    }
    found
}

/// The rows in a row of a group, all branches open, the outermost at no depth.
pub(crate) fn inside(
    tree: &Tree<'_, '_>,
    group: Option<&TreeGroup<'_>>,
    key: &RowKey,
) -> Vec<ProcessRow> {
    let mut found = with(tree, group, key);
    found.drain(..found.len().min(1));
    for row in &mut found {
        row.depth -= 1;
    }
    found
}

/// The rows in a group, all branches open, the outermost at no depth.
pub fn inside_of(
    snap: &Snapshot,
    forest: &Forest,
    order: Order<'_>,
    key: &RowKey,
) -> Vec<ProcessRow> {
    let RowKey::Group(group) = key else {
        return Vec::new();
    };
    let tree = Tree::new(snap, forest, GroupMode::Project).ordered(order);
    inside(&tree, tree.group(group).as_ref(), key)
}

/// What is known of the row with `key`, wherever it is in the tree.
pub fn about(snap: &Snapshot, forest: &Forest, key: &RowKey) -> Option<Details> {
    let tree = Tree::new(snap, forest, GroupMode::Project);
    let groups = tree.groups(None);
    let rows = tree.expanded_rows(&groups);
    Some(details(rows.iter().find(|row| &row.key == key)?, snap))
}

/// What can be told of rows, and where one of them leads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Offer {
    /// What can be copied, and what that is called.
    pub copies: Vec<(&'static str, String)>,
    /// The process that started it.
    pub parent: Option<RowKey>,
}

/// What the rows with `keys` offer.
pub fn offer(snap: &Snapshot, forest: &Forest, keys: &[RowKey]) -> Offer {
    let tree = Tree::new(snap, forest, GroupMode::Project);
    let groups = tree.groups(None);
    let all = tree.expanded_rows(&groups);
    let rows: Vec<_> = all.iter().filter(|row| keys.contains(&row.key)).collect();
    let pids = || {
        let pids: BTreeSet<_> = once(&rows).into_iter().map(|p| p.pid).collect();
        let pids: Vec<_> = pids.into_iter().map(|pid| pid.to_string()).collect();
        let label = match pids.len() {
            1 => "Copy PID",
            _ => "Copy PIDs",
        };
        (label, pids.join(" "))
    };
    let row = match rows.as_slice() {
        [] => return Offer::default(),
        [row] => *row,
        several => {
            let names: Vec<_> = several.iter().map(|row| row.label.as_str()).collect();
            return Offer {
                copies: vec![("Copy Names", names.join("\n")), pids()],
                parent: None,
            };
        }
    };
    let subject = subject(row, &TreeState::default());
    let path = row.key.path().map(str::to_owned);
    let name = match &path {
        // Of a path, only all of it is worth copying.
        Some(path) => ("Copy Path", path.clone()),
        None => ("Copy Name", row.label.clone()),
    };
    let first = row.process.or_else(|| first_of(row));
    let command = first.map(|process| process.cmd.clone());
    let container = match &row.key {
        RowKey::Container(id) => Some(id.clone()),
        _ => row
            .process
            .and_then(|process| process.docker_container.clone()),
    };
    let folder = subject.folder.filter(|_| path.is_none());
    let more = [
        ("Copy Command", command),
        (
            "Copy Program Path",
            subject.executable.filter(|_| path.is_none()),
        ),
        ("Copy Folder Path", folder),
        ("Copy Container ID", container),
        ("Copy Details", Some(details(row, snap).text())),
    ];
    let known = more
        .into_iter()
        .filter_map(|(label, text)| Some((label, text.filter(|text| !text.is_empty())?)));
    let parent = row.process.and_then(|process| {
        let parent = snap.procs.iter().find(|other| other.pid == process.ppid)?;
        Some(RowKey::Process(parent.pid, parent.start_time))
    });
    Offer {
        copies: [name, pids()].into_iter().chain(known).collect(),
        parent,
    }
}

/// The branches under `key`, at every depth.
pub fn branches_below(snap: &Snapshot, forest: &Forest, key: &RowKey) -> Vec<RowKey> {
    let tree = Tree::new(snap, forest, GroupMode::Project);
    let rows = tree.expanded_rows(&tree.groups(None));
    let Some(at) = rows.iter().position(|row| &row.key == key) else {
        return Vec::new();
    };
    let depth = rows[at].depth;
    rows[at + 1..]
        .iter()
        .take_while(|row| row.depth > depth)
        .filter(|row| row.process.is_none())
        .map(|row| row.key.clone())
        .collect()
}

pub(crate) fn target(process: &ProcTick) -> Target {
    Target {
        pid: process.pid,
        start: process.start_time,
        name: process.name.clone(),
    }
}

/// The processes of several rows, each once though one row may hold another.
fn subjects(key: &RowKey, rows: &[&TreeRow<'_>]) -> Subject {
    Subject {
        key: key.clone(),
        label: format!("{} rows", rows.len()),
        rows: rows.len(),
        targets: once(rows).into_iter().map(target).collect(),
        executable: None,
        folder: None,
        open: None,
    }
}

/// The processes of `rows`, each once, in their order.
fn once<'s>(rows: &[&TreeRow<'s>]) -> Vec<&'s ProcTick> {
    let mut seen = BTreeSet::new();
    rows.iter()
        .flat_map(|row| row.members.iter().copied())
        .filter(|process| seen.insert((process.pid, process.start_time)))
        .collect()
}

fn subject(row: &TreeRow<'_>, state: &TreeState) -> Subject {
    let only = |paths: BTreeSet<&str>| match paths.len() {
        1 => paths.into_iter().next().map(str::to_owned),
        _ => None,
    };
    let members = || row.members.iter();
    let checkouts = || {
        only(
            members()
                .filter_map(|p| Some(p.project.as_ref()?.checkout.as_str()))
                .collect(),
        )
    };
    Subject {
        key: row.key.clone(),
        label: row.label.clone(),
        rows: 1,
        targets: members().map(|p| target(p)).collect(),
        executable: only(members().filter_map(|p| p.exe.as_deref()).collect())
            .filter(|path| !path.is_empty() && !path.ends_with(" (deleted)")),
        folder: match &row.key {
            RowKey::Process(..) => row.process.and_then(|p| p.cwd.clone()),
            RowKey::Directory(GroupKey::Project { .. }, path) => Some(path.clone()),
            RowKey::Directory(..) | RowKey::Group(GroupKey::Directory { .. }) => {
                process_tree::folder_of(row)
            }
            RowKey::Group(GroupKey::Project { .. }) => checkouts(),
            _ => None,
        },
        open: row
            .process
            .is_none()
            .then(|| state.expanded.contains(&row.key)),
    }
}

fn present(
    tree: &Tree<'_, '_>,
    rows: &[TreeRow<'_>],
    expanded: impl Fn(&RowKey) -> bool,
) -> Vec<ProcessRow> {
    let mut before = None;
    rows.iter()
        .map(|row| {
            let expandable = row.process.is_none();
            let expanded = expandable && expanded(&row.key);
            ProcessRow {
                key: row.key.clone(),
                collapsed_from: row.collapsed_from,
                group: row.group.clone(),
                depth: row.depth,
                icon: match row.icon {
                    FOLDER if expanded => FOLDER_OPEN,
                    icon => icon,
                },
                label: label(row),
                count: row.count,
                pid: row.process.map(|p| p.pid),
                cpu: cpu_span(row.totals.cpu_pct),
                memory: Span::new(
                    format::bytes(row.totals.mem_rss),
                    Tone::memory(row.totals.mem_rss),
                ),
                network: {
                    let total = row.totals.net_rx_rate.unwrap_or(0.0).max(0.0)
                        + row.totals.net_tx_rate.unwrap_or(0.0).max(0.0);
                    rate_span(total)
                },
                disk: {
                    let total =
                        row.totals.io_read_rate.max(0.0) + row.totals.io_write_rate.max(0.0);
                    rate_span(total)
                },
                age: row.totals.age(tree.snap()),
                expandable,
                expanded,
                section: section(tree, row, &mut before),
                marks: Vec::new(),
            }
        })
        .collect()
}

/// The section a row starts, after the top-level row `before`.
fn section(tree: &Tree<'_, '_>, row: &TreeRow<'_>, before: &mut Option<Rank>) -> Option<Section> {
    // Without a CPU share there is nothing to rank by yet, nor where rows are sorted.
    let ranked = tree.order().sort == Sort::Tiers;
    if row.depth > 0 || row.totals.cpu_pct.is_none() || !ranked {
        return None;
    }
    let rank = tree.rank(&row.group, &row.members, &row.totals);
    Section::between(before.replace(rank), rank)
}

/// Separate the optional container name or workload from its short ID.
fn named_container<'a>(row: &'a TreeRow<'_>) -> Option<(&'a str, &'a str)> {
    if matches!(row.key, RowKey::Container(_)) {
        return row.label.rsplit_once(" · ");
    }
    None
}

/// The label toned by the row's CPU, with container IDs, `(deleted)` and
/// `[system]` receding at every CPU level.
pub(crate) fn label(row: &TreeRow<'_>) -> Vec<Span> {
    let tone = Tone::label(row.totals.cpu_pct);
    let mut spans = if let Some((name, id)) = named_container(row) {
        vec![
            Span::new(name.to_owned(), tone),
            Span::new(format!(" · {id}"), Tone::Muted),
        ]
    } else if matches!(row.key, RowKey::Container(_)) {
        vec![Span::new(row.label.clone(), Tone::Muted)]
    } else if let Some((before, after)) = row.label.split_once("(deleted)") {
        vec![
            Span::new(before.to_owned(), tone),
            Span::new("(deleted)", Tone::Muted),
            Span::new(after.to_owned(), tone),
        ]
    } else {
        vec![Span::new(row.label.clone(), tone)]
    };
    spans.retain(|span| !span.text.is_empty());
    if system_only(&row.members) {
        spans.push(Span::new(" [system]", Tone::Muted));
    }
    spans
}

/// What a row is and uses.
pub(crate) fn details(row: &TreeRow<'_>, snap: &Snapshot) -> Details {
    match row.process {
        Some(process) => of_process(row, process, snap),
        None => of_group(row, snap),
    }
}

/// What several rows use together.
pub(crate) fn several(rows: &[&TreeRow<'_>], snap: &Snapshot) -> Details {
    let members = once(rows);
    let mut details = Details {
        title: format!("{} rows", rows.len()),
        kind: Kind::Selected,
        ..Details::default()
    };
    details.add("Processes", members.len().to_string());
    usage(
        &mut details,
        &Totals::of(snap, members.iter().copied()),
        snap,
    );
    details.add_ages(members.iter().filter_map(|process| process.age(snap)));
    details.add_list(
        "Rows",
        Items::Names,
        rows.iter().map(|row| row.label.clone()),
    );
    details
}

/// `15.1%`, or `15%` where that is all.
fn percent(pct: f32) -> String {
    let text = format!("{pct:.1}");
    format!("{}%", text.strip_suffix(".0").unwrap_or(&text))
}

fn usage(details: &mut Details, totals: &Totals, snap: &Snapshot) {
    let load = |pct: f32| match Tone::cpu(pct) {
        Tone::Good => Tone::Primary,
        on => on,
    };
    details.used.push(Used {
        label: "CPU",
        value: totals.cpu_pct.map_or_else(|| "n/a".into(), percent),
        of: match snap.cpu.per_core.len() {
            0 => String::new(),
            1 => "of 1 thread".into(),
            threads => format!("of {threads} threads"),
        },
        tone: totals.cpu_pct.map_or(Tone::Muted, load),
    });
    let total = snap.mem.total_bytes;
    details.used.push(Used {
        label: "Memory",
        value: format::bytes(totals.mem_rss),
        of: match total {
            0 => String::new(),
            total => format!("of {}", format::bytes(total)),
        },
        tone: Tone::Primary,
    });
    let gpu = totals.gpu_pct.filter(|pct| *pct >= 0.5);
    details.add(
        "GPU",
        gpu.map(|pct| format!("{pct:.0}%")).unwrap_or_default(),
    );
    details.add("Download", format::rate(totals.net_rx_rate.unwrap_or(0.)));
    details.add("Upload", format::rate(totals.net_tx_rate.unwrap_or(0.)));
    details.add("Reading", format::rate(totals.io_read_rate));
    details.add("Writing", format::rate(totals.io_write_rate));
}

/// Whether a directory is a checkout, rather than a folder that some are in.
fn is_checkout(row: &TreeRow<'_>, path: &str) -> bool {
    let checkouts = row.members.iter().filter_map(|p| p.project.as_ref());
    checkouts
        .into_iter()
        .any(|project| project.checkout == path)
}

/// The process that started all others of a program, where there is one.
fn first_of<'s>(row: &TreeRow<'s>) -> Option<&'s ProcTick> {
    let program = matches!(
        row.key,
        RowKey::Application(..) | RowKey::Helper(..) | RowKey::Group(GroupKey::Application { .. })
    );
    let pids: BTreeSet<_> = row.members.iter().map(|process| process.pid).collect();
    let mut first = row
        .members
        .iter()
        .filter(|process| !pids.contains(&process.ppid));
    match (program, first.next(), first.next()) {
        (true, Some(first), None) => Some(first),
        _ => None,
    }
}

fn of_group(row: &TreeRow<'_>, snap: &Snapshot) -> Details {
    let home = snap.host.home.as_deref();
    let shown = |path: &str| process_tree::display_path(path, home);
    let mut details = Details {
        title: named_container(row)
            .map_or(row.label.as_str(), |(name, _)| name)
            .to_owned(),
        icon: Some(row.icon),
        kind: match &row.key {
            RowKey::Container(_) => Kind::Container,
            RowKey::Group(GroupKey::Docker) => Kind::Containers,
            RowKey::Group(GroupKey::Project { .. }) => Kind::Repository,
            RowKey::Group(GroupKey::WorkloadProject(_)) => Kind::WorkloadProject,
            RowKey::Group(GroupKey::Workload(_)) => Kind::Workload,
            RowKey::Directory(GroupKey::Project { .. }, path) if is_checkout(row, path) => {
                Kind::Checkout
            }
            RowKey::Directory(..) | RowKey::Group(GroupKey::Directory { .. }) => Kind::Folder,
            _ => Kind::Application,
        },
        key: Some(row.key.clone()),
        ..Details::default()
    };
    details.add("Processes", row.count.to_string());
    usage(&mut details, &row.totals, snap);
    details.add_ages(row.members.iter().filter_map(|process| process.age(snap)));
    let users: BTreeSet<_> = row.members.iter().map(|p| p.user.as_str()).collect();
    let users: Vec<_> = users.into_iter().filter(|user| !user.is_empty()).collect();
    details.add(
        if users.len() == 1 { "User" } else { "Users" },
        users.join(", "),
    );
    if let RowKey::Container(id) = &row.key {
        container_details(&mut details, snap, id);
    }
    if let RowKey::Group(GroupKey::Workload(id)) = &row.key {
        details.add("Run ID", id);
        let locations: BTreeSet<_> = row
            .members
            .iter()
            .filter_map(|p| p.cwd.as_deref().map(shown))
            .collect();
        details.add_list("Working directories", Items::Paths, locations);
    }
    let paths = |of: &dyn Fn(&ProcTick) -> Option<String>| -> BTreeSet<String> {
        row.members.iter().filter_map(|p| of(p)).collect()
    };
    if matches!(row.key, RowKey::Directory(..)) {
        let folder = match &row.key {
            RowKey::Directory(_, path) => shown(path),
            _ => String::new(),
        };
        details.add_list("Folder", Items::Paths, Some(folder));
    }
    if matches!(row.key, RowKey::Group(GroupKey::Project { .. })) {
        let checkouts = paths(&|p| Some(shown(&p.project.as_ref()?.checkout)));
        details.add_list("Checkouts", Items::Paths, checkouts);
    }
    let programs = paths(&|p| Some(shown(p.exe.as_deref()?)));
    details.add_list(PROGRAMS, Items::Paths, programs);
    let command = first_of(row).map(|first| first.cmd.clone());
    let command = command.filter(|command| !command.is_empty());
    details.add_list(COMMAND, Items::Command, command);
    details
}

fn container_details(details: &mut Details, snap: &Snapshot, id: &str) {
    details.add("Container", id);
    if let Some(container) = snap.containers.get(id) {
        if details.kind == Kind::Process {
            details.add("Container name", &container.name);
        }
        details.add("Image", &container.image);
        details.add("Compose project", &container.compose_project);
        details.add("Compose service", &container.compose_service);
    }
}

fn of_process(row: &TreeRow<'_>, process: &ProcTick, snap: &Snapshot) -> Details {
    let home = snap.host.home.as_deref();
    let shown = |path: &str| process_tree::display_path(path, home);
    let parent = snap.procs.iter().find(|parent| {
        process.ppid > 0
            && process.ppid != process.pid
            && parent.pid == process.ppid
            && parent
                .start_time
                .zip(process.start_time)
                .is_none_or(|(parent, child)| parent <= child)
    });
    let mut details = Details {
        title: row.label.clone(),
        icon: Some(row.icon),
        kind: Kind::Process,
        key: Some(row.key.clone()),
        ..Details::default()
    };
    details.add("PID", process.pid.to_string());
    if process.ppid != 0 {
        let label = parent.map_or_else(
            || process.ppid.to_string(),
            |parent| format!("{} ({})", parent.name, parent.pid),
        );
        details.add("Parent", label);
    }
    if let Some(parent) = parent {
        details.add("Parent User", parent.user.as_str());
    }
    let tool = row.owner.filter(|owner| owner.pid != process.pid);
    let tool = tool.map(|owner| format!("{} ({})", process_tree::application(owner).1, owner.pid));
    details.add("Tool", tool.unwrap_or_default());
    details.add("User", process.user.as_str());
    details.add("State", state(process.state));
    usage(&mut details, &row.totals, snap);
    let threads = process.threads.map(|threads| threads.to_string());
    details.add("Threads", threads.unwrap_or_default());
    let bytes = |bytes: Option<u64>| match bytes {
        Some(bytes) if bytes > 0 => format::bytes(bytes),
        _ => String::new(),
    };
    details.add("Peak memory", bytes(process.mem_peak));
    details.add("Swapped", bytes(process.mem_swap));
    details.add("Address space", bytes(Some(process.mem_virt)));
    details.add_ages(process.age(snap));
    let project = process.project.as_ref();
    details.add("Repository", project.map_or("", |project| &project.repo));
    if let Some(id) = &process.docker_container {
        container_details(&mut details, snap, id);
    }
    let line = |text: Option<String>| text.filter(|text| !text.is_empty());
    details.add_list(
        "Folder",
        Items::Paths,
        line(process.cwd.as_deref().map(shown)),
    );
    details.add_list(
        "Program",
        Items::Paths,
        line(process.exe.as_deref().map(shown)),
    );
    details.add_list(COMMAND, Items::Command, line(Some(process.cmd.clone())));
    details
}

/// What a process does, as the system's letter for it tells.
fn state(letter: char) -> String {
    match letter {
        'R' => "Running",
        'S' | 'I' => "Sleeping",
        'D' | 'U' => "Waiting for the system",
        'T' | 't' => "Stopped",
        'Z' => "Ended, not collected",
        letter if letter.is_ascii_graphic() => return letter.to_string(),
        _ => "",
    }
    .into()
}

#[cfg(test)]
mod tests;
