//! The Dense view: every subsystem in one window.
//!
//! [`DenseView`] owns zoom, keys and the window's layout. The two panes render
//! independently and are cached, so scrolling the process list does not repaint
//! the graphs.

mod keys;
mod overview;
mod panels;
mod processes;

use std::rc::Rc;

use gpui::{
    div, prelude::*, App, Context, Entity, FocusHandle, Focusable, KeyDownEvent, Pixels, Render,
    StyleRefinement, Window,
};

use crate::command::{command, Command};
use crate::components::ZoomHandler;
use crate::metrics::{Layout, Metrics, PanelId};
use crate::monitor::Monitor;
use crate::theme::Theme;
use crate::FONT;
use overview::Overview;
pub use processes::Processes;

/// Asks for a panel to be zoomed, or restored if it already is.
#[derive(Debug, Clone, Copy)]
pub struct ZoomRequested(pub PanelId);

pub struct DenseView {
    monitor: Entity<Monitor>,
    overview: Entity<Overview>,
    processes: Entity<Processes>,
    zoom: Option<PanelId>,
    keys_shown: bool,
    focus: FocusHandle,
}

impl DenseView {
    pub fn new(monitor: Entity<Monitor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Metrics::apply_to_ely(window, cx);
        let overview = cx.new(|cx| Overview::new(monitor.clone(), cx));
        let processes = cx.new(|cx| Processes::new(monitor.clone(), cx));
        cx.subscribe(&overview, |this, _, event: &ZoomRequested, cx| {
            this.toggle_zoom(event.0, cx)
        })
        .detach();
        cx.subscribe(&processes, |this, _, event: &ZoomRequested, cx| {
            this.toggle_zoom(event.0, cx)
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            monitor,
            overview,
            processes,
            zoom: None,
            keys_shown: false,
            focus,
        }
    }

    pub fn zoom(&self) -> Option<PanelId> {
        self.zoom
    }

    pub fn keys_shown(&self) -> bool {
        self.keys_shown
    }

    pub fn processes(&self) -> &Entity<Processes> {
        &self.processes
    }

    fn toggle_zoom(&mut self, panel: PanelId, cx: &mut Context<Self>) {
        self.set_zoom((self.zoom != Some(panel)).then_some(panel), cx);
    }

    fn set_zoom(&mut self, zoom: Option<PanelId>, cx: &mut Context<Self>) {
        self.zoom = zoom;
        self.overview
            .update(cx, |overview, cx| overview.set_zoom(zoom, cx));
        self.processes
            .update(cx, |processes, cx| processes.set_zoom(zoom, cx));
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(command) = command(&event.keystroke) else {
            return;
        };
        cx.stop_propagation();
        self.run(command, cx);
    }

    pub fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        match command {
            Command::Quit => cx.quit(),
            Command::Zoom(panel) => self.toggle_zoom(panel, cx),
            Command::Back if self.keys_shown => {
                self.keys_shown = false;
                cx.notify();
            }
            Command::Back => self.set_zoom(None, cx),
            Command::Pause => self
                .monitor
                .update(cx, |monitor, cx| monitor.toggle_pause(cx)),
            Command::Keys => {
                self.keys_shown = !self.keys_shown;
                cx.notify();
            }
            Command::Move(_)
            | Command::PageUp
            | Command::PageDown
            | Command::Expand
            | Command::Collapse => self
                .processes
                .update(cx, |processes, cx| processes.run(command, cx)),
        }
    }
}

impl Focusable for DenseView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A zoom callback for a pane's panels.
fn zoom_handler<T>(cx: &Context<T>) -> ZoomHandler
where
    T: gpui::EventEmitter<ZoomRequested>,
{
    let pane = cx.entity();
    Rc::new(move |panel, _, cx| {
        pane.update(cx, |_, cx| cx.emit(ZoomRequested(panel)));
    })
}

impl Render for DenseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = Metrics::measure(window);
        let layout = Layout::new(window.viewport_size(), &metrics, self.zoom);
        let theme = cx.global::<Theme>();
        let procs = layout.frame(PanelId::Procs).size;
        let overview_height: Pixels = match self.zoom {
            Some(panel) => layout.frame(panel).size.height,
            None => layout.size.height - layout.padding * 2. - procs.height,
        };
        let width = procs.width.max(layout.size.width - layout.padding * 2.);
        div()
            .id("dense")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .overflow_scroll()
            .bg(theme.background)
            .text_color(theme.primary)
            .font_family(FONT)
            .text_size(metrics.font_size)
            .line_height(metrics.line)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(layout.size.width)
                    .h(layout.size.height)
                    .p(layout.padding)
                    .when(self.zoom != Some(PanelId::Procs), |panes| {
                        panes.child(
                            self.overview.clone().cached(
                                StyleRefinement::default()
                                    .flex_none()
                                    .w(width)
                                    .h(overview_height),
                            ),
                        )
                    })
                    .when(matches!(self.zoom, None | Some(PanelId::Procs)), |panes| {
                        panes.child(
                            self.processes.clone().cached(
                                StyleRefinement::default()
                                    .flex_none()
                                    .w(procs.width)
                                    .h(procs.height),
                            ),
                        )
                    }),
            )
            .when(self.keys_shown, |view| {
                view.child(keys::overlay(theme, &metrics))
            })
    }
}

#[cfg(test)]
mod tests;
