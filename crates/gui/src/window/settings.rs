//! The settings.

use ely_core::buttons::{Button, SegmentedControl};
use ely_core::feedback::InlineMessage;
use ely_core::overlays::Dialog;
use ely_core::primitives::Severity;
use ely_core::theme::{ActiveTheme as _, ControlSize, TextSize};
use gpui::{div, prelude::*, App, Entity, FontWeight, IntoElement};
use syswatch_core::config::{HistorySettings, ThemePreference};

use super::MainWindow;
use crate::components::message;
use crate::elevation::{describe, offered, Action, Elevation, Told};
use crate::preferences::Preferences;

const MIB: u64 = 1024 * 1024;
const THEMES: [(ThemePreference, &str, &str); 3] = [
    (ThemePreference::System, "system", "System"),
    (ThemePreference::Light, "light", "Light"),
    (ThemePreference::Dark, "dark", "Dark"),
];

fn theme_choice(preferences: &Entity<Preferences>, cx: &App) -> SegmentedControl {
    let chosen = preferences.read(cx).theme();
    let selected = THEMES
        .iter()
        .find(|(theme, _, _)| *theme == chosen)
        .unwrap()
        .1;
    let preferences = preferences.clone();
    THEMES
        .into_iter()
        .fold(
            SegmentedControl::new("theme", selected).size(ControlSize::Sm),
            |control, (_, value, label)| control.segment(value, label, None),
        )
        .on_change(move |picked, _, cx| {
            if let Some((theme, _, _)) = THEMES
                .iter()
                .find(|(_, value, _)| *value == picked.as_ref())
            {
                preferences.update(cx, |preferences, cx| preferences.set_theme(*theme, cx));
            }
        })
}

fn every(seconds: u64) -> String {
    format!("{seconds} s")
}

fn keep(seconds: u64) -> String {
    match seconds / 60 {
        60 => "1 hour".into(),
        minutes if minutes % 60 == 0 => format!("{} hours", minutes / 60),
        minutes => format!("{minutes} min"),
    }
}

/// What keeping the past takes, roughly.
fn estimate(machines: &[(String, Option<u64>)]) -> String {
    let known: Vec<u64> = machines.iter().filter_map(|(_, bytes)| *bytes).collect();
    let total = known.iter().sum::<u64>() / MIB + 1;
    match (machines, known.len()) {
        (_, 0) => "The memory this takes is known after the first sample.".into(),
        ([(name, _)], _) => format!("Uses about {total} MB for {name}."),
        (_, 1) => format!("Takes about {total} MB of memory for the computer measured so far."),
        (_, measured) => format!("Takes about {total} MB of memory for {measured} computers."),
    }
}

/// Where the settings are saved, under the title: the path on one line, cut at
/// its start.
fn saved_in(path: &str, cx: &App) -> impl IntoElement {
    div()
        .debug_selector(|| "settings-path".into())
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .text_size(cx.theme().text_size(TextSize::Sm))
        .text_color(cx.theme().colors.fg_muted)
        .child(path.to_owned())
}

/// Whether SysWatch reads every process of this Mac, and the buttons that ask
/// macOS to let it. Nothing until it is known which readers answer, and
/// nothing elsewhere, where processes are read in full without them.
fn readers(elevation: &Entity<Elevation>, cx: &App) -> Option<impl IntoElement> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let shown = elevation.read(cx);
    let status = shown.status()?;
    let busy = shown.busy();
    let buttons = offered(status).into_iter().map(|action| {
        let elevation = elevation.clone();
        let id = match action {
            Action::Install => "reader-install",
            Action::Session => "reader-session",
            Action::Remove => "reader-remove",
        };
        Button::new(id, action.label(status))
            .size(ControlSize::Sm)
            .disabled(busy.is_some())
            .loading(busy == Some(action))
            .on_click(move |_, _, cx| {
                elevation.update(cx, |elevation, cx| elevation.run(action, cx))
            })
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child("Processes of other users"),
            )
            .child(message(describe(status), cx))
            .children(shown.told().map(|told| match told {
                Told::Done(text) => InlineMessage::new(Severity::Success, text.clone()),
                Told::Failed(text) => InlineMessage::new(Severity::Danger, text.clone()),
            }))
            .child(div().flex().justify_end().gap_2().children(buttons)),
    )
}

pub(super) fn dialog(
    main: &Entity<MainWindow>,
    preferences: &Entity<Preferences>,
    elevation: &Entity<Elevation>,
    machines: &[(String, Option<u64>)],
    cx: &App,
) -> impl IntoElement {
    let close = main.clone();
    let shown = preferences.read(cx);
    let history = shown.history();
    let choice = |id: &'static str,
                  offered: &[u64],
                  chosen: u64,
                  title: fn(u64) -> String,
                  change: fn(HistorySettings, u64) -> HistorySettings| {
        let (preferences, values) = (preferences.clone(), offered.to_vec());
        offered
            .iter()
            .fold(
                SegmentedControl::new(id, title(chosen)).size(ControlSize::Sm),
                |control, value| control.segment(title(*value), title(*value), None),
            )
            .on_change(move |picked, _, cx| {
                let value = values
                    .iter()
                    .find(|value| title(**value) == picked.as_ref());
                if let Some(value) = value {
                    preferences.update(cx, |preferences, cx| {
                        let history = change(preferences.history(), *value);
                        preferences.set_history(history, cx);
                    });
                }
            })
    };
    let row = |label: &'static str, control: SegmentedControl| {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(label)
            .child(div().flex_none().child(control))
    };
    let path = shown.path();
    Dialog::new("settings", "Settings", move |_, cx| {
        close.update(cx, |main, cx| main.close_dialog(cx));
    })
    .children(path.map(|path| saved_in(&path, cx)))
    .children(
        shown
            .broken()
            .map(|error| InlineMessage::new(Severity::Danger, error.to_owned())),
    )
    .child(row("Theme", theme_choice(preferences, cx)))
    .child(
        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child("History for looking back"),
            )
            .child(row(
                "Record every",
                choice(
                    "history-every",
                    &HistorySettings::EVERY,
                    history.every_secs,
                    every,
                    |history, every_secs| HistorySettings {
                        every_secs,
                        ..history
                    },
                ),
            ))
            .child(row(
                "Keep",
                choice(
                    "history-keep",
                    &HistorySettings::KEEP,
                    history.keep_secs,
                    keep,
                    |history, keep_secs| HistorySettings {
                        keep_secs,
                        ..history
                    },
                ),
            ))
            .child(message(
                format!("{} Never written to disk.", estimate(machines)),
                cx,
            )),
    )
    .children(readers(elevation, cx))
    .action(|close| {
        Button::new("settings-done", "Done")
            .primary()
            .on_click(move |_, window, cx| close(window, cx))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_name_what_they_are_for() {
        let machine = |name: &str, bytes| (name.to_owned(), bytes);
        assert_eq!(
            estimate(&[machine("box", Some(24 * MIB))]),
            "Uses about 25 MB for box."
        );
        assert_eq!(
            estimate(&[machine("box", Some(24 * MIB)), machine("web", None)]),
            "Takes about 25 MB of memory for the computer measured so far."
        );
        assert_eq!(
            estimate(&[
                machine("box", Some(24 * MIB)),
                machine("web", Some(8 * MIB)),
            ]),
            "Takes about 33 MB of memory for 2 computers."
        );
        assert!(estimate(&[machine("box", None)]).contains("first sample"));
        assert_eq!(
            HistorySettings::KEEP.map(keep),
            ["15 min", "30 min", "1 hour"]
        );
    }
}
