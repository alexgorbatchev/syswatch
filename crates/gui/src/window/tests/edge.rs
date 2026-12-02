use gpui::{Bounds, MouseButton};
use syswatch_core::config::SettingsFile;

use super::*;

fn details(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds("panel-Details").expect("beside the list")
}

/// Drag the edge of the details by so much, in steps as a pointer does.
fn drag(by: f32, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds("details-edge").expect("an edge").center();
    let none = Modifiers::none();
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    // It is a drag once the pointer is off its place.
    for part in [0., 0.5, 1.] {
        let off = if by > 0. { 3. } else { -3. };
        let at = at + point(px(off + by * part), px(40. * part));
        cx.simulate_mouse_move(at, MouseButton::Left, none);
        cx.run_until_parked();
    }
    let end = at + point(px(by), px(40.));
    cx.simulate_mouse_up(end, MouseButton::Left, none);
    cx.run_until_parked();
}

fn keep_in(file: &SettingsFile, view: &Entity<MainWindow>, cx: &mut VisualTestContext) {
    let preferences = view.read_with(cx, |view, _| view.preferences.clone());
    preferences.update(cx, |preferences, _| {
        *preferences = Preferences::new(Some(file.clone()));
    });
}

#[gpui::test]
fn escape_hides_process_details_and_returns_the_space(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    let list = |cx: &mut VisualTestContext| cx.debug_bounds("panel-Processes").unwrap();
    let press = |key, cx: &mut VisualTestContext| {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    };
    let show = |cx: &mut VisualTestContext| {
        let button = cx.debug_bounds("process-details-toggle").unwrap().center();
        cx.simulate_click(button, Modifiers::none());
        cx.run_until_parked();
    };
    let before = list(cx);
    press("/", cx);
    press("escape", cx);
    assert_eq!(list(cx), before, "the finder closes first");
    press("escape", cx);
    assert!(!view.read_with(cx, |view, cx| view.preferences.read(cx).details_visible()));
    assert!(cx.debug_bounds("panel-Details").is_none());
    assert!(cx.debug_bounds("details-edge").is_none());
    assert!(list(cx).size.width > before.size.width);
    press("0", cx);
    assert!(cx.debug_bounds("panel-Details").is_none());
    show(cx);
    assert_eq!(details(cx).size.width, px(360.));
    let current = view.read_with(cx, |view, _| view.view);
    press("escape", cx);
    assert_eq!(view.read_with(cx, |view, _| view.view), current);
    assert!(cx.debug_bounds("panel-Details").is_none());
    press("6", cx);
    cx.simulate_resize(size(px(850.), px(940.)));
    cx.run_until_parked();
    let hidden = list(cx);
    show(cx);
    assert!(cx.debug_bounds("panel-Details").is_some());
    assert!(list(cx).size.height < hidden.size.height);
    press("escape", cx);
    assert_eq!(list(cx), hidden);
}

#[gpui::test]
fn the_edge_of_the_details_is_dragged(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(home.path().join("settings.json"));
    // Quitting through the window's context would free that context while
    // quitting still uses it.
    let app = cx.clone();
    let (view, _, cx) = open(cx, Some(machine(4)));
    keep_in(&file, &view, cx);
    let before = details(cx);
    assert_eq!(before.size.width, px(360.));
    let list = cx.debug_bounds("panel-Processes").unwrap();
    drag(-100., cx);
    let after = details(cx);
    assert_eq!(after.size.width, px(460.));
    assert_eq!(after.right(), before.right(), "only its edge moves");
    let smaller = cx.debug_bounds("panel-Processes").unwrap();
    assert_eq!(smaller.size.width, list.size.width - px(100.));
    assert!(smaller.right() <= after.left());
    // It is saved once the pointer rests.
    assert_eq!(file.load().unwrap().details_width, None);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(file.load().unwrap().details_width, Some(460));
    // Every list has the same.
    for view in ["6", "0"] {
        cx.simulate_keystrokes(view);
        cx.run_until_parked();
        assert_eq!(details(cx).size.width, px(460.), "{view}");
    }
    drag(60., cx);
    assert_eq!(details(cx).size.width, px(400.));
    // The app may end before the pointer rested.
    app.quit();
    assert_eq!(file.load().unwrap().details_width, Some(400));
}

#[gpui::test]
fn the_details_are_as_wide_as_they_were_left(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(home.path().join("settings.json"));
    let settings = syswatch_core::config::Settings {
        details_width: Some(500),
        ..Default::default()
    };
    file.save(&settings).unwrap();
    let (view, _, cx) = open(cx, Some(machine(4)));
    keep_in(&file, &view, cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(details(cx).size.width, px(500.));
    // A smaller window has no room for that, and forgets nothing.
    cx.simulate_resize(size(px(1030.), px(940.)));
    cx.run_until_parked();
    assert_eq!(details(cx).size.width, px(418.));
    cx.simulate_resize(size(px(900.), px(940.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("details-edge").is_none(), "under the list");
    cx.simulate_resize(size(px(1400.), px(940.)));
    cx.run_until_parked();
    assert_eq!(details(cx).size.width, px(500.));
    // Nor does a drag go further than there is room for.
    drag(-900., cx);
    assert_eq!(details(cx).size.width, px(788.));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(file.load().unwrap().details_width, Some(788));
    drag(900., cx);
    assert_eq!(details(cx).size.width, px(320.));
}
