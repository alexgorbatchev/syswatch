use std::time::{Duration, SystemTime};

use gpui::MouseButton;
use syswatch_core::format;
use syswatch_core::remote::{Event, Measure, Status};

use super::menu::{item, kill, toasts, type_keys, wait};
use super::*;

/// What a window's command key is.
pub(super) fn command_key() -> Modifiers {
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
    cx.simulate_mouse_move(point(px(600.), px(10.)), None, Modifiers::none());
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
    assert!(item("Expand", cx).is_none() && item("Copy Names", cx).is_some());
    kill("4 Processes", "Force Quit", cx);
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
    kill("2 Processes", "Force Quit", cx);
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
    assert!(memory.right() < panel.right());
    // What sort of thing it is, in its middle its icon.
    let (kind, icon) = (
        cx.debug_bounds("details-kind").unwrap(),
        cx.debug_bounds("details-icon").unwrap(),
    );
    assert!(kind.left() >= title.right() && kind.right() == memory.right());
    assert!((kind.center().y - title.center().y).abs() < px(2.));
    assert!(icon.right() < title.left() && icon.left() < cpu.left() + px(4.));
    // Every row has the same of them.
    cx.simulate_keystrokes("enter down");
    cx.run_until_parked();
    assert_eq!(details(&view, cx).title, "/work/repo00");
    assert_eq!(
        cx.debug_bounds("details-title").unwrap().origin,
        title.origin
    );
    assert_eq!(cx.debug_bounds("details-CPU"), Some(cpu));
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
}

#[gpui::test]
fn details_have_the_rows_in_the_row(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    let tree = |cx: &mut VisualTestContext| -> Vec<String> {
        view.read_with(cx, |view, cx| {
            let table = view.processes().read(cx).table();
            let rows = table.details.tree.iter();
            rows.map(|row| format!("{:?}", row.key)).collect()
        })
    };
    let keys = tree(cx);
    assert_eq!(
        keys.len(),
        4,
        "its checkout, tool and two processes: {keys:?}"
    );
    let row = |at: usize, cx: &mut VisualTestContext| {
        cx.debug_bounds(format!("column-tree-row-inside {}", keys[at]).leak())
    };
    let panel = cx.debug_bounds("panel-Details").unwrap();
    for at in 0..4 {
        let row = row(at, cx).expect("a row");
        assert!(row.left() > panel.left() && row.right() <= panel.right());
    }
    // Branches close, and stay so between samples.
    let chevron = format!("column-tree-chevron-inside {}", keys[0]).leak();
    let at = cx.debug_bounds(chevron).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert!(row(0, cx).is_some() && row(1, cx).is_none());
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert!(row(3, cx).is_some());
    // A process has no rows, and all there is to it instead.
    cx.simulate_keystrokes("enter down enter down enter down");
    cx.run_until_parked();
    assert!(tree(cx).is_empty());
    assert!(row(0, cx).is_none());
}

/// A Codex process with a session matched to it, a thread guessed from its logs and
/// a subagent guessed from its transcript.
fn codex_sessions(harness: &str, pid: u32) -> Vec<Session> {
    assert_eq!((harness, pid), ("codex", 300));
    let session = |id: &str, guess, last_activity| Session {
        id: id.into(),
        name: format!("Work on {id}"),
        state: "working".into(),
        guess,
        last_activity,
    };
    let minutes_ago = |minutes: u64| {
        let ago = SystemTime::now() - Duration::from_secs(60 * minutes);
        Some(
            ago.duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64,
        )
    };
    vec![
        session("matched", None, None),
        session("thread", Some(Guess::Logged), minutes_ago(12)),
        session("subagent", Some(Guess::Unfinished), None),
    ]
}

#[gpui::test]
fn guessed_sessions_say_so_and_why(cx: &mut TestAppContext) {
    let mut snap = machine(0);
    snap.procs = vec![ProcTick {
        cwd: None,
        project: None,
        start_time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000)),
        ..process(300, 1, "codex", "agents", 1.)
    }];
    let (view, _, cx) = open(cx, Some(snap));
    cx.update(|_, cx| cx.set_global(Answer(codex_sessions)));
    let shown = view.read_with(cx, |view, cx| {
        view.processes().read(cx).table().details.key.clone()
    });
    assert!(matches!(
        shown,
        Some(syswatch_core::process_tree::RowKey::Process(300, Some(_)))
    ));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-sessions").is_some());
    assert!(cx.debug_bounds("session-guess-0").is_none(), "matched");
    assert!(cx.debug_bounds("session-guess-2").is_some(), "guessed");
    let guessed = cx
        .debug_bounds("session-guess-1")
        .expect("guessed")
        .center();
    cx.simulate_mouse_move(guessed, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tip").is_some(), "why it may have ended");
}

