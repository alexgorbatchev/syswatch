use std::time::{Duration, SystemTime};

use gpui::MouseButton;
use syswatch_core::format;
use syswatch_core::remote::{Event, Measure, Status};

use super::menu::{item, kill, toasts, type_keys, wait};
use super::*;

/// What a window's command key is.
fn command_key() -> Modifiers {
    Modifiers {
        control: cfg!(not(target_os = "macos")),
        platform: cfg!(target_os = "macos"),
        ..Modifiers::none()
    }
}

fn at(row: usize, view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> gpui::Point<Pixels> {
    let chevron = drawn("column-tree-chevron-", row, "", view, cx).expect("a drawn row");
    chevron.center() + point(px(120.), px(0.))
}

fn press(row: usize, modifiers: Modifiers, view: &Entity<MainWindow>, cx: &mut VisualTestContext) {
    let at = at(row, view, cx);
    cx.simulate_click(at, modifiers);
    cx.run_until_parked();
}

fn press_secondary(row: usize, view: &Entity<MainWindow>, cx: &mut VisualTestContext) {
    let at = at(row, view, cx);
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

fn chosen(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Vec<usize> {
    view.read_with(cx, |view, cx| {
        view.processes().read(cx).table().chosen.clone()
    })
}

#[gpui::test]
fn presses_choose_one_row_or_several(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(machine(8)));
    assert_eq!(chosen(&view, cx), [0], "the first, at first");
    press(2, Modifiers::none(), &view, cx);
    assert_eq!(chosen(&view, cx), [2]);
    press(5, Modifiers::shift(), &view, cx);
    assert_eq!(chosen(&view, cx), [2, 3, 4, 5]);
    press(1, Modifiers::shift(), &view, cx);
    assert_eq!(chosen(&view, cx), [1, 2]);
    press(6, command_key(), &view, cx);
    assert_eq!(chosen(&view, cx), [1, 2, 6]);
    press(2, command_key(), &view, cx);
    assert_eq!(chosen(&view, cx), [1, 6]);
    // They are the same rows wherever the next sample puts them.
    let mut busier = machine(8);
    busier.procs[12].cpu_pct = 3000.;
    monitor.update(cx, |monitor, cx| monitor.push(busier, cx));
    cx.run_until_parked();
    assert_eq!(chosen(&view, cx), [0, 2], "repo06 is first now");
    press(4, Modifiers::none(), &view, cx);
    assert_eq!(chosen(&view, cx), [4]);
}

#[gpui::test]
fn shift_with_arrows_chooses_several(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(8)));
    cx.simulate_keystrokes("down shift-down shift-down");
    assert_eq!(chosen(&view, cx), [1, 2, 3]);
    cx.simulate_keystrokes("shift-up");
    assert_eq!(chosen(&view, cx), [1, 2]);
    cx.simulate_keystrokes("shift-home");
    assert_eq!(chosen(&view, cx), [0, 1]);
    cx.simulate_keystrokes("shift-end");
    assert_eq!(chosen(&view, cx), [1, 2, 3, 4, 5, 6, 7]);
    cx.simulate_keystrokes("up");
    assert_eq!(chosen(&view, cx), [6], "one again");
}

