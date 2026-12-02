use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use gpui::MouseButton;
use syswatch_core::signal::{Refusal, Target};

use super::*;
use crate::window::row_menu::Asked;

/// Press a row with the secondary button.
fn press(row: usize, view: &Entity<MainWindow>, cx: &mut VisualTestContext) {
    let at = drawn("column-tree-chevron-", row, "", view, cx)
        .expect("a drawn row")
        .center()
        + point(px(160.), px(0.));
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

pub(super) fn item(label: &str, cx: &mut VisualTestContext) -> Option<gpui::Bounds<Pixels>> {
    cx.debug_bounds(format!("menu-row-{label}").leak())
}

pub(super) fn choose(label: &str, cx: &mut VisualTestContext) {
    let row = item(label, cx).unwrap_or_else(|| panic!("no {label}"));
    cx.simulate_click(row.center(), Modifiers::none());
    cx.run_until_parked();
}

/// Choose a signal for `whom` in a row's menu.
pub(super) fn kill(whom: &str, signal: &str, cx: &mut VisualTestContext) {
    choose(&format!("Kill {whom}"), cx);
    choose(signal, cx);
}

/// Press and let go of keys. Menus and buttons wait for the release.
pub(super) fn type_keys(keys: &'static str, cx: &mut VisualTestContext) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
        });
        cx.run_until_parked();
    }
}

/// What the process list asks of the window.
fn asked(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Rc<RefCell<Vec<Asked>>> {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let notes = heard.clone();
    cx.update(|_, cx| {
        let processes = view.read(cx).processes().clone();
        cx.subscribe(&processes, move |_, asked: &Asked, _| {
            notes.borrow_mut().push(asked.clone());
        })
        .detach();
    });
    heard
}

fn copied(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard()?.text()
}

#[gpui::test]
fn a_right_press_selects_the_row_and_opens_its_menu_there(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    assert!(item("Expand", cx).is_none());
    press(2, &view, cx);
    assert_eq!(selected(&view, cx), "owner/repo02");
    assert_eq!(row_count(&view, cx), 4, "it does not open the row");
    let row = drawn("column-tree-row-", 2, "", &view, cx).expect("a drawn row");
    let panel = cx.debug_bounds("menu-panel-0").expect("the menu");
    assert!(row.top() <= panel.top() && panel.top() <= row.bottom() + px(1.));
    // Another row's menu takes its place.
    press(0, &view, cx);
    assert_eq!(selected(&view, cx), "owner/repo00");
    assert!(item("Expand", cx).is_some());
    cx.simulate_keystrokes("escape");
    assert!(item("Expand", cx).is_none());
    assert_eq!(shown(&view, cx), View::Overview);
}

#[gpui::test]
fn the_menu_has_the_keys_while_it_is_open(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(machine(4)));
    cx.simulate_keystrokes("down shift-f10");
    cx.run_until_parked();
    assert!(item("Expand", cx).is_some());
    let row = drawn("column-tree-row-", 1, "", &view, cx).expect("a drawn row");
    let panel = cx.debug_bounds("menu-panel-0").expect("the menu");
    assert!(
        (panel.top() - row.bottom()).abs() < px(6.),
        "{panel:?} {row:?}"
    );
    cx.simulate_keystrokes("p 3");
    assert!(!monitor.read_with(cx, |monitor, _| monitor.paused()));
    assert_eq!(shown(&view, cx), View::Overview);
    type_keys("down down enter", cx);
    assert_eq!(row_count(&view, cx), 5, "Expand comes after Kill");
    cx.simulate_keystrokes("3");
    assert_eq!(shown(&view, cx), View::Memory, "keys come back");
}

#[gpui::test]
fn a_menu_does_not_open_again_when_its_list_comes_back(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    press(0, &view, cx);
    cx.simulate_keystrokes("escape 2");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), View::Cpu);
    cx.simulate_keystrokes("1");
    cx.run_until_parked();
    assert!(item("Copy Name", cx).is_none());
    press(0, &view, cx);
    assert!(item("Copy Name", cx).is_some());
}

#[gpui::test]
fn the_menu_key_waits_for_processes(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx, None);
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    assert!(item("Copy Name", cx).is_none());
}

