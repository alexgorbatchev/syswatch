//! The app's window: a toolbar over the overview or one view.
//!
//! [`MainWindow`] owns the view shown, keys and layout. The charts and the
//! processes render independently and are cached, so scrolling the process list
//! does not repaint the charts.

mod cards;
mod dashboard;
mod pages;
mod processes;
mod readings;
mod shortcuts;
mod toolbar;

use ely_core::shell::ResizeBorder;
use ely_core::theme::{ActiveTheme as _, Radius, TextSize};
use gpui::{
    div, prelude::*, px, App, Context, Decorations, Entity, FocusHandle, Focusable, KeyDownEvent,
    Render, ScrollHandle, StyleRefinement, Window,
};
use syswatch_core::format;

use crate::command::{
    command, CloseWindow, Command, Minimize, Show, ShowShortcuts, TogglePause, View,
};
use crate::components::scrolled;
use crate::layout::{cards_height, GAP, MIN_PROCESSES};
use crate::monitor::Monitor;
use crate::{theme, FONT};
use dashboard::Dashboard;
pub use processes::Processes;

pub struct MainWindow {
    monitor: Entity<Monitor>,
    dashboard: Entity<Dashboard>,
    processes: Entity<Processes>,
    view: View,
    scroll: ScrollHandle,
    shortcuts_shown: bool,
    focus: FocusHandle,
}

impl MainWindow {
    pub fn new(monitor: Entity<Monitor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dashboard = cx.new(|cx| Dashboard::new(monitor.clone(), cx));
        let processes = cx.new(|cx| Processes::new(monitor.clone(), cx));
        cx.subscribe(&dashboard, |this, _, &Show(view), cx| this.show(view, cx))
            .detach();
        // The toolbar names the machine once it is known, and shows a pause.
        cx.observe(&monitor, |_, _, cx| cx.notify()).detach();
        cx.observe_window_appearance(window, |_, window, cx| {
            theme::follow(window.appearance(), cx);
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            monitor,
            dashboard,
            processes,
            view: View::default(),
            scroll: ScrollHandle::new(),
            shortcuts_shown: false,
            focus,
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn shortcuts_shown(&self) -> bool {
        self.shortcuts_shown
    }

    pub fn processes(&self) -> &Entity<Processes> {
        &self.processes
    }

    fn show(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.dashboard
            .update(cx, |dashboard, cx| dashboard.show(view, cx));
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(command) = command(&event.keystroke) else {
            return;
        };
        // The list answers only to what closes it.
        if self.shortcuts_shown && !matches!(command, Command::Back | Command::Shortcuts) {
            return;
        }
        cx.stop_propagation();
        self.run(command, cx);
    }

    pub fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        match command {
            Command::Show(view) => self.show(view, cx),
            Command::Back if self.shortcuts_shown => {
                self.shortcuts_shown = false;
                cx.notify();
            }
            Command::Back => self.show(View::Overview, cx),
            Command::Pause => self
                .monitor
                .update(cx, |monitor, cx| monitor.toggle_pause(cx)),
            Command::Shortcuts => {
                self.shortcuts_shown = !self.shortcuts_shown;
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

    /// The machine's name and how long it has run.
    fn machine(&self, cx: &App) -> Option<String> {
        let snap = self.monitor.read(cx).snapshot.clone()?;
        Some(format!(
            "{} · up {}",
            snap.host.hostname,
            format::uptime(snap.host.uptime_secs)
        ))
    }
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let main = cx.entity();
        let (paused, machine) = (self.monitor.read(cx).paused(), self.machine(cx));
        let toolbar =
            toolbar::toolbar(self.view, paused, machine, &main, window, cx).into_any_element();
        let cards = cards_height(window.viewport_size().width);
        let fill = || StyleRefinement::default().size_full();
        let content = div().flex_1().min_h_0();
        let content = match self.view {
            View::Overview => content
                .child(scrolled(
                    "overview",
                    &self.scroll,
                    div()
                        .flex()
                        .flex_col()
                        .h_full()
                        .min_h(cards + MIN_PROCESSES + GAP * 3.)
                        .p(GAP)
                        .gap(GAP)
                        .child(
                            self.dashboard
                                .clone()
                                .cached(StyleRefinement::default().flex_none().w_full().h(cards)),
                        )
                        .child(
                            self.processes.clone().cached(
                                StyleRefinement::default()
                                    .flex_1()
                                    .w_full()
                                    .min_h(MIN_PROCESSES),
                            ),
                        ),
                ))
                .into_any_element(),
            View::Processes => content
                .p(GAP)
                .child(self.processes.clone().cached(fill()))
                .into_any_element(),
            _ => content
                .child(self.dashboard.clone().cached(fill()))
                .into_any_element(),
        };
        let floating = matches!(
            window.window_decorations(),
            Decorations::Client { tiling } if !tiling.is_tiled()
        );
        let theme = cx.theme();
        let dialog = self
            .shortcuts_shown
            .then(|| shortcuts::dialog(&main, cx).into_any_element());
        ResizeBorder::new().child(
            div()
                .id("main")
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::on_key))
                .on_action(cx.listener(|this, &Show(view), _, cx| this.show(view, cx)))
                .on_action(cx.listener(|this, _: &TogglePause, _, cx| this.run(Command::Pause, cx)))
                .on_action(
                    cx.listener(|this, _: &ShowShortcuts, _, cx| this.run(Command::Shortcuts, cx)),
                )
                .on_action(|_: &CloseWindow, window, _| window.remove_window())
                .on_action(|_: &Minimize, window, _| window.minimize_window())
                .flex()
                .flex_col()
                .size_full()
                .bg(theme.colors.bg)
                // Children of a rounded frame are not cut to its corners.
                .when(floating, |main| main.rounded(theme.radius(Radius::Lg)))
                .text_color(theme.colors.fg)
                .font_family(FONT)
                .text_size(theme.text_size(TextSize::Base))
                .line_height(px(18.))
                .child(toolbar)
                .child(content)
                .children(dialog),
        )
    }
}

#[cfg(test)]
mod tests;
