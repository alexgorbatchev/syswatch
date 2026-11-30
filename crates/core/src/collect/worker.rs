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
        self.wake();
    }

    /// Have the worker look at its knobs now, whatever it waits for.
    fn wake(&self) {
        if let Some(worker) = &self.join {
            worker.thread().unpark();
        }
    }
}

impl Drop for CollectorHandle {
    fn drop(&mut self) {
        self.ctrl.stop.store(true, Ordering::Relaxed);
        self.wake();
        // Do not join: a subprocess inside `sample()` is bounded by
        // `command::PERIODIC_TIMEOUT`, but quitting should never wait
        // for it. The thread dies with the process.
        let _ = self.join.take();
    }
}

fn run_loop(tx: Sender<Snapshot>, ctrl: Arc<Control>, tick_ms: u64, probes: Probes) {
    let mut collector = Collector::new(tick_ms, probes);
    let tick = Duration::from_millis(tick_ms.clamp(MIN_TICK_MS, MAX_TICK_MS));
    // Any sooner, and the first sample would read an idle machine.
    let mut next_sample = Instant::now() + sysinfo::MINIMUM_CPU_UPDATE_INTERVAL;
    loop {
        if ctrl.stop.load(Ordering::Relaxed) {
            return;
        }
        let paused = ctrl.paused.load(Ordering::Relaxed);
        // A turned knob ends either wait, so nothing is looked at meanwhile.
        match wait(Instant::now(), next_sample, paused) {
            Wait::UntilTold => std::thread::park(),
            Wait::For(due_in) => std::thread::park_timeout(due_in),
            Wait::No => {
                if !deliver(&tx, collector.sample()) {
                    return;
                }
                next_sample = Instant::now() + tick;
            }
        }
    }
}

/// What the worker waits for before its next sample.
#[derive(Debug, PartialEq, Eq)]
enum Wait {
    /// It is paused.
    UntilTold,
    /// The sample is due in this long.
    For(Duration),
    No,
}

fn wait(now: Instant, next_sample: Instant, paused: bool) -> Wait {
    match next_sample.checked_duration_since(now) {
        _ if paused => Wait::UntilTold,
        Some(due_in) if !due_in.is_zero() => Wait::For(due_in),
        _ => Wait::No,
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
    fn a_resumed_worker_samples_again() {
        let handle = CollectorHandle::spawn(100, Probes::PROCESSES);
        first(&handle);
        handle.set_paused(true);
        std::thread::sleep(Duration::from_millis(400));
        while handle.snapshots().try_recv().is_ok() {}
        handle.set_paused(false);
        first(&handle);
    }

    /// It sleeps through to its sample instead of waking to look at its knobs.
    #[test]
    fn a_worker_waits_until_its_sample_is_due() {
        let now = Instant::now();
        let second = Duration::from_secs(1);
        assert_eq!(wait(now, now + second, false), Wait::For(second));
        assert_eq!(wait(now, now, false), Wait::No);
        assert_eq!(wait(now + second, now, false), Wait::No);
        for due in [now, now + second] {
            assert_eq!(wait(now, due, true), Wait::UntilTold);
        }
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
