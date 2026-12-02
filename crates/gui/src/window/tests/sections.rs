use std::time::Duration;

use gpui::{size, Bounds};
use syswatch_core::collect::ProcessScope;

use super::*;
use crate::window::head::ColumnRules;

#[test]
fn column_rules_continue_across_the_section_height() {
    // Name fills the remaining width. The count and charts have no borders.
    let widths = [
        (84., false),
        (59., true),
        (71., true),
        (116., false),
        (103., true),
    ];
    let rules = ColumnRules::new(widths.into_iter().map(|(width, rule)| (px(width), rule)));
    // The rule positions use the actual right edge. Both inline and pinned
    // headers meet the adjoining row even as their heights and widths differ.
    for (right, height) in [(900., ROW), (700., px(20.))] {
        let bounds = Bounds::new(point(px(250.), px(100.)), size(px(right - 250.), height));
        let strokes: Vec<_> = rules.strokes(bounds, 1.).collect();
        let offsets = [98., 285., 344.];
        assert_eq!(strokes.len(), offsets.len());
        for (stroke, offset) in strokes.into_iter().zip(offsets) {
            assert_eq!(
                stroke,
                Bounds::new(point(px(right - offset), px(100.)), size(px(1.), height))
            );
        }
    }
}

/// A busy repository, two idle ones, an idle folder and an idle daemon.
fn mixed() -> Snapshot {
    let mut snap = machine(3);
    snap.procs[0].cpu_pct = 640.;
    let idle = |pid, name: &str, folder: Option<&str>| ProcTick {
        project: None,
        cwd: folder.map(Into::into),
        ..process(pid, 1, name, "", 0.)
    };
    // It has as much memory as one of the repositories.
    snap.procs.push(ProcTick {
        mem_rss: 4 * GIB,
        ..idle(900, "vim", Some("/notes"))
    });
    snap.procs.push(ProcTick {
        scope: ProcessScope::System,
        ..idle(901, "sshd", None)
    });
    snap
}

/// A section's header among the rows, or the one held over them.
fn line(row: usize, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(format!("section-{row}").leak())
        .or_else(|| cx.debug_bounds(format!("held-{row}").leak()))
}

fn title(row: usize, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(format!("section-title-{row}").leak())
        .or_else(|| cx.debug_bounds(format!("held-title-{row}").leak()))
}

