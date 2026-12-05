use std::collections::HashMap;
use std::time::SystemTime;

use syswatch_core::collect::Snapshot;
use syswatch_core::config::Settings;
use syswatch_core::finder::Query;
use syswatch_core::history::History;
use syswatch_core::order::Sort;
use syswatch_core::process_tree::{ForestCache, RowKey, TreeState};
use syswatch_core::procs::{branches_over, ProcessTable};
use syswatch_core::recording::Recording;
use syswatch_core::tiers::Tiers;

#[derive(PartialEq)]
pub struct Rows {
    pub table: ProcessTable,
    pub guides: Vec<Vec<bool>>,
    pub indices: HashMap<RowKey, usize>,
}

/// At each indent, whether the branch continues below the current row.
pub fn guide_paths(depths: impl DoubleEndedIterator<Item = usize>) -> Vec<Vec<bool>> {
    let mut later = Vec::new();
    let mut paths = Vec::new();
    for depth in depths.rev() {
        later.resize(depth + 1, false);
        paths.push(later[1..].to_vec());
        later[depth] = true;
    }
    paths.reverse();
    paths
}

pub struct Monitor {
    pub terminations: syswatch_core::signal::termination::Terminations,
    pub remote_attempts: std::collections::VecDeque<syswatch_core::signal::termination::Attempt>,
    latest: Option<Snapshot>,
    past: Option<(Snapshot, History, Tiers)>,
    history: History,
    recording: Recording,
    forests: ForestCache,
    tree: TreeState,
    held: Option<(Sort, syswatch_core::order::Held)>,
    search_tree: TreeState,
}

impl Monitor {
    pub fn new(settings: &Settings) -> Self {
        let mut history = History::default();
        history.set_range(settings.history);
        let mut tree = TreeState::default();
        tree.sorting.sort = settings.sort;
        tree.hide_system = true;
        Self {
            terminations: Default::default(),
            remote_attempts: Default::default(),
            latest: None,
            past: None,
            history,
            recording: Recording::new(settings.history),
            forests: ForestCache::default(),
            held: None,
            search_tree: tree.clone(),
            tree,
        }
    }

    pub fn push(&mut self, snap: Snapshot) {
        let forest = self.forests.get(&snap);
        self.terminations.observe(&snap, std::time::Instant::now());
        self.terminations.group(&snap, &forest);
        self.history.push_with(&snap, &forest);
        self.recording.push(&snap);
        self.latest = Some(snap);
    }

    pub fn mark_termination(
        &mut self,
        targets: &[syswatch_core::signal::Target],
    ) -> syswatch_core::signal::termination::Attempt {
        let attempt = self.terminations.begin(targets);
        if let Some(snapshot) = &self.latest {
            self.terminations
                .group(snapshot, &self.forests.get(snapshot));
        }
        attempt
    }

    pub fn set_history(&mut self, settings: syswatch_core::config::HistorySettings) {
        self.history.set_range(settings);
        self.recording.set(settings);
        self.live();
    }

    pub fn history_estimate(&self) -> String {
        let settings = self.recording.settings();
        if settings.keep_secs == 0 {
            return "Snapshot history is off. Live charts stay available.".into();
        }
        self.recording
            .estimate(settings)
            .map(|bytes| {
                format!(
                    "Estimated RAM: ~{:.1} MiB ({})",
                    bytes as f64 / 1048576.,
                    self.host()
                        .map(|s| s.host.hostname.as_str())
                        .unwrap_or("this computer")
                )
            })
            .unwrap_or_default()
    }

    pub fn host(&self) -> Option<&syswatch_core::collect::Snapshot> {
        self.latest.as_ref()
    }

    pub fn self_usage(&self, synthetic: bool) -> Option<syswatch_core::panels::SelfUse> {
        let snap = self.host()?;
        let pid = if synthetic {
            crate::demo::self_pid(snap)?
        } else {
            std::process::id()
        };
        syswatch_core::panels::SelfUse::of(snap, &self.forests.get(snap), pid)
    }

