//! The collector thread.
//!
//! `Collector::sample` does real work — a sysinfo process refresh,
//! `/proc` and sysfs reads, and on a budget `ss`, `systemctl`, `ioreg`
//! and friends. Running it on the UI thread meant every one of those
//! stalled input and rendering for its duration (issue #2). The
//! `Collector` now lives on its own thread and hands finished
//! `Snapshot`s to the UI over a channel; the UI never waits on it.
//!
//! The channel holds one snapshot. If the UI falls behind, the newest
//! sample replaces the one it has not read yet rather than queueing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

use super::collector::{Collector, Probes};
use super::model::Snapshot;

/// Allowed sample interval.
pub const MIN_TICK_MS: u64 = 100;
pub const MAX_TICK_MS: u64 = 5000;

/// Knobs the UI thread can turn while the worker runs.
struct Control {
    paused: AtomicBool,
    stop: AtomicBool,
}

/// UI-side handle to the collector thread.
pub struct CollectorHandle {
    rx: Receiver<Snapshot>,
    ctrl: Arc<Control>,
    join: Option<JoinHandle<()>>,
}

impl CollectorHandle {
    /// Spawn the collector thread. The `Collector` is constructed on
    /// the worker so none of its platform handles ever cross threads.
    /// The first sample is taken as soon as CPU use can be measured.
    pub fn spawn(tick_ms: u64, probes: Probes) -> Self {
        let (tx, rx) = async_channel::bounded::<Snapshot>(1);
        let ctrl = Arc::new(Control {
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let worker_ctrl = Arc::clone(&ctrl);
        let join = std::thread::Builder::new()
            .name("syswatch-collector".into())
            .spawn(move || run_loop(tx, worker_ctrl, tick_ms, probes))
            .expect("spawn collector thread");
        Self {
            rx,
            ctrl,
            join: Some(join),
        }
    }

    /// The newest finished snapshot, awaitable from any executor.
    pub fn snapshots(&self) -> Receiver<Snapshot> {
        self.rx.clone()
    }

    /// While paused the worker sleeps instead of sampling, so a paused
    /// screen costs nothing and no snapshots pile up behind it.
    pub fn set_paused(&self, paused: bool) {
        self.ctrl.paused.store(paused, Ordering::Relaxed);
    }
}

impl Drop for CollectorHandle {
    fn drop(&mut self) {
        self.ctrl.stop.store(true, Ordering::Relaxed);
        // Do not join: a subprocess inside `sample()` is bounded by
        // `command::PERIODIC_TIMEOUT`, but quitting should never wait
        // for it. The thread dies with the process.
        let _ = self.join.take();
    }
}

fn run_loop(tx: Sender<Snapshot>, ctrl: Arc<Control>, tick_ms: u64, probes: Probes) {
    let mut collector = Collector::new(tick_ms, probes);
    let tick = Duration::from_millis(tick_ms.clamp(MIN_TICK_MS, MAX_TICK_MS));
    // Poll the control flags at this granularity so pause, tick
    // changes and quit are picked up promptly without busy-waiting.
    const SLICE: Duration = Duration::from_millis(50);
    // Any sooner, and the first sample would read an idle machine.
    let mut next_sample = Instant::now() + sysinfo::MINIMUM_CPU_UPDATE_INTERVAL;
    loop {
        if ctrl.stop.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        if now < next_sample || ctrl.paused.load(Ordering::Relaxed) {
            std::thread::sleep(SLICE.min(next_sample.saturating_duration_since(now).max(SLICE)));
            continue;
        }
        if !deliver(&tx, collector.sample()) {
            return;
        }
        next_sample = Instant::now() + tick;
    }
}

/// Hand over a snapshot, replacing one nobody has read yet so the collector
/// never blocks on a slow consumer. Returns whether anyone is still listening.
fn deliver(tx: &Sender<Snapshot>, snap: Snapshot) -> bool {
    tx.force_send(snap).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(handle: &CollectorHandle) -> Snapshot {
        let started = Instant::now();
        loop {
            if let Ok(snap) = handle.snapshots().try_recv() {
                return snap;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "no snapshot");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn worker_delivers_a_first_snapshot_once_cpu_can_be_measured() {
        // Something to measure, whatever else the machine is doing.
        let done = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&done);
        let busy = std::thread::spawn(move || while !stop.load(Ordering::Relaxed) {});
        let handle = CollectorHandle::spawn(1000, Probes::PROCESSES);
        let snap = first(&handle);
        done.store(true, Ordering::Relaxed);
        busy.join().unwrap();
        assert!(snap.cpu.usage_pct > 0.0);
        assert!(!snap.cpu.per_core.is_empty() || snap.host.cpu_cores > 0);
    }

    #[test]
    fn paused_worker_stops_producing() {
        let handle = CollectorHandle::spawn(100, Probes::PROCESSES);
        first(&handle);
        handle.set_paused(true);
        // Anything already in flight lands within one slice.
        std::thread::sleep(Duration::from_millis(400));
        while handle.snapshots().try_recv().is_ok() {}
        std::thread::sleep(Duration::from_millis(400));
        assert!(
            handle.snapshots().try_recv().is_err(),
            "paused worker kept sampling"
        );
    }

    #[test]
    fn an_unread_snapshot_is_replaced_by_a_newer_one() {
        let (tx, rx) = async_channel::bounded(1);
        let at = |secs| Snapshot {
            t: std::time::UNIX_EPOCH + Duration::from_secs(secs),
            ..Default::default()
        };
        assert!(deliver(&tx, at(1)));
        assert!(deliver(&tx, at(2)));
        assert_eq!(rx.try_recv().unwrap().t, at(2).t);
        assert!(rx.try_recv().is_err());
        drop(rx);
        assert!(!deliver(&tx, at(3)), "a closed channel stops the worker");
    }
}