/// The middle of each top-level row, from its chevron.
fn middle(row: usize, view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Pixels {
    let chevron = drawn("column-tree-chevron-", row, "", view, cx).expect("a drawn row");
    chevron.center().y
}

fn sections(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Vec<Option<String>> {
    view.read_with(cx, |view, cx| {
        let table = view.processes().read(cx).table();
        let title = |section: &syswatch_core::procs::Section| section.title.clone();
        let rows = table.rows.iter();
        rows.map(|row| row.section.as_ref().map(title)).collect()
    })
}

/// Look at a machine so many times, each time with a little more memory in use.
fn push_looks(
    monitor: &Entity<Monitor>,
    mut snap: Snapshot,
    looks: u64,
    cx: &mut VisualTestContext,
) {
    for _ in 0..looks {
        snap.procs[0].mem_rss += 1;
        monitor.update(cx, |monitor, cx| monitor.push(snap.clone(), cx));
    }
    cx.run_until_parked();
}

fn names(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, cx| {
        let table = view.processes().read(cx).table();
        table.rows.iter().map(|row| row.text()).collect()
    })
}

fn toggle_system(cx: &mut VisualTestContext) {
    let button = cx.debug_bounds("process-system-toggle").unwrap().center();
    cx.simulate_click(button, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn system_processes_are_hidden_unless_shown_with_the_header_button(cx: &mut TestAppContext) {
    let mut snap = mixed();
    snap.procs[1].scope = ProcessScope::System;
    let (view, _, cx) = open(cx, Some(snap));
    let counts = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let table = view.processes().read(cx).table();
            (table.groups, table.pids, table.of)
        })
    };
    assert_eq!(counts(cx), (4, 6, None));
    let chosen = selected(&view, cx);
    toggle_system(cx);
    assert_eq!(counts(cx), (5, 8, None));
    assert_eq!(selected(&view, cx), chosen);
    assert!(names(&view, cx).iter().any(|row| row == "sshd [system]"));
    cx.simulate_keystrokes("/");
    cx.simulate_input("system");
    cx.run_until_parked();
    assert_eq!(names(&view, cx).len(), 2);
    toggle_system(cx);
    assert!(names(&view, cx).is_empty());
    assert!(counts(cx).2.is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(selected(&view, cx), chosen);
    assert_eq!(counts(cx), (4, 6, None));
}

#[gpui::test]
fn rows_hold_still_while_they_are_pointed_at(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(mixed()));
    let first = names(&view, cx);
    point_at(0, &view, cx);
    // The second row takes most of the machine from now on.
    let mut busy = mixed();
    busy.procs[0].cpu_pct = 0.;
    busy.procs[1].cpu_pct = 0.;
    let second = first[2].clone();
    let of = |process: &ProcTick| {
        let project = process.project.as_ref();
        project.is_some_and(|project| project.repo == second)
    };
    for process in busy.procs.iter_mut().filter(|process| of(process)) {
        process.cpu_pct = 1600.;
    }
    push_looks(&monitor, busy.clone(), 30, cx);
    assert_eq!(names(&view, cx), first, "nothing moves under the pointer");
    let cpu = view.read_with(cx, |view, cx| {
        let row = &view.processes().read(cx).table().rows[2];
        row.cpu.text.clone()
    });
    assert_ne!(cpu, "0%", "values are those of now");
    // It moves once the pointer is elsewhere.
    cx.simulate_mouse_move(point(px(600.), px(10.)), None, Modifiers::none());
    pass(20, cx);
    assert_eq!(names(&view, cx)[0], second);
    // A menu holds rows too, wherever the pointer is.
    cx.simulate_keystrokes("home");
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    push_looks(&monitor, mixed(), 60, cx);
    assert_eq!(names(&view, cx)[0], second);
    cx.simulate_keystrokes("escape");
    pass(20, cx);
    assert_eq!(names(&view, cx), first);
}

#[gpui::test]
fn the_past_ranks_by_what_was_used_then(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(mixed()));
    let first = names(&view, cx);
    let began = mixed().t;
    for look in 1..80 {
        let mut snap = mixed();
        snap.t = began + Duration::from_secs(5 * look);
        snap.procs[1].mem_rss += look;
        if look > 20 {
            snap.procs[0].cpu_pct = 0.;
            snap.procs[2].cpu_pct = 1600.;
        }
        monitor.update(cx, |monitor, cx| monitor.push(snap, cx));
    }
    cx.run_until_parked();
    let last = names(&view, cx);
    assert_ne!(last, first);
    // Pointed at or not.
    point_at(0, &view, cx);
    monitor.update(cx, |monitor, cx| {
        monitor.look_at(began + Duration::from_secs(100), cx);
    });
    cx.run_until_parked();
    assert_eq!(names(&view, cx), first);
    monitor.update(cx, |monitor, cx| monitor.look_at_now(cx));
    cx.simulate_mouse_move(point(px(600.), px(10.)), None, Modifiers::none());
    pass(20, cx);
    assert_eq!(names(&view, cx), last);
}