#[gpui::test]
fn a_modified_chevron_toggles_every_branch(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    let at = drawn("column-tree-chevron-", 1, "", &view, cx)
        .unwrap()
        .center();
    let modifier = super::selection::command_key();
    cx.simulate_click(at, modifier);
    assert_eq!(row_count(&view, cx), 8);
    assert_eq!(selected(&view, cx), "owner/repo01");
    cx.simulate_click(at, modifier);
    assert_eq!(row_count(&view, cx), 4);
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(row_count(&view, cx), 5, "descendants were also closed");
}

#[gpui::test]
fn tree_menu_shows_working_branch_shortcuts(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    press(1, &view, cx);
    let os = cx.update(|_, cx| cx.platform_info().os);
    for key in ["right", "alt-right", "alt-left"] {
        let key = gpui::Keystroke::parse(key).unwrap();
        let label = key.display(os);
        assert!(
            cx.debug_bounds(format!("menu-trailing-{label}").leak())
                .is_some(),
            "{label} has a shortcut"
        );
    }
    cx.simulate_keystrokes("escape alt-right");
    assert_eq!(row_count(&view, cx), 8);
    cx.simulate_keystrokes("alt-left right");
    assert_eq!(row_count(&view, cx), 5);
}

#[gpui::test]
fn branches_open_and_close_from_the_menu(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    press(1, &view, cx);
    choose("Expand All", cx);
    assert_eq!(row_count(&view, cx), 8, "checkout, tool and two processes");
    press(1, &view, cx);
    choose("Collapse", cx);
    assert_eq!(row_count(&view, cx), 4);
    press(1, &view, cx);
    choose("Expand", cx);
    assert_eq!(row_count(&view, cx), 8, "what was open under it stays so");
    press(1, &view, cx);
    choose("Collapse All", cx);
    press(1, &view, cx);
    choose("Expand", cx);
    assert_eq!(row_count(&view, cx), 5);
}

#[gpui::test]
fn a_process_offers_everything_known_about_it(cx: &mut TestAppContext) {
    let mut snap = machine(1);
    snap.procs[1].cmd = "/usr/bin/helper --flag".into();
    let (view, _, cx) = open(cx, Some(snap));
    press(0, &view, cx);
    choose("Expand All", cx);
    let heard = asked(&view, cx);
    let helper = (0..row_count(&view, cx))
        .find(|row| {
            view.read_with(cx, |view, cx| {
                view.processes().read(cx).table().rows[*row].pid == Some(101)
            })
        })
        .expect("the helper");
    for (label, text) in [
        ("Copy Name", "helper"),
        ("Copy PID", "101"),
        ("Copy Command", "/usr/bin/helper --flag"),
        ("Copy Program Path", "/usr/bin/helper"),
        ("Copy Folder Path", "/work/repo00"),
    ] {
        press(helper, &view, cx);
        assert!(item("Expand", cx).is_none(), "it does not open");
        choose(label, cx);
        assert_eq!(copied(cx).as_deref(), Some(text));
    }
    press(helper, &view, cx);
    choose("Copy Details", cx);
    let told = copied(cx).unwrap();
    for line in [
        "helper (Process)",
        "PID: 101",
        "Command: /usr/bin/helper --flag",
    ] {
        assert!(told.lines().any(|told| told == line), "{told}");
    }
    press(helper, &view, cx);
    choose("Open Folder", cx);
    press(helper, &view, cx);
    let reveal = if cfg!(target_os = "macos") {
        "Show Program in Finder"
    } else {
        "Show Program in Files"
    };
    assert!(item(reveal, cx).is_some());
    assert_eq!(heard.take(), [Asked::Open(PathBuf::from("/work/repo00"))]);
    cx.simulate_keystrokes("escape");
}

