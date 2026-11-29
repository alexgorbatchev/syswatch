//! The Dense view's panels as data.
//!
//! Each panel is built from a snapshot, the history and the number of graph
//! columns its frontend has room for. The process panel lives in
//! [`crate::procs`], which the CLI shares.

use std::time::Duration;

use crate::collect::{MemPressureLevel, PowerTick, PressureTick, Ring, Snapshot};
use crate::format;
use crate::history::History;
use crate::series::{perceptual, Series};

/// Temperatures worth a meter: nothing happens below 30°C and the machine has
/// already throttled by 100°C.
const THERMAL_RANGE: (f32, f32) = (30.0, 100.0);
const HOT: f32 = 85.0;

fn window(ring: &Ring<f64>) -> impl Iterator<Item = f64> + '_ {
    ring.iter().copied()
}

#[derive(Debug, Clone, PartialEq)]
pub struct CpuPanel {
    pub subtitle: String,
    pub host: String,
    pub usage: f32,
    pub load: [f32; 3],
    pub graph: Series,
    pub span: Option<Duration>,
    pub vitals: Vitals,
}

impl CpuPanel {
    pub fn new(snap: &Snapshot, history: &History, columns: usize) -> Self {
        let model = format::cpu_model(&snap.host.cpu_model);
        Self {
            subtitle: match snap.cpu.per_core.len() {
                0 => model.into(),
                cores => format!("{model} · {cores} cores"),
            },
            host: format!(
                "syswatch  {}  up {}",
                snap.host.hostname,
                format::uptime(snap.host.uptime_secs)
            ),
            usage: snap.cpu.usage_pct,
            load: [snap.cpu.load_1, snap.cpu.load_5, snap.cpu.load_15],
            graph: Series::fixed(
                window(&history.cpu).map(|v| v.clamp(0.0, 100.0)),
                columns,
                100.0,
            ),
            span: history.span(columns),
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
    /// Position within the range worth watching, 0..=1.
    pub share: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Throttle {
    None,
    /// Clocks limited to this percentage of nominal speed.
    Capped(u32),
}

impl Vitals {
    fn new(power: &PowerTick, pressure: Option<&PressureTick>) -> Self {
        let (cool, throttled) = THERMAL_RANGE;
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
                    share: ((celsius - cool) / (throttled - cool)).clamp(0.0, 1.0),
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
    pub footer: String,
}

impl MemPanel {
    pub fn new(snap: &Snapshot, history: &History, columns: usize) -> Self {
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
            resident: Series::fixed(window(&history.memory), columns, total.max(1) as f64),
            pressure: snap.pressure,
            level: mem.pressure_level,
            footer: if mem.swap_total_bytes > 0 {
                format!(
                    "swap {} / {}",
                    format::bytes(mem.swap_used_bytes),
                    format::bytes(mem.swap_total_bytes)
                )
            } else {
                format!("{} free", format::bytes(free))
            },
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
    pub fn new(snap: &Snapshot, history: &History, columns: usize) -> Self {
        let up = || snap.net.iter().filter(|i| i.is_up);
        let mut down_series = Series::rate(window(&history.net_down), columns);
        let mut up_series = Series::rate(window(&history.net_up), columns);
        Series::share_ceiling(&mut down_series, &mut up_series);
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
            span: history.span(columns),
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
    pub fn new(snap: &Snapshot, history: &History, columns: usize) -> Self {
        Self {
            usage: snap.cpu.usage_pct,
            span: history.span(columns),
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
                            .into_iter()
                            .flat_map(window)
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
    pub volumes: Vec<Volume>,
}

impl DiskPanel {
    pub fn new(snap: &Snapshot, history: &History, columns: usize) -> Self {
        let mut read = Series::rate(window(&history.disk_read), columns);
        let mut write = Series::rate(window(&history.disk_write), columns);
        Series::share_ceiling(&mut read, &mut write);
        Self {
            device: snap
                .disks
                .iter()
                .max_by_key(|d| d.total_bytes)
                .map_or_else(|| "disk".into(), |d| d.device.clone()),
            read,
            write,
            volumes: snap
                .disks
                .iter()
                .filter(|d| d.total_bytes > 0)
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

/// A group's recent share of the machine, perceptually scaled to 0..=1.
pub fn recent(history: &History, group: &crate::process_tree::GroupKey, columns: usize) -> Series {
    Series::fixed(
        history
            .group(group, columns)
            .into_iter()
            .map(|pct| perceptual(pct / 100.0)),
        columns,
        1.0,
    )
}

#[cfg(test)]
mod tests;
