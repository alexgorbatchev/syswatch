//! The app's panels as data.
//!
//! Each panel is built from the snapshot shown, the history and the stretch of
//! it its frontend draws. The process panel lives in
//! [`crate::procs`], which the CLI shares.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use crate::collect::{MemPressureLevel, PowerTick, PressureTick, Snapshot};
use crate::format;
use crate::history::{History, Placed, Track};
use crate::process_tree::{Forest, GroupMode, RowKey, Tree};
use crate::row_history::Use;
use crate::series::{perceptual, Series, Timing};
use crate::tone::Tone;

/// Near where processors start to throttle.
const HOT: f32 = 85.0;

/// A series with about `detail` points.
fn fixed(
    history: &History,
    track: &Track,
    detail: usize,
    ceiling: f64,
    shown: impl Fn(f64) -> f64,
) -> Series {
    let average = shown(history.average(track));
    let mut placed = history.tracked(track, detail);
    let points = std::mem::take(&mut placed.points).into_iter();
    let latest = shown(track.last().unwrap_or(0.0));
    Series::fixed(
        points.map(|(place, value)| (place, shown(value))),
        average,
        ceiling,
    )
    .timed(timing(placed, latest))
}

fn rate(history: &History, track: &Track, detail: usize) -> Series {
    let mut placed = history.tracked(track, detail);
    let points = std::mem::take(&mut placed.points);
    let latest = track.last().unwrap_or(0.0).max(0.0);
    Series::rate(points, history.average(track)).timed(timing(placed, latest))
}

/// When the points of a series are, and its newest reading.
fn timing(placed: Placed, latest: f64) -> Timing {
    Timing {
        step: placed.step.as_secs(),
        slots: placed.slots,
        covers: placed.covers.as_secs_f64(),
        until: placed.until,
        latest,
    }
}

/// The time that graphs cover.
fn span(history: &History) -> Option<Duration> {
    history.axis().map(|axis| axis.covers())
}

#[derive(Debug, Clone, PartialEq)]
pub struct CpuPanel {
    /// The processor and its core count.
    pub subtitle: String,
    pub hostname: String,
    pub uptime: String,
    pub usage: f32,
    pub load: [f32; 3],
    pub graph: Series,
    pub span: Option<Duration>,
    pub vitals: Vitals,
}