#[gpui::test]
fn a_path_is_copied_whole(cx: &mut TestAppContext) {
    let mut snap = machine(1);
    for (process, place) in snap.procs.iter_mut().zip(["one", "two"]) {
        process.project.as_mut().unwrap().checkout = format!("/trees/repo/{place}");
    }
    let (view, _, cx) = open(cx, Some(snap));
    press(0, &view, cx);
    choose("Expand All", cx);
    let labelled = |label: &str, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let rows = &view.processes().read(cx).table().rows;
            rows.iter()
                .position(|row| row.text() == label)
                .expect(label)
        })
    };
    for (label, path) in [("/trees/repo", "/trees/repo"), ("two", "/trees/repo/two")] {
        let row = labelled(label, cx);
        press(row, &view, cx);
        assert!(item("Copy Name", cx).is_none() && item("Copy Folder Path", cx).is_none());
        choose("Copy Path", cx);
        assert_eq!(copied(cx).as_deref(), Some(path));
    }
}

#[gpui::test]
fn a_group_offers_only_what_it_has(cx: &mut TestAppContext) {
    let mut snap = machine(1);
    for process in &mut snap.procs {
        process.project = None;
        process.cwd = None;
    }
    let (view, _, cx) = open(cx, Some(snap));
    press(0, &view, cx);
    assert!(item("Open Folder", cx).is_none());
    assert!(item("Copy Name", cx).is_some() && item("Copy PIDs", cx).is_some());
    for label in [
        "Copy PID",
        "Copy Program Path",
        "Copy Folder Path",
        "Show Parent",
    ] {
        assert!(item(label, cx).is_none(), "{label}");
    }
    choose("Copy PIDs", cx);
    assert_eq!(copied(cx).as_deref(), Some("100 101"));
}

#[gpui::test]
fn several_rows_are_copied_together(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    cx.simulate_keystrokes("shift-down");
    for (label, text) in [
        ("Copy Names", "owner/repo00\nowner/repo01"),
        ("Copy PIDs", "100 101 102 103"),
    ] {
        press(0, &view, cx);
        choose(label, cx);
        assert_eq!(copied(cx).as_deref(), Some(text));
    }
}

#[gpui::test]
fn the_menu_leads_to_the_parent_and_to_rows_of_the_same_name(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    press(0, &view, cx);
    choose("Expand All", cx);
    let at = |pid: u32, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let rows = &view.processes().read(cx).table().rows;
            rows.iter()
                .position(|row| row.pid == Some(pid))
                .expect("a process")
        })
    };
    let helper = at(101, cx);
    press(helper, &view, cx);
    choose("Show Parent", cx);
    let chosen = view.read_with(cx, |view, cx| {
        view.processes().read(cx).table().subject.clone().unwrap()
    });
    assert_eq!(chosen.targets[0].pid, 100);
    // And back, as from anything that was drilled down to.
    let back = cx.debug_bounds("details-back").expect("a way back");
    cx.simulate_click(back.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(selected(&view, cx), "helper");
    let helper = at(101, cx);
    press(helper, &view, cx);
    choose("Find by This Name", cx);
    assert!(cx.debug_bounds("finder").is_some());
    let found = view.read_with(cx, |view, cx| {
        let rows = &view.processes().read(cx).table().rows;
        rows.iter().map(|row| row.text()).collect::<Vec<_>>()
    });
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found.iter().all(|row| row.ends_with("helper")));
    // It has the keys.
    cx.simulate_input("zz");
    cx.run_until_parked();
    assert!(cx.debug_bounds("found-none").is_some());
}

