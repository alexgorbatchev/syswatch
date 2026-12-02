use std::time::Duration;

use syswatch_core::fleet::Table;
use syswatch_core::remote::{Event, Measure, Status};
use syswatch_core::signal::Signal;

use super::hosts::{helper, Lab, CONFIG};
use super::menu::{choose, item, kill, wait};
use super::*;

const LIVE: Status = Status::Live(Measure::Helper);

fn table(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Table {
    view.read_with(cx, |view, cx| view.fleet.read(cx).table().clone())
}

fn rows(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Vec<String> {
    let table = table(view, cx);
    table.rows.iter().map(|row| row.text()).collect()
}

fn monitor(name: &str, view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Entity<Monitor> {
    view.read_with(cx, |view, _| {
        let machine = view.machines.iter().find(|machine| machine.is(name));
        machine.expect(name).monitor.clone()
    })
}

fn status(name: &str, view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Option<Status> {
    let monitor = monitor(name, view, cx);
    monitor.read_with(cx, |monitor, _| monitor.status().cloned())
}

/// A window over this machine and two hosts, none of which can be reached.
fn open_hosts(cx: &mut TestAppContext) -> (Entity<MainWindow>, &mut VisualTestContext) {
    let hosts = cx.new(|_| no_hosts());
    let (view, cx) = open_with(cx, Some(machine(2)), hosts.clone());
    hosts.update(cx, |hosts, cx| {
        let saved = ["web", "db"].map(Host::alias).to_vec();
        hosts.add(saved, cx).unwrap();
    });
    cx.run_until_parked();
    (view, cx)
}

/// Show all hosts, `web` being measured.
pub(super) fn open_all(cx: &mut TestAppContext) -> (Entity<MainWindow>, &mut VisualTestContext) {
    let (view, cx) = open_hosts(cx);
    cx.simulate_keystrokes("0");
    cx.run_until_parked();
    let mut far = machine(1);
    far.procs[0].cpu_pct = 640.;
    far.host.hostname = "far.example".into();
    far.host.home = Some("/work".into());
    monitor("web", &view, cx).update(cx, |monitor, cx| {
        monitor.take(Event::Status(LIVE), cx);
        monitor.push(far, cx);
    });
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn every_host_has_a_tile_and_shares_the_list(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    assert_eq!(shown(&view, cx), View::AllHosts);
    for tile in ["panel-box", "panel-web", "panel-db"] {
        assert!(cx.debug_bounds(tile).is_some(), "{tile}");
    }
    // The repository of both machines, then this one's own.
    assert_eq!(rows(&view, cx), ["owner/repo00", "owner/repo01"]);
    let both = &table(&view, cx).rows[0];
    let cpu: Vec<_> = both.cpu.iter().flatten().map(|cpu| &*cpu.text).collect();
    assert_eq!(cpu, ["0%", "20%"]);
    // A machine that went away is nobody's work, but keeps its tile.
    monitor("web", &view, cx).update(cx, |monitor, cx| {
        monitor.take(Event::Status(Status::Ended("lost".into())), cx);
    });
    cx.run_until_parked();
    assert_eq!(table(&view, cx).rows[0].cpu.len(), 1);
    assert!(cx.debug_bounds("tile-connect-web").is_some());
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(&view, cx), View::AllHosts, "details close first");
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(&view, cx), View::Overview);
}

/// Each machine tells its readings when it has them, and a list of them all is much
/// work to put together.
#[gpui::test]
fn readings_that_come_together_are_drawn_together(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    let cpu = |view: &Entity<MainWindow>, cx: &mut VisualTestContext| {
        let cpu = &table(view, cx).rows[0].cpu;
        cpu[1].as_ref().expect("web's").text.to_string()
    };
    let measure = |share: f32, cx: &mut VisualTestContext| {
        let mut far = machine(1);
        far.procs[0].cpu_pct = share * 32.;
        monitor("web", &view, cx).update(cx, |monitor, cx| monitor.push(far, cx));
        cx.run_until_parked();
    };
    assert_eq!(cpu(&view, cx), "20%");
    measure(30., cx);
    measure(40., cx);
    assert_eq!(cpu(&view, cx), "20%", "the list was just drawn");
    cx.executor().advance_clock(Duration::from_millis(999));
    cx.run_until_parked();
    assert_eq!(cpu(&view, cx), "20%");
    cx.executor().advance_clock(Duration::from_millis(2));
    cx.run_until_parked();
    assert_eq!(cpu(&view, cx), "40%", "both at once");
    // Nothing waits where nothing came before.
    cx.executor().advance_clock(Duration::from_secs(1));
    measure(50., cx);
    assert_eq!(cpu(&view, cx), "50%");
}

/// Only its standing is of interest, such as a question it asks.
#[gpui::test]
fn a_machine_that_is_not_shown_draws_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open_hosts(cx);
    view.update(cx, |view, cx| view.show_host("web", cx));
    cx.run_until_parked();
    let hidden = monitor("web", &view, cx);
    let far = || machine(3);
    hidden.update(cx, |monitor, cx| {
        monitor.take(Event::Status(LIVE), cx);
        monitor.push(far(), cx);
    });
    view.update(cx, |view, cx| view.show_this_computer(cx));
    cx.run_until_parked();
    let told = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = told.clone();
    cx.update(|_, cx| {
        cx.observe(&view, move |_, _| count.set(count.get() + 1))
            .detach()
    });
    let rows = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let machine = view.machines.iter().find(|machine| machine.is("web"));
            let processes = machine.expect("web").processes.read(cx);
            processes.table().rows.len()
        })
    };
    assert_eq!(rows(cx), 3);
    hidden.update(cx, |monitor, cx| monitor.push(machine(5), cx));
    cx.run_until_parked();
    assert_eq!((told.get(), rows(cx)), (0, 3));
    let lost = Status::Ended("lost".into());
    hidden.update(cx, |monitor, cx| monitor.take(Event::Status(lost), cx));
    cx.run_until_parked();
    assert_eq!(told.get(), 1);
    // It has caught up once it is shown.
    view.update(cx, |view, cx| view.show_host("web", cx));
    cx.run_until_parked();
    assert_eq!(rows(cx), 5);
}

