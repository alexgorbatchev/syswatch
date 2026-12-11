//! Another machine, measured with the commands it already has.
//!
//! [`SCRIPT`] answers requests at the far end; [`Measured`] turns the answers
//! into the same [`Snapshot`] a collector takes. Nothing is left on the machine.
//! It misses what plain commands do not tell: temperatures, fans and power, and
//! on macOS the use of each core and other users' working directories.

mod darwin;
mod linux;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use crate::collect::containers::{MetadataCache, DOCKER_FORMAT};
use crate::collect::projects::remote_identity;
use crate::collect::{DiskUsageTick, HostInfo, InterfaceTick, ProcTick, ProjectIdentity, Snapshot};
use crate::signal::{Refusal, Signal, Target};

/// What the far end's shell runs, after its settings.
pub(super) const SCRIPT: &str = include_str!("host.sh");

/// How often what changes slowly, or takes long to ask, is asked again.
const PROCESSES: Duration = Duration::from_secs(3);
const DISKS: Duration = Duration::from_secs(15);
const REPOSITORIES: Duration = Duration::from_secs(30);
/// Directories looked up at a time, so one round stays short.
const LOOKUPS: usize = 40;

/// An answer: the sections of it, in order.
#[derive(Debug, Default)]
pub(super) struct Answer(Vec<(String, Vec<u8>)>);

impl Answer {
    pub fn section(&mut self, title: &str) {
        self.0.push((title.to_owned(), Vec::new()));
    }

    /// Text before the first section is nobody's.
    pub fn text(&mut self, bytes: &[u8]) {
        if let Some((_, body)) = self.0.last_mut() {
            body.extend_from_slice(bytes);
        }
    }

    fn bytes(&self, title: &str) -> &[u8] {
        let found = self.0.iter().find(|(name, _)| name == title);
        found.map_or(&[], |(_, body)| body)
    }

    fn sections(&self, prefix: &'static str) -> impl Iterator<Item = (&str, &[u8])> {
        self.0
            .iter()
            .filter_map(move |(name, body)| Some((name.strip_prefix(prefix)?, body.as_slice())))
    }

    fn get(&self, title: &str) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(self.bytes(title))
    }

    /// The first line of a section, without its end.
    fn line(&self, title: &str) -> Option<String> {
        let text = self.get(title);
        let line = text.lines().next()?.trim();
        (!line.is_empty()).then(|| line.to_owned())
    }
}

/// Where a request is answered.
pub(super) trait Asks {
    fn ask(&mut self, request: &str) -> std::io::Result<Answer>;
}

/// What the machine runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum System {
    Linux,
    Darwin,
}

impl System {
    /// From `uname -s`.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "Linux" => Some(Self::Linux),
            "Darwin" => Some(Self::Darwin),
            _ => None,
        }
    }
}

/// The processes of one answer, and how each began as the machine tells it.
struct Processes {
    list: Vec<ProcTick>,
    began: HashMap<u32, String>,
    workloads: Vec<crate::collect::Workload>,
}

/// A machine measured so far.
pub(super) struct Measured {
    system: System,
    arch: String,
    about: Answer,
    users: HashMap<u32, String>,
    linux: linux::Counters,
    darwin: darwin::Counters,
    rates: Rates,
    disks: (Option<Instant>, Vec<DiskUsageTick>),
    processes: (Option<Instant>, Vec<ProcTick>),
    workloads: Vec<crate::collect::Workload>,
    containers: MetadataCache,
    began: HashMap<u32, String>,
    repositories: HashMap<String, (Instant, Option<ProjectIdentity>)>,
}

impl Measured {
    /// Learn what stays the same, and take what rates are measured from.
    pub fn start(
        system: System,
        arch: &str,
        host: &mut impl Asks,
        baseline: Duration,
    ) -> std::io::Result<Self> {
        let about = host.ask("about")?;
        let users = users(&about.get("passwd"));
        let mut this = Self {
            system,
            arch: arch.to_owned(),
            about,
            users,
            linux: linux::Counters::default(),
            darwin: darwin::Counters::default(),
            rates: Rates::default(),
            disks: (None, Vec::new()),
            processes: (None, Vec::new()),
            workloads: Vec::new(),
            containers: MetadataCache::default(),
            began: HashMap::new(),
            repositories: HashMap::new(),
        };
        this.darwin.learn(&this.about);
        this.snapshot(host)?;
        this.processes.0 = None;
        std::thread::sleep(baseline);
        Ok(this)
    }