impl CpuPanel {
    pub fn new(snap: &Snapshot, history: &History, detail: usize) -> Self {
        let model = format::cpu_model(&snap.host.cpu_model);
        Self {
            subtitle: match snap.cpu.per_core.len() {
                0 => model.into(),
                cores => format!("{model} · {cores} threads"),
            },
            hostname: snap.host.hostname.clone(),
            uptime: format::uptime(snap.host.uptime_secs),
            usage: snap.cpu.usage_pct,
            load: [snap.cpu.load_1, snap.cpu.load_5, snap.cpu.load_15],
            graph: fixed(history, &history.cpu, detail, 100.0, |pct| {
                pct.clamp(0.0, 100.0)
            }),
            span: span(history),
            vitals: Vitals::new(&snap.power, snap.pressure.as_ref()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Vitals {
    pub temperature: Option<Temperature>,
    pub fan_rpm: Option<u32>,
    pub power_w: Option<f32>,
    /// Time tasks waited for CPU. `None` where the platform cannot say.
    pub cpu_pressure: Option<f32>,
    pub throttle: Option<Throttle>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Temperature {
    pub celsius: f32,
    pub hot: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Throttle {
    None,
    /// Clocks limited to this percentage of nominal speed.
    Capped(u32),
}

impl Vitals {
    fn new(power: &PowerTick, pressure: Option<&PressureTick>) -> Self {
        Self {
            temperature: power
                .thermal_zones
                .iter()
                .map(|zone| zone.temp_c)
                .filter(|celsius| celsius.is_finite())
                .max_by(f32::total_cmp)
                .map(|celsius| Temperature {
                    celsius,
                    hot: celsius >= HOT,
                }),
            fan_rpm: power.fans.iter().map(|fan| fan.rpm).max(),
            power_w: power.system_power_w,
            cpu_pressure: pressure.map(|p| p.cpu_some),
            // A CPU speed limit, not an amount of throttling: 100 is flat out.
            throttle: power.thermal_throttle_pct.map(|limit| match limit {
                limit if limit < 100 => Throttle::Capped(limit),
                _ => Throttle::None,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeterKind {
    /// High is bad.
    Load,
    /// High is good.
    Headroom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Meter {
    pub label: String,
    pub bytes: u64,
    pub share: f32,
    pub kind: MeterKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemPanel {
    pub total: u64,
    pub meters: [Meter; 3],
    pub resident: Series,
    pub pressure: Option<PressureTick>,
    pub level: Option<MemPressureLevel>,
    pub span: Option<Duration>,
}

impl MemPanel {
    pub fn new(snap: &Snapshot, history: &History, detail: usize) -> Self {
        let mem = &snap.mem;
        let total = mem.total_bytes;
        // Derived: macOS reports available memory as ~0 because spare pages
        // are always held as cache.
        let free = total.saturating_sub(mem.used_bytes);
        let meter = |label: &str, bytes: u64, of: u64, kind| Meter {
            label: label.into(),
            bytes,
            share: if of > 0 {
                bytes as f32 / of as f32
            } else {
                0.0
            },
            kind,
        };
        Self {
            total,
            meters: [
                meter("used", mem.used_bytes, total, MeterKind::Load),
                meter("free", free, total, MeterKind::Headroom),
                // Swap is measured against the swap space, not against RAM.
                meter(
                    "swap",
                    mem.swap_used_bytes,
                    mem.swap_total_bytes,
                    MeterKind::Load,
                ),
            ],
            resident: fixed(
                history,
                &history.memory,
                detail,
                total.max(1) as f64,
                |used| used,
            ),
            pressure: snap.pressure,
            level: mem.pressure_level,
            span: span(history),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetPanel {
    pub interface: String,
    pub interfaces_up: usize,
    pub down: Series,
    pub up: Series,
    pub span: Option<Duration>,
}

impl NetPanel {
    pub fn new(snap: &Snapshot, history: &History, detail: usize) -> Self {
        let up = || snap.net.iter().filter(|i| i.is_up);
        let mut down_series = rate(history, &history.net_down, detail);
        let mut up_series = rate(history, &history.net_up, detail);
        Series::share_ceiling(&mut down_series, &mut up_series);
        // The moment shown, which is not always the last of the graph.
        down_series.current = snap.net.iter().map(|i| i.rx_rate).sum();
        up_series.current = snap.net.iter().map(|i| i.tx_rate).sum();
        Self {
            interface: up()
                // Idle links tie on rate; the one that carried most stays named.
                .max_by(|a, b| {
                    (a.rx_rate + a.tx_rate)
                        .total_cmp(&(b.rx_rate + b.tx_rate))
                        .then((a.rx_bytes + a.tx_bytes).cmp(&(b.rx_bytes + b.tx_bytes)))
                })
                .map_or_else(|| "no link".into(), |i| i.name.clone()),
            interfaces_up: up().count(),
            down: down_series,
            up: up_series,
            span: span(history),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Core {
    pub index: usize,
    pub usage: f32,
    /// Perceptually scaled to 0..=1.
    pub graph: Series,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoresPanel {
    pub usage: f32,
    pub span: Option<Duration>,
    /// Every core, in topology order.
    pub cores: Vec<Core>,
}

impl CoresPanel {
    pub fn new(snap: &Snapshot, history: &History, detail: usize) -> Self {
        Self {
            usage: snap.cpu.usage_pct,
            span: span(history),
            cores: snap
                .cpu
                .per_core
                .iter()
                .enumerate()
                .map(|(index, &usage)| Core {
                    index,
                    usage,
                    graph: history
                        .cores
                        .get(index)
                        .map(|core| {
                            fixed(history, core, detail, 1.0, |pct| perceptual(pct / 100.0))
                        })
                        .unwrap_or_default(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Volume {
    pub mount: String,
    pub used: u64,
    pub total: u64,
    /// 0..=100.
    pub usage: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiskPanel {
    pub device: String,
    pub read: Series,
    pub write: Series,
    pub span: Option<Duration>,
    pub volumes: Vec<Volume>,
}

impl DiskPanel {
    pub fn new(snap: &Snapshot, history: &History, detail: usize) -> Self {
        let mut read = rate(history, &history.disk_read, detail);
        let mut write = rate(history, &history.disk_write, detail);
        Series::share_ceiling(&mut read, &mut write);
        read.current = snap.disk_io.read_rate;
        write.current = snap.disk_io.write_rate;
        // Where the root shares its container, as on macOS, the machine is
        // named by its startup disk; elsewhere by its largest.
        let startup = snap
            .disks
            .iter()
            .find(|d| d.mount_point == "/" && !d.store.is_empty());
        Self {
            device: startup
                .or_else(|| snap.disks.iter().max_by_key(|d| d.total_bytes))
                .map_or_else(|| "disk".into(), |d| d.device.clone()),
            read,
            write,
            span: span(history),
            volumes: Self::volumes(snap),
        }
    }

    /// One a mount point, and one a container whose volumes share its space,
    /// under the mount point nearest the root.
    fn volumes(snap: &Snapshot) -> Vec<Volume> {
        // A mount can cover another at the same path, as a filesystem covers
        // its automount; both report the one that shows.
        let mut mounts = BTreeSet::new();
        let mut stores = HashMap::new();
        let mut volumes: Vec<Volume> = Vec::new();
        for d in snap
            .disks
            .iter()
            .filter(|d| d.total_bytes > 0 && mounts.insert(&d.mount_point))
        {
            let volume = Volume {
                mount: d.mount_point.clone(),
                used: d.used_bytes,
                total: d.total_bytes,
                usage: d.usage_pct,
            };
            if !d.store.is_empty() {
                if let Some(&at) = stores.get(&d.store) {
                    let shown: &mut Volume = &mut volumes[at];
                    if volume.mount.len() < shown.mount.len() {
                        *shown = volume;
                    }
                    continue;
                }
                stores.insert(&d.store, volumes.len());
            }
            volumes.push(volume);
        }
        volumes
    }
}

/// A machine among others.
#[derive(Debug, Clone, PartialEq)]
pub struct HostPanel {
    /// Aggregate CPU, 0..=100.
    pub usage: f32,
    pub cpu: Series,
    pub used: u64,
    pub total: u64,
    pub memory: Series,
    pub down: Series,
    pub up: Series,
    /// The volume with the least room, by share.
    pub fullest: Option<Volume>,
}

impl HostPanel {
    pub fn new(snap: &Snapshot, history: &History, detail: usize) -> Self {
        let cpu = CpuPanel::new(snap, history, detail);
        let memory = MemPanel::new(snap, history, detail);
        let net = NetPanel::new(snap, history, detail);
        let volumes = DiskPanel::new(snap, history, detail).volumes;
        Self {
            usage: cpu.usage,
            cpu: cpu.graph,
            used: memory.meters[0].bytes,
            total: memory.total,
            memory: memory.resident,
            down: net.down,
            up: net.up,
            fullest: volumes
                .into_iter()
                .max_by(|a, b| a.usage.total_cmp(&b.usage)),
        }
    }
}

/// A row's use of the machine over time.
#[derive(Debug, Clone, PartialEq)]
pub struct RowUse {
    pub cpu: Series,
    pub memory: Series,
}

impl RowUse {
    /// Of a machine with `total` memory. Scaled so that what uses little can be told
    /// from nothing.
    pub fn new(history: &History, key: &RowKey, total: u64) -> Self {
        Self {
            cpu: Self::cpu(history, key),
            memory: Self::memory(history, key, total),
        }
    }

    /// Its CPU alone.
    pub fn cpu(history: &History, key: &RowKey) -> Series {
        Self::series(history, key, |used| f64::from(used.cpu) / 100.0)
    }

    /// Its memory alone.
    pub fn memory(history: &History, key: &RowKey, total: u64) -> Series {
        let total = total.max(1) as f64;
        Self::series(history, key, |used| used.memory as f64 / total)
    }

    /// Its download and upload rates over time, sharing one ceiling.
    pub fn network(history: &History, key: &RowKey) -> (Series, Series) {
        Self::duplex(history, key, |used| {
            (f64::from(used.net_down), f64::from(used.net_up))
        })
    }

    /// Its disk read and write rates over time, sharing one ceiling.
    pub fn disk(history: &History, key: &RowKey) -> (Series, Series) {
        Self::duplex(history, key, |used| {
            (f64::from(used.disk_read), f64::from(used.disk_write))
        })
    }

    fn series(history: &History, key: &RowKey, share: impl Fn(&Use) -> f64) -> Series {
        let Some(axis) = history.axis() else {
            return Series::fixed([], 0.0, 1.0);
        };
        let points = history
            .row_iter(key)
            .filter_map(|(t, used)| Some((axis.place(t)?, perceptual(share(&used)))));
        Series::fixed(points, 0.0, 1.0)
    }

    fn duplex(
        history: &History,
        key: &RowKey,
        pair: impl Fn(&Use) -> (f64, f64),
    ) -> (Series, Series) {
        let Some(axis) = history.axis() else {
            return (Series::default(), Series::default());
        };
        if !history.row_iter(key).any(|(_, used)| {
            let (a, b) = pair(&used);
            a > 0.0 || b > 0.0
        }) {
            return (Series::default(), Series::default());
        }
        let mut up = Vec::new();
        let mut down = Vec::new();
        for (t, used) in history.row_iter(key) {
            let Some(place) = axis.place(t) else {
                continue;
            };
            let (a, b) = pair(&used);
            up.push((place, a));
            down.push((place, b));
        }
        let mut a = Series::rate(up, 0.0);
        let mut b = Series::rate(down, 0.0);
        Series::share_ceiling(&mut a, &mut b);
        (a, b)
    }

    /// The memory of one row on several machines, each with its history, the row of its
    /// own tree and its memory, of what they have together.
    pub fn memory_together(parts: &[(&History, &RowKey, u64)]) -> Series {
        let axes: Vec<_> = parts.iter().filter_map(|part| part.0.axis()).collect();
        let Some(axis) = axes.iter().max_by_key(|axis| axis.covers()) else {
            return Series::fixed([], 0.0, 1.0);
        };
        // Each machine has a clock of its own, and is measured at its own times.
        let used: Vec<Vec<(Duration, u64)>> = parts
            .iter()
            .filter_map(|(history, key, _)| {
                let until = history.newest()?;
                let used = history.row(key).into_iter();
                let ago = |t| until.duration_since(t).unwrap_or_default();
                Some(used.map(|(t, used)| (ago(t), used.memory)).collect())
            })
            .collect();
        let then = |ago: Duration| -> u64 {
            let last = |used: &Vec<(Duration, u64)>| {
                let began = used.partition_point(|one| one.0 >= ago);
                used[..began].last().map_or(0, |one| one.1)
            };
            used.iter().map(last).sum()
        };
        let total: u64 = parts.iter().map(|part| part.2).sum();
        let longest = used.iter().max_by_key(|used| used.len());
        let points = longest.into_iter().flatten().filter_map(|(ago, _)| {
            let share = then(*ago) as f64 / total.max(1) as f64;
            Some((
                axis.place(axis.until.checked_sub(*ago)?)?,
                perceptual(share),
            ))
        });
        Series::fixed(points, 0.0, 1.0)
    }
}

/// What the running SysWatch application row uses on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfUse {
    /// Share of whole-machine CPU, formatted like a process row.
    pub cpu: String,
    /// Emphasis for SysWatch's whole-machine CPU load.
    pub cpu_tone: Tone,
    /// Resident memory in 1024-based units (e.g. `274.0 MB`).
    pub memory: String,
    /// Emphasis for SysWatch's own resident memory.
    pub memory_tone: Tone,
    /// Hover explanation of the scope, CPU share and RSS.
    pub tip: String,
}

impl SelfUse {
    /// Read the application row containing SysWatch from the local process tree.
    pub fn of(snap: &Snapshot, forest: &Forest, pid: u32) -> Option<Self> {
        let totals = Tree::new(snap, forest, GroupMode::Project).application_totals(pid)?;
        let cpu = crate::procs::cpu_span(totals.cpu_pct).text.into_owned();
        let cpu_tone = match totals.cpu_pct {
            Some(pct) if pct >= crate::tone::CPU_WARN => Tone::Critical,
            Some(pct) if pct >= crate::tone::LABEL_ACTIVE => Tone::Warn,
            _ => Tone::Muted,
        };
        let memory = format::bytes(totals.mem_rss);
        let memory_tone = Tone::memory(totals.mem_rss);
        let tip = format!("SysWatch and grouped helpers\nCPU {cpu} · {memory} RSS");
        Some(Self {
            cpu,
            cpu_tone,
            memory,
            memory_tone,
            tip,
        })
    }
}

#[cfg(test)]
mod tests;