#[gpui::test]
fn a_tile_shows_its_machine(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    click_on("panel-web", cx);
    assert_eq!(shown(&view, cx), View::Overview);
    assert_eq!(view.read_with(cx, |view, cx| view.name(cx)), "web");
    cx.simulate_keystrokes("0");
    cx.run_until_parked();
    click_on("panel-box", cx);
    assert_eq!(view.read_with(cx, |view, cx| view.name(cx)), "box");
    assert_eq!(shown(&view, cx), View::Overview);
}

#[gpui::test]
fn recursive_expansion_spans_hosts_and_can_close_one_host(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    let root = table(&view, cx).rows[0].key.clone();
    let root = format!("column-tree-chevron-{root:?}");
    let at = cx.debug_bounds(root.leak()).unwrap().center();
    cx.simulate_click(at, super::selection::command_key());
    let open = table(&view, cx);
    assert_eq!(open.rows.len(), 12);
    assert!(open.rows.iter().any(|row| row.depth == 4));
    assert_eq!(open.selected, Some(0));

    cx.simulate_keystrokes("down alt-left right");
    let one = table(&view, cx);
    assert!(one.rows.len() < open.rows.len());
    assert!(one.rows[2].expandable && !one.rows[2].expanded);
    assert!(
        one.rows.iter().any(|row| row.depth == 4),
        "the other host stays open"
    );
    cx.simulate_keystrokes("home alt-left right");
    let closed = table(&view, cx);
    assert_eq!(closed.rows.len(), 4);
    assert!(closed.rows[1..3].iter().all(|host| !host.expanded));
}

#[gpui::test]
fn keys_move_through_the_work_and_open_it(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    cx.simulate_keystrokes("right down");
    cx.run_until_parked();
    let shown = rows(&view, cx);
    assert_eq!(shown.len(), 4);
    assert_eq!(shown[1], "web  ~/repo00", "the busier first");
    assert_eq!(table(&view, cx).selected, Some(1));
    cx.simulate_keystrokes("enter");
    assert_eq!(rows(&view, cx).len(), 5);
    cx.simulate_keystrokes("left left");
    assert_eq!(rows(&view, cx).len(), 4, "it was closed already");
    cx.simulate_keystrokes("end");
    assert_eq!(table(&view, cx).selected, Some(3));
    cx.simulate_keystrokes("pageup");
    assert_eq!(table(&view, cx).selected, Some(0));
    cx.simulate_keystrokes("pagedown [ ]");
    assert_eq!(table(&view, cx).selected, Some(3));
    let local = view.read_with(cx, |view, _| view.machines[0].monitor.clone());
    assert!(local.read_with(cx, |monitor, _| monitor.look().is_none()));
}

