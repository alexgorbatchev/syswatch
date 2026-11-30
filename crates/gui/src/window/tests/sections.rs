use gpui::Bounds;
use syswatch_core::collect::ProcessScope;

use super::*;

/// A busy repository, two idle ones, an idle folder and an idle daemon.
fn mixed() -> Snapshot {
    let mut snap = machine(3);
    snap.procs[0].cpu_pct = 640.;
    let idle = |pid, name: &str, folder: Option<&str>| ProcTick {
        project: None,
        cwd: folder.map(Into::into),
        ..process(pid, 1, name, "", 0.)
    };
    snap.procs.push(idle(900, "vim", Some("/notes")));
    snap.procs.push(ProcTick {
        scope: ProcessScope::System,
        ..idle(901, "sshd", None)
    });
    snap
}

fn line(row: usize, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(format!("section-{row}").leak())
}

fn title(row: usize, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(format!("section-title-{row}").leak())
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

#[gpui::test]
fn lines_divide_rows_that_rank_apart(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(mixed()));
    let titled = |title: &str| Some(title.to_owned());
    assert_eq!(
        sections(&view, cx),
        [
            titled("20–25% CPU"),
            titled("Under 5% CPU"),
            None,
            titled("Folders and apps"),
            titled("System"),
        ]
    );
    for row in [0, 1, 3, 4] {
        let between = middle(row, &view, cx) - ROW / 2.;
        let found = line(row, cx).expect("a line");
        assert_eq!(found.center().y, between, "row {row}");
        let title = title(row, cx).expect("its title");
        assert_eq!(title.center().y, between, "row {row}");
        assert!(title.left() > found.left() && title.right() < found.right());
    }
    assert!(line(2, cx).is_none() && title(2, cx).is_none());
    // Bands are divided from end to end, what a band holds less.
    let (band, kind, system) = (
        line(1, cx).unwrap(),
        line(3, cx).unwrap(),
        line(4, cx).unwrap(),
    );
    assert!(kind.left() > band.left());
    assert_eq!((system.left(), system.right()), (band.left(), band.right()));
    // Rows keep their distance.
    let rows: Vec<_> = (0..4).map(|row| middle(row, &view, cx)).collect();
    assert!(
        rows.windows(2).all(|two| two[1] - two[0] == ROW),
        "{rows:?}"
    );
}

#[gpui::test]
fn titles_end_where_names_do(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(mixed()));
    // The history has a column where there is room.
    for (width, history) in [(1400., px(160.)), (1000., px(0.)), (640., px(0.))] {
        cx.simulate_resize(size(px(width), px(940.)));
        cx.simulate_keystrokes("6");
        cx.run_until_parked();
        assert_eq!(shown(&view, cx), View::Processes);
        let (found, title) = (line(1, cx).unwrap(), title(1, cx).unwrap());
        let columns = px(84. + 84. + 72. + 100. + 24.) + history;
        assert_eq!(title.right(), found.right() - columns, "{width}");
        assert!(title.left() > found.left(), "{width}");
    }
}

#[gpui::test]
fn sections_move_with_their_rows(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(mixed()));
    // The first row is now under the second one's band.
    let mut calm = mixed();
    calm.procs[0].cpu_pct = 0.;
    monitor.update(cx, |monitor, cx| monitor.push(calm, cx));
    cx.run_until_parked();
    assert!(line(0, cx).is_some() && line(1, cx).is_none());
    // An open row's children are in its section.
    cx.simulate_keystrokes("home enter");
    cx.run_until_parked();
    assert_eq!(row_count(&view, cx), 6);
    assert!(line(1, cx).is_none() && line(4, cx).is_some());
}

#[gpui::test]
fn a_press_on_a_line_is_the_rows(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(mixed()));
    let title = title(3, cx).unwrap();
    for (y, row) in [(px(3.), 3), (px(-3.), 2)] {
        let at = point(title.center().x, title.center().y + y);
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(view.processes().read(cx).table().selected, Some(row));
        });
    }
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
    let found = line(1, cx).unwrap();
    assert!(title(1, cx).unwrap().right() < found.right() - px(200.));
}
