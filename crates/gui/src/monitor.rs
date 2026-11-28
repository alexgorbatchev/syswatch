//! The sampled machine every view observes.

use std::rc::Rc;

use gpui::{Context, Task};
use syswatch_core::collect::{CollectorHandle, Probes, Snapshot};
use syswatch_core::history::History;
use syswatch_core::process_tree::ForestCache;

#[derive(Default)]
pub struct Monitor {
    pub history: History,
    /// The latest sample, once there is one.
    pub snapshot: Option<Rc<Snapshot>>,
    /// Process grouping for the displayed sample, shared by redraws.
    pub forests: ForestCache,
    paused: bool,
    collector: Option<CollectorHandle>,
    _receive: Option<Task<()>>,
}

impl Monitor {
    /// Sample this machine every `tick_ms` until dropped.
    pub fn live(tick_ms: u64, cx: &mut Context<Self>) -> Self {
        let collector = CollectorHandle::spawn(tick_ms, Probes::DENSE);
        let snapshots = collector.snapshots();
        let receive = cx.spawn(async move |this, cx| {
            while let Ok(snapshot) = snapshots.recv().await {
                if this.update(cx, |this, cx| this.push(snapshot, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            collector: Some(collector),
            _receive: Some(receive),
            ..Self::default()
        }
    }

    pub fn push(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.history.push(&snapshot);
        self.snapshot = Some(Rc::new(snapshot));
        cx.notify();
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        self.paused = !self.paused;
        if let Some(collector) = &self.collector {
            collector.set_paused(self.paused);
        }
        cx.notify();
    }
}