    /// Measure the machine.
    pub fn snapshot(&mut self, host: &mut impl Asks) -> std::io::Result<Snapshot> {
        let answer = host.ask("system")?;
        let now = Instant::now();
        let mut snap = Snapshot {
            t: SystemTime::now(),
            host: self.host(&answer),
            ..Snapshot::default()
        };
        match self.system {
            System::Linux => self.linux.system(&answer, &mut self.rates, &mut snap),
            System::Darwin => self.darwin.system(&answer, now, &mut self.rates, &mut snap),
        }
        if due(self.disks.0, now, DISKS) {
            let answer = host.ask("disks")?;
            let mounts = answer.get("mounts");
            let df = answer.get("df");
            self.disks = (
                Some(now),
                match self.system {
                    System::Linux => linux::disks(&mounts, &df),
                    System::Darwin => darwin::disks(&mounts, &df),
                },
            );
        }
        if due(self.processes.0, now, PROCESSES) {
            let answer = host.ask("processes")?;
            let Processes {
                list,
                began,
                workloads,
            } = match self.system {
                System::Linux => self.linux.processes(&answer, &self.about, &self.users),
                System::Darwin => self.darwin.processes(&answer, now),
            };
            self.processes = (Some(now), list);
            self.workloads = workloads;
            self.began = began;
            if self.system == System::Linux && self.containers.observe(&self.processes.1) {
                let answer = host.ask(&format!("containers {DOCKER_FORMAT}"))?;
                self.containers.update(&answer.get("containers"));
            }
            self.find_repositories(now, host)?;
            // A host that is slow to list them is not asked again at once.
            self.processes.0 = Some(Instant::now());
        }
        snap.disks.clone_from(&self.disks.1);
        snap.procs.clone_from(&self.processes.1);
        snap.workloads.clone_from(&self.workloads);
        snap.containers.clone_from(self.containers.entries());
        Ok(snap)
    }

    fn host(&self, system: &Answer) -> HostInfo {
        let home = self.about.line("home");
        let mut host = match self.system {
            System::Linux => linux::host(&self.about, system),
            System::Darwin => darwin::host(&self.about),
        };
        host.os = format!("{} {}", host.os, self.arch).trim().to_owned();
        host.home = home;
        host
    }

    /// Learn which checkout each working directory is in.
    fn find_repositories(&mut self, now: Instant, host: &mut impl Asks) -> std::io::Result<()> {
        self.repositories
            .retain(|_, (at, _)| now.duration_since(*at) < REPOSITORIES);
        let mut asked = 0;
        for process in &mut self.processes.1 {
            let Some(cwd) = process.cwd.as_deref().filter(|cwd| can_look_up(cwd)) else {
                continue;
            };
            if !self.repositories.contains_key(cwd) {
                if asked == LOOKUPS {
                    continue;
                }
                asked += 1;
                let answer = host.ask(&format!("repository {cwd}"))?;
                self.repositories
                    .insert(cwd.to_owned(), (now, repository(&answer)));
            }
            process.project = self.repositories[cwd].1.clone();
        }
        Ok(())
    }

    /// Signal the targets that still are the processes that were shown.
    pub fn signal(
        &self,
        signal: Signal,
        targets: &[Target],
        host: &mut impl Asks,
    ) -> std::io::Result<Vec<Refusal>> {
        let shown = |target: &Target| {
            let process = self.processes.1.iter().find(|p| p.pid == target.pid)?;
            // One that was not there when last asked is gone, or another.
            (process.start_time == target.start).then(|| self.began.get(&target.pid))?
        };
        let mut request = format!("signal {}", signal.name());
        let mut refusals = Vec::new();
        for target in targets {
            if target.pid <= 1 {
                refusals.push(Refusal {
                    target: target.clone(),
                    reason: "the system depends on it".into(),
                });
            } else if let Some(began) = shown(target) {
                request.push_str(&format!(" {}:{began}", target.pid));
            }
        }
        if !request.contains(':') {
            return Ok(refusals);
        }
        let answer = host.ask(&request)?;
        refusals.extend(answer.0.iter().filter_map(|(title, _)| {
            let (pid, said) = title.strip_prefix("refused ")?.split_once(' ')?;
            let pid: u32 = pid.parse().ok()?;
            let target = targets.iter().find(|target| target.pid == pid)?.clone();
            let reason = match said.to_lowercase() {
                text if text.contains("not permitted") => "permission denied".into(),
                _ => said.rsplit(": ").next().unwrap_or(said).to_owned(),
            };
            Some(Refusal { target, reason })
        }));
        Ok(refusals)
    }
}

