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
    pub indices: HashMap<RowKey, usize>,
}

pub struct Monitor {
    latest: Option<Snapshot>,
    past: Option<(Snapshot, History, Tiers)>,
    history: History,
    recording: Recording,
    forests: ForestCache,
    tree: TreeState,
    search_tree: TreeState,
}

impl Monitor {
    pub fn new(settings: &Settings) -> Self {
        let mut history = History::default();
        history.set_range(settings.history);
        let mut tree = TreeState::default();
        tree.sorting.sort = settings.sort;
        Self {
            latest: None,
            past: None,
            history,
            recording: Recording::new(settings.history),
            forests: ForestCache::default(),
            search_tree: tree.clone(),
            tree,
        }
    }

    pub fn push(&mut self, snap: Snapshot) {
        self.history.push_with(&snap, &self.forests.get(&snap));
        self.recording.push(&snap);
        self.latest = Some(snap);
    }

    pub fn shown(&self) -> Option<(&Snapshot, &History)> {
        if let Some((snap, history, _)) = &self.past {
            return Some((snap, history));
        }
        Some((self.latest.as_ref()?, &self.history))
    }

    pub fn look(&mut self, at: SystemTime) {
        let Some(snap) = self.recording.at(at) else {
            return;
        };
        let history = self.history.clone();
        let tiers = history.tiers_at(at, snap.mem.total_bytes);
        self.past = Some((snap, history, tiers));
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
        let (snap, tiers) = match &self.past {
            Some((snap, _, tiers)) => (snap, tiers),
            None => (self.latest.as_ref()?, self.history.tiers().as_ref()),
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
        Some(Rows { table, indices })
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
