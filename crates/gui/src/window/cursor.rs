//! Pointing at the past on a chart, and going there.

use std::rc::Rc;
use std::time::{Duration, SystemTime};

use ely_core::theme::ActiveTheme as _;
use gpui::{App, Entity, Hsla, Stateful};
use syswatch_core::axis::{Axis, RECENT};
use syswatch_core::format;

use super::dashboard::Dashboard;
use crate::components::{plot, Marks, OnPlace, OnPoint, Trace};
use crate::monitor::Monitor;

/// What every chart of one stretch of the past shares.
#[derive(Clone)]
pub(super) struct Cursor {
    marks: Marks,
    /// When what is pointed at, or else shown, was.
    at: Option<SystemTime>,
    /// The ends of the stretch, where it does not end now.
    ends: Option<(String, String)>,
    /// When the last minutes of such a stretch began.
    began: Option<String>,
    on_point: OnPoint,
    on_pick: OnPlace,
}

impl Cursor {
    pub fn new(
        pointed: Option<f32>,
        dashboard: &Entity<Dashboard>,
        monitor: &Entity<Monitor>,
        cx: &App,
    ) -> Self {
        let shown = monitor.read(cx);
        let history = shown.charts();
        let axis = history.axis();
        let place = |t| axis.as_ref()?.place(t);
        let marks = Marks {
            pointed,
            shown: shown.look().and_then(|look| place(look.at)),
            recent: axis.as_ref().and_then(Axis::recent),
        };
        let time = |share| history.moment(share);
        let ended = shown.look().is_some() || !shown.is_live();
        let clock = |share| {
            let axis = axis.as_ref();
            axis.map_or_else(String::new, |axis| format::clock(axis.time(share)))
        };
        let (view, machine) = (dashboard.clone(), monitor.clone());
        Self {
            marks,
            at: pointed
                .and_then(time)
                .or_else(|| marks.shown.and(shown.look()).map(|look| look.at)),
            ends: ended.then(|| (clock(0.), clock(1.))),
            began: ended.then(|| clock(marks.recent.unwrap_or_default())),
            on_point: Rc::new(move |at, _, cx| {
                view.update(cx, |view, cx| view.point_at(at, cx));
            }),
            on_pick: Rc::new(move |share, _, cx| {
                machine.update(cx, |machine, cx| {
                    if let Some(t) = machine.charts().moment(share) {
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

    /// Where the last minutes begin, and when that was.
    pub fn recent(&self) -> Option<(f32, String)> {
        let label = match &self.began {
            Some(began) => began.clone(),
            None => format!("{}m ago", RECENT.as_secs() / 60),
        };
        Some((self.marks.recent?, label))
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
