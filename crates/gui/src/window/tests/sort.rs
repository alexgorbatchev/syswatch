use syswatch_core::config::SettingsFile;
use syswatch_core::order::{HostSort, Sort};

use super::*;

/// Repositories that use the more of one thing the less they use of the other.
fn uneven() -> Snapshot {
    let mut snap = machine(3);
    for (at, process) in snap.procs.iter_mut().enumerate() {
        let repo = (at / 2) as u64;
        process.cpu_pct = 64. * (repo + 1) as f32;
        process.mem_rss = (9 - repo) * GIB / 8;
    }
    snap
}

fn names(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, cx| {
        let rows = &view.processes().read(cx).table().rows;
        rows.iter().map(|row| row.text()).collect()
    })
}

fn press(head: &'static str, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(head).expect(head).center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    // Clear of the list, which holds still under the pointer.
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
    cx.run_until_parked();
}

fn keep_in(file: &SettingsFile, view: &Entity<MainWindow>, cx: &mut VisualTestContext) {
    let preferences = view.read_with(cx, |view, _| view.preferences.clone());
    preferences.update(cx, |preferences, cx| {
        *preferences = Preferences::new(Some(file.clone()));
        cx.notify();
    });
    cx.run_until_parked();
}

const BY_CPU: [&str; 3] = ["owner/repo02", "owner/repo01", "owner/repo00"];
const BY_MEMORY: [&str; 3] = ["owner/repo00", "owner/repo01", "owner/repo02"];

#[gpui::test]
fn titles_sort_rows_and_bring_back_the_default_order(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(home.path().join("settings.json"));
    let (view, monitor, cx) = open(cx, Some(uneven()));
    keep_in(&file, &view, cx);
    let usual = names(&view, cx);
    let marked = |cx: &mut VisualTestContext| cx.debug_bounds("held-0").is_some();
    assert!(marked(cx), "in sections");
    let height = |head, cx: &mut VisualTestContext| cx.debug_bounds(head).unwrap().center().y;
    assert_eq!(
        height("head-Name", cx),
        height("head-CPU", cx),
        "on one line"
    );
    press("head-CPU", cx);
    assert_eq!(names(&view, cx), BY_CPU);
    assert!(!marked(cx));
    assert_eq!(file.load().unwrap().sort, Sort::Cpu);
    press("head-Memory", cx);
    assert_eq!(names(&view, cx), BY_MEMORY);
    assert_eq!(file.load().unwrap().sort, Sort::Memory);
    // Both ways back.
    press("head-Name", cx);
    assert_eq!((names(&view, cx), marked(cx)), (usual.clone(), true));
    press("head-Memory", cx);
    press("head-Memory", cx);
    assert_eq!((names(&view, cx), marked(cx)), (usual, true));
    assert_eq!(file.load().unwrap().sort, Sort::Tiers);
    // Every list of one machine, and the samples to come.
    press("head-CPU", cx);
    cx.simulate_keystrokes("6");
    cx.run_until_parked();
    assert_eq!(names(&view, cx), BY_CPU);
    let mut other = uneven();
    for process in &mut other.procs {
        process.cpu_pct = 900. - process.cpu_pct;
    }
    monitor.update(cx, |monitor, cx| monitor.push(other, cx));
    cx.run_until_parked();
    assert_eq!(names(&view, cx), BY_MEMORY, "turned around");
}

#[gpui::test]
fn rows_hold_still_under_the_pointer_while_sorted(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(uneven()));
    press("head-CPU", cx);
    let row = drawn("column-tree-row-", 1, "", &view, cx).expect("a row");
    cx.simulate_mouse_move(row.center(), None, Modifiers::none());
    cx.run_until_parked();
    let turned = || {
        let mut snap = uneven();
        for process in &mut snap.procs {
            process.cpu_pct = 900. - process.cpu_pct;
        }
        snap
    };
    monitor.update(cx, |monitor, cx| monitor.push(turned(), cx));
    cx.run_until_parked();
    assert_eq!(names(&view, cx), BY_CPU, "as they were");
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(names(&view, cx), BY_MEMORY);
    // A press moves them, and they hold still after it too.
    press("head-Name", cx);
    let at = cx.debug_bounds("head-CPU").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(names(&view, cx), BY_MEMORY);
    monitor.update(cx, |monitor, cx| monitor.push(uneven(), cx));
    cx.run_until_parked();
    assert_eq!(names(&view, cx), BY_MEMORY);
}

