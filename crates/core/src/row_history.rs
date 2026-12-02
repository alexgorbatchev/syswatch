//! What each row of the process tree used over time.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::collect::Snapshot;
use crate::process_activity::ActivityKey;
use crate::process_tree::{machine_pct, Forest, GroupKey, GroupMode, RowKey, Tree};

/// What a row used at one look at the processes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Use {
    /// Of the whole machine, in percent.
    pub cpu: f32,
    /// Resident memory in bytes.
    pub memory: u64,
    /// Network download and upload rates, bytes/sec.
    pub net_down: f32,
    pub net_up: f32,
    /// Disk read and write rates, bytes/sec.
    pub disk_read: f32,
    pub disk_write: f32,
}

impl Use {
    /// An even part of it.
    pub fn over(self, parts: u32) -> Self {
        let parts = parts.max(1);
        let divisor = parts as f32;
        Self {
            cpu: self.cpu / divisor,
            memory: self.memory / u64::from(parts),
            net_down: self.net_down / divisor,
            net_up: self.net_up / divisor,
            disk_read: self.disk_read / divisor,
            disk_write: self.disk_write / divisor,
        }
    }

    pub fn net_total(self) -> f64 {
        f64::from(self.net_down) + f64::from(self.net_up)
    }

    pub fn disk_total(self) -> f64 {
        f64::from(self.disk_read) + f64::from(self.disk_write)
    }
}

/// What every row of the tree used at one look at the processes, open or not.
/// Rows are known by a number made of their key, which takes far less than it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowTotals(HashMap<u64, Use>);

fn number(key: &RowKey) -> u64 {
    if let RowKey::Group(key) = key {
        return group_number(key);
    }
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

/// The number of the row that a group is.
fn group_number(key: &GroupKey) -> u64 {
    let mut hasher = DefaultHasher::new();
    ("group", key).hash(&mut hasher);
    hasher.finish()
}

impl RowTotals {
    pub fn of(snap: &Snapshot, forest: &Forest) -> Self {
        Rows::default().totals(snap, forest)
    }

    /// Nothing where there was no such row.
    pub fn get(&self, key: &RowKey) -> Use {
        self.get_number(number(key))
    }

    /// What a row is known by here.
    pub(crate) fn number(key: &RowKey) -> u64 {
        number(key)
    }

    /// What the row of a group is known by here.
    pub(crate) fn group_number(key: &GroupKey) -> u64 {
        group_number(key)
    }

    pub(crate) fn get_number(&self, number: u64) -> Use {
        self.find_number(number).unwrap_or_default()
    }

    pub(crate) fn find_number(&self, number: u64) -> Option<Use> {
        self.0.get(&number).copied()
    }

    /// Each row's number and what it used.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u64, Use)> + '_ {
        self.0.iter().map(|(number, used)| (*number, *used))
    }

    /// An even part of it.
    pub(crate) fn over(mut self, parts: u32) -> Self {
        for used in self.0.values_mut() {
            *used = used.over(parts);
        }
        self
    }

    /// Put another look together with it.
    pub(crate) fn add(&mut self, other: &Self) {
        for (number, used) in other.iter() {
            let sum = self.0.entry(number).or_default();
            sum.cpu += used.cpu;
            sum.memory += used.memory;
            sum.net_down += used.net_down;
            sum.net_up += used.net_up;
            sum.disk_read += used.disk_read;
            sum.disk_write += used.disk_write;
        }
    }
}

impl FromIterator<(u64, Use)> for RowTotals {
    fn from_iter<T: IntoIterator<Item = (u64, Use)>>(rows: T) -> Self {
        Self(rows.into_iter().collect())
    }
}

/// Which processes each row stands for. Building the tree takes long, so it is
/// built again only of groups whose processes are others than before.
#[derive(Clone, Default)]
pub(crate) struct Rows(HashMap<u64, Group>);

#[derive(Clone)]
struct Group {
    /// What its processes are.
    print: u64,
    /// Each row's number and the PIDs it stands for.
    rows: Vec<(u64, Box<[u32]>)>,
    /// The branch a singleton stands for while it is shown as a process.
    collapsed: Vec<(ActivityKey, u32)>,
    /// Whether it was there at the last look.
    met: bool,
}