/// A child to end, reaped with the test.
pub(super) struct Sleeper(pub std::process::Child);

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Wait on real work without the test clock moving.
pub(super) fn wait(
    what: &str,
    cx: &mut VisualTestContext,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    cx.executor().allow_parking();
    let started = std::time::Instant::now();
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
fn terminate_sends_sigterm_immediately(cx: &mut TestAppContext) {
    use std::os::unix::process::ExitStatusExt as _;

    let mut sleeper = Sleeper(
        std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap(),
    );
    let mut snap = machine(1);
    snap.t = SystemTime::now();
    snap.procs.truncate(1);
    snap.procs[0].pid = sleeper.0.id();
    snap.procs[0].start_time = Some(snap.t);
    let (view, _, cx) = open(cx, Some(snap));

    press(0, &view, cx);
    kill("zed", "Terminate", cx);
    assert!(!view.read_with(cx, |view, _| view.covered));
    wait("SIGTERM exit", cx, |_| {
        sleeper.0.try_wait().unwrap().is_some_and(|status| {
            assert_eq!(status.signal(), Some(15));
            true
        })
    });
    wait("message", cx, |cx| !toasts(&view, cx).is_empty());
    assert_eq!(toasts(&view, cx), ["Asked 1 process to exit"]);
}

#[gpui::test]
fn a_collapsed_process_group_shows_the_termination_refusal(cx: &mut TestAppContext) {
    let mut snapshot = machine(1);
    snapshot.procs[0].pid = 1;
    // The other demo PID is outside the possible range of system PIDs.
    snapshot.procs[1].pid = 1_000_000_000;
    let (view, monitor, cx) = open(cx, Some(snapshot));
    press(0, &view, cx);
    kill("2 Processes", "Terminate", cx);
    assert_eq!(row_count(&view, cx), 1);
    wait("group refusal", cx, |cx| {
        cx.debug_bounds("termination-failed").is_some()
    });
    monitor.read_with(cx, |monitor, _| {
        let key = &monitor.latest().unwrap().procs[0];
        assert_eq!(
            monitor.termination(&syswatch_core::process_tree::RowKey::Process(
                1,
                key.start_time
            )),
            Some(&crate::monitor::Termination::Failed {
                process: format!("{} (1)", key.name),
                reason: "the system depends on it".into(),
            }),
        );
    });
    let icon = cx.debug_bounds("termination-failed").unwrap();
    cx.simulate_mouse_move(icon.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("termination-reason").is_some());
}

#[gpui::test]
fn ending_a_process_asks_first(cx: &mut TestAppContext) {
    let mut sleeper = Sleeper(
        std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap(),
    );
    let mut snap = machine(1);
    snap.procs.truncate(1);
    snap.procs[0].pid = sleeper.0.id();
    snap.procs[0].start_time = Some(SystemTime::now());
    let (view, _, cx) = open(cx, Some(snap));

    press(0, &view, cx);
    kill("zed", "Force Quit", cx);
    assert!(view.read_with(cx, |view, _| view.covered));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.covered));
    std::thread::sleep(Duration::from_millis(50));
    assert!(sleeper.0.try_wait().unwrap().is_none(), "Escape ended it");

    press(0, &view, cx);
    kill("zed", "Force Quit", cx);
    // Tab leaves the confirming button for Cancel.
    type_keys("tab enter", cx);
    assert!(!view.read_with(cx, |view, _| view.covered));
    std::thread::sleep(Duration::from_millis(50));
    assert!(sleeper.0.try_wait().unwrap().is_none(), "Cancel ended it");

    press(0, &view, cx);
    kill("zed", "Force Quit", cx);
    // Enter presses the confirming button, which holds focus.
    type_keys("enter", cx);
    assert!(!view.read_with(cx, |view, _| view.covered));
    wait("end", cx, |_| sleeper.0.try_wait().unwrap().is_some());
    wait("message", cx, |cx| !toasts(&view, cx).is_empty());
    assert_eq!(toasts(&view, cx), ["Ended 1 process"]);
}

#[gpui::test]
fn a_process_is_paused_and_resumed(cx: &mut TestAppContext) {
    let mut sleep = std::process::Command::new("sleep");
    let sleeper = Sleeper(sleep.arg("60").spawn().unwrap());
    let mut snap = machine(1);
    snap.procs.truncate(1);
    snap.procs[0].pid = sleeper.0.id();
    snap.procs[0].start_time = Some(SystemTime::now());
    let (view, _, cx) = open(cx, Some(snap));
    let halted = || {
        let mut ps = std::process::Command::new("ps");
        let ps = ps.args(["-o", "state=", "-p", &sleeper.0.id().to_string()]);
        ps.output().unwrap().stdout.starts_with(b"T")
    };
    for (signal, halts, said) in [
        ("Pause", true, "Paused 1 process"),
        ("Resume", false, "Resumed 1 process"),
    ] {
        press(0, &view, cx);
        kill("zed", signal, cx);
        type_keys("enter", cx);
        wait("change", cx, |_| halted() == halts);
        wait("message", cx, |cx| {
            toasts(&view, cx).last().is_some_and(|last| last == said)
        });
    }
}