fn due(last: Option<Instant>, now: Instant, every: Duration) -> bool {
    last.is_none_or(|last| now.duration_since(last) >= every)
}

/// A directory that can be sent on one line and read back as it was.
fn can_look_up(path: &str) -> bool {
    path.starts_with('/')
        && path != "/"
        && path.trim() == path
        && !path.chars().any(char::is_control)
        && !path.ends_with(" (deleted)")
}

fn repository(answer: &Answer) -> Option<ProjectIdentity> {
    let checkout = answer.line("checkout")?;
    let (host, repo) = answer
        .line("origin")
        .and_then(|origin| remote_identity(&origin))
        .unwrap_or_else(|| {
            let name = checkout.rsplit('/').next().unwrap_or_default();
            (String::new(), name.to_owned())
        });
    Some(ProjectIdentity {
        host,
        repo,
        checkout,
    })
}

/// User names by number, from `/etc/passwd`.
fn users(passwd: &str) -> HashMap<u32, String> {
    let entry = |line: &str| {
        let mut fields = line.split(':');
        let name = fields.next()?.to_owned();
        Some((fields.nth(1)?.parse().ok()?, name))
    };
    passwd.lines().filter_map(entry).collect()
}

/// Counters that only grow, and when they were read in seconds of any clock.
#[derive(Default)]
struct Rates {
    at: Option<f64>,
    interfaces: HashMap<String, (u64, u64)>,
    disk: Option<(u64, u64)>,
}

impl Rates {
    /// Seconds since the last reading.
    fn elapsed(&mut self, at: f64) -> Option<f64> {
        let before = self.at.replace(at)?;
        Some((at - before).max(0.001))
    }

    fn interface(
        &mut self,
        name: &str,
        is_up: bool,
        (rx_bytes, tx_bytes): (u64, u64),
        dt: Option<f64>,
    ) -> InterfaceTick {
        let before = self
            .interfaces
            .insert(name.to_owned(), (rx_bytes, tx_bytes));
        let (rx_rate, tx_rate) = match (before, dt) {
            (Some((rx, tx)), Some(dt)) => (rate(rx, rx_bytes, dt), rate(tx, tx_bytes, dt)),
            _ => (0., 0.),
        };
        InterfaceTick {
            name: name.to_owned(),
            is_up,
            rx_bytes,
            tx_bytes,
            rx_rate,
            tx_rate,
        }
    }

    fn disk(&mut self, (read, write): (u64, u64), dt: Option<f64>) -> crate::collect::DiskIoTick {
        let before = self.disk.replace((read, write));
        let (read_rate, write_rate) = match (before, dt) {
            (Some((r, w)), Some(dt)) => (rate(r, read, dt), rate(w, write, dt)),
            _ => (0., 0.),
        };
        crate::collect::DiskIoTick {
            read_bytes_total: read,
            write_bytes_total: write,
            read_rate,
            write_rate,
        }
    }
}

fn rate(before: u64, now: u64, dt: f64) -> f64 {
    now.saturating_sub(before) as f64 / dt
}

/// A row of `df -kP`: its mount point and how much it holds and has left.
fn df_rows(text: &str) -> impl Iterator<Item = (&str, &str, u64, u64)> {
    text.lines().filter_map(|line| {
        let mut rest = line;
        let mut field = || {
            rest = rest.trim_start();
            let (word, after) = rest.split_once(char::is_whitespace)?;
            rest = after;
            Some(word)
        };
        let device = field()?;
        let total: u64 = field()?.parse().ok()?;
        field()?;
        let available: u64 = field()?.parse().ok()?;
        field()?;
        Some((device, rest.trim(), total * 1024, available * 1024))
    })
}

fn disk(
    mount_point: &str,
    device: &str,
    fs_type: &str,
    (total, available): (u64, u64),
    read_only: bool,
) -> DiskUsageTick {
    let used = total.saturating_sub(available);
    DiskUsageTick {
        mount_point: mount_point.to_owned(),
        device: device.to_owned(),
        fs_type: fs_type.to_owned(),
        total_bytes: total,
        used_bytes: used,
        available_bytes: available,
        usage_pct: if total == 0 {
            0.
        } else {
            used as f32 / total as f32 * 100.
        },
        read_only,
        store: DiskUsageTick::apfs_container(device, fs_type),
    }
}