#[gpui::test]
fn several_rows_are_ended_together(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    press(1, Modifiers::none(), &view, cx);
    press(2, Modifiers::shift(), &view, cx);
    press_secondary(2, &view, cx);
    assert_eq!(chosen(&view, cx), [1, 2], "the menu is of them all");
    assert!(item("Expand", cx).is_none() && item("Copy", cx).is_none());
    kill("4 Processes", "Terminate (SIGTERM)…", cx);
    view.read_with(cx, |view, _| {
        let Some(Dialog::End(ending)) = &view.dialog else {
            panic!("no question");
        };
        assert_eq!((ending.rows, ending.on.len()), (2, 1));
        let mut pids: Vec<_> = ending.on[0].targets.iter().map(|t| t.pid).collect();
        pids.sort_unstable();
        assert_eq!(pids, [102, 103, 104, 105]);
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    // Another row's menu is its own.
    press_secondary(0, &view, cx);
    assert_eq!(chosen(&view, cx), [0]);
    assert!(item("Kill 2 Processes", cx).is_some());
}

#[gpui::test]
fn every_chosen_process_is_signalled(cx: &mut TestAppContext) {
    let mut sleepers: Vec<_> = (0..2)
        .map(|_| {
            let mut sleep = std::process::Command::new("sleep");
            super::menu::Sleeper(sleep.arg("60").spawn().unwrap())
        })
        .collect();
    let mut snap = machine(2);
    snap.procs.retain(|process| process.name == "zed");
    for (process, sleeper) in snap.procs.iter_mut().zip(&sleepers) {
        process.pid = sleeper.0.id();
        process.start_time = Some(SystemTime::now());
    }
    let (view, _, cx) = open(cx, Some(snap));
    cx.simulate_keystrokes("home shift-end shift-f10");
    cx.run_until_parked();
    kill("2 Processes", "Force Quit (SIGKILL)…", cx);
    type_keys("tab tab enter", cx);
    wait("ends", cx, |_| {
        sleepers
            .iter_mut()
            .all(|sleeper| sleeper.0.try_wait().unwrap().is_some())
    });
    wait("word of it", cx, |cx| {
        toasts(&view, cx) == ["Ended 2 processes"]
    });
}

#[gpui::test]
fn details_are_beside_the_list_or_under_it(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    let details = |view: &Entity<MainWindow>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.processes().read(cx).table().details.clone()
        })
    };
    assert_eq!(details(&view, cx).title, "owner/repo00", "the first row's");
    let list = cx.debug_bounds("panel-Processes").unwrap();
    let panel = cx.debug_bounds("panel-Details").unwrap();
    assert!(panel.left() > list.right() && panel.top() == list.top());
    let title = cx.debug_bounds("details-title").unwrap();
    let (cpu, memory) = (
        cx.debug_bounds("details-CPU").unwrap(),
        cx.debug_bounds("details-Memory").unwrap(),
    );
    assert!(cpu.top() > title.bottom() && cpu.top() == memory.top());
    assert!(
        memory.right() < panel.right() - px(20.),
        "clear of the scrollbar"
    );
    let history = cx.debug_bounds("details-history").expect("a group's CPU");
    assert!(history.top() > cpu.bottom());
    cx.simulate_keystrokes("enter down");
    cx.run_until_parked();
    assert_eq!(details(&view, cx).title, "/work/repo00");
    assert!(
        cx.debug_bounds("details-history").is_none(),
        "deeper rows have none of their own"
    );
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    cx.simulate_resize(size(px(800.), px(1100.)));
    cx.run_until_parked();
    let list = cx.debug_bounds("panel-Processes").unwrap();
    let panel = cx.debug_bounds("panel-Details").unwrap();
    assert!(panel.top() > list.bottom() && panel.left() == list.left());
    assert!(panel.bottom() <= px(1100.));
    cx.simulate_keystrokes("shift-down");
    assert_eq!(details(&view, cx).title, "2 rows");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("details-history").is_none(),
        "two have none"
    );
}

#[gpui::test]
fn the_list_names_the_moment_it_shows(cx: &mut TestAppContext) {
    let (_, monitor, cx) = open(cx, None);
    let now = SystemTime::now();
    monitor.update(cx, |monitor, cx| {
        for second in 0..30 {
            let mut snap = machine(2);
            snap.t = now + Duration::from_secs(second);
            monitor.push(snap, cx);
        }
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("panel-aside").is_none(),
        "it is the present"
    );
    monitor.update(cx, |monitor, cx| monitor.look_at(now, cx));
    cx.run_until_parked();
    let aside = cx.debug_bounds("panel-aside").expect("the moment");
    let list = cx.debug_bounds("panel-Processes").unwrap();
    assert!(aside.top() >= list.top() && aside.bottom() < list.top() + px(60.));
    let shown = format::clock(now);
    assert_eq!(shown.len(), 8, "{shown}");
}

#[gpui::test]
fn another_machine_is_named_above_its_views(cx: &mut TestAppContext) {
    let hosts = cx.new(|_| no_hosts());
    let (view, cx) = open_with(cx, Some(machine(2)), hosts.clone());
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap();
    });
    assert!(cx.debug_bounds("host-bar").is_none(), "this is the machine");
    view.update(cx, |view, cx| view.show_host("web", cx));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("host-bar").is_none(),
        "there is nothing of it yet"
    );
    let monitor = view.read_with(cx, |view, _| view.monitor().clone());
    monitor.update(cx, |monitor, cx| {
        monitor.take(Event::Status(Status::Live(Measure::Helper)), cx);
        monitor.push(machine(1), cx);
    });
    cx.run_until_parked();
    let bar = cx.debug_bounds("host-bar").expect("the machine's name");
    let card = cx.debug_bounds("panel-CPU").unwrap();
    assert!(bar.bottom() <= card.top() && bar.size.width == px(1400.));
    cx.simulate_keystrokes("2");
    cx.run_until_parked();
    assert!(cx.debug_bounds("host-bar").is_some(), "on every view");
    click_on("bar-disconnect", cx);
    cx.run_until_parked();
    let status = monitor.read_with(cx, |monitor, _| monitor.status().cloned());
    assert!(matches!(status, Some(Status::Ended(_))));
    assert!(cx.debug_bounds("bar-disconnect").is_none());
    click_on("bar-leave", cx);
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |view, cx| view.name(cx)), "box");
    assert!(cx.debug_bounds("host-bar").is_none());
}