#[gpui::test]
fn every_signal_is_offered(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(2)));
    let heard = asked(&view, cx);
    for (label, signal) in [
        ("Force Quit", Signal::Kill),
        ("Interrupt", Signal::Interrupt),
        ("Hang Up", Signal::HangUp),
        ("Quit with Core Dump", Signal::Quit),
        ("Abort", Signal::Abort),
        ("Pause", Signal::Pause),
        ("Resume", Signal::Resume),
        ("User Signal 1", Signal::User1),
        ("User Signal 2", Signal::User2),
    ] {
        press(1, &view, cx);
        kill("2 Processes", label, cx);
        let heard = heard.take();
        let [Asked::End { signal: asked, .. }] = heard.as_slice() else {
            panic!("{label}: {heard:?}");
        };
        assert_eq!(*asked, signal);
        assert!(view.read_with(cx, |view, _| view.covered), "{label} asks");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn signals_are_named_at_the_end_and_explained(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(2)));
    press(1, &view, cx);
    type_keys("down right", cx);
    let mut ends = Vec::new();
    for (label, name) in [
        ("Terminate", "SIGTERM"),
        ("Force Quit", "SIGKILL"),
        ("Interrupt", "SIGINT"),
        ("Hang Up", "SIGHUP"),
        ("Quit with Core Dump", "SIGQUIT"),
        ("Abort", "SIGABRT"),
        ("Pause", "SIGSTOP"),
        ("Resume", "SIGCONT"),
        ("User Signal 1", "SIGUSR1"),
        ("User Signal 2", "SIGUSR2"),
    ] {
        let row = item(label, cx).unwrap_or_else(|| panic!("no {label}"));
        let name = cx.debug_bounds(format!("menu-trailing-{name}").leak());
        let name = name.unwrap_or_else(|| panic!("no name of {label}"));
        assert!(row.contains(&name.center()), "{label}");
        ends.push(row.right() - name.right());

        assert!(cx.debug_bounds("menu-tooltip").is_none(), "{label}");
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let tip = cx.debug_bounds("menu-tooltip");
        let tip = tip.unwrap_or_else(|| panic!("{label} is not explained"));
        assert!(tip.size.width > px(200.), "{label}: {tip:?}");
        let menu = cx.debug_bounds("menu-panel-1").expect("the submenu");
        assert!(!menu.intersects(&tip), "{label}");
        type_keys("down", cx);
    }
    assert!(ends.iter().all(|end| *end == ends[0]), "{ends:?}");
    assert!(ends[0] < px(10.), "{ends:?}");
}

pub(super) fn toasts(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, cx| {
        let shown = view.toaster.read(cx).shown();
        shown.into_iter().map(|(title, _)| title.into()).collect()
    })
}

#[gpui::test]
fn a_group_is_ended_whole(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(2)));
    let heard = asked(&view, cx);
    press(1, &view, cx);
    assert!(item("Kill 2 Processes", cx).is_some());
    kill("2 Processes", "Force Quit", cx);
    let heard = heard.take();
    let [Asked::End { signal, subject }] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    assert_eq!(*signal, Signal::Kill);
    let mut pids: Vec<_> = subject.targets.iter().map(|target| target.pid).collect();
    pids.sort_unstable();
    assert_eq!(pids, [102, 103]);
    cx.simulate_keystrokes("escape");
}

#[gpui::test]
fn what_became_of_them_is_said(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(machine(1)));
    let refusal = |pid| Refusal {
        target: Target {
            pid,
            start: None,
            name: "postgres".into(),
        },
        reason: "permission denied".into(),
    };
    for (signal, asked, refused, said) in [
        (Signal::Kill, 2, 0, "Ended 2 processes"),
        (Signal::Kill, 1, 1, "The process was not signalled"),
        (Signal::Terminate, 5, 1, "1 process of 5 was not signalled"),
        (
            Signal::Terminate,
            5,
            4,
            "4 processes of 5 were not signalled",
        ),
    ] {
        let signalled = Signalled {
            signal,
            asked,
            refusals: (0..refused).map(refusal).collect(),
        };
        monitor.update(cx, |_, cx| cx.emit(signalled));
        cx.run_until_parked();
        assert_eq!(toasts(&view, cx).last().map(String::as_str), Some(said));
    }
}
