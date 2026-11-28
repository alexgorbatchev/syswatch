//! Bounded series behind the graphs.

use std::time::{Duration, SystemTime};

use crate::collect::{Ring, Snapshot};
use crate::process_tree::{GroupKey, GroupMode, GroupTotals};

/// Samples kept per scalar series: more than the widest graph has columns.
const SAMPLES: usize = 2048;
/// Samples of per-group CPU. Each holds every group, so it stays short.
const GROUP_SAMPLES: usize = 120;

pub struct History {
    times: Ring<SystemTime>,
    /// Aggregate CPU, 0..=100.
    pub cpu: Ring<f64>,
    /// Memory in use, bytes.
    pub memory: Ring<f64>,
    pub net_down: Ring<f64>,
    pub net_up: Ring<f64>,
    pub disk_read: Ring<f64>,
    pub disk_write: Ring<f64>,
    /// One ring per logical core, 0..=100.
    pub cores: Vec<Ring<f64>>,
    groups: Ring<GroupTotals>,
}

impl Default for History {
    fn default() -> Self {
        let ring = || Ring::new(SAMPLES);
        Self {
            times: Ring::new(SAMPLES),
            cpu: ring(),
            memory: ring(),
            net_down: ring(),
            net_up: ring(),
            disk_read: ring(),
            disk_write: ring(),
            cores: Vec::new(),
            groups: Ring::new(GROUP_SAMPLES),
        }
    }
}

impl History {
    pub fn push(&mut self, snap: &Snapshot) {
        self.times.push(snap.t);
        self.cpu.push(f64::from(snap.cpu.usage_pct));
        self.memory.push(snap.mem.used_bytes as f64);
        self.net_down.push(snap.net.iter().map(|i| i.rx_rate).sum());
        self.net_up.push(snap.net.iter().map(|i| i.tx_rate).sum());
        self.disk_read.push(snap.disk_io.read_rate);
        self.disk_write.push(snap.disk_io.write_rate);
        // The first snapshot may precede the core count.
        if self.cores.len() < snap.cpu.per_core.len() {
            self.cores
                .resize_with(snap.cpu.per_core.len(), || Ring::new(SAMPLES));
        }
        for (ring, &pct) in self.cores.iter_mut().zip(&snap.cpu.per_core) {
            ring.push(f64::from(pct));
        }
        self.groups.push(GroupTotals::new(snap));
    }

    /// Wall-clock time `columns` samples cover, from the measured sample
    /// spacing rather than the configured one. `None` until two samples exist.
    pub fn span(&self, columns: usize) -> Option<Duration> {
        let samples = columns.min(self.times.len());
        if samples < 2 {
            return None;
        }
        let newest = *self.times.nth_back(0)?;
        let oldest = *self.times.nth_back(samples - 1)?;
        let covered = newest.duration_since(oldest).ok()?;
        Some(covered.mul_f64((columns - 1) as f64 / (samples - 1) as f64))
    }

    /// A top-level project group's whole-machine CPU, oldest first.
    pub fn group(&self, key: &GroupKey, samples: usize) -> Vec<f64> {
        let mut values: Vec<f64> = (0..samples)
            .map_while(|back| self.groups.nth_back(back))
            .map(|totals| f64::from(totals.get(GroupMode::Project, key)))
            .collect();
        values.reverse();
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::{InterfaceTick, ProcTick};

    fn snap(secs: u64) -> Snapshot {
        let mut snap = Snapshot {
            t: SystemTime::UNIX_EPOCH + Duration::from_secs(secs),
            ..Default::default()
        };
        snap.cpu.per_core = vec![10.0, 20.0];
        snap.net = vec![
            InterfaceTick {
                rx_rate: 1.0,
                tx_rate: 2.0,
                ..Default::default()
            },
            InterfaceTick {
                rx_rate: 10.0,
                tx_rate: 20.0,
                ..Default::default()
            },
        ];
        snap.procs = vec![ProcTick {
            pid: 1,
            name: "zed".into(),
            cwd: Some("/work".into()),
            cpu_pct: secs as f32,
            ..Default::default()
        }];
        snap
    }

    #[test]
    fn a_push_records_every_series() {
        let mut history = History::default();
        history.push(&snap(4));
        assert_eq!(history.net_down.last(), Some(&11.0));
        assert_eq!(history.net_up.last(), Some(&22.0));
        assert_eq!(history.cores.len(), 2);
        assert_eq!(history.cores[1].last(), Some(&20.0));
    }

    #[test]
    fn spans_extrapolate_to_the_whole_graph() {
        let mut history = History::default();
        assert_eq!(history.span(10), None);
        history.push(&snap(0));
        assert_eq!(history.span(10), None);
        history.push(&snap(2));
        assert_eq!(history.span(10), Some(Duration::from_secs(18)));
        assert_eq!(history.span(2), Some(Duration::from_secs(2)));
        assert_eq!(history.span(0), None);
    }

    #[test]
    fn group_history_is_whole_machine_and_oldest_first() {
        let mut history = History::default();
        for secs in [2, 4] {
            history.push(&snap(secs));
        }
        let key = GroupKey::Directory {
            path: "/work".into(),
        };
        assert_eq!(history.group(&key, 10), [1.0, 2.0]);
        assert_eq!(history.group(&key, 1), [2.0]);
        assert_eq!(history.group(&GroupKey::Docker, 10), [0.0, 0.0]);
    }
}
