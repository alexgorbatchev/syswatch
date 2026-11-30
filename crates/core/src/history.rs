//! Bounded series behind the graphs.

use std::time::{Duration, SystemTime};

use crate::collect::{Ring, Snapshot};
use crate::process_tree::{Forest, RowKey};
use crate::row_history::{look, RowTotals, Rows, Use};
use crate::series::Samples;

/// Samples kept per scalar series, unless told: two hours of one a second.
const SAMPLES: usize = 7200;
/// Looks at the processes. Each holds every row, so there are few.
pub const ROW_LOOKS: usize = 20;

/// The stretch of the past a graph shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lens {
    /// Samples across the graph.
    pub samples: usize,
    /// The last moment it shows; the newest sample unless set.
    pub until: Option<SystemTime>,
}

impl From<usize> for Lens {
    fn from(samples: usize) -> Self {
        Self {
            samples,
            until: None,
        }
    }
}

pub struct History {
    /// Samples ever taken.
    taken: usize,
    /// Samples kept.
    kept: usize,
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
    rows: Ring<RowTotals>,
    known: Rows,
    /// The processes last taken in.
    look: Option<u64>,
}

impl Default for History {
    fn default() -> Self {
        let ring = || Ring::new(SAMPLES);
        Self {
            taken: 0,
            kept: SAMPLES,
            times: Ring::new(SAMPLES),
            cpu: ring(),
            memory: ring(),
            net_down: ring(),
            net_up: ring(),
            disk_read: ring(),
            disk_write: ring(),
            cores: Vec::new(),
            rows: Ring::new(ROW_LOOKS),
            known: Rows::default(),
            look: None,
        }
    }
}

impl History {
    /// Keep this many samples from now on.
    pub fn keep(&mut self, samples: usize) {
        self.times.resize(samples);
        let series = [
            &mut self.cpu,
            &mut self.memory,
            &mut self.net_down,
            &mut self.net_up,
            &mut self.disk_read,
            &mut self.disk_write,
        ];
        for ring in series.into_iter().chain(&mut self.cores) {
            ring.resize(samples);
        }
        self.kept = samples;
    }

    pub fn push(&mut self, snap: &Snapshot) {
        self.push_with(snap, &Forest::new(snap));
    }

