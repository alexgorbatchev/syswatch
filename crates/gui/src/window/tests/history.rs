use std::time::{Duration, SystemTime};

use syswatch_core::config::{HistorySettings, Settings, SettingsFile};

use super::menu::{choose, item, kill, type_keys};
use super::*;
use crate::window::cursor::Cursor;

fn start() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

fn at(second: u64) -> SystemTime {
    start() + Duration::from_secs(second)
}

/// A machine with one repository more each minute, starting with one.
fn past(second: u64) -> Snapshot {
    let mut snap = machine(1 + second as u32 / 60);
    snap.t = at(second);
    snap.cpu.usage_pct = (second % 100) as f32;
    for process in &mut snap.procs {
        process.cpu_pct = 10.;
    }
    snap
}

/// Four minutes of a machine.
fn open_past(
    cx: &mut TestAppContext,
) -> (Entity<MainWindow>, Entity<Monitor>, &mut VisualTestContext) {
    let (view, monitor, cx) = open(cx, None);
    monitor.update(cx, |monitor, cx| {
        for second in 0..240 {
            monitor.push(past(second), cx);
        }
    });
    cx.run_until_parked();
    (view, monitor, cx)
}

fn on_chart(name: &'static str, share: f32, cx: &mut VisualTestContext) -> gpui::Point<Pixels> {
    let chart = cx.debug_bounds(name).expect(name);
    point(chart.left() + chart.size.width * share, chart.center().y)
}

fn pick(name: &'static str, share: f32, cx: &mut VisualTestContext) {
    let place = on_chart(name, share, cx);
    cx.simulate_click(place, Modifiers::none());
    cx.run_until_parked();
}

fn looked_at(monitor: &Entity<Monitor>, cx: &mut VisualTestContext) -> Option<u64> {
    monitor.read_with(cx, |monitor, _| {
        let at = monitor.look()?.at;
        Some(at.duration_since(start()).unwrap().as_secs())
    })
}

fn pointed(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Option<f32> {
    view.read_with(cx, |view, cx| {
        view.machines[view.shown].dashboard.read(cx).pointed()
    })
}

#[gpui::test]
fn pointing_at_a_chart_marks_every_chart(cx: &mut TestAppContext) {
    let (view, _, cx) = open_past(cx);
    assert_eq!(pointed(&view, cx), None);
    let place = on_chart("network-chart", 0.25, cx);
    cx.simulate_mouse_move(place, None, Modifiers::none());
    cx.run_until_parked();
    let share = pointed(&view, cx).expect("a place");
    assert!((share - 0.25).abs() < 0.01, "{share}");
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(pointed(&view, cx), None, "the pointer left");
}

#[gpui::test]
fn pressing_a_chart_shows_the_machine_as_it_was(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open_past(cx);
    assert_eq!(row_count(&view, cx), 4);
    // Four minutes, evenly, the last sample at 239.
    pick("cpu-chart", 0., cx);
    assert_eq!(looked_at(&monitor, cx), Some(0));
    pick("memory-chart", 0.87, cx);
    assert_eq!(looked_at(&monitor, cx), Some(205), "208 itself is not kept");
    assert_eq!(shown(&view, cx), View::Overview, "the card stays closed");
    cx.simulate_keystrokes("2");
    cx.run_until_parked();
    pick("cpu-chart", 0.24, cx);
    assert_eq!(looked_at(&monitor, cx), Some(55));
    cx.simulate_keystrokes("1");
    assert_eq!(row_count(&view, cx), 1, "there was one repository then");
    // The present goes on without being shown.
    monitor.update(cx, |monitor, cx| monitor.push(past(300), cx));
    cx.run_until_parked();
    assert_eq!(row_count(&view, cx), 1);
    assert_eq!(looked_at(&monitor, cx), Some(55));
    cx.simulate_keystrokes("3 escape");
    assert_eq!(looked_at(&monitor, cx), None);
    assert_eq!(shown(&view, cx), View::Memory, "one thing at a time");
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(&view, cx), View::Overview);
    cx.run_until_parked();
    assert_eq!(row_count(&view, cx), 6);
}