#[gpui::test]
fn vim_keys_navigate_all_hosts(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    let collapsed = rows(&view, cx).len();
    cx.simulate_keystrokes("l");
    assert!(rows(&view, cx).len() > collapsed);
    cx.simulate_keystrokes("h");
    assert_eq!(rows(&view, cx).len(), collapsed);
    let last = collapsed - 1;
    for (keys, row) in [("G", last), ("g g", 0), ("ctrl-d", last), ("ctrl-u", 0)] {
        cx.simulate_keystrokes(keys);
        assert_eq!(table(&view, cx).selected, Some(row), "{keys}");
    }
}

#[gpui::test]
fn rows_are_pressed_and_have_a_menu(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    let chevron = |row: usize, cx: &mut VisualTestContext| {
        let key = format!("{:?}", table(&view, cx).rows[row].key);
        let selector = format!("column-tree-chevron-{key}");
        let bounds = cx.debug_bounds(selector.leak()).expect("a drawn row");
        bounds.center()
    };
    let aside = point(px(120.), px(0.));
    let at = chevron(1, cx) + aside;
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(table(&view, cx).selected, Some(1));
    let at = chevron(1, cx);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(rows(&view, cx).len(), 5);
    // A checkout there is copied by its path.
    let at = chevron(2, cx) + aside;
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    assert!(item("Copy Name", cx).is_none());
    choose("Copy Path", cx);
    let path = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(path.as_deref(), Some("/work/repo00"));
    let at = chevron(1, cx) + aside;
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    choose("Collapse", cx);
    assert_eq!(rows(&view, cx).len(), 4);
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    choose("Copy Name", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("web"));
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    choose("Show web", cx);
    assert_eq!(view.read_with(cx, |view, cx| view.name(cx)), "web");
    // Work is on several machines.
    cx.simulate_keystrokes("0 home shift-f10");
    cx.run_until_parked();
    assert!(item("Copy Name", cx).is_some());
    assert!(item("Show web", cx).is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    // So several rows may be.
    cx.simulate_keystrokes("shift-end");
    cx.run_until_parked();
    let chosen = table(&view, cx).chosen;
    assert!(chosen.len() > 1);
    let at = chevron(chosen[0], cx) + aside;
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(table(&view, cx).chosen, chosen);
    assert!(item("Copy Name", cx).is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let at = chevron(1, cx) + aside;
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    let at = chevron(2, cx) + aside;
    cx.simulate_click(at, Modifiers::shift());
    cx.run_until_parked();
    assert_eq!(table(&view, cx).chosen, [1, 2]);
}

#[gpui::test]
fn the_toolbar_shows_all_hosts_once_there_are_any(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(1)));
    assert!(cx.debug_bounds("segment All Hosts").is_none());
    click_on("machines", cx);
    assert!(item("All Hosts", cx).is_none());
    cx.simulate_keystrokes("escape");
    let hosts = view.read_with(cx, |view, _| view.hosts.clone());
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap()
    });
    cx.run_until_parked();
    click_on("segment All Hosts", cx);
    assert_eq!(shown(&view, cx), View::AllHosts);
    click_on("machines", cx);
    assert!(item("Connect", cx).is_none(), "of which one");
    choose("This Computer", cx);
    assert_eq!(shown(&view, cx), View::Overview);
    click_on("machines", cx);
    choose("All Hosts", cx);
    assert_eq!(shown(&view, cx), View::AllHosts);
    assert_eq!(
        view.read_with(cx, |view, cx| view.shown(cx).all),
        Some((2, 1)),
        "the host cannot be reached"
    );
    // Hosts come and go while they are shown.
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("db")], cx).unwrap();
        hosts.remove("web", cx).unwrap();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("panel-db").is_some());
    assert!(cx.debug_bounds("panel-web").is_none());
}

#[gpui::test]
fn everything_shown_is_paused(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    let paused = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let monitors = view.machines.iter().map(|machine| &machine.monitor);
            let paused = monitors.map(|monitor| monitor.read(cx).paused());
            (view.paused(cx), paused.collect::<Vec<_>>())
        })
    };
    monitor("web", &view, cx).update(cx, |monitor, cx| monitor.toggle_pause(cx));
    assert!(!paused(cx).0, "some of them go on");
    cx.simulate_keystrokes("p");
    assert_eq!(paused(cx), (true, vec![true; 3]));
    cx.run_until_parked();
    cx.simulate_keystrokes("p");
    assert_eq!(paused(cx), (false, vec![false; 3]));
    cx.simulate_keystrokes("1 p");
    assert_eq!(paused(cx), (true, vec![true, false, false]));
}

