//! The five panels above the process list.

use std::rc::Rc;

use gpui::{div, prelude::*, App, Context, Div, Entity, EventEmitter, Render, Window};
use syswatch_core::collect::Snapshot;
use syswatch_core::dense::{CoresPanel, CpuPanel, DiskPanel, MemPanel, NetPanel};
use syswatch_core::history::History;
use syswatch_core::series::EasedCeiling;

use super::panels::{self, Scene};
use super::{zoom_handler, ZoomRequested};
use crate::metrics::{Layout, Metrics, PanelId};
use crate::monitor::Monitor;
use crate::theme::Theme;

pub(super) struct Overview {
    monitor: Entity<Monitor>,
    zoom: Option<PanelId>,
    net_ceiling: EasedCeiling,
    disk_ceiling: EasedCeiling,
    /// A sample arrived since the ceilings last moved. Redraws for other
    /// reasons must not speed the easing up.
    sampled: bool,
}

impl EventEmitter<ZoomRequested> for Overview {}

impl Overview {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        cx.observe(&monitor, |this, _, cx| {
            this.sampled = true;
            cx.notify();
        })
        .detach();
        Self {
            monitor,
            zoom: None,
            net_ceiling: EasedCeiling::default(),
            disk_ceiling: EasedCeiling::default(),
            sampled: true,
        }
    }

    pub fn set_zoom(&mut self, zoom: Option<PanelId>, cx: &mut Context<Self>) {
        self.zoom = zoom;
        cx.notify();
    }

    fn net(&mut self, snap: &Snapshot, history: &History, columns: usize) -> NetPanel {
        let mut panel = NetPanel::new(snap, history, columns);
        let ceiling = ease(&mut self.net_ceiling, panel.down.ceiling, self.sampled);
        panel.down.ceiling = ceiling;
        panel.up.ceiling = ceiling;
        panel
    }

    fn disk(&mut self, snap: &Snapshot, history: &History, columns: usize) -> DiskPanel {
        let mut panel = DiskPanel::new(snap, history, columns);
        let ceiling = ease(&mut self.disk_ceiling, panel.read.ceiling, self.sampled);
        panel.read.ceiling = ceiling;
        panel.write.ceiling = ceiling;
        panel
    }

    fn panel(
        &mut self,
        id: PanelId,
        scene: &Scene,
        snap: &Snapshot,
        history: &History,
    ) -> gpui::AnyElement {
        let frame = scene.layout.frame(id);
        match id {
            PanelId::Cpu => {
                let data = CpuPanel::new(snap, history, frame.graph_columns());
                panels::cpu(&data, scene).into_any_element()
            }
            PanelId::Mem => {
                let data = MemPanel::new(snap, history, frame.graph_columns());
                panels::mem(&data, scene).into_any_element()
            }
            PanelId::Net => {
                let data = self.net(snap, history, frame.graph_columns());
                panels::net(&data, scene).into_any_element()
            }
            PanelId::Cores => {
                let data = CoresPanel::new(snap, history, panels::core_columns(frame));
                panels::cores(&data, scene).into_any_element()
            }
            PanelId::Disk => {
                let data = self.disk(snap, history, panels::disk_columns(frame));
                panels::disk(&data, scene).into_any_element()
            }
            PanelId::Procs => unreachable!("the process panel has its own pane"),
        }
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

impl Render for Overview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = Metrics::measure(window);
        let layout = Layout::new(window.viewport_size(), &metrics, self.zoom);
        let on_zoom = zoom_handler(cx);
        let monitor = self.monitor.clone();
        let app: &App = cx;
        let monitor = monitor.read(app);
        let Some(snap) = monitor.snapshot.as_ref().map(Rc::clone) else {
            return placeholder(app, &metrics);
        };
        let scene = Scene {
            theme: app.global::<Theme>().clone(),
            metrics,
            layout,
            paused: monitor.paused(),
            zoomed: self.zoom.is_some(),
            on_zoom,
        };
        let history = &monitor.history;
        let view = match self.zoom {
            Some(PanelId::Procs) => div(),
            Some(id) => div().child(self.panel(id, &scene, &snap, history)),
            None => {
                let mut pair = |left, right| {
                    div()
                        .flex()
                        .gap(layout.gap)
                        .child(self.panel(left, &scene, &snap, history))
                        .child(self.panel(right, &scene, &snap, history))
                };
                let middle = pair(PanelId::Mem, PanelId::Net);
                let lower = pair(PanelId::Cores, PanelId::Disk);
                div()
                    .flex()
                    .flex_col()
                    .child(self.panel(PanelId::Cpu, &scene, &snap, history))
                    .child(middle)
                    .child(lower)
            }
        };
        self.sampled = false;
        view
    }
}

fn placeholder(cx: &App, metrics: &Metrics) -> Div {
    div()
        .p(metrics.line)
        .text_color(cx.global::<Theme>().muted)
        .child("Taking the first sample…")
}
