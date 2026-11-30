//! The past of a machine, in memory.
//!
//! A [`Recording`] keeps whole moments, so that any of them can be shown as it
//! was. What processes are rarely changes, so it is kept once and shared; what
//! they use is a few numbers each. The rest of a snapshot is kept encoded.
//! Nothing is ever written to disk.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::mem::size_of;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::axis::{KEPT, RECENT, STEP};
use crate::collect::{ProcTick, Snapshot};
use crate::config::HistorySettings;

/// What the history takes for a row and a step.
const ROW: usize = 2 * size_of::<u64>() * 2;
/// Processes refresh this often, so closer moments share them.
const PROCESSES_REFRESH: u64 = 3;

#[derive(Default)]
pub struct Recording {
    settings: HistorySettings,
    moments: VecDeque<Moment>,
    /// The latest of each process, by PID and start.
    known: HashMap<(u32, Option<SystemTime>), Known>,
    /// Lists of processes taken after the first, and the bytes of what had
    /// changed in them.
    lists: u64,
    changed: u64,
}

/// What a process was when last seen, shared with the moments it was so in.
struct Known {
    program: Arc<ProcTick>,
    rare: Option<Arc<Rare>>,
}

/// One moment.
struct Moment {
    t: SystemTime,
    /// The snapshot without its processes.
    machine: Box<[u8]>,
    processes: Arc<[Used]>,
}

/// What a process used.
#[derive(Clone, PartialEq)]
struct Used {
    /// What it is, with what it used left out.
    program: Arc<ProcTick>,
    cpu_pct: f32,
    threads: Option<u32>,
    mem_rss: u64,
    mem_virt: u64,
    state: char,
    rare: Option<Arc<Rare>>,
}

/// Measurements that most processes are without, or that rarely change.
#[derive(Clone, PartialEq, Default)]
struct Rare {
    io_read_rate: f64,
    io_write_rate: f64,
    net_rx_rate: Option<f64>,
    net_tx_rate: Option<f64>,
    gpu_pct: Option<f32>,
    gpu_mem_bytes: Option<u64>,
    mem_footprint: Option<u64>,
    mem_pss: Option<u64>,
    mem_private: Option<u64>,
    mem_shared: Option<u64>,
    mem_swap: Option<u64>,
    mem_peak: Option<u64>,
    power_w: Option<f32>,
}

impl Rare {
    fn of(process: &ProcTick) -> Option<Self> {
        let rare = Self {
            io_read_rate: process.io_read_rate,
            io_write_rate: process.io_write_rate,
            net_rx_rate: process.net_rx_rate,
            net_tx_rate: process.net_tx_rate,
            gpu_pct: process.gpu_pct,
            gpu_mem_bytes: process.gpu_mem_bytes,
            mem_footprint: process.mem_footprint,
            mem_pss: process.mem_pss,
            mem_private: process.mem_private,
            mem_shared: process.mem_shared,
            mem_swap: process.mem_swap,
            mem_peak: process.mem_peak,
            power_w: process.power_w,
        };
        (rare != Self::default()).then_some(rare)
    }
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

    /// Keep more or less from now on. What no longer fits is dropped.
    pub fn set(&mut self, settings: HistorySettings) {
        self.settings = settings;
        let every = settings.every();
        // Thin what is closer together than is wanted.
        let mut last: Option<SystemTime> = None;
        self.moments.retain(|moment| {
            let far = last.is_none_or(|last| since(moment.t, last) + SLACK >= every);
            if far {
                last = Some(moment.t);
            }
            far
        });
        self.forget();
    }