#[gpui::test]
fn places_before_the_first_sample_are_no_moments(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(past(0)));
    pick("cpu-chart", 0.2, cx);
    assert_eq!(looked_at(&monitor, cx), None);
    assert_eq!(shown(&view, cx), View::Overview);
    pick("cpu-chart", 0.995, cx);
    assert_eq!(looked_at(&monitor, cx), Some(0));
}

#[gpui::test]
fn brackets_and_buttons_lead_through_the_past(cx: &mut TestAppContext) {
    let (_, monitor, cx) = open_past(cx);
    assert!(cx.debug_bounds("look-now").is_none());
    cx.simulate_keystrokes("]");
    assert_eq!(looked_at(&monitor, cx), None, "nothing is later than now");
    cx.simulate_keystrokes("[");
    cx.run_until_parked();
    assert_eq!(looked_at(&monitor, cx), Some(235));
    cx.simulate_keystrokes("[ [");
    assert_eq!(looked_at(&monitor, cx), Some(225));
    cx.simulate_keystrokes("]");
    assert_eq!(looked_at(&monitor, cx), Some(230));
    cx.run_until_parked();
    click_on("look-earlier", cx);
    assert_eq!(looked_at(&monitor, cx), Some(225));
    click_on("look-later", cx);
    assert_eq!(looked_at(&monitor, cx), Some(230));
    click_on("look-now", cx);
    assert_eq!(looked_at(&monitor, cx), None);
}

#[gpui::test]
fn processes_of_the_past_cannot_be_ended(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open_past(cx);
    cx.simulate_keystrokes("[ home shift-f10");
    cx.run_until_parked();
    choose("Kill 2 Processes", cx);
    assert!(item("Terminate", cx).is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    monitor.update(cx, |monitor, cx| monitor.look_at_now(cx));
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    kill("2 Processes", "Force Quit", cx);
    assert!(view.read_with(cx, |view, _| view.dialog.is_some()));
}

#[gpui::test]
fn charts_stay_as_they_were_and_hold_the_moment(cx: &mut TestAppContext) {
    let (_, monitor, cx) = open_past(cx);
    monitor.update(cx, |monitor, cx| {
        let until = |monitor: &Monitor| monitor.charts().newest();
        monitor.look_at(at(200), cx);
        monitor.push(past(240), cx);
        assert_eq!(until(monitor), Some(at(239)), "newer samples move nothing");
        monitor.step(1, cx);
        assert_eq!(until(monitor), Some(at(239)));
        monitor.look_at(at(100), cx);
        assert_eq!(until(monitor), Some(at(239)));
        let axis = monitor.charts().axis().unwrap();
        assert!(axis.place(at(100)).is_some(), "it is on them");
        // The latest moment is later than what was shown.
        monitor.look_at(at(240), cx);
        assert_eq!(until(monitor), Some(at(240)));
        monitor.look_at_now(cx);
        monitor.push(past(241), cx);
        assert_eq!(until(monitor), Some(at(241)));
    });
}

#[gpui::test]
fn only_charts_that_go_on_end_now(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open_past(cx);
    let end = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let dashboard = &view.read(cx).machines[0].dashboard;
            let cursor = Cursor::new(None, dashboard, &monitor, cx);
            cursor.ends(Some(Duration::from_secs(60)))
        })
    };
    assert_eq!(end(cx), ("60s ago".into(), "now".into()));
    let clock = |second| syswatch_core::format::clock(at(second));
    monitor.update(cx, |monitor, cx| monitor.look_at(at(200), cx));
    assert_eq!(end(cx), (clock(0), clock(239)));
    monitor.update(cx, |monitor, cx| {
        monitor.look_at_now(cx);
        let lost = Status::Ended("The connection was lost".into());
        monitor.take(syswatch_core::remote::Event::Status(lost), cx);
    });
    assert_eq!(end(cx), (clock(0), clock(239)), "nothing is measured");
}