    /// As [`Self::push`], with the grouping of the snapshot's processes, which
    /// is made once for all samples and views of the same processes.
    pub fn push_with(&mut self, snap: &Snapshot, forest: &Forest) {
        self.taken += 1;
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
                .resize_with(snap.cpu.per_core.len(), || Ring::new(self.kept));
        }
        for (ring, &pct) in self.cores.iter_mut().zip(&snap.cpu.per_core) {
            ring.push(f64::from(pct));
        }
        // Processes are looked at every few samples.
        let look = look(snap);
        if self.look.replace(look) != Some(look) {
            self.rows.push(self.known.totals(snap, forest));
        }
    }

    /// Samples newer than the last one a lens shows.
    fn newer(&self, lens: Lens) -> usize {
        let Some(until) = lens.until else {
            return 0;
        };
        (0..self.times.len())
            .take_while(|&back| self.times.nth_back(back).is_some_and(|t| *t > until))
            .count()
    }

    /// The samples of a series that a lens shows.
    pub fn samples(&self, ring: &Ring<f64>, lens: Lens) -> Samples {
        let end = ring.len().saturating_sub(self.newer(lens));
        let start = end.saturating_sub(lens.samples);
        Samples {
            values: ring.iter().skip(start).take(end - start).copied().collect(),
            first: self.taken - ring.len() + start,
        }
    }

    /// Wall-clock time a lens covers, from the measured sample spacing rather
    /// than the configured one. `None` until two samples exist.
    pub fn span(&self, lens: impl Into<Lens>) -> Option<Duration> {
        let lens = lens.into();
        let newer = self.newer(lens);
        let samples = lens.samples.min(self.times.len().saturating_sub(newer));
        if samples < 2 {
            return None;
        }
        let newest = *self.times.nth_back(newer)?;
        let oldest = *self.times.nth_back(newer + samples - 1)?;
        let covered = newest.duration_since(oldest).ok()?;
        Some(covered.mul_f64((lens.samples - 1) as f64 / (samples - 1) as f64))
    }

    /// When the sample at a share of a lens, from its start, was taken.
    pub fn time_at(&self, lens: Lens, share: f32) -> Option<SystemTime> {
        let last = lens.samples.checked_sub(1)?;
        let back = last - (last as f32 * share.clamp(0., 1.)).round() as usize;
        self.times.nth_back(self.newer(lens) + back).copied()
    }

    /// Where in a lens a moment is, as a share from its start.
    pub fn share_of(&self, lens: Lens, t: SystemTime) -> Option<f32> {
        let after = Lens {
            until: Some(t),
            ..lens
        };
        let back = self.newer(after).checked_sub(self.newer(lens))?;
        let last = lens.samples.checked_sub(1).filter(|last| *last > 0)?;
        (back <= last).then(|| (last - back) as f32 / last as f32)
    }

    /// The newest sample's time.
    pub fn newest(&self) -> Option<SystemTime> {
        self.times.last().copied()
    }

    /// What a row used at the last looks at the processes, oldest first.
    pub fn row(&self, key: &RowKey) -> Vec<Use> {
        self.rows.iter().map(|totals| totals.get(key)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::{InterfaceTick, ProcTick};
    use crate::process_tree::GroupKey;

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

    fn lens(samples: usize, until: Option<u64>) -> Lens {
        Lens {
            samples,
            until: until.map(|secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
        }
    }

    #[test]
    fn a_lens_shows_any_stretch() {
        let mut history = History::default();
        for secs in 0..20 {
            history.push(&snap(secs));
        }
        let shown = |lens| {
            let samples = history.samples(&history.cpu, lens);
            (samples.first, samples.values.len())
        };
        assert_eq!(shown(lens(5, None)), (15, 5));
        assert_eq!(shown(lens(5, Some(9))), (5, 5));
        assert_eq!(shown(lens(50, Some(9))), (0, 10));
        assert_eq!(history.span(lens(5, Some(9))), Some(Duration::from_secs(4)));
        let time = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        assert_eq!(history.time_at(lens(5, Some(9)), 1.), Some(time(9)));
        assert_eq!(history.time_at(lens(5, Some(9)), 0.), Some(time(5)));
        assert_eq!(history.time_at(lens(50, None), 0.), None);
        assert_eq!(history.share_of(lens(5, Some(9)), time(7)), Some(0.5));
        assert_eq!(history.share_of(lens(5, Some(9)), time(5)), Some(0.));
        assert_eq!(
            history.share_of(lens(5, Some(9)), time(4)),
            None,
            "before it"
        );
        assert_eq!(
            history.share_of(lens(5, Some(9)), time(11)),
            None,
            "after it"
        );
        assert_eq!(history.newest(), Some(time(19)));
    }

    #[test]
    fn less_can_be_kept() {
        let mut history = History::default();
        for secs in 0..20 {
            history.push(&snap(secs));
        }
        history.keep(5);
        assert_eq!((history.cpu.len(), history.cores[1].len()), (5, 5));
        history.push(&snap(20));
        assert_eq!(history.cpu.len(), 5);
        let samples = history.samples(&history.cpu, Lens::from(10));
        assert_eq!((samples.first, samples.values.len()), (16, 5));
    }

    #[test]
    fn rows_have_a_sample_for_each_look_at_the_processes() {
        let mut history = History::default();
        let key = RowKey::Group(GroupKey::Directory {
            path: "/work".into(),
        });
        // The processes of second 2 are still shown in the next sample.
        let mut again = snap(3);
        again.procs = snap(2).procs;
        for snap in [snap(2), again, snap(4)] {
            history.push(&snap);
        }
        let cpu = |key: &RowKey| -> Vec<f32> {
            let used = history.row(key);
            used.iter().map(|used| used.cpu).collect()
        };
        assert_eq!(cpu(&key), [1.0, 2.0], "of two cores");
        assert_eq!(cpu(&RowKey::Group(GroupKey::Docker)), [0.0, 0.0]);
        for second in 5..60 {
            history.push(&snap(second));
        }
        assert_eq!(history.row(&key).len(), ROW_LOOKS);
        assert_eq!(history.row(&key).last().unwrap().cpu, 29.5);
    }
}