    /// Keep a moment, if it is time for one.
    pub fn push(&mut self, snap: &Snapshot) {
        if let Some(last) = self.moments.back() {
            if since(snap.t, last.t) + SLACK < self.settings.every() {
                return;
            }
        }
        // Nothing in a snapshot fails to encode.
        let Ok(machine) = postcard::to_stdvec(&without_processes(snap)) else {
            return;
        };
        let processes: Vec<Used> = snap
            .procs
            .iter()
            .map(|process| self.used(process))
            .collect();
        self.lists += u64::from(!self.moments.is_empty());
        let shared = self
            .moments
            .back()
            .filter(|last| last.processes[..] == processes[..])
            .map(|last| Arc::clone(&last.processes));
        self.moments.push_back(Moment {
            t: snap.t,
            machine: machine.into_boxed_slice(),
            processes: shared.unwrap_or_else(|| processes.into()),
        });
        self.forget();
        // Moments keep what they need; the rest is only for the next one.
        let current: std::collections::HashSet<_> =
            snap.procs.iter().map(|p| (p.pid, p.start_time)).collect();
        self.known.retain(|key, _| current.contains(key));
    }

    fn used(&mut self, process: &ProcTick) -> Used {
        let program = ProcTick {
            cpu_pct: 0.,
            threads: None,
            mem_rss: 0,
            mem_virt: 0,
            state: ' ',
            io_read_rate: 0.,
            io_write_rate: 0.,
            net_rx_rate: None,
            net_tx_rate: None,
            gpu_pct: None,
            gpu_mem_bytes: None,
            mem_footprint: None,
            mem_pss: None,
            mem_private: None,
            mem_shared: None,
            mem_swap: None,
            mem_peak: None,
            power_w: None,
            ..process.clone()
        };
        let rare = Rare::of(process);
        let first = self.moments.is_empty();
        let mut changed = 0;
        let mut now_known = |program: ProcTick| {
            changed += weight(&program);
            Arc::new(program)
        };
        let known = match self.known.entry((process.pid, process.start_time)) {
            Entry::Occupied(known) => {
                let known = known.into_mut();
                if *known.program != program {
                    known.program = now_known(program);
                }
                known
            }
            Entry::Vacant(place) => place.insert(Known {
                program: now_known(program),
                rare: None,
            }),
        };
        if known.rare.as_deref() != rare.as_ref() {
            changed += if rare.is_some() { SHARED_RARE } else { 0 };
            known.rare = rare.map(Arc::new);
        }
        if !first {
            self.changed += changed as u64;
        }
        Used {
            program: Arc::clone(&known.program),
            cpu_pct: process.cpu_pct,
            threads: process.threads,
            mem_rss: process.mem_rss,
            mem_virt: process.mem_virt,
            state: process.state,
            rare: known.rare.clone(),
        }
    }

    fn forget(&mut self) {
        let Some(newest) = self.moments.back().map(|moment| moment.t) else {
            return;
        };
        while let Some(oldest) = self.moments.front() {
            if since(newest, oldest.t) <= self.settings.keep() {
                return;
            }
            self.moments.pop_front();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.moments.is_empty()
    }

    /// The moment that was showing at `t`: the last one by then, or the first.
    pub fn nearest(&self, t: SystemTime) -> Option<SystemTime> {
        let at = self.moments.partition_point(|moment| moment.t <= t);
        Some(self.moments.get(at.saturating_sub(1))?.t)
    }

    /// The moment `by` away from the one at `t`, as far as there are any.
    pub fn step(&self, t: SystemTime, by: isize) -> Option<SystemTime> {
        let at = self.moments.partition_point(|moment| moment.t < t);
        let last = self.moments.len().checked_sub(1)?;
        Some(self.moments[at.saturating_add_signed(by).min(last)].t)
    }

    /// The whole machine at a moment.
    pub fn at(&self, t: SystemTime) -> Option<Snapshot> {
        let at = self.moments.partition_point(|moment| moment.t < t);
        self.moments.get(at).filter(|moment| moment.t == t)?.show()
    }

    /// The moments up to `t`, at most `count`, oldest first.
    pub fn before(&self, t: SystemTime, count: usize) -> impl Iterator<Item = Snapshot> + '_ {
        let end = self.moments.partition_point(|moment| moment.t <= t);
        let range = end.saturating_sub(count)..end;
        self.moments.range(range).filter_map(Moment::show)
    }