#[gpui::test]
fn the_list_fits_narrow_windows(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    for width in [1400., 820., 640.] {
        cx.simulate_resize(size(px(width), px(700.)));
        cx.run_until_parked();
        let panel = cx.debug_bounds("panel-Processes").expect("the list");
        assert!(panel.right() <= px(width), "{width}");
        assert!(panel.size.height >= px(230.), "{width}");
        let details = cx.debug_bounds("panel-Details").expect("the details");
        assert!(details.right() <= px(width), "{width}");
    }
    assert_eq!(rows(&view, cx).len(), 2);
}

#[gpui::test]
fn rows_have_lines_where_there_is_room(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    let lines = ["fleet-line-Cpu-0", "fleet-line-Memory-0"];
    cx.simulate_resize(size(px(2000.), px(1200.)));
    cx.run_until_parked();
    for line in lines {
        assert!(cx.debug_bounds(line).is_some(), "{line}");
    }
    let first = table(&view, cx).rows[0].clone();
    assert!(first.own.iter().any(Option::is_some));
    cx.simulate_resize(size(px(900.), px(900.)));
    cx.run_until_parked();
    for line in lines {
        assert!(cx.debug_bounds(line).is_none(), "{line}");
    }
}

#[gpui::test]
fn a_past_that_is_looked_at_changes_no_line_of_all_hosts(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    let web = monitor("web", &view, cx);
    let key = table(&view, cx)
        .rows
        .iter()
        .find_map(|row| row.own.get(1)?.clone())
        .expect("a row of web");
    web.update(cx, |monitor, cx| {
        let mut next = machine(1);
        let began = next.t;
        let mut take = |seconds, monitor: &mut Monitor, cx: &mut Context<Monitor>| {
            next.t = began + Duration::from_secs(seconds);
            next.procs[0].cpu_pct = 100. + seconds as f32;
            monitor.push(next.clone(), cx);
        };
        take(60, monitor, cx);
        take(120, monitor, cx);
        monitor.look_at(began + Duration::from_secs(60), cx);
        assert!(monitor.look().is_some());
        take(240, monitor, cx);
        assert_ne!(monitor.recent(&key), monitor.recent_now(&key));
    });
}

