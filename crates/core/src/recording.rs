//! Lossless, memory-only snapshot history. The open block is immediately
//! readable; closing it drops its encoder and leaves only compressed bytes.
mod block;

use crate::collect::Snapshot;
use crate::config::HistorySettings;
use block::{Batch, Block};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, SystemTime};

const BLOCK_SAMPLES: usize = 21;
const SLACK: Duration = Duration::from_millis(400);

#[derive(Clone, Copy)]
struct Moment {
    t: SystemTime,
    block: u64,
    slot: usize,
}

#[derive(Default)]
pub struct Recording {
    settings: HistorySettings,
    moments: VecDeque<Moment>,
    blocks: BTreeMap<u64, Block>,
    open: Batch,
    open_id: u64,
    latest: HashMap<u32, usize>,
    /// Recent complete blocks at the current sample interval (packed bytes,
    /// unpacked bytes, elapsed seconds including the first sample interval).
    measured: VecDeque<(usize, usize, f64)>,
    block_start: Option<SystemTime>,
}

impl Recording {
    pub fn new(settings: HistorySettings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }
    pub fn settings(&self) -> HistorySettings {
        self.settings
    }

    pub fn set(&mut self, settings: HistorySettings) {
        if settings.keep_secs == 0 {
            *self = Self::new(settings);
            return;
        }
        let newest = self.moments.back().map(|m| m.t);
        if settings.every_secs != self.settings.every_secs {
            self.seal();
            self.measured.clear();
            let mut last = None;
            self.moments.retain(|m| {
                let keep = last.is_none_or(|t| since(m.t, t) + SLACK >= settings.every());
                if keep {
                    last = Some(m.t);
                }
                keep
            });
            let retained: std::collections::HashSet<_> =
                self.moments.iter().map(|m| m.block).collect();
            self.blocks.retain(|id, _| retained.contains(id));
        }
        self.settings = settings;
        if let Some(now) = newest {
            self.forget(now);
        }
    }

    pub fn push(&mut self, snap: &Snapshot) {
        if self.settings.keep_secs == 0 {
            return;
        }
        if let Some(last) = self.moments.back() {
            if snap.t < last.t {
                *self = Self::new(self.settings);
            } else if since(snap.t, last.t) + SLACK < self.settings.every() {
                return;
            }
        }
        let Some(slot) = self.open.push(snap, &mut self.latest) else {
            return;
        };
        self.block_start.get_or_insert(snap.t);
        self.moments.push_back(Moment {
            t: snap.t,
            block: self.open_id,
            slot,
        });
        if slot + 1 == BLOCK_SAMPLES {
            self.seal();
        }
        self.forget(snap.t);
    }

    fn seal(&mut self) {
        let Some(start) = self.block_start.take() else {
            return;
        };
        let block = std::mem::take(&mut self.open).seal();
        if let Some(last) = self.moments.back() {
            if last.slot + 1 == BLOCK_SAMPLES {
                if let Some((packed, plain)) = block.sizes() {
                    if self.measured.len() == 4 {
                        self.measured.pop_front();
                    }
                    let span = since(last.t, start).as_secs_f64() + self.settings.every_secs as f64;
                    self.measured.push_back((packed, plain, span));
                }
            }
        }
        self.blocks.insert(self.open_id, block);
        self.open_id += 1;
        self.latest.clear();
    }