    /// Roughly the memory that keeping this much of this machine takes, once
    /// there is that much.
    pub fn estimate(&self, settings: HistorySettings) -> Option<u64> {
        let last = self.moments.back()?;
        let moments = settings.keep_secs / settings.every_secs.max(1) + 1;
        let lists = settings.keep_secs / settings.every_secs.max(PROCESSES_REFRESH) + 1;
        let moment = size_of::<Moment>() + last.machine.len();
        let changed = self.changed / self.lists.max(1);
        let list = std::mem::size_of_val(&*last.processes) as u64 + changed;
        let programs: usize = last
            .processes
            .iter()
            .map(|used| {
                let rare = if used.rare.is_some() { SHARED_RARE } else { 0 };
                weight(&used.program) + rare
            })
            .sum();
        // One number a second for each chart, and each core's, while it is recent.
        let series = RECENT.as_secs() as usize * size_of::<f64>() * (7 + self.cores(last));
        // What each row of the process tree used, of which there are about two a
        // process.
        let steps = RECENT.as_secs() / 15 + KEPT.as_secs() / STEP.as_secs();
        let series = series + last.processes.len() * 2 * ROW * steps as usize;
        Some(moments * moment as u64 + lists * list + (programs + series) as u64)
    }

    fn cores(&self, moment: &Moment) -> usize {
        moment.show().map_or(0, |snap| snap.cpu.per_core.len())
    }
}

/// Samples are a little early or late.
const SLACK: Duration = Duration::from_millis(400);

fn since(later: SystemTime, earlier: SystemTime) -> Duration {
    // A clock that was set back starts over.
    later.duration_since(earlier).unwrap_or_default()
}

/// A copy of everything but the processes.
fn without_processes(snap: &Snapshot) -> Snapshot {
    Snapshot {
        t: snap.t,
        host: snap.host.clone(),
        cpu: snap.cpu.clone(),
        mem: snap.mem.clone(),
        disks: snap.disks.clone(),
        disk_io: snap.disk_io.clone(),
        net: snap.net.clone(),
        procs: Vec::new(),
        gpus: snap.gpus.clone(),
        power: snap.power.clone(),
        services: snap.services.clone(),
        net_rates_estimated: snap.net_rates_estimated,
        pressure: snap.pressure,
    }
}

/// The measurements and the counts of who shares them.
const SHARED_RARE: usize = size_of::<Rare>() + 2 * size_of::<usize>();

/// A process's share of the memory its words take.
fn weight(program: &ProcTick) -> usize {
    let optional = [&program.exe, &program.cwd, &program.docker_container];
    let project = program.project.as_ref().map_or(0, |project| {
        project.host.len() + project.repo.len() + project.checkout.len()
    });
    size_of::<ProcTick>()
        + program.user.len()
        + program.name.len()
        + program.cmd.len()
        + optional
            .iter()
            .filter_map(|text| text.as_ref())
            .map(String::len)
            .sum::<usize>()
        + project
}

