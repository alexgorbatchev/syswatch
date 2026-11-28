//! The process table every frontend draws: Dense's tree as display-ready rows.

use std::collections::BTreeSet;

use crate::collect::Snapshot;
use crate::format;
use crate::process_tree::{
    self, system_only, Forest, GroupKey, GroupMode, Metric, RowKey, Tree, TreeRow, TreeState,
};
use crate::tone::Tone;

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
    /// Branch lines drawn before the icon.
    pub guide: String,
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
}

impl ProcessRow {
    /// The whole label as one string.
    pub fn text(&self) -> String {
        self.label.iter().map(|span| span.text.as_str()).collect()
    }

    /// The label's main tone.
    pub fn tone(&self) -> Tone {
        self.label.first().map_or(Tone::Muted, |span| span.tone)
    }
}

/// What the selected row is made of.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    pub summary: String,
    pub context: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProcessTable {
    pub rows: Vec<ProcessRow>,
    /// The row the tree state selects, once it has one.
    pub selected: Option<usize>,
    pub details: Details,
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
        Self {
            details: selected.map_or_else(Details::default, |index| details(&rows[index])),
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

fn present(rows: &[TreeRow<'_>], expanded: impl Fn(&RowKey) -> bool) -> Vec<ProcessRow> {
    let depths: Vec<usize> = rows.iter().map(|row| row.depth).collect();
    rows.iter()
        .zip(guides(&depths))
        .map(|(row, guide)| {
            let expandable = row.process.is_none();
            let expanded = expandable && expanded(&row.key);
            ProcessRow {
                key: row.key.clone(),
                group: row.group.clone(),
                depth: row.depth,
                guide: if expandable {
                    guide
                } else {
                    guide.replace('─', "")
                },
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
            }
        })
        .collect()
}

/// The label toned by the row's CPU, with container IDs, `(deleted)` and
/// `[system]` receding at every CPU level.
fn label(row: &TreeRow<'_>) -> Vec<Span> {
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

/// Branch lines for rows at these depths, in display order.
fn guides(depths: &[usize]) -> Vec<String> {
    // The next row at the same or a shallower depth decides whether a branch
    // has another sibling. Descendants do not affect that.
    let mut pending: Vec<usize> = Vec::new();
    let mut last = vec![true; depths.len()];
    for (index, &depth) in depths.iter().enumerate().rev() {
        while pending.last().is_some_and(|&next| next > depth) {
            pending.pop();
        }
        last[index] = pending.last() != Some(&depth);
        pending.push(depth);
    }
    let mut ancestors: Vec<bool> = Vec::new();
    depths
        .iter()
        .zip(last)
        .map(|(&depth, last)| {
            ancestors.truncate(depth);
            let mut guide = String::new();
            if depth > 0 {
                for &ended in ancestors.iter().skip(1) {
                    guide.push_str(if ended { "   " } else { "│  " });
                }
                guide.push_str(if last { "╰─ " } else { "├─ " });
            }
            ancestors.push(last);
            guide
        })
        .collect()
}

fn details(row: &TreeRow<'_>) -> Details {
    let container = match &row.key {
        RowKey::Container(id) => Some(id.as_str()),
        _ => row.process.and_then(|p| p.docker_container.as_deref()),
    }
    .map(|id| format!("container {id} · "))
    .unwrap_or_default();
    let Some(process) = row.process else {
        let owners: BTreeSet<&str> = row
            .members
            .iter()
            .map(|p| if p.user.is_empty() { "?" } else { &p.user })
            .collect();
        let paths: BTreeSet<String> = row
            .members
            .iter()
            .filter_map(|p| p.exe.as_deref())
            .map(process_tree::display_path)
            .collect();
        return Details {
            summary: format!(
                "{} · {} processes · owners {}",
                row.label,
                row.count,
                join(owners)
            ),
            context: format!("{container}executables {}", join(paths)),
        };
    };
    let owner = row
        .owner
        .filter(|owner| owner.pid != process.pid)
        .map(|owner| {
            format!(
                " · tool {} ({})",
                process_tree::application(owner).1,
                owner.pid
            )
        })
        .unwrap_or_default();
    Details {
        summary: format!(
            "{} · pid {} · ppid {} · user {} · {} threads · state {} · virt {}",
            row.label,
            process.pid,
            process.ppid,
            process.user,
            process
                .threads
                .map_or_else(|| "·".into(), |threads| threads.to_string()),
            process.state,
            format::bytes(process.mem_virt)
        ),
        context: format!(
            "{container}cwd {}{owner} · {}",
            process
                .cwd
                .as_deref()
                .map_or_else(|| "·".into(), process_tree::display_path),
            format::command(&process.cmd)
        ),
    }
}

fn join<T: AsRef<str>>(values: impl IntoIterator<Item = T>) -> String {
    let mut out = String::new();
    for value in values {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(value.as_ref());
    }
    if out.is_empty() {
        out.push('·');
    }
    out
}

#[cfg(test)]
mod tests;
