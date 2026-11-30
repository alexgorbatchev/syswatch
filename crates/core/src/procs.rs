//! The process table every frontend draws, as display-ready rows.

use std::collections::BTreeSet;

use crate::collect::{ProcTick, Snapshot};
use crate::format;
use crate::process_tree::rank::Rank;
use crate::process_tree::{
    self, machine_pct, system_only, Forest, GroupKey, GroupMode, Metric, RowKey, Totals, Tree,
    TreeRow, TreeState,
};
use crate::signal::Target;
use crate::tone::Tone;

pub use crate::process_tree::rank::Section;

const FOLDER: char = '\u{f07b}';
const FOLDER_OPEN: char = '\u{f07c}';

/// Text and how prominently to show it.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub tone: Tone,
}

impl Span {
    fn new(text: impl Into<String>, tone: Tone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessRow {
    pub key: RowKey,
    pub group: GroupKey,
    pub depth: usize,
    pub icon: char,
    /// The label, then quieter annotations.
    pub label: Vec<Span>,
    /// Processes in the row. Frontends leave one blank.
    pub count: usize,
    /// Only leaves have a PID.
    pub pid: Option<u32>,
    pub cpu: Span,
    pub memory: Span,
    pub expandable: bool,
    pub expanded: bool,
    /// Set where it ranks apart from the top-level rows before it.
    pub section: Option<Section>,
}

impl ProcessRow {
    /// The whole label as one string.
    pub fn text(&self) -> String {
        self.label.iter().map(|span| span.text.as_str()).collect()
    }

    /// The label's main tone.
    pub fn tone(&self) -> Tone {
        self.label.first().map_or(Tone::Idle, |span| span.tone)
    }
}

/// One thing known about a row.
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    pub label: &'static str,
    pub value: String,
}

/// How much of a resource is used.
#[derive(Debug, Clone, PartialEq)]
pub struct Used {
    pub label: &'static str,
    pub value: String,
    /// All there is of it, where that is known.
    pub of: String,
    /// What part that is, 0..=1.
    pub share: Option<f32>,
    pub tone: Tone,
}

/// A process among the busiest.
#[derive(Debug, Clone, PartialEq)]
pub struct Busy {
    pub name: String,
    pub pid: u32,
    pub cpu: String,
    /// Of what they all use, 0..=1.
    pub share: f32,
}

/// What one of several machines uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub name: String,
    pub cpu: String,
    pub tone: Tone,
    /// Of that machine's CPU, 0..=1.
    pub share: f32,
    pub memory: String,
    pub count: usize,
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
    /// What sort of thing it is.
    pub kind: String,
    pub used: Vec<Used>,
    pub facts: Vec<Fact>,
    pub busiest: Vec<Busy>,
    pub machines: Vec<Part>,
    pub lists: Vec<List>,
}

impl Details {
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

    pub(crate) fn add(&mut self, label: &'static str, value: impl Into<String>) {
        let value = value.into();
        if !value.is_empty() {
            self.facts.push(Fact { label, value });
        }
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

/// Items of a list told one by one.
const LISTED: usize = 12;
/// The busiest processes of a group.
const BUSIEST: usize = 5;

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
    /// Set for a single process.
    pub pid: Option<u32>,
    pub command: Option<String>,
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
}

impl ProcessTable {
    /// The rows `state` shows. The selection is kept on the same process as
    /// rows move, and `state` is updated to match what was drawn.
    pub fn navigable(snap: &Snapshot, forest: &Forest, state: &mut TreeState) -> Self {
        let tree = Tree::new(snap, forest, GroupMode::Project, Metric::Cpu);
        let groups = tree.groups(None);
        let rows = tree.rows(&groups, state);
        state.apply(state.reconcile(&rows));
        let selected = (!rows.is_empty()).then(|| state.selected_index(&rows));
        let chosen: Vec<usize> = (0..rows.len())
            .filter(|at| state.is_chosen(&rows[*at].key))
            .collect();
        let of = |at: &[usize]| at.iter().map(|at| &rows[*at]).collect::<Vec<_>>();
        Self {
            details: match (selected, chosen.len()) {
                (Some(index), 0 | 1) => details(&rows[index], snap),
                (Some(_), _) => several(&of(&chosen), snap),
                (None, _) => Details::default(),
            },
            subject: match (selected, chosen.len()) {
                (Some(index), 0 | 1) => Some(subject(&rows[index], state)),
                (Some(index), _) => Some(subjects(&rows[index].key, &of(&chosen))),
                (None, _) => None,
            },
            chosen,
            rows: present(&rows, |key| state.expanded.contains(key)),
            selected,
            groups: groups.len(),
            pids: snap.procs.len(),
        }
    }