impl Rows {
    pub fn count(&self, pids: &HashSet<u32>, mut on_row: impl FnMut(ActivityKey, usize)) {
        if pids.is_empty() {
            return;
        }
        for group in self.0.values() {
            for (number, members) in &group.rows {
                let count = members.iter().filter(|pid| pids.contains(pid)).count();
                if count > 0 {
                    on_row(ActivityKey::numbered(*number), count);
                }
            }
            for &(key, pid) in &group.collapsed {
                if pids.contains(&pid) {
                    on_row(key, 1);
                }
            }
        }
    }

    pub fn totals(&mut self, snap: &Snapshot, forest: &Forest) -> RowTotals {
        for group in self.0.values_mut() {
            group.met = false;
        }
        let mut others = Vec::new();
        for (key, print, members) in forest.projects(snap) {
            let number = group_number(key);
            match self.0.get_mut(&number) {
                Some(group) if group.print == print => group.met = true,
                _ => others.push((number, print, key, members)),
            }
        }
        self.0.retain(|_, group| group.met);
        if !others.is_empty() {
            let tree = Tree::new(snap, forest, GroupMode::Project);
            for (number, print, key, members) in others {
                let Some(group) = tree.group(key) else {
                    continue;
                };
                let pids = members.iter().map(|&at| snap.procs[at].pid).collect();
                // A group of one process is shown as that process, and as a group
                // again once there is another.
                let whole = number;
                let mut rows = vec![(whole, pids)];
                let below = tree.expanded_rows(std::slice::from_ref(&group));
                rows.extend(below.iter().filter_map(|row| {
                    let number = self::number(&row.key);
                    let pids = || row.members.iter().map(|process| process.pid).collect();
                    (number != whole).then(|| (number, pids()))
                }));
                let collapsed = below
                    .iter()
                    .filter(|row| row.depth > 0)
                    .filter_map(|row| Some((row.collapsed_from?, row.process?.pid)))
                    .collect();
                let met = true;
                self.0.insert(
                    number,
                    Group {
                        print,
                        rows,
                        collapsed,
                        met,
                    },
                );
            }
        }
        let used: HashMap<u32, Use> = snap
            .procs
            .iter()
            .map(|process| {
                let used = Use {
                    cpu: machine_pct(snap, process.cpu_pct.max(0.)).unwrap_or(0.),
                    memory: process.mem_rss,
                    net_down: process.net_rx_rate.unwrap_or(0.).max(0.) as f32,
                    net_up: process.net_tx_rate.unwrap_or(0.).max(0.) as f32,
                    disk_read: process.io_read_rate.max(0.) as f32,
                    disk_write: process.io_write_rate.max(0.) as f32,
                };
                (process.pid, used)
            })
            .collect();
        let rows = || self.0.values().flat_map(|group| &group.rows);
        let mut totals = HashMap::with_capacity(rows().count());
        for (number, pids) in rows() {
            let mut all = Use::default();
            for used in pids.iter().filter_map(|pid| used.get(pid)) {
                all.cpu += used.cpu;
                all.memory += used.memory;
                all.net_down += used.net_down;
                all.net_up += used.net_up;
                all.disk_read += used.disk_read;
                all.disk_write += used.disk_write;
            }
            totals.insert(*number, all);
        }
        RowTotals(totals)
    }
}