#[gpui::test]
fn graph_clicks_follow_the_selected_history_range(cx: &mut TestAppContext) {
    let (_, monitor, cx) = open(cx, None);
    let keep = |minutes, cx: &mut VisualTestContext| {
        monitor.update(cx, |monitor, cx| {
            monitor.keep(
                HistorySettings {
                    keep_secs: minutes * 60,
                    every_secs: 5,
                },
                cx,
            )
        });
        cx.run_until_parked();
    };
    keep(120, cx);
    monitor.update(cx, |monitor, cx| {
        for second in (0..=7_200).step_by(5) {
            let mut sample = past(60);
            sample.t = at(second);
            monitor.push(sample, cx);
        }
    });
    cx.run_until_parked();
    for minutes in [120, 60, 45, 30, 15] {
        keep(minutes, cx);
        monitor.read_with(cx, |monitor, _| {
            assert_eq!(
                monitor.charts().axis().unwrap().covers().as_secs(),
                minutes * 60
            );
        });
        pick("cpu-chart", 0.25, cx);
        let expected = 7_200 - 45 * minutes;
        let picked = looked_at(&monitor, cx).unwrap();
        assert!(
            picked.abs_diff(expected) <= 5,
            "{minutes}m: {picked}, expected {expected}"
        );
        // Leave a recent moment selected as the next range takes effect.
        pick("cpu-chart", 0.99, cx);
    }
    keep(0, cx);
    monitor.update(cx, |monitor, cx| monitor.push(past(7_205), cx));
    cx.run_until_parked();
    pick("cpu-chart", 0.5, cx);
    assert_eq!(looked_at(&monitor, cx), None);
    monitor.read_with(cx, |monitor, _| {
        assert_eq!(monitor.charts().newest(), Some(at(7_205)));
        assert_eq!(monitor.charts().axis().unwrap().covers().as_secs(), 300);
    });
    keep(15, cx);
    monitor.update(cx, |monitor, cx| monitor.push(past(7_210), cx));
    cx.run_until_parked();
    pick("cpu-chart", 0.5, cx);
    assert_eq!(looked_at(&monitor, cx), None, "before recording resumed");
    monitor.update(cx, |monitor, cx| monitor.push(past(7_215), cx));
    cx.run_until_parked();
    pick("cpu-chart", 0.99, cx);
    assert_eq!(looked_at(&monitor, cx), Some(7_210));
}

#[gpui::test]
fn rows_have_the_history_charts_have(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open_past(cx);
    let key = view.read_with(cx, |view, cx| {
        let rows = &view.processes().read(cx).table().rows;
        rows.iter()
            .find(|row| row.text() == "owner/repo02")
            .expect("a repository")
            .key
            .clone()
    });
    monitor.update(cx, |monitor, cx| {
        let cpu = monitor.recent(&key).cpu;
        // It began at 120, of 240 seconds.
        let began = cpu.values.iter().position(|value| *value > 0.).unwrap();
        assert!((cpu.places[began] - 0.5).abs() < 0.05, "{:?}", cpu.places);
        monitor.look_at(at(145), cx);
        monitor.push(past(240), cx);
        assert_eq!(monitor.recent(&key).cpu, cpu, "as charts do");
    });
}

