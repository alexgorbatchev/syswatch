//! The window's title bar: views, the machine and controls.

use ely_core::buttons::{IconButton, SegmentedControl};
use ely_core::data_display::{Badge, Tone as BadgeTone};
use ely_core::primitives::IconName;
use ely_core::shell::{drag_region, WindowControls};
use ely_core::theme::ActiveTheme as _;
use gpui::{div, prelude::*, px, App, Decorations, Entity, IntoElement, Window};

use super::MainWindow;
use crate::command::{Command, View};
use crate::components::note;
use crate::layout::TOOLBAR;

/// Whether the app draws its own minimize, maximize and close buttons. macOS
/// draws its own over the toolbar; a Linux window manager may draw a title bar.
fn draws_controls(window: &Window) -> bool {
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. })
}

pub(super) fn toolbar(
    view: View,
    paused: bool,
    machine: Option<String>,
    main: &Entity<MainWindow>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let controls = draws_controls(window).then(|| WindowControls::new("window-controls"));
    let under_lights = cfg!(target_os = "macos") && !window.is_fullscreen();
    let bar = drag_region("toolbar", window, cx);
    let rem = window.rem_size();
    let theme = cx.theme();
    let run = |command: Command| {
        let main = main.clone();
        move |cx: &mut App| main.update(cx, |main, cx| main.run(command, cx))
    };
    let show = main.clone();
    let views = View::ALL
        .into_iter()
        .fold(
            SegmentedControl::new("views", view.title()),
            |views, view| views.segment(view.title(), view.title(), Some(view.icon())),
        )
        .on_change(move |title, _, cx| {
            if let Some(view) = View::from_title(title) {
                show.update(cx, |main, cx| main.run(Command::Show(view), cx));
            }
        });
    let (icon, tip) = if paused {
        (IconName::Play, "Resume (P)")
    } else {
        (IconName::Pause, "Pause (P)")
    };
    let (pause, shortcuts) = (run(Command::Pause), run(Command::Shortcuts));
    bar.flex()
        .flex_none()
        .items_center()
        .gap_3()
        .w_full()
        .h(TOOLBAR)
        .map(|bar| match under_lights {
            // Clear of the lights, as far as the toolbar is from its other edge.
            true => bar.pl(theme.traffic_light_inset().to_pixels(rem) + px(8.)),
            false => bar.pl_3(),
        })
        .pr_2()
        .border_b_1()
        .border_color(theme.colors.border)
        .child(div().min_w_0().flex_shrink_1().occlude().child(views))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .justify_end()
                .children(machine.map(|machine| note(machine, cx))),
        )
        .when(paused, |bar| {
            bar.child(Badge::new("Paused").tone(BadgeTone::Warning))
        })
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .occlude()
                .child(
                    IconButton::new("pause", icon)
                        .tooltip(tip)
                        .on_click(move |_, _, cx| pause(cx)),
                )
                .child(
                    IconButton::new("shortcuts", IconName::Keyboard)
                        .tooltip("Keyboard shortcuts (?)")
                        .on_click(move |_, _, cx| shortcuts(cx)),
                ),
        )
        .children(controls)
}