    pub fn machine(
        &self,
    ) -> Option<(
        &Snapshot,
        std::rc::Rc<syswatch_core::process_tree::Forest>,
        &Tiers,
    )> {
        let (snap, history) = self.shown()?;
        let tiers = self
            .past
            .as_ref()
            .map(|(_, _, tiers)| tiers)
            .unwrap_or_else(|| {
                self.held()
                    .map_or_else(|| history.tiers().as_ref(), |h| h.tiers.as_ref())
            });
        Some((snap, self.forests.get(snap), tiers))
    }

    pub fn shown(&self) -> Option<(&Snapshot, &History)> {
        if let Some((snap, history, _)) = &self.past {
            return Some((snap, history));
        }
        Some((self.latest.as_ref()?, &self.history))
    }

    pub fn look(&mut self, at: SystemTime) {
        let Some(at) = self.recording.nearest(at) else {
            return;
        };
        let Some(snap) = self.recording.at(at) else {
            return;
        };
        let history = match self.past.take() {
            Some((_, history, _)) if history.newest() >= Some(at) => history,
            _ => self.history.clone(),
        };
        let tiers = history.tiers_at(at, snap.mem.total_bytes);
        self.past = Some((snap, history, tiers));
    }

    fn time_range(&self) -> Option<(SystemTime, SystemTime)> {
        let end = self.recording.nearest(self.latest.as_ref()?.t)?;
        Some((self.recording.step(end, isize::MIN)?, end))
    }

    pub fn history_position(&self) -> f64 {
        self.time_range()
            .and_then(|(start, end)| {
                let span = end.duration_since(start).ok()?.as_secs_f64();
                let shown = self.shown()?.0.t.duration_since(start).ok()?.as_secs_f64();
                (span > 0.).then(|| (shown / span).clamp(0., 1.))
            })
            .unwrap_or(1.)
    }

    pub fn seek(&mut self, position: f64) {
        if let Some((start, end)) = self.time_range() {
            if let Ok(span) = end.duration_since(start) {
                let target = start + span.mul_f64(position.clamp(0., 1.));
                self.look(target);
            }
        }
    }

    pub fn step(&mut self, by: isize) {
        if self.past.is_none() && by > 0 {
            return;
        }
        let Some((snap, _)) = self.shown() else {
            return;
        };
        if let Some(at) = self.recording.step(snap.t, by) {
            self.look(at);
        }
    }

    pub fn is_historical(&self) -> bool {
        self.past.is_some()
    }

    pub fn live(&mut self) {
        self.past = None;
    }