#[gpui::test]
fn settings_are_changed_saved_and_applied(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(home.path().join("syswatch/settings.json"));
    let (view, monitor, cx) = open_past(cx);
    cx.update(|_, cx| {
        let preferences = view.read(cx).preferences.clone();
        preferences.update(cx, |preferences, _| {
            *preferences = Preferences::new(Some(file.clone()));
        });
        crate::command::bind(cx);
    });
    cx.simulate_keystrokes(crate::command::SETTINGS_KEYS);
    cx.run_until_parked();
    cx.simulate_resize(size(px(640.), px(400.)));
    cx.run_until_parked();
    // The Charts row put the history below the fold of a small window, so the
    // wheel turns over the first row just far enough to bring the whole panel
    // into view without scrolling `Keep` past the top when macOS also shows the
    // reader controls below it.
    let keep = cx.debug_bounds("segment dark").unwrap();
    let before = cx.debug_bounds("history-settings").unwrap();
    let scroll = (before.bottom() - px(285.)).max(px(0.));
    cx.simulate_event(gpui::ScrollEvent {
        position: keep.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), -scroll)),
        ..Default::default()
    });
    cx.run_until_parked();
    let segment = cx.debug_bounds("segment 30 s").expect("the choices");
    let history_panel = cx.debug_bounds("history-settings").unwrap();
    assert!(
        history_panel.top() >= keep.top() && history_panel.bottom() <= px(290.),
        "the history controls and estimate are both visible: {history_panel:?} (top >= {:?})",
        keep.top()
    );
    cx.simulate_click(segment.center(), Modifiers::none());
    cx.run_until_parked();
    let segment = cx.debug_bounds("segment 30m").expect("the choices");
    cx.simulate_click(segment.center(), Modifiers::none());
    cx.run_until_parked();
    let history = HistorySettings {
        every_secs: 30,
        keep_secs: 30 * 60,
    };
    assert_eq!(file.load().unwrap().history, history);
    monitor.read_with(cx, |monitor, _| {
        assert_eq!(monitor.recording.settings(), history);
        assert_eq!(monitor.recording.step(at(0), 1), Some(at(30)), "thinned");
    });
    monitor.update(cx, |monitor, cx| monitor.look_at(at(30), cx));
    assert_eq!(looked_at(&monitor, cx), Some(30));
    for (label, minutes) in [
        ("segment 45m", 45),
        ("segment 120m", 120),
        ("segment Off", 0),
    ] {
        let segment = cx.debug_bounds(label).expect("retention range");
        cx.simulate_click(segment.center(), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(file.load().unwrap().history.keep_secs, minutes * 60);
    }
    assert!(
        monitor.read_with(cx, |monitor, _| monitor.recording.is_empty()
            && monitor.look().is_none())
    );
    type_keys("escape", cx);
    assert!(view.read_with(cx, |view, _| view.dialog.is_none()));
}

#[gpui::test]
fn settings_are_in_the_machine_menu(cx: &mut TestAppContext) {
    let (view, _, cx) = open_past(cx);
    click_on("machines", cx);
    assert!(item("Settings…", cx).is_some());
    choose("Settings…", cx);
    assert!(view.read_with(cx, |view, _| view.dialog.is_some()));
}

#[gpui::test]
fn a_file_that_cannot_be_read_is_left_alone(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("settings.json");
    std::fs::write(&path, "{").unwrap();
    let preferences = cx.new(|_| Preferences::new(Some(SettingsFile::new(&path))));
    let history = HistorySettings {
        every_secs: 1,
        keep_secs: 900,
    };
    preferences.update(cx, |preferences, cx| {
        assert!(preferences.broken().unwrap().starts_with("Cannot read "));
        preferences.set_history(history, cx);
        assert_eq!(preferences.history(), history, "it is used anyway");
    });
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
}

#[gpui::test]
fn what_cannot_be_saved_is_said_until_it_can_be(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join("syswatch");
    std::fs::write(&directory, "in the way").unwrap();
    let file = SettingsFile::new(directory.join("settings.json"));
    let mut preferences = Preferences::new(None);
    assert_eq!(preferences.path(), None);
    // Nothing can be a directory under a file, so it is not read either.
    std::fs::remove_file(&directory).unwrap();
    preferences = Preferences::new(Some(file.clone()));
    assert!(preferences.path().unwrap().ends_with("settings.json"));
    if let Some(home) = dirs::home_dir() {
        let file = SettingsFile::new(home.join(".config/syswatch/settings.json"));
        let path = Preferences::new(Some(file)).path().unwrap();
        assert_eq!(path, "~/.config/syswatch/settings.json");
    }
    std::fs::write(&directory, "in the way").unwrap();
    let preferences = cx.new(|_| preferences);
    preferences.update(cx, |preferences, cx| {
        preferences.set_history(HistorySettings::default(), cx);
        assert!(preferences.broken().unwrap().starts_with("Cannot write "));
        std::fs::remove_file(&directory).unwrap();
        preferences.set_history(HistorySettings::default(), cx);
        assert_eq!(preferences.broken(), None);
    });
    assert_eq!(file.load().unwrap(), Settings::default());
}