/// Tells a look at the processes from the one before by what they use.
pub fn look(snap: &Snapshot) -> u64 {
    let mut hasher = DefaultHasher::new();
    // What shares are of.
    snap.cpu.per_core.len().hash(&mut hasher);
    for process in &snap.procs {
        process.pid.hash(&mut hasher);
        process.start_time.hash(&mut hasher);
        process.cpu_pct.to_bits().hash(&mut hasher);
        process.mem_rss.hash(&mut hasher);
        process.io_read_rate.to_bits().hash(&mut hasher);
        process.io_write_rate.to_bits().hash(&mut hasher);
        process.net_rx_rate.map(f64::to_bits).hash(&mut hasher);
        process.net_tx_rate.map(f64::to_bits).hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::ProcTick;
    use crate::procs::ProcessTable;

    fn snap() -> Snapshot {
        let process = |pid, ppid, name: &str, cpu| ProcTick {
            pid,
            ppid,
            name: name.into(),
            exe: Some(format!("/usr/bin/{name}")),
            cwd: Some("/work".into()),
            cpu_pct: cpu,
            mem_rss: 100,
            ..ProcTick::default()
        };
        let mut snap = Snapshot {
            procs: vec![
                process(1, 0, "zed", 40.),
                process(2, 1, "helper", 20.),
                process(3, 1, "helper", 20.),
            ],
            ..Snapshot::default()
        };
        snap.cpu.per_core = vec![0.; 4];
        snap
    }

    #[test]
    fn every_row_has_what_it_used() {
        let snap = snap();
        let totals = RowTotals::of(&snap, &Forest::new(&snap));
        let rows = ProcessTable::expanded(&snap).rows;
        assert!(rows.len() >= 5, "{rows:?}");
        for row in &rows {
            let used = totals.get(&row.key);
            assert_eq!(used.memory, 100 * row.count as u64, "{}", row.text());
            assert_eq!(format!("{:.0}%", used.cpu), row.cpu.text);
        }
        assert_eq!(
            totals.get(&RowKey::Process(9, None)),
            Use::default(),
            "there is no such row"
        );
    }

    #[test]
    fn a_group_keeps_its_history_when_it_shrinks_to_one_process() {
        let mut one = snap();
        one.procs.truncate(1);
        one.procs[0].cwd = None;
        let rows = ProcessTable::expanded(&one).rows;
        assert!(matches!(rows[0].key, RowKey::Process(..)));
        let totals = RowTotals::of(&one, &Forest::new(&one));
        let group = RowKey::Group(rows[0].group.clone());
        assert_eq!(totals.get(&group), totals.get(&rows[0].key));
        assert_eq!(totals.get(&group).cpu, 10.);
    }

    #[test]
    fn only_groups_that_changed_are_looked_into_again() {
        let mut rows = Rows::default();
        let mut snap = snap();
        for (pid, folder) in [(10, "/other"), (11, "/third")] {
            snap.procs.push(ProcTick {
                pid,
                cwd: Some(folder.into()),
                ..snap.procs[0].clone()
            });
        }
        let made = |rows: &Rows| {
            let mut made: Vec<_> = rows.0.values().map(|group| group.rows.as_ptr()).collect();
            made.sort_unstable();
            made
        };
        rows.totals(&snap, &Forest::new(&snap));
        let first = made(&rows);
        assert_eq!(first.len(), 3);
        // They use more, and are the same.
        snap.procs[1].cpu_pct = 80.;
        let totals = rows.totals(&snap, &Forest::new(&snap));
        assert_eq!(totals, RowTotals::of(&snap, &Forest::new(&snap)));
        assert_eq!(made(&rows), first);
        // Another process in one group, and one group fewer.
        snap.procs[1].pid = 99;
        snap.procs.pop();
        let totals = rows.totals(&snap, &Forest::new(&snap));
        assert_eq!(totals, RowTotals::of(&snap, &Forest::new(&snap)));
        let last = made(&rows);
        assert_eq!(last.len(), 2);
        assert!(last.iter().any(|group| first.contains(group)));
        assert_eq!(totals.get(&RowKey::Process(2, None)), Use::default());
        assert_eq!(totals.get(&RowKey::Process(99, None)).memory, 100);
    }

    #[test]
    fn looks_are_put_together_by_row() {
        let (first, mut later) = (snap(), snap());
        later.procs.truncate(1);
        later.procs[0].cpu_pct = 80.;
        let of = |snap: &Snapshot| RowTotals::of(snap, &Forest::new(snap));
        let mut both = of(&first);
        both.add(&of(&later));
        let used = |pid| both.get(&RowKey::Process(pid, None)).over(2);
        assert_eq!(
            used(1),
            Use {
                cpu: 15.,
                memory: 100,
                ..Use::default()
            }
        );
        assert_eq!(
            used(2),
            Use {
                cpu: 2.5,
                memory: 50,
                ..Use::default()
            },
            "it was there half the time"
        );
    }

    #[test]
    fn looks_differ_by_what_is_used() {
        let (first, mut later) = (snap(), snap());
        later.t += std::time::Duration::from_secs(1);
        assert_eq!(look(&first), look(&later));
        later.procs[1].mem_rss += 1;
        assert_ne!(look(&first), look(&later));
    }
}
