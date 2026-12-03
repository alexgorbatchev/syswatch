//! The charts: the overview's cards, or one subsystem's page.

use ely_core::buttons::{Button, ButtonVariant};
use ely_core::theme::ControlSize;
use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, EventEmitter, Pixels, Render, ScrollHandle,
    StyleRefinement, Window,
};
use syswatch_core::collect::Snapshot;
use syswatch_core::history::History;
use syswatch_core::panels::{CoresPanel, CpuPanel, DiskPanel, MemPanel, NetPanel};
use syswatch_core::remote::{Host, Ssh};
use syswatch_core::series::EasedCeiling;

use super::cursor::Cursor;
use super::disk_space::{Analysis, Back};
use super::{cards, pages};
use crate::command::{Show, View};
use crate::components::{detail as points_for, marked, quiet, scrolled};
use crate::layout::{cards_across, CARD, CARD_DETAIL, GAP, PAGE_DETAIL};
use crate::monitor::Monitor;

/// Runs when a card is pressed.
pub(super) type OnShow = Box<dyn Fn(&mut App)>;

pub(super) struct Dashboard {
    monitor: Entity<Monitor>,
    host: Option<Host>,
    ssh: Ssh,
    analysis: Option<Entity<Analysis>>,
    analyzing: bool,
    view: View,
    /// Where charts are pointed at, as a share from their start.
    pointed: Option<f32>,
    scroll: ScrollHandle,
    net_ceiling: EasedCeiling,
    disk_ceiling: EasedCeiling,
    /// A sample arrived since the ceilings last moved. Redraws for other
    /// reasons must not speed the easing up.
    sampled: bool,
}

impl EventEmitter<Show> for Dashboard {}

impl Dashboard {
    pub fn editing_space(&self, window: &Window, cx: &App) -> bool {
        self.analyzing
            && self
                .analysis
                .as_ref()
                .is_some_and(|analysis| analysis.read(cx).editing(window, cx))
    }

    pub fn new(
        monitor: Entity<Monitor>,
        host: Option<Host>,
        ssh: Ssh,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&monitor, |this, _, cx| {
            this.sampled = true;
            cx.notify();
        })
        .detach();
        Self {
            monitor,
            host,
            ssh,
            analysis: None,
            analyzing: false,
            view: View::default(),
            pointed: None,
            scroll: ScrollHandle::new(),
            net_ceiling: EasedCeiling::default(),
            disk_ceiling: EasedCeiling::default(),
            sampled: true,
        }
    }

    fn analyze(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.analysis.is_none() {
            let analysis = cx.new(|cx| {
                Analysis::new(
                    self.host.clone(),
                    self.ssh.clone(),
                    self.monitor.clone(),
                    window,
                    cx,
                )
            });
            cx.subscribe(&analysis, |this, _, _: &Back, cx| {
                this.analyzing = false;
                cx.notify();
            })
            .detach();
            self.analysis = Some(analysis);
        }
        self.analyzing = true;
        cx.notify();
    }

    pub fn show(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.scroll = ScrollHandle::new();
        self.pointed = None;
        self.restart(cx);
    }

    /// Show another span of samples, whose ceilings are their own.
    fn restart(&mut self, cx: &mut Context<Self>) {
        self.net_ceiling = EasedCeiling::default();
        self.disk_ceiling = EasedCeiling::default();
        cx.notify();
    }

    /// Point at a place on the charts, or at none.
    pub fn point_at(&mut self, place: Option<f32>, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.pointed, place) != place {
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn pointed(&self) -> Option<f32> {
        self.pointed
    }

    /// Points across its charts' last minutes.
    fn detail(&self, cx: &App) -> usize {
        points_for(
            match self.view {
                View::Overview | View::Processes | View::AllHosts => CARD_DETAIL,
                _ => PAGE_DETAIL,
            },
            cx,
        )
    }

    fn net(&mut self, snap: &Snapshot, history: &History, detail: usize) -> NetPanel {
        let mut panel = NetPanel::new(snap, history, detail);
        let ceiling = ease(&mut self.net_ceiling, panel.down.ceiling, self.sampled);
        panel.down.ceiling = ceiling;
        panel.up.ceiling = ceiling;
        panel
    }

    fn disk(&mut self, snap: &Snapshot, history: &History, detail: usize) -> DiskPanel {
        let mut panel = DiskPanel::new(snap, history, detail);
        let ceiling = ease(&mut self.disk_ceiling, panel.read.ceiling, self.sampled);
        panel.read.ceiling = ceiling;
        panel.write.ceiling = ceiling;
        panel
    }

    fn overview(
        &mut self,
        snap: &Snapshot,
        history: &History,
        cursor: &Cursor,
        width: Pixels,
        this: &Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let opener = |view: View| -> OnShow {
            let this = this.clone();
            Box::new(move |cx| this.update(cx, |_, cx| cx.emit(Show(view))))
        };
        let detail = self.detail(cx);
        let net = self.net(snap, history, detail);
        let disk = self.disk(snap, history, detail);
        let cpu = cards::cpu(
            &CpuPanel::new(snap, history, detail),
            &CoresPanel::new(snap, history, 0),
            cursor,
            opener(View::Cpu),
            cx,
        );
        let memory = cards::memory(
            &MemPanel::new(snap, history, detail),
            cursor,
            opener(View::Memory),
            cx,
        );
        let network = cards::network(&net, cursor, opener(View::Network), cx);
        let disk = cards::disk(&disk, cursor, opener(View::Disk), cx);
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
        if self.view == View::Disk && self.analyzing {
            if let Some(analysis) = &self.analysis {
                return analysis
                    .clone()
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element();
            }
        }
        let (this, monitor) = (cx.entity(), self.monitor.clone());
        let app: &App = cx;
        let detail = self.detail(app);
        let entity = &monitor;
        let monitor = entity.read(app);
        let cursor = &Cursor::new(self.pointed, &this, entity, app);
        let (snap, history) = (monitor.shown().cloned(), monitor.charts());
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
                &CpuPanel::new(&snap, history, detail),
                &CoresPanel::new(&snap, history, CARD_DETAIL),
                cursor,
                width,
                app,
            )
            .into_any_element(),
            View::Memory => pages::memory(&MemPanel::new(&snap, history, detail), cursor, app)
                .into_any_element(),
            View::Network => {
                let net = self.net(&snap, history, detail);
                pages::network(&net, cursor, app).into_any_element()
            }
            View::Disk => {
                let disk = self.disk(&snap, history, detail);
                let analyze = Button::new("analyze-space", "Analyze space")
                    .variant(ButtonVariant::Secondary)
                    .size(ControlSize::Sm)
                    .on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.analyze(window, cx))
                    });
                pages::disk(
                    &disk,
                    cursor,
                    width,
                    marked("analyze-space").child(analyze),
                    app,
                )
                .into_any_element()
            }
            View::Overview | View::Processes | View::AllHosts => {
                self.overview(&snap, history, cursor, width, &this, app)
            }
        };
        self.sampled = false;
        if self.view == View::Overview {
            view
        } else {
            scrolled("page", &self.scroll, view).into_any_element()
        }
    }
}
