//! The charts: the overview's cards, or one subsystem's page.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, EventEmitter, Pixels, Render, ScrollHandle,
    Window,
};
use syswatch_core::collect::Snapshot;
use syswatch_core::history::History;
use syswatch_core::panels::{CoresPanel, CpuPanel, DiskPanel, MemPanel, NetPanel};
use syswatch_core::series::EasedCeiling;

use super::{cards, pages};
use crate::command::{Show, View};
use crate::components::{quiet, scrolled};
use crate::layout::{cards_across, CARD, CARD_SAMPLES, GAP, PAGE_SAMPLES};
use crate::monitor::Monitor;

/// Runs when a card is pressed.
pub(super) type OnShow = Box<dyn Fn(&mut App)>;

pub(super) struct Dashboard {
    monitor: Entity<Monitor>,
    view: View,
    scroll: ScrollHandle,
    net_ceiling: EasedCeiling,
    disk_ceiling: EasedCeiling,
    /// A sample arrived since the ceilings last moved. Redraws for other
    /// reasons must not speed the easing up.
    sampled: bool,
}

impl EventEmitter<Show> for Dashboard {}

impl Dashboard {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        cx.observe(&monitor, |this, _, cx| {
            this.sampled = true;
            cx.notify();
        })
        .detach();
        Self {
            monitor,
            view: View::default(),
            scroll: ScrollHandle::new(),
            net_ceiling: EasedCeiling::default(),
            disk_ceiling: EasedCeiling::default(),
            sampled: true,
        }
    }

    pub fn show(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.scroll = ScrollHandle::new();
        // Each view shows its own span of samples.
        self.net_ceiling = EasedCeiling::default();
        self.disk_ceiling = EasedCeiling::default();
        cx.notify();
    }

    fn net(&mut self, snap: &Snapshot, history: &History, samples: usize) -> NetPanel {
        let mut panel = NetPanel::new(snap, history, samples);
        let ceiling = ease(&mut self.net_ceiling, panel.down.ceiling, self.sampled);
        panel.down.ceiling = ceiling;
        panel.up.ceiling = ceiling;
        panel
    }

    fn disk(&mut self, snap: &Snapshot, history: &History, samples: usize) -> DiskPanel {
        let mut panel = DiskPanel::new(snap, history, samples);
        let ceiling = ease(&mut self.disk_ceiling, panel.read.ceiling, self.sampled);
        panel.read.ceiling = ceiling;
        panel.write.ceiling = ceiling;
        panel
    }

    fn overview(
        &mut self,
        snap: &Snapshot,
        history: &History,
        width: Pixels,
        this: &Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let opener = |view: View| -> OnShow {
            let this = this.clone();
            Box::new(move |cx| this.update(cx, |_, cx| cx.emit(Show(view))))
        };
        let net = self.net(snap, history, CARD_SAMPLES);
        let disk = self.disk(snap, history, CARD_SAMPLES);
        let cpu = cards::cpu(
            &CpuPanel::new(snap, history, CARD_SAMPLES),
            &CoresPanel::new(snap, history, CARD_SAMPLES),
            opener(View::Cpu),
            cx,
        );
        let memory = cards::memory(
            &MemPanel::new(snap, history, CARD_SAMPLES),
            opener(View::Memory),
            cx,
        );
        let network = cards::network(&net, opener(View::Network), cx);
        let disk = cards::disk(&disk, opener(View::Disk), cx);
        div()
            .grid()
            .w_full()
            .grid_cols(cards_across(width) as u16)
            .gap(GAP)
            .children([cpu, memory, network, disk].map(|card| card.h(CARD)))
            .into_any_element()
    }
}

/// Ceilings move once per sample, and never below the trace being drawn.
fn ease(ceiling: &mut EasedCeiling, target: f64, sampled: bool) -> f64 {
    if sampled {
        ceiling.follow(target)
    } else {
        ceiling.current().max(target)
    }
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, monitor) = (cx.entity(), self.monitor.clone());
        let app: &App = cx;
        let monitor = monitor.read(app);
        let (snap, history) = (monitor.snapshot.clone(), &monitor.history);
        let Some(snap) = snap else {
            return div()
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .child(quiet("Taking the first sample…", app))
                .into_any_element();
        };
        let width = window.viewport_size().width;
        let view = match self.view {
            View::Cpu => pages::cpu(
                &CpuPanel::new(&snap, history, PAGE_SAMPLES),
                &CoresPanel::new(&snap, history, CARD_SAMPLES),
                width,
                app,
            )
            .into_any_element(),
            View::Memory => {
                pages::memory(&MemPanel::new(&snap, history, PAGE_SAMPLES), app).into_any_element()
            }
            View::Network => {
                let net = self.net(&snap, history, PAGE_SAMPLES);
                pages::network(&net, app).into_any_element()
            }
            View::Disk => {
                let disk = self.disk(&snap, history, PAGE_SAMPLES);
                pages::disk(&disk, width, app).into_any_element()
            }
            View::Overview | View::Processes => self.overview(&snap, history, width, &this, app),
        };
        self.sampled = false;
        if self.view == View::Overview {
            view
        } else {
            scrolled("page", &self.scroll, view).into_any_element()
        }
    }
}
