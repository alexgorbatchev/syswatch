//! The shortcut list.

use ely_core::buttons::Button;
use ely_core::overlays::Dialog;
use ely_core::theme::ActiveTheme as _;
use ely_core::typography::KbdCombo;
use gpui::{div, prelude::*, px, App, Entity, Hsla, IntoElement};

use super::MainWindow;
use crate::command::{Command, SHORTCUTS};

pub(super) fn dialog(main: &Entity<MainWindow>, cx: &App) -> impl IntoElement {
    let muted = cx.theme().colors.fg_muted;
    let close = main.clone();
    Dialog::new("shortcut-list", "Keyboard shortcuts", move |window, cx| {
        close.update(cx, |main, cx| main.run(Command::Shortcuts, window, cx))
    })
    .child(
        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(SHORTCUTS.iter().map(|group| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(group.iter().map(|(keys, action)| row(keys, action, muted)))
            })),
    )
    .action(|close| {
        Button::new("shortcuts-done", "Done")
            .primary()
            .on_click(move |_, window, cx| close(window, cx))
    })
}

fn row(keys: &[&str], action: &'static str, muted: Hsla) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .min_h(px(22.))
        .child(div().min_w_0().text_color(muted).child(action))
        .child(
            div()
                .flex()
                .flex_none()
                .gap_1()
                .children(keys.iter().enumerate().map(|(index, key)| {
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .when(index > 0, |group| {
                            group.child(div().text_color(muted).child("or"))
                        })
                        .child(KbdCombo::new(key))
                })),
        )
}
