//! What says that the past is shown, and leads through it.

use std::time::{Duration, SystemTime};

use ely_core::buttons::{Button, IconButton};
use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, ControlSize, IconSize};
use gpui::{div, prelude::*, px, AnyElement, App, Entity};
use syswatch_core::format;

use super::MainWindow;
use crate::command::Command;
use crate::components::{marked, quiet};

fn ago(age: Duration) -> String {
    let seconds = age.as_secs();
    match seconds {
        0..60 => format!("{seconds}s ago"),
        60..3600 => format!("{}m {:02}s ago", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m ago", seconds / 3600, seconds % 3600 / 60),
    }
}

/// A strip over the views while they show the moment `at`.
pub(super) fn strip(at: SystemTime, main: &Entity<MainWindow>, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    let step = |id: &'static str, icon, tip: &'static str, command: Command| {
        let main = main.clone();
        marked(id).child(
            IconButton::new(id, icon)
                .size(ControlSize::Sm)
                .tooltip(tip)
                .on_click(move |_, window, cx| {
                    main.update(cx, |main, cx| main.run(command, window, cx));
                }),
        )
    };
    let back = main.clone();
    // A clock that was set back is no age.
    let age = SystemTime::now().duration_since(at).unwrap_or_default();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .h(px(36.))
        .px_3()
        .bg(colors.active)
        .border_b_1()
        .border_color(colors.border)
        .child(
            Icon::new(IconName::History)
                .size(IconSize::Sm)
                .color(colors.fg),
        )
        .child(format!("Looking back to {}", format::clock(at)))
        .child(quiet(ago(age), cx))
        .child(div().flex_1())
        .child(step(
            "look-earlier",
            IconName::ChevronLeft,
            "Earlier ([)",
            Command::Earlier,
        ))
        .child(step(
            "look-later",
            IconName::ChevronRight,
            "Later (])",
            Command::Later,
        ))
        .child(
            marked("look-now").child(
                Button::new("look-now", "Back to Now")
                    .size(ControlSize::Sm)
                    .on_click(move |_, _, cx| back.update(cx, |main, cx| main.look_at_now(cx))),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_are_told_in_two_units() {
        let ago = |seconds| ago(Duration::from_secs(seconds));
        assert_eq!(ago(7), "7s ago");
        assert_eq!(ago(347), "5m 47s ago");
        assert_eq!(ago(3_900), "1h 05m ago");
    }
}