#[gpui::test]
fn a_row_on_several_computers_opens_to_the_tree_of_each(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    let details = view.read_with(cx, |view, cx| view.fleet.read(cx).table().details.clone());
    assert_eq!(details.machines.len(), 2);
    for tile in ["details-CPU", "details-Memory"] {
        assert!(cx.debug_bounds(tile).is_some(), "{tile}");
    }
    let row = |cx: &mut VisualTestContext| cx.debug_bounds("column-tree-row-computer web");
    let computer = row(cx).expect("a computer");
    let own = format!(
        "column-tree-row-inside web {:?}",
        view.read_with(cx, |view, cx| {
            let monitor = &view
                .machines
                .iter()
                .find(|machine| machine.is("web"))
                .unwrap()
                .monitor;
            let monitor = monitor.read(cx);
            let snap = monitor.latest().unwrap();
            let key = &details.machines[1].row.key;
            let tiers = monitor.history.tiers();
            let forest = monitor.forests.get(snap);
            let tree = syswatch_core::procs::inside_of(
                snap,
                &forest,
                syswatch_core::order::Order::of(tiers),
                key,
            );
            tree[0].key.clone()
        })
    )
    .leak();
    assert!(cx.debug_bounds(own).is_none(), "closed at first");
    let chevron = cx
        .debug_bounds("column-tree-chevron-computer web")
        .expect("its chevron");
    cx.simulate_click(chevron.center(), Modifiers::none());
    cx.run_until_parked();
    let inner = cx.debug_bounds(own).expect("its own tree");
    assert!(inner.top() >= computer.bottom());
    // A branch of it closes.
    let chevron = own.replace("-row-", "-chevron-").leak();
    let rows = |cx: &mut VisualTestContext| {
        let tree = cx.debug_bounds(own);
        tree.is_some()
    };
    let at = cx.debug_bounds(chevron).expect("a branch").center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert!(rows(cx));
    let at = computer.center() - point(computer.size.width / 2. - px(70.), px(0.));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tip").is_some(), "what it uses there");
    assert!(cx.debug_bounds("tip-ended").is_none());
    // So do the rows of its tree, of that computer.
    let inner = cx.debug_bounds(own).unwrap();
    let at = inner.origin + point(px(90.), inner.size.height / 2.);
    cx.simulate_mouse_move(point(px(700.), px(20.)), None, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tip").is_some());
    assert!(cx.debug_bounds("tip-ended").is_none());
    let chevron = cx
        .debug_bounds("column-tree-chevron-computer web")
        .expect("its chevron");
    cx.simulate_click(chevron.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(!rows(cx));
    // It is closed again after another row was shown.
    cx.simulate_click(chevron.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(rows(cx));
    cx.simulate_keystrokes("down up");
    cx.run_until_parked();
    assert!(!rows(cx));
}

#[gpui::test]
fn questions_wait_for_a_press(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    lab.write("bin/syswatch", &helper());
    // It lets in only those who can be asked.
    lab.write(
        "login",
        r#"#!/bin/sh
test -n "$SSH_ASKPASS" || { echo 'Permission denied' >&2; exit 1; }
printf '%s\n' "$SYSWATCH_ASKPASS" >> "${0%/*}/askpass-sockets"
"#,
    );
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        hosts.ask_with(lab.path("askpass"));
        hosts
            .add(["web", "db"].map(Host::alias).to_vec(), cx)
            .unwrap();
    });
    cx.simulate_keystrokes("0");
    let denied = |name: &str, view: &Entity<MainWindow>, cx: &mut VisualTestContext| {
        let status = status(name, view, cx);
        matches!(status, Some(Status::Ended(reason)) if reason.contains("Permission denied"))
    };
    wait("refusals", cx, |cx| {
        denied("web", &view, cx) && denied("db", &view, cx)
    });
    assert_eq!(shown(&view, cx), View::AllHosts, "nothing is asked");
    click_on("tile-connect-web", cx);
    assert_eq!(shown(&view, cx), View::AllHosts, "the tile is not pressed");
    wait("connection", cx, |cx| {
        status("web", &view, cx) == Some(LIVE)
    });
    wait("sample", cx, |cx| table(&view, cx).rows[0].cpu.len() == 2);
    assert!(denied("db", &view, cx), "it was not pressed");
    // Showing one asks as well.
    cx.run_until_parked();
    click_on("panel-db", cx);
    wait("connection", cx, |cx| status("db", &view, cx) == Some(LIVE));
    for name in ["web", "db"] {
        monitor(name, &view, cx).update(cx, |monitor, cx| monitor.disconnect(cx));
    }
    let sockets = std::fs::read_to_string(lab.path("askpass-sockets")).unwrap();
    assert_eq!(sockets.lines().count(), 2);
    for socket in sockets.lines() {
        assert!(
            !std::path::Path::new(socket).exists(),
            "left socket {socket}"
        );
    }
}

#[gpui::test]
fn processes_of_several_hosts_are_ended_together(cx: &mut TestAppContext) {
    let (view, cx) = open_all(cx);
    cx.simulate_keystrokes("home shift-f10");
    cx.run_until_parked();
    kill("4 Processes", "Force Quit", cx);
    view.read_with(cx, |view, cx| {
        let Some(Dialog::End(ending, _)) = &view.dialog else {
            panic!("no question");
        };
        assert_eq!(ending.label, "owner/repo00");
        let on: Vec<_> = ending
            .on
            .iter()
            .map(|on| (on.name.clone(), on.targets.len()))
            .collect();
        assert_eq!(on, [("box".to_owned(), 2), ("web".to_owned(), 2)]);
        // Each on its own machine.
        let here = &view.machines[0].monitor;
        assert_eq!(&ending.on[0].monitor, here);
        assert_ne!(&ending.on[1].monitor, here);
        assert!(ending.on[1].monitor.read(cx).status().is_some());
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    // One that is gone meanwhile is left out.
    let subject = view.read_with(cx, |view, cx| {
        view.fleet.read(cx).table().subject.clone().unwrap()
    });
    let hosts = view.read_with(cx, |view, _| view.hosts.clone());
    hosts.update(cx, |hosts, cx| hosts.remove("web", cx).unwrap());
    cx.run_until_parked();
    view.update(cx, |view, cx| view.end_on(Signal::Kill, &subject, cx));
    view.read_with(cx, |view, _| {
        let Some(Dialog::End(ending, _)) = &view.dialog else {
            panic!("no question");
        };
        assert_eq!(ending.on.len(), 1);
    });
}