#[gpui::test]
fn rows_are_as_they_were_sorted_last(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(home.path().join("settings.json"));
    let settings = syswatch_core::config::Settings {
        sort: Sort::Cpu,
        all_hosts_sort: HostSort {
            by: Sort::Memory,
            host: None,
        },
        ..Default::default()
    };
    file.save(&settings).unwrap();
    cx.update(|cx| crate::init(cx).unwrap());
    let monitor = cx.new(|_| Monitor::default());
    monitor.update(cx, |monitor, cx| monitor.push(uneven(), cx));
    let hosts = cx.new(|_| no_hosts());
    let preferences = cx.new(|_| Preferences::new(Some(file.clone())));
    let (view, cx) =
        cx.add_window_view(|window, cx| MainWindow::new(monitor, hosts, preferences, window, cx));
    cx.simulate_resize(size(px(1400.), px(940.)));
    cx.run_until_parked();
    assert_eq!(names(&view, cx), BY_CPU);
    cx.simulate_keystrokes("0");
    cx.run_until_parked();
    let rows = view.read_with(cx, |view, cx| {
        let rows = &view.fleet.read(cx).table().rows;
        rows.iter().map(|row| row.text()).collect::<Vec<_>>()
    });
    assert_eq!(rows, BY_MEMORY);
}

#[gpui::test]
fn all_hosts_are_sorted_by_any_of_them(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(home.path().join("settings.json"));
    let (view, cx) = fleet::open_all(cx);
    keep_in(&file, &view, cx);
    let shares = |at: usize, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let rows = &view.fleet.read(cx).table().rows;
            let share = |row: &syswatch_core::fleet::Row| {
                row.cpu[at]
                    .as_ref()
                    .map(|share| share.cpu.unwrap().round() as i64)
            };
            rows.iter().map(share).collect::<Vec<_>>()
        })
    };
    let kept = |file: &SettingsFile| file.load().unwrap().all_hosts_sort;
    let usual = (shares(0, cx), shares(1, cx));
    assert!(cx.debug_bounds("held-0").is_some());
    for (at, head, host) in [(1, "head-host-web", "web"), (0, "head-host-", "")] {
        press(head, cx);
        let found = shares(at, cx);
        assert!(found.is_sorted_by(|a, b| a >= b), "{head}: {found:?}");
        assert!(cx.debug_bounds("held-0").is_none());
        let sort = HostSort {
            by: Sort::Cpu,
            host: Some(host.into()),
        };
        assert_eq!(kept(&file), sort);
    }
    press("head-Memory", cx);
    assert_eq!(kept(&file).by, Sort::Memory);
    press("head-Name", cx);
    assert_eq!((shares(0, cx), shares(1, cx)), usual);
    assert_eq!(kept(&file), HostSort::default());
    press("head-host-web", cx);
    press("head-host-web", cx);
    assert_eq!(kept(&file), HostSort::default(), "as another press does");
    // Where hosts have no columns of their own.
    press("head-host-web", cx);
    cx.simulate_resize(size(px(620.), px(900.)));
    cx.run_until_parked();
    press("head-Busiest CPU", cx);
    assert_eq!(
        kept(&file),
        HostSort::default(),
        "it is sorted by it already"
    );
    press("head-Busiest CPU", cx);
    let busiest = HostSort {
        by: Sort::Cpu,
        host: None,
    };
    assert_eq!(kept(&file), busiest);
}