    pub fn table(&mut self, query: &str) -> Option<Rows> {
        self.tree.sorting.held = self.held().and_then(|h| h.used.clone());
        self.search_tree.sorting.held = self.tree.sorting.held.clone();
        let (snap, tiers) = match &self.past {
            Some((snap, _, tiers)) => (snap, tiers),
            None => (
                self.latest.as_ref()?,
                self.held
                    .as_ref()
                    .map_or_else(|| self.history.tiers().as_ref(), |(_, h)| h.tiers.as_ref()),
            ),
        };
        let forest = self.forests.get(snap);
        let table = match Query::new(query) {
            Some(query) => ProcessTable::found(snap, &forest, tiers, &query, &mut self.search_tree),
            None => ProcessTable::navigable(snap, &forest, tiers, &mut self.tree),
        };
        let indices = table
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.key.clone(), index))
            .collect();
        let guides = guide_paths(table.rows.iter().map(|row| row.depth));
        Some(Rows {
            table,
            indices,
            guides,
        })
    }

    pub fn choose(&mut self, key: RowKey, searching: bool, extend: bool, toggle: bool) {
        let state = if searching {
            &mut self.search_tree
        } else {
            &mut self.tree
        };
        if toggle {
            state.flip(key);
        } else if extend && !searching {
            if let Some(rows) = self.table("") {
                if let Some(&index) = rows.indices.get(&key) {
                    let keys: Vec<_> = rows.table.rows.into_iter().map(|row| row.key).collect();
                    self.tree.extend(&keys, index);
                }
            }
        } else {
            state.choose(key);
        }
    }

    pub fn navigate(&mut self, key: &str, extend: bool) -> bool {
        use syswatch_core::process_tree::Step;
        let step = match key {
            "k" | "ArrowUp" => Step::Previous(1),
            "j" | "ArrowDown" => Step::Next(1),
            "Home" => Step::First,
            "End" | "G" => Step::Last,
            "Enter" | " " | "h" | "l" | "ArrowLeft" | "ArrowRight" => Step::Toggle,
            _ => return false,
        };
        let Some(rows) = self.table("") else {
            return false;
        };
        if step == Step::Toggle {
            let Some(row) = rows.table.selected.and_then(|i| rows.table.rows.get(i)) else {
                return false;
            };
            if !row.expandable
                || match key {
                    "h" | "ArrowLeft" => !row.expanded,
                    "l" | "ArrowRight" => row.expanded,
                    _ => false,
                }
            {
                return true;
            }
        }
        let keys = rows
            .table
            .rows
            .into_iter()
            .map(|r| r.key)
            .collect::<Vec<_>>();
        if extend && step != Step::Toggle {
            self.tree.step_extending(&keys, step);
        } else {
            self.tree.step(&keys, step);
        }
        true
    }

    pub fn set_branch(&mut self, key: RowKey, expanded: bool, recursive: bool) {
        let mut keys = if recursive {
            self.machine()
                .map(|(snap, forest, _)| syswatch_core::procs::branches_below(snap, &forest, &key))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        keys.push(key);
        for branch in keys {
            if expanded {
                self.tree.expanded.insert(branch);
            } else {
                self.tree.expanded.remove(&branch);
            }
        }
    }

    pub fn page_rows(&mut self, down: bool, count: usize) {
        use syswatch_core::process_tree::Step;
        if let Some(rows) = self.table("") {
            let keys = rows
                .table
                .rows
                .into_iter()
                .map(|r| r.key)
                .collect::<Vec<_>>();
            self.tree.step(
                &keys,
                if down {
                    Step::Next(count)
                } else {
                    Step::Previous(count)
                },
            );
        }
    }
    pub fn branch_selected(&mut self, expanded: bool) {
        if let Some(key) = self.tree.selected.clone() {
            self.set_branch(key, expanded, true);
        }
    }

    pub fn expand(&mut self, key: RowKey) {
        if !self.tree.expanded.remove(&key) {
            self.tree.expanded.insert(key);
        }
    }

    pub fn reveal(&mut self, key: RowKey) {
        let snap = self
            .past
            .as_ref()
            .map(|(snap, _, _)| snap)
            .or(self.latest.as_ref());
        if let Some(snap) = snap {
            self.tree
                .expanded
                .extend(branches_over(snap, &self.forests.get(snap), &key));
            self.tree.choose(key);
        }
    }

    pub fn hold(&mut self, sort: Option<Sort>) {
        if self.held.as_ref().map(|(sort, _)| *sort) == sort {
            return;
        }
        self.held = sort.map(|sort| {
            (
                sort,
                syswatch_core::order::Held::new(
                    self.history.tiers(),
                    self.latest.as_ref(),
                    &self.forests,
                    sort,
                ),
            )
        });
    }

    pub fn held(&self) -> Option<&syswatch_core::order::Held> {
        self.held
            .as_ref()
            .filter(|_| self.past.is_none())
            .map(|(_, held)| held)
    }

    pub fn order(&self) -> Sort {
        self.tree.sorting.sort
    }

    pub fn sort(&mut self, sort: Sort) {
        let current = &mut self.tree.sorting.sort;
        *current = if *current == sort { Sort::Tiers } else { sort };
        self.search_tree.sorting.sort = *current;
    }

    pub fn hide_system(&mut self, hide: bool) {
        self.tree.hide_system = hide;
        self.search_tree.hide_system = hide;
    }
}

#[cfg(test)]
mod tests;
