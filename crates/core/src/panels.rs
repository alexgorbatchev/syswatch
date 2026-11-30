//! The app's panels as data.
//!
//! Each panel is built from the snapshot shown, the history and the stretch of
//! it its frontend draws. The process panel lives in
//! [`crate::procs`], which the CLI shares.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::collect::{MemPressureLevel, PowerTick, PressureTick, Snapshot};
use crate::format;
use crate::history::{History, Lens};
use crate::row_history::Use;
use crate::series::{perceptual, Series};

/// Near where processors start to throttle.
const HOT: f32 = 85.0;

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
    pub fn new(snap: &Snapshot, history: &History, lens: impl Into<Lens>) -> Self {
        let lens = lens.into();
        let columns = lens.samples;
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
            graph: Series::fixed(
                history
                    .samples(&history.cpu, lens)
                    .map(|v| v.clamp(0.0, 100.0)),
                columns,
                100.0,
            ),
            span: history.span(lens),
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
    pub fn new(snap: &Snapshot, history: &History, lens: impl Into<Lens>) -> Self {
        let lens = lens.into();
        let columns = lens.samples;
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
            resident: Series::fixed(
                history.samples(&history.memory, lens),
                columns,
                total.max(1) as f64,
            ),
            pressure: snap.pressure,
            level: mem.pressure_level,
            span: history.span(lens),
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
    pub fn new(snap: &Snapshot, history: &History, lens: impl Into<Lens>) -> Self {
        let lens = lens.into();
        let columns = lens.samples;
        let up = || snap.net.iter().filter(|i| i.is_up);
        let mut down_series = Series::rate(history.samples(&history.net_down, lens), columns);
        let mut up_series = Series::rate(history.samples(&history.net_up, lens), columns);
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
            span: history.span(lens),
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
    pub fn new(snap: &Snapshot, history: &History, lens: impl Into<Lens>) -> Self {
        let lens = lens.into();
        let columns = lens.samples;
        Self {
            usage: snap.cpu.usage_pct,
            span: history.span(lens),
            cores: snap
                .cpu
                .per_core
                .iter()
                .enumerate()
                .map(|(index, &usage)| Core {
                    index,
                    usage,
                    graph: Series::fixed(
                        history
                            .cores
                            .get(index)
                            .map(|core| history.samples(core, lens))
                            .unwrap_or_default()
                            .map(|pct| perceptual(pct / 100.0)),
                        columns,
                        1.0,
                    ),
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
    pub fn new(snap: &Snapshot, history: &History, lens: impl Into<Lens>) -> Self {
        let lens = lens.into();
        let columns = lens.samples;
        let mut read = Series::rate(history.samples(&history.disk_read, lens), columns);
        let mut write = Series::rate(history.samples(&history.disk_write, lens), columns);
        Series::share_ceiling(&mut read, &mut write);
        read.current = snap.disk_io.read_rate;
        write.current = snap.disk_io.write_rate;
        // A mount can cover another at the same path, as a filesystem covers
        // its automount; both report the one that shows.
        let mut mounts = BTreeSet::new();
        Self {
            device: snap
                .disks
                .iter()
                .max_by_key(|d| d.total_bytes)
                .map_or_else(|| "disk".into(), |d| d.device.clone()),
            read,
            write,
            span: history.span(lens),
            volumes: snap
                .disks
                .iter()
                .filter(|d| d.total_bytes > 0 && mounts.insert(&d.mount_point))
                .map(|d| Volume {
                    mount: d.mount_point.clone(),
                    used: d.used_bytes,
                    total: d.total_bytes,
                    usage: d.usage_pct,
                })
                .collect(),
        }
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
    pub fn new(snap: &Snapshot, history: &History, lens: impl Into<Lens>) -> Self {
        let lens = lens.into();
        let cpu = CpuPanel::new(snap, history, lens);
        let memory = MemPanel::new(snap, history, lens);
        let net = NetPanel::new(snap, history, lens);
        let volumes = DiskPanel::new(snap, history, lens).volumes;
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

/// A row's use of the machine over the last looks at its processes.
#[derive(Debug, Clone, PartialEq)]
pub struct RowUse {
    pub cpu: Series,
    pub memory: Series,
}

impl RowUse {
    /// `used`, oldest first, where there are `most` looks at the processes and
    /// `total` memory. Scaled so that what uses little can be told from nothing.
    pub fn new(used: &[Use], most: usize, total: u64) -> Self {
        let shares = |share: &dyn Fn(&Use) -> f64| {
            let shares: Vec<f64> = used.iter().map(|used| perceptual(share(used))).collect();
            Series::fixed(shares, most, 1.0)
        };
        Self {
            cpu: shares(&|used| f64::from(used.cpu) / 100.0),
            memory: shares(&|used| used.memory as f64 / total.max(1) as f64),
        }
    }
}

#[cfg(test)]
mod tests;
