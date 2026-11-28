//! How each panel's data is laid out.

mod cores;
mod cpu;
mod disk;
mod mem;
mod net;

pub(super) use cores::{columns as core_columns, cores};
pub(super) use cpu::cpu;
pub(super) use disk::{columns as disk_columns, disk};
pub(super) use mem::mem;
pub(super) use net::net;

use std::rc::Rc;

use gpui::{Div, Hsla, Styled};
use syswatch_core::tone::Tone;

use crate::components::{line, readout, text, Panel, ZoomHandler};
use crate::metrics::{Layout, Metrics, PanelId};
use crate::theme::Theme;

/// What every panel in a frame is drawn with.
pub(super) struct Scene {
    pub theme: Theme,
    pub metrics: Metrics,
    pub layout: Layout,
    pub paused: bool,
    pub zoomed: bool,
    pub on_zoom: ZoomHandler,
}

impl Scene {
    fn panel(&self, id: PanelId) -> Panel {
        let panel =
            Panel::new(id, self.layout.frame(id), self.metrics).on_zoom(Rc::clone(&self.on_zoom));
        if self.zoomed {
            panel.hints([("esc", "back")])
        } else {
            panel
        }
    }

    fn line(&self) -> Div {
        line(&self.metrics)
    }

    fn muted(&self, content: impl Into<gpui::SharedString>) -> Div {
        text(content, self.theme.muted)
    }

    /// A bold, fixed-width value.
    fn value(&self, content: impl Into<gpui::SharedString>, cells: usize) -> Div {
        readout(content, cells, self.theme.primary, &self.metrics)
            .font_weight(gpui::FontWeight::BOLD)
    }

    fn toned(&self, content: impl Into<gpui::SharedString>, tone: Tone) -> Div {
        text(content, self.theme.tone(tone))
    }

    fn colored(&self, content: impl Into<gpui::SharedString>, color: Hsla) -> Div {
        text(content, color)
    }
}