#[gpui::test]
fn lines_divide_rows_that_rank_apart(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(mixed()));
    toggle_system(cx);
    let titled = |title: &str| Some(title.to_owned());
    assert_eq!(
        sections(&view, cx),
        [
            titled("Busy"),
            titled("Light"),
            None,
            titled("Folders and apps"),
            titled("System"),
        ]
    );
    for row in [0, 1, 3, 4] {
        let found = line(row, cx).expect("a header");
        let over = middle(row, &view, cx) - ROW / 2.;
        assert_eq!(found.bottom(), over, "row {row}");
        let title = title(row, cx).expect("its title");
        assert!(
            (title.center().y - found.center().y).abs() < px(1.),
            "in its middle"
        );
        // The first has no space over it, the others have as much as under them.
        let height = if row == 0 { px(20.) } else { ROW };
        assert_eq!(found.size.height, height, "row {row}");
    }
    assert!(line(2, cx).is_none() && title(2, cx).is_none());
    assert!(
        cx.debug_bounds("section-0").is_none(),
        "the first one is held"
    );
    let rows: Vec<_> = (0..5).map(|row| middle(row, &view, cx)).collect();
    let apart: Vec<_> = rows.windows(2).map(|two| two[1] - two[0]).collect();
    assert_eq!(apart, [ROW * 2., ROW, ROW * 2., ROW * 2.]);
}

#[gpui::test]
fn the_header_scrolled_to_is_held_over_the_rows(cx: &mut TestAppContext) {
    let mut snap = machine(60);
    for process in &mut snap.procs[..20] {
        process.cpu_pct = 320.;
    }
    let (view, _, cx) = open(cx, Some(snap));
    cx.simulate_keystrokes("6");
    cx.run_until_parked();
    let held = |cx: &mut VisualTestContext| {
        let of = |row: usize, cx: &mut VisualTestContext| {
            cx.debug_bounds(format!("held-{row}").leak())
                .map(|held| held.top())
        };
        (of(0, cx), of(10, cx))
    };
    let (first, second) = held(cx);
    assert!(first.is_some() && second.is_none());
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    let (gone, second) = held(cx);
    assert_eq!((gone, second), (None, first), "in the same place");
    // The last row is in view, past the headers.
    assert_eq!(selected(&view, cx), "owner/repo59");
    let last = drawn("column-tree-row-", 59, "", &view, cx).expect("the last row");
    let panel = cx.debug_bounds("panel-Processes").unwrap();
    assert!(last.bottom() <= panel.bottom(), "{last:?} {panel:?}");
}

#[gpui::test]
fn titles_are_over_the_names_after_a_bit_of_line(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(mixed()));
    for width in [1400., 1050., 640.] {
        cx.simulate_resize(size(px(width), px(940.)));
        cx.simulate_keystrokes("6");
        cx.run_until_parked();
        assert_eq!(shown(&view, cx), View::Processes);
        let chevron = drawn("column-tree-chevron-", 1, "", &view, cx).unwrap();
        let (found, title) = (line(1, cx).unwrap(), title(1, cx).unwrap());
        assert!(title.left() > found.left() + px(10.), "{width}");
        assert!((title.left() - chevron.right()).abs() < px(8.), "{width}");
        assert!(title.right() < found.left() + px(200.), "{width}");
    }
}

fn tinted(cx: &mut VisualTestContext) -> Vec<usize> {
    let mut drawn = |row: &usize| {
        let tint = format!("section-tint-{row}").leak();
        cx.debug_bounds(tint).is_some()
    };
    (0..6).filter(|row| drawn(row)).collect()
}

fn point_at(row: usize, view: &Entity<MainWindow>, cx: &mut VisualTestContext) {
    let chevron = drawn("column-tree-chevron-", row, "", view, cx).expect("a drawn row");
    cx.simulate_mouse_move(chevron.center(), None, Modifiers::none());
    pass(20, cx);
}

/// Let time pass, and draw what it is like then.
fn pass(millis: u64, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(millis));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