    /// Every row of the tree, with every branch open.
    pub fn expanded(snap: &Snapshot) -> Self {
        let forest = Forest::new(snap);
        let tree = Tree::new(snap, &forest, GroupMode::Project, Metric::Cpu);
        let groups = tree.groups(None);
        Self {
            rows: present(&tree.expanded_rows(&groups), |_| true),
            groups: groups.len(),
            pids: snap.procs.len(),
            ..Self::default()
        }
    }
}

/// The branches under `key`, at every depth.
pub fn branches_below(snap: &Snapshot, forest: &Forest, key: &RowKey) -> Vec<RowKey> {
    let tree = Tree::new(snap, forest, GroupMode::Project, Metric::Cpu);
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
        pid: None,
        command: None,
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
        pid: row.process.map(|p| p.pid),
        command: row
            .process
            .map(|p| p.cmd.clone())
            .filter(|command| !command.is_empty()),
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

fn present(rows: &[TreeRow<'_>], expanded: impl Fn(&RowKey) -> bool) -> Vec<ProcessRow> {
    let mut before = None;
    rows.iter()
        .map(|row| {
            let expandable = row.process.is_none();
            let expanded = expandable && expanded(&row.key);
            ProcessRow {
                key: row.key.clone(),
                group: row.group.clone(),
                depth: row.depth,
                icon: match row.icon {
                    FOLDER if expanded => FOLDER_OPEN,
                    icon => icon,
                },
                label: label(row),
                count: row.count,
                pid: row.process.map(|p| p.pid),
                cpu: row
                    .totals
                    .cpu_pct
                    .map_or(Span::new("n/a", Tone::Muted), |pct| {
                        Span::new(format!("{pct:.0}%"), Tone::cpu(pct))
                    }),
                memory: Span::new(
                    format::bytes(row.totals.mem_rss),
                    Tone::memory(row.totals.mem_rss),
                ),
                expandable,
                expanded,
                section: section(row, &mut before),
            }
        })
        .collect()
}

/// The section a row starts, after the top-level row `before`.
fn section(row: &TreeRow<'_>, before: &mut Option<Rank>) -> Option<Section> {
    // Without a CPU share there is nothing to rank by yet.
    if row.depth > 0 || row.totals.cpu_pct.is_none() {
        return None;
    }
    let rank = Rank::by_cpu(&row.group, &row.members, &row.totals);
    Section::between(before.replace(rank), rank)
}

/// The label toned by the row's CPU, with container IDs, `(deleted)` and
/// `[system]` receding at every CPU level.
pub(crate) fn label(row: &TreeRow<'_>) -> Vec<Span> {
    let tone = Tone::label(row.totals.cpu_pct);
    let quiet = |text: &str| Span::new(text, Tone::Muted);
    let mut spans =
        if let (RowKey::Container(_), Some((kind, id))) = (&row.key, row.label.split_once(' ')) {
            vec![Span::new(format!("{kind} "), tone), quiet(id)]
        } else if let Some((before, after)) = row.label.split_once("(deleted)") {
            vec![
                Span::new(before, tone),
                quiet("(deleted)"),
                Span::new(after, tone),
            ]
        } else {
            vec![Span::new(row.label.as_str(), tone)]
        };
    spans.retain(|span| !span.text.is_empty());
    if system_only(&row.members) {
        spans.push(quiet(" [system]"));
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
        kind: "Selected".into(),
        ..Details::default()
    };
    details.add("Processes", members.len().to_string());
    usage(
        &mut details,
        &Totals::of(snap, members.iter().copied()),
        snap,
    );
    details.add_list(
        "Rows",
        Items::Names,
        rows.iter().map(|row| row.label.clone()),
    );
    busiest(&mut details, &members, snap);
    details
}

/// `15.1%`, or `15%` where that is all.
fn percent(pct: f32) -> String {
    let text = format!("{pct:.1}");
    format!("{}%", text.strip_suffix(".0").unwrap_or(&text))
}

fn usage(details: &mut Details, totals: &Totals, snap: &Snapshot) {
    let rate = |rate: f64| match rate >= 1. {
        true => format!("{}/s", format::bytes(rate as u64)),
        false => String::new(),
    };
    let load = |pct: f32| match Tone::cpu(pct) {
        Tone::Good => Tone::Primary,
        on => on,
    };
    details.used.extend(totals.cpu_pct.map(|pct| Used {
        label: "CPU",
        value: percent(pct),
        of: match snap.cpu.per_core.len() {
            1 => "of 1 thread".into(),
            threads => format!("of {threads} threads"),
        },
        share: Some((pct / 100.).clamp(0., 1.)),
        tone: load(pct),
    }));
    let total = snap.mem.total_bytes;
    details.used.push(Used {
        label: "Memory",
        value: format::bytes(totals.mem_rss),
        of: match total {
            0 => String::new(),
            total => format!("of {}", format::bytes(total)),
        },
        share: (total > 0).then(|| (totals.mem_rss as f64 / total as f64).min(1.) as f32),
        tone: Tone::Primary,
    });
    let gpu = totals.gpu_pct.filter(|pct| *pct >= 0.5);
    details.used.extend(gpu.map(|pct| Used {
        label: "GPU",
        value: format!("{pct:.0}%"),
        of: String::new(),
        share: Some((pct / 100.).clamp(0., 1.)),
        tone: load(pct),
    }));
    details.add("Reading", rate(totals.io_read_rate));
    details.add("Writing", rate(totals.io_write_rate));
}

fn busiest(details: &mut Details, members: &[&ProcTick], snap: &Snapshot) {
    let mut busy: Vec<_> = members
        .iter()
        .filter_map(|p| Some((machine_pct(snap, p.cpu_pct)?, p)))
        .filter(|(pct, _)| *pct >= 0.05)
        .collect();
    busy.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    let all: f32 = busy.iter().map(|(pct, _)| pct).sum();
    let told = busy.iter().take(BUSIEST).map(|(pct, process)| Busy {
        name: process.name.clone(),
        pid: process.pid,
        cpu: percent(*pct),
        share: pct / all,
    });
    details.busiest.extend(told);
}

fn of_group(row: &TreeRow<'_>, snap: &Snapshot) -> Details {
    let home = snap.host.home.as_deref();
    let shown = |path: &str| process_tree::display_path(path, home);
    let mut details = Details {
        title: row.label.clone(),
        icon: Some(row.icon),
        kind: match &row.key {
            RowKey::Container(_) => "Container",
            RowKey::Group(GroupKey::Docker) => "Containers",
            RowKey::Group(GroupKey::Project { .. }) => "Repository",
            RowKey::Directory(GroupKey::Project { .. }, _) => "Checkout",
            RowKey::Directory(..) | RowKey::Group(GroupKey::Directory { .. }) => "Folder",
            _ => "Application",
        }
        .into(),
        ..Details::default()
    };
    details.add("Processes", row.count.to_string());
    usage(&mut details, &row.totals, snap);
    let users: BTreeSet<_> = row.members.iter().map(|p| p.user.as_str()).collect();
    let users: Vec<_> = users.into_iter().filter(|user| !user.is_empty()).collect();
    details.add(
        if users.len() == 1 { "User" } else { "Users" },
        users.join(", "),
    );
    if let RowKey::Container(id) = &row.key {
        details.add("Container", id.as_str());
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
    busiest(&mut details, &row.members, snap);
    let programs = paths(&|p| Some(shown(p.exe.as_deref()?)));
    details.add_list("Programs", Items::Paths, programs);
    details
}

fn of_process(row: &TreeRow<'_>, process: &ProcTick, snap: &Snapshot) -> Details {
    let home = snap.host.home.as_deref();
    let shown = |path: &str| process_tree::display_path(path, home);
    let named = |pid: u32| {
        let found = snap.procs.iter().find(|p| p.pid == pid)?;
        Some(format!("{} ({pid})", found.name))
    };
    let mut details = Details {
        title: row.label.clone(),
        icon: Some(row.icon),
        kind: "Process".into(),
        ..Details::default()
    };
    details.add("PID", process.pid.to_string());
    let parent = named(process.ppid).unwrap_or_else(|| process.ppid.to_string());
    details.add(
        "Parent",
        if process.ppid == 0 {
            String::new()
        } else {
            parent
        },
    );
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
    let age = process
        .start_time
        .and_then(|start| snap.t.duration_since(start).ok());
    details.add("Running for", age.map(format::age).unwrap_or_default());
    let project = process.project.as_ref();
    details.add("Repository", project.map_or("", |project| &project.repo));
    details.add(
        "Container",
        process.docker_container.as_deref().unwrap_or_default(),
    );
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
    details.add_list("Command", Items::Command, line(Some(process.cmd.clone())));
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
