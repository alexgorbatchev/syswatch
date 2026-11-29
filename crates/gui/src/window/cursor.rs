//! Pointing at the past on a chart, and going there.

use std::rc::Rc;
use std::time::{Duration, SystemTime};

use ely_core::theme::ActiveTheme as _;
use gpui::{App, Entity, Hsla, Stateful};
use syswatch_core::format;
use syswatch_core::history::Lens;

use super::dashboard::Dashboard;
use crate::components::{plot, Marks, OnPlace, OnPoint, Trace};
use crate::monitor::Monitor;

/// What every chart of one stretch of the past shares.
#[derive(Clone)]
pub(super) struct Cursor {
    pub lens: Lens,
    marks: Marks,
    /// When what is pointed at, or else shown, was.
    at: Option<SystemTime>,
    /// The ends of the stretch, where it does not end now.
    ends: Option<(String, String)>,
    on_point: OnPoint,
    on_pick: OnPlace,
}

impl Cursor {
    pub fn new(
        lens: Lens,
        pointed: Option<f32>,
        dashboard: &Entity<Dashboard>,
        monitor: &Entity<Monitor>,
        cx: &App,
    ) -> Self {
        let shown = monitor.read(cx);
        let history = &shown.history;
        let marks = Marks {
            pointed,
            shown: shown
                .look()
                .and_then(|look| history.share_of(lens, look.at)),
        };
        let time = |share| history.time_at(lens, share);
        let (view, machine) = (dashboard.clone(), monitor.clone());
        Self {
            lens,
            marks,
            at: pointed
                .and_then(time)
                .or_else(|| marks.shown.and(shown.look()).map(|look| look.at)),
            ends: (shown.look().is_some() || !shown.is_live()).then(|| {
                let clock = |share| time(share).map_or_else(String::new, format::clock);
                (clock(0.), clock(1.))
            }),
            on_point: Rc::new(move |at, _, cx| {
                view.update(cx, |view, cx| view.point_at(at, cx));
            }),
            on_pick: Rc::new(move |share, _, cx| {
                machine.update(cx, |machine, cx| {
                    if let Some(t) = machine.history.time_at(lens, share) {
                        machine.look_at(t, cx);
                    }
                });
            }),
        }
    }

    /// A chart that can be pointed at, named `name` among the window's.
    pub fn plot(
        &self,
        name: &'static str,
        traces: Vec<Trace>,
        grid: Option<Hsla>,
        cx: &App,
    ) -> Stateful<gpui::Div> {
        let colors = &cx.theme().colors;
        plot(
            name,
            traces,
            grid,
            self.marks,
            (colors.fg_subtle, colors.focus),
            (self.on_point.clone(), self.on_pick.clone()),
        )
    }

    /// The place pointed at, if anything was measured then.
    pub fn place(&self) -> Option<f32> {
        self.at.and(self.marks.pointed)
    }

    /// Where what is pointed at, or else shown, is, and when it was.
    pub fn time(&self) -> Option<(f32, String)> {
        let place = self.marks.pointed.or(self.marks.shown)?;
        Some((place, format::clock(self.at?)))
    }

    /// What is written at the ends of the axis.
    pub fn ends(&self, span: Option<Duration>) -> (String, String) {
        if let Some(ends) = &self.ends {
            return ends.clone();
        }
        let started = match format::span(span).as_str() {
            "--" => String::new(),
            span => format!("{span} ago"),
        };
        (started, "now".into())
    }
}