#[gpui::test]
fn the_section_under_the_pointer_lights_up(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(mixed()));
    toggle_system(cx);
    assert!(tinted(cx).is_empty());
    point_at(2, &view, cx);
    assert_eq!(tinted(cx), [1, 2], "every row of it");
    point_at(1, &view, cx);
    assert_eq!(tinted(cx), [1, 2]);
    let first = cx.debug_bounds("section-tint-1").unwrap();
    assert!(
        first.top() >= line(1, cx).unwrap().bottom(),
        "not its header"
    );
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(15));
        let frames = cx.update(|window, cx| window.simulate_next_frame(cx));
        assert!(frames > 0, "it is drawn until it is lit");
        cx.run_until_parked();
    }
    pass(250, cx);
    point_at(4, &view, cx);
    assert_eq!(tinted(cx), [1, 2, 4], "one fades as the other lights up");
    pass(250, cx);
    assert_eq!(tinted(cx), [4], "the one it left has faded");
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let frames = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "and nothing is drawn for it any more");
}

#[gpui::test]
fn sections_move_with_their_rows(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(mixed()));
    toggle_system(cx);
    // The first row is in the second one's tier after a minute.
    let mut calm = mixed();
    calm.procs[0].cpu_pct = 0.;
    push_looks(&monitor, calm, 2, cx);
    assert!(line(1, cx).is_some(), "not at once");
    let mut calm = mixed();
    calm.procs[0].cpu_pct = 0.;
    push_looks(&monitor, calm, 30, cx);
    assert!(line(0, cx).is_some() && line(1, cx).is_none());
    // An open row's children are in its section.
    cx.simulate_keystrokes("home enter");
    cx.run_until_parked();
    assert_eq!(row_count(&view, cx), 6);
    assert!(line(1, cx).is_none() && line(4, cx).is_some());
}

#[gpui::test]
fn a_header_is_no_row(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(mixed()));
    cx.simulate_keystrokes("down");
    for row in [0, 3] {
        let title = title(row, cx).unwrap().center();
        cx.simulate_click(title, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(view.processes().read(cx).table().selected, Some(1));
        });
    }
    // It lights its section up.
    let title = title(3, cx).unwrap().center();
    cx.simulate_mouse_move(title, None, Modifiers::none());
    pass(20, cx);
    assert_eq!(tinted(cx), [3]);
    let row = point(title.x, middle(3, &view, cx));
    cx.simulate_mouse_move(row, None, Modifiers::none());
    pass(300, cx);
    assert_eq!(tinted(cx), [3], "and so does the row under it");
}

#[gpui::test]
fn all_hosts_have_sections_too(cx: &mut TestAppContext) {
    let hosts = cx.new(|_| no_hosts());
    let (view, cx) = open_with(cx, Some(mixed()), hosts.clone());
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap();
    });
    cx.simulate_keystrokes("0");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), View::AllHosts);
    for row in [0, 1, 3, 4] {
        assert!(line(row, cx).is_some() && title(row, cx).is_some(), "{row}");
    }
    assert!(line(2, cx).is_none());
    let middle = line(3, cx).unwrap().center() + point(px(0.), ROW);
    cx.simulate_mouse_move(middle, None, Modifiers::none());
    pass(20, cx);
    assert_eq!(tinted(cx), [3]);
    // They hold still as well.
    let names = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let rows = &view.fleet.read(cx).table().rows;
            rows.iter().map(|row| row.text()).collect::<Vec<_>>()
        })
    };
    let first = names(cx);
    let monitor = view.read_with(cx, |view, _| view.machines[0].monitor.clone());
    let mut busy = mixed();
    busy.procs[0].cpu_pct = 0.;
    for process in busy.procs.iter_mut().filter(|process| process.pid == 900) {
        process.cpu_pct = 1600.;
    }
    push_looks(&monitor, busy, 30, cx);
    pass(1_500, cx);
    assert_eq!(names(cx), first);
    cx.simulate_mouse_move(point(px(600.), px(10.)), None, Modifiers::none());
    pass(20, cx);
    assert_eq!(names(cx)[0], "/notes");
}