    fn forget(&mut self, newest: SystemTime) {
        while self
            .moments
            .front()
            .is_some_and(|m| since(newest, m.t) > self.settings.keep())
        {
            self.moments.pop_front();
        }
        if let Some(first) = self.moments.front() {
            while self
                .blocks
                .first_key_value()
                .is_some_and(|(&id, _)| id < first.block)
            {
                self.blocks.pop_first();
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.moments.is_empty()
    }
    pub fn nearest(&self, t: SystemTime) -> Option<SystemTime> {
        let at = self.moments.partition_point(|m| m.t <= t);
        Some(self.moments.get(at.checked_sub(1)?)?.t)
    }
    pub fn step(&self, t: SystemTime, by: isize) -> Option<SystemTime> {
        let at = self.moments.partition_point(|m| m.t < t);
        let last = self.moments.len().checked_sub(1)?;
        Some(self.moments[at.saturating_add_signed(by).min(last)].t)
    }
    fn show(&self, m: &Moment) -> Option<Snapshot> {
        if m.block == self.open_id {
            self.open.show(m.slot)
        } else {
            self.blocks.get(&m.block)?.read(m.slot)
        }
    }
    pub fn at(&self, t: SystemTime) -> Option<Snapshot> {
        let at = self.moments.partition_point(|m| m.t < t);
        self.show(self.moments.get(at).filter(|m| m.t == t)?)
    }
    pub fn before(&self, t: SystemTime, count: usize) -> impl Iterator<Item = Snapshot> + '_ {
        let end = self.moments.partition_point(|m| m.t <= t);
        self.moments
            .range(end.saturating_sub(count)..end)
            .filter_map(|m| self.show(m))
    }

    /// Snapshot history at capacity, including its time index and an allowance
    /// for the open block. Live charts are maintained separately.
    pub fn estimate(&self, settings: HistorySettings) -> Option<u64> {
        if settings.keep_secs == 0 {
            return Some(0);
        }
        if self.measured.is_empty() {
            return None;
        }
        let (bytes, open, span) = self
            .measured
            .iter()
            .fold((0, 0, 0.), |(b, o, s), &(compressed, plain, secs)| {
                (b + compressed, o.max(plain), s + secs)
            });
        let samples = settings.keep_secs / settings.every_secs.max(1) + 1;
        let rate = bytes as f64 / span * self.settings.every_secs as f64
            / settings.every_secs.max(1) as f64;
        Some(
            (rate * settings.keep_secs as f64) as u64
                + open as u64
                + samples * size_of::<Moment>() as u64,
        )
    }
}

fn since(later: SystemTime, earlier: SystemTime) -> Duration {
    later.duration_since(earlier).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::ProcTick;
    use crate::collect::{DiskUsageTick, InterfaceTick, ProjectIdentity};

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + secs)
    }

    fn process(pid: u32, cpu: f32) -> ProcTick {
        ProcTick {
            pid,
            name: format!("tool{pid}"),
            cmd: format!("/usr/bin/tool{pid} --flag"),
            exe: Some(format!("/usr/bin/tool{pid}")),
            cwd: Some("/work/repo".into()),
            project: Some(ProjectIdentity {
                host: "github.com".into(),
                repo: "owner/repo".into(),
                checkout: "/work/repo".into(),
            }),
            start_time: Some(at(0)),
            cpu_pct: cpu,
            mem_rss: 4096,
            mem_virt: 8192,
            threads: Some(3),
            state: 'S',
            io_read_rate: 1.5,
            ..Default::default()
        }
    }

    fn snap(secs: u64) -> Snapshot {
        let mut snap = Snapshot {
            t: at(secs),
            procs: (1..=200).map(|pid| process(pid, secs as f32)).collect(),
            ..Default::default()
        };
        snap.host.hostname = "box".into();
        snap.containers.insert(
            "a".repeat(64),
            crate::collect::DockerMetadata {
                name: format!("web-{secs}"),
                ..Default::default()
            },
        );
        snap.cpu.usage_pct = secs as f32;
        snap.cpu.per_core = vec![1.5; 32];
        snap.disks = vec![DiskUsageTick {
            mount_point: "/".into(),
            total_bytes: 100,
            ..Default::default()
        }];
        snap.net = vec![InterfaceTick {
            name: "lan0".into(),
            rx_rate: 2.5,
            ..Default::default()
        }];
        snap
    }

    fn recorded(settings: (u64, u64), seconds: u64) -> Recording {
        let mut recording = Recording::new(HistorySettings {
            every_secs: settings.0,
            keep_secs: settings.1,
        });
        for second in 0..seconds {
            recording.push(&snap(second));
        }
        recording
    }

    fn moments(recording: &Recording) -> Vec<u64> {
        let seconds = |moment: &Moment| since(moment.t, at(0)).as_secs();
        recording.moments.iter().map(seconds).collect()
    }

    #[test]
    fn turning_history_off_drops_the_past_and_skips_future_samples() {
        let mut recording = recorded((1, 900), 3);
        recording.set(HistorySettings {
            every_secs: 1,
            keep_secs: 0,
        });
        recording.push(&snap(9));
        assert!(recording.is_empty());
        assert_eq!(recording.at(at(9)).map(|s| s.t), None);
        assert_eq!(recording.estimate(recording.settings()), Some(0));
    }

    #[test]
    fn two_hours_expire_at_the_boundary_and_resume_after_off() {
        let settings = HistorySettings {
            every_secs: 30,
            keep_secs: 7200,
        };
        let mut recording = Recording::new(settings);
        let mut sample = Snapshot::default();
        for second in (0..=7230).step_by(30) {
            sample.t = at(second);
            recording.push(&sample);
        }
        assert!(recording.at(at(0)).is_none());
        assert_eq!(recording.at(at(30)).unwrap().t, at(30));
        assert_eq!(recording.at(at(7230)).unwrap().t, at(7230));
        recording.set(HistorySettings {
            keep_secs: 0,
            ..settings
        });
        recording.set(settings);
        sample.t = at(7260);
        recording.push(&sample);
        assert_eq!(moments(&recording), [7260]);
    }

    #[test]
    fn a_moment_is_shown_exactly_as_it_was() {
        let recording = recorded((1, 60), 10);
        let shown = recording.at(at(4)).unwrap();
        assert_eq!(format!("{shown:?}"), format!("{:?}", snap(4)));
        assert!(recording.at(at(99)).is_none());
    }

    #[test]
    fn moments_are_as_far_apart_as_asked_and_no_older() {
        assert_eq!(moments(&recorded((5, 900), 21)), [0, 5, 10, 15, 20]);
        assert_eq!(moments(&recorded((1, 3), 10)), [6, 7, 8, 9]);
        assert!(Recording::default().is_empty());
        assert!(!recorded((1, 3), 1).is_empty());
    }

    #[test]
    fn early_samples_still_count() {
        let mut recording = recorded((5, 900), 1);
        let mut early = snap(5);
        early.t = at(5) - Duration::from_millis(200);
        recording.push(&early);
        assert_eq!(recording.moments.len(), 2);
    }

    #[test]
    fn changing_the_settings_drops_what_no_longer_fits() {
        let mut recording = recorded((1, 900), 21);
        recording.set(HistorySettings {
            every_secs: 10,
            keep_secs: 900,
        });
        assert_eq!(moments(&recording), [0, 10, 20]);
        recording.set(HistorySettings {
            every_secs: 10,
            keep_secs: 10,
        });
        assert_eq!(moments(&recording), [10, 20]);
        assert_eq!(recording.settings().keep_secs, 10);
    }

    #[test]
    fn the_nearest_moment_is_the_last_by_then() {
        let recording = recorded((5, 900), 21);
        assert_eq!(recording.nearest(at(12)), Some(at(10)));
        assert_eq!(recording.nearest(at(10)), Some(at(10)));
        assert_eq!(recording.nearest(at(999)), Some(at(20)));
        assert_eq!(recording.nearest(SystemTime::UNIX_EPOCH), None);
        assert_eq!(Recording::default().nearest(at(0)), None);
        assert_eq!(recording.step(at(10), 1), Some(at(15)));
        assert_eq!(recording.step(at(10), -1), Some(at(5)));
        assert_eq!(recording.step(at(0), -1), Some(at(0)));
        assert_eq!(recording.step(at(20), 1), Some(at(20)));
        assert_eq!(Recording::default().step(at(0), 1), None);
        let before: Vec<_> = recording.before(at(12), 2).map(|snap| snap.t).collect();
        assert_eq!(before, [at(5), at(10)]);
    }

    #[test]
    fn sealed_blocks_preserve_process_lifetimes_and_reused_pids() {
        let mut recording = recorded((1, 900), 20);
        let mut changed = snap(20);
        changed.procs.truncate(1);
        changed.procs[0].start_time = Some(at(20));
        changed.procs[0].cwd = Some("/changed".into());
        changed.procs[0].mem_peak = Some(991);
        changed.workloads.push(crate::collect::Workload {
            id: "run-20".into(),
            title: "Integration".into(),
            project: Some("Copper".into()),
            pids: vec![changed.procs[0].pid],
        });
        recording.push(&changed);
        assert_eq!(recording.blocks.len(), 1);
        assert_eq!(recording.at(at(19)).unwrap().procs.len(), 200);
        assert_eq!(
            postcard::to_stdvec(&recording.at(at(20)).unwrap()).unwrap(),
            postcard::to_stdvec(&changed).unwrap()
        );
        assert!(recording.estimate(recording.settings()).is_some());
        for second in 21..66 {
            recording.push(&snap(second));
        }
        recording.set(HistorySettings {
            every_secs: 30,
            keep_secs: 60,
        });
        assert_eq!(moments(&recording), [30, 60]);
        assert_eq!(recording.at(at(30)).unwrap().procs.len(), 200);
        assert!(recording.at(at(29)).is_none());
    }

    #[test]
    fn estimates_scale_with_the_selected_window_after_measuring_a_block() {
        let recording = recorded((1, 7200), 21);
        let estimate = |keep_secs| {
            recording
                .estimate(HistorySettings {
                    every_secs: 1,
                    keep_secs,
                })
                .unwrap()
        };
        assert!(estimate(3600) > estimate(1800));
        assert!(estimate(7200) > estimate(3600));
        assert_eq!(recorded((1, 900), 2).estimate(recording.settings()), None);
        assert_eq!(
            recording.estimate(HistorySettings {
                every_secs: 1,
                keep_secs: 0
            }),
            Some(0)
        );
    }

    #[test]
    fn a_clock_set_back_is_survived() {
        let mut recording = recorded((1, 60), 5);
        recording.push(&snap(0));
        recording.push(&snap(100));
        assert!(recording.at(at(100)).is_some());
        assert!(recording.nearest(at(100)).is_some());
    }
}