impl Moment {
    fn show(&self) -> Option<Snapshot> {
        let mut snap: Snapshot = postcard::from_bytes(&self.machine).ok()?;
        snap.procs = self
            .processes
            .iter()
            .map(|used| {
                let rare = used.rare.as_deref().cloned().unwrap_or_default();
                ProcTick {
                    cpu_pct: used.cpu_pct,
                    threads: used.threads,
                    mem_rss: used.mem_rss,
                    mem_virt: used.mem_virt,
                    state: used.state,
                    io_read_rate: rare.io_read_rate,
                    io_write_rate: rare.io_write_rate,
                    net_rx_rate: rare.net_rx_rate,
                    net_tx_rate: rare.net_tx_rate,
                    gpu_pct: rare.gpu_pct,
                    gpu_mem_bytes: rare.gpu_mem_bytes,
                    mem_footprint: rare.mem_footprint,
                    mem_pss: rare.mem_pss,
                    mem_private: rare.mem_private,
                    mem_shared: rare.mem_shared,
                    mem_swap: rare.mem_swap,
                    mem_peak: rare.mem_peak,
                    power_w: rare.power_w,
                    ..ProcTick::clone(&used.program)
                }
            })
            .collect();
        Some(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(recording.nearest(SystemTime::UNIX_EPOCH), Some(at(0)));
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
    fn what_stays_the_same_is_kept_once() {
        let mut recording = Recording::new(HistorySettings {
            every_secs: 1,
            keep_secs: 900,
        });
        let mut same = snap(0);
        for second in 0..5 {
            same.t = at(second);
            recording.push(&same);
        }
        let lists: std::collections::HashSet<_> = recording
            .moments
            .iter()
            .map(|moment| Arc::as_ptr(&moment.processes).cast::<u8>())
            .collect();
        assert_eq!(lists.len(), 1);
        // Use changes; what they are does not.
        let mut busier = snap(6);
        busier.procs[0].cpu_pct = 99.;
        busier.procs[0].io_write_rate = 99.;
        busier.procs[0].mem_peak = Some(99);
        assert_eq!(busier.procs[1].io_read_rate, 1.5);
        recording.push(&busier);
        let first = &recording.moments[0].processes[0].program;
        let last = &recording.moments[5].processes[0].program;
        assert!(Arc::ptr_eq(first, last));
        let rare = |moment: usize, process: usize| {
            let used = &recording.moments[moment].processes[process];
            Arc::as_ptr(used.rare.as_ref().unwrap())
        };
        assert_ne!(rare(0, 0), rare(5, 0));
        assert_eq!(rare(0, 1), rare(5, 1), "it wrote nothing");
        assert_eq!(recording.at(at(6)).unwrap().procs[0].mem_peak, Some(99));
        // Until they move.
        let mut moved = snap(8);
        moved.procs[0].cwd = Some("/elsewhere".into());
        recording.push(&moved);
        let shown = |secs| recording.at(at(secs)).unwrap().procs[0].cwd.clone();
        assert_eq!(shown(8).as_deref(), Some("/elsewhere"));
        assert_eq!(shown(6).as_deref(), Some("/work/repo"));
        // One that is gone is kept only by the moments it was in.
        let mut gone = snap(10);
        gone.procs.truncate(1);
        recording.push(&gone);
        assert_eq!(recording.known.len(), 1);
        assert_eq!(recording.at(at(8)).unwrap().procs.len(), 200);
    }

    #[test]
    fn the_estimate_is_near_what_is_taken() {
        let settings = HistorySettings {
            every_secs: 3,
            keep_secs: 900,
        };
        assert_eq!(Recording::default().estimate(settings), None);
        let recording = recorded((3, 900), 904);
        let taken: usize = recording
            .moments
            .iter()
            .map(|moment| {
                size_of::<Moment>()
                    + moment.machine.len()
                    + moment.processes.len() * size_of::<Used>()
            })
            .sum::<usize>()
            + 200 * (weight(&process(1, 0.)) + SHARED_RARE)
            + 300 * 8 * (7 + 32)
            // Two rows a process, in 20 recent and 12 older steps.
            + 200 * 2 * 32 * 32;
        let guess = recording.estimate(settings).unwrap() as f64;
        assert!((guess / taken as f64 - 1.).abs() < 0.05, "{guess} {taken}");
        // What changes is kept again each time.
        let mut busy = Recording::new(settings);
        for second in (0..60).step_by(3) {
            let mut snap = snap(second);
            for process in &mut snap.procs {
                process.io_write_rate = 1. + second as f64;
            }
            busy.push(&snap);
        }
        let more = busy.estimate(settings).unwrap() as f64 - guess;
        let kept = (301 * 200 * SHARED_RARE) as f64;
        assert!((more / kept - 1.).abs() < 0.05, "{more} {kept}");
        // Coarser or shorter takes less.
        let estimate = |every_secs, keep_secs| {
            let settings = HistorySettings {
                every_secs,
                keep_secs,
            };
            recording.estimate(settings).unwrap()
        };
        assert!(estimate(1, 3600) > estimate(5, 3600));
        assert!(estimate(5, 3600) > estimate(30, 3600));
        assert!(estimate(5, 3600) > estimate(5, 900));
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
