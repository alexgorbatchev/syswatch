//! The settings.

use ely_core::buttons::{Button, SegmentedControl};
use ely_core::feedback::InlineMessage;
use ely_core::overlays::Dialog;
use ely_core::primitives::Severity;
use ely_core::theme::{ActiveTheme as _, ControlSize, TextSize};
use gpui::{div, prelude::*, App, Entity, FontWeight, IntoElement};
use syswatch_core::config::{ChartStyle, HistorySettings, ThemePreference};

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

const CHARTS: [(ChartStyle, &str, &str); 3] = [
    (ChartStyle::Lines, "lines", "Lines"),
    (ChartStyle::Bars3, "bars3", "3 px bars"),
    (ChartStyle::Bars5, "bars5", "5 px bars"),
];

fn charts_choice(preferences: &Entity<Preferences>, cx: &App) -> SegmentedControl {
    let chosen = preferences.read(cx).charts();
    let selected = CHARTS
        .iter()
        .find(|(style, _, _)| *style == chosen)
        .unwrap()
        .1;
    let preferences = preferences.clone();
    CHARTS
        .into_iter()
        .fold(
            SegmentedControl::new("charts", selected).size(ControlSize::Sm),
            |control, (_, value, label)| control.segment(value, label, None),
        )
        .on_change(move |picked, _, cx| {
            if let Some((style, _, _)) = CHARTS
                .iter()
                .find(|(_, value, _)| *value == picked.as_ref())
            {
                preferences.update(cx, |preferences, cx| preferences.set_charts(*style, cx));
            }
        })
}

fn every(seconds: u64) -> String {
    format!("{seconds} s")
}

fn keep(seconds: u64) -> String {
    if seconds == 0 {
        "Off".into()
    } else {
        format!("{}m", seconds / 60)
    }
}

/// Project the snapshot storage across the machines reporting a measured rate.
fn estimate(machines: &[(String, Option<u64>)]) -> String {
    let bytes: Vec<_> = machines.iter().filter_map(|(_, bytes)| *bytes).collect();
    if bytes.is_empty() {
        return "Measuring snapshot memory…".into();
    }
    let total = bytes.iter().sum::<u64>() as f64 / MIB as f64;
    let hosts = match machines {
        [(name, _)] => name.clone(),
        _ => format!("{} of {} computers", bytes.len(), machines.len()),
    };
    format!("Estimated RAM: ~{total:.1} MiB ({hosts})")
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
    .child(row("Charts", charts_choice(preferences, cx)))
    .child(
        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .debug_selector(|| "history-settings".into())
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child("History for looking back"),
            )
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
            .when(history.keep_secs > 0, |panel| {
                panel.child(row(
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
            })
            .child(message(
                if history.keep_secs == 0 {
                    "Snapshot history is off. Live charts stay available.".into()
                } else {
                    estimate(machines)
                },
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
            "Estimated RAM: ~24.0 MiB (box)"
        );
        assert_eq!(
            estimate(&[machine("box", Some(24 * MIB)), machine("web", None)]),
            "Estimated RAM: ~24.0 MiB (1 of 2 computers)"
        );
        assert_eq!(
            estimate(&[
                machine("box", Some(24 * MIB)),
                machine("web", Some(8 * MIB)),
            ]),
            "Estimated RAM: ~32.0 MiB (2 of 2 computers)"
        );
        assert!(estimate(&[machine("box", None)]).contains("Measuring"));
        assert_eq!(
            HistorySettings::KEEP.map(keep),
            ["Off", "15m", "30m", "45m", "60m", "120m"]
        );
    }
}