#[gpui::test]
fn rows_in_the_details_tell_more_when_pointed_at(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    let key = view.read_with(cx, |view, cx| {
        let table = view.processes().read(cx).table();
        format!("{:?}", table.details.tree[2].key)
    });
    let row = format!("column-tree-chevron-inside {key}").leak();
    let at = cx.debug_bounds(row).expect("a row").center() + point(px(30.), px(0.));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tip").is_some(), "its path and facts");
    // So does what sort of thing it is.
    let kind = cx.debug_bounds("details-kind").unwrap().center();
    cx.simulate_mouse_move(point(px(700.), px(20.)), None, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(kind, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tip").is_some());
}

/// A repository where each program started only the next, and the last one workers.
fn chain() -> Snapshot {
    let mut snap = machine(1);
    let names = ["just", "runner", "cargo", "rustc", "rustc", "sccache"];
    snap.procs = names
        .into_iter()
        .zip(500..)
        .map(|(name, pid)| process(pid, (pid - 1).min(502), name, "deep", 20.))
        .collect();
    snap.procs[0].ppid = 1;
    snap
}

fn inside(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Vec<String> {
    let keys: Vec<String> = view.read_with(cx, |view, cx| {
        let tree = &view.processes().read(cx).table().details.tree;
        tree.iter().map(|row| format!("{:?}", row.key)).collect()
    });
    let drawn = |key: &String| {
        let row = format!("column-tree-row-inside {key}").leak();
        cx.debug_bounds(row).is_some()
    };
    keys.into_iter().filter(drawn).collect()
}

#[gpui::test]
fn details_chevron_recursively_toggles_branches_and_workers(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(chain()));
    let shown = inside(&view, cx);
    let root = format!("column-tree-chevron-inside {}", shown[0]);
    let at = cx.debug_bounds(root.leak()).unwrap().center();
    cx.simulate_click(at, command_key());
    assert_eq!(inside(&view, cx).len(), 1);
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(inside(&view, cx).len(), 2, "descendants stay closed");
    cx.simulate_click(at, command_key());
    cx.simulate_click(at, command_key());
    assert_eq!(
        inside(&view, cx).len(),
        7,
        "workers expand while chains stay folded"
    );
}

#[gpui::test]
fn programs_that_each_started_the_next_unfold(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(chain()));
    let folded = inside(&view, cx);
    let all = view.read_with(cx, |view, cx| {
        view.processes().read(cx).table().details.tree.len()
    });
    // The checkout, the chain, its workers, the compiler and the cache.
    assert_eq!((folded.len(), all), (5, 11), "{folded:?}");
    let fold = cx.debug_bounds("fold-1").expect("a button");
    cx.simulate_click(fold.center(), Modifiers::none());
    cx.run_until_parked();
    let one_by_one = inside(&view, cx);
    assert_eq!(one_by_one.len(), 9, "all but the workers: {one_by_one:?}");
    // It folds again where it unfolded.
    let fold = cx.debug_bounds("fold-1").expect("a button");
    cx.simulate_click(fold.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(inside(&view, cx), folded);
    // Workers open with their chevron.
    let workers = format!("column-tree-chevron-inside {}", folded[2]).leak();
    let at = cx.debug_bounds(workers).expect("workers").center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(inside(&view, cx).len(), folded.len() + 2);
    // Another row starts over.
    cx.simulate_keystrokes("enter down up enter");
    cx.run_until_parked();
    assert_eq!(inside(&view, cx), folded);
    // Pointed at, it tells each of them.
    let row = format!("column-tree-chevron-inside {}", folded[1]).leak();
    let at = cx.debug_bounds(row).unwrap().center() + point(px(30.), px(0.));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tip").is_some());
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

/// A host measured with its own commands offers what installing adds, where it can.
#[gpui::test]
fn the_host_bar_offers_to_install_and_says_why(cx: &mut TestAppContext) {
    let hosts = cx.new(|_| no_hosts());
    let (view, cx) = open_with(cx, Some(machine(2)), hosts.clone());
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap();
    });
    view.update(cx, |view, cx| view.show_host("web", cx));
    let monitor = view.read_with(cx, |view, _| view.monitor().clone());
    let shell = |installable| Event::Status(Status::Live(Measure::Shell { installable }));
    monitor.update(cx, |monitor, cx| {
        monitor.take(shell(false), cx);
        monitor.push(machine(1), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("host-bar").is_some());
    assert!(
        cx.debug_bounds("bar-install").is_none(),
        "nothing to install there"
    );
    monitor.update(cx, |monitor, cx| monitor.take(shell(true), cx));
    cx.run_until_parked();
    let install = cx.debug_bounds("bar-install").expect("an install button");
    let leave = cx.debug_bounds("bar-disconnect").unwrap();
    assert!(install.right() <= leave.left(), "before Disconnect");
    cx.simulate_mouse_move(install.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("bar-install-tip").is_some(), "what it adds");
    click_on("bar-install", cx);
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.covered), "it asks first");
    let status = monitor.read_with(cx, |monitor, _| monitor.status().cloned());
    let bare = Status::Live(Measure::Shell { installable: true });
    assert_eq!(
        status,
        Some(bare),
        "nothing is installed by the press alone"
    );
}

/// The same numbers are other processes here.
#[gpui::test]
fn processes_of_a_host_that_is_gone_are_not_signalled_here(cx: &mut TestAppContext) {
    let mut sleeping = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let target = syswatch_core::signal::Target {
        pid: sleeping.id(),
        start: Some(std::time::SystemTime::now()),
        name: "sleep".into(),
    };
    let monitor = cx.new(|_| Monitor::default());
    monitor.update(cx, |monitor, cx| {
        monitor.disconnect(cx);
        monitor.signal(Signal::Kill, vec![target], cx);
    });
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(200));
    let ended = sleeping.try_wait().unwrap();
    sleeping.kill().unwrap();
    sleeping.wait().unwrap();
    assert_eq!(ended, None);
}
