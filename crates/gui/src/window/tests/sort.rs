use std::time::Duration;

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

/// The same, where those that use more memory are older.
fn uneven_ages() -> Snapshot {
    let mut snap = uneven();
    snap.t = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000);
    for (at, process) in snap.procs.iter_mut().enumerate() {
        let repo = (at / 2) as u64;
        process.start_time = Some(snap.t - Duration::from_secs(90_000 / (repo + 1)));
    }
    snap
}

const BY_CPU: [&str; 3] = ["owner/repo02", "owner/repo01", "owner/repo00"];
const BY_MEMORY: [&str; 3] = ["owner/repo00", "owner/repo01", "owner/repo02"];

fn right_aligned(rule: &'static str, value: &'static str, cx: &mut VisualTestContext) {
    let rule = cx.debug_bounds(rule).expect(rule);
    let readout = cx.debug_bounds(value).expect(value);
    assert_eq!(readout.right(), rule.right(), "{value} right edge");
    assert!(readout.left() >= rule.left() + px(5.), "{value} fits");
}

#[gpui::test]
fn charted_readouts_are_right_aligned(cx: &mut TestAppContext) {
    let mut snap = machine(1);
    snap.procs.truncate(1);
    snap.procs[0].cpu_pct = 3200.;
    // This rounds to "1024.0 GB", a nine-character reading.
    snap.procs[0].mem_rss = 1024 * GIB - 1;
    snap.procs[0].net_rx_rate = Some(1_500_000.);
    snap.procs[0].io_write_rate = 2_400_000.;
    let (_, _, cx) = open(cx, Some(snap));
    right_aligned("process-rule-Cpu-0", "process-value-Cpu-0", cx);
    right_aligned("process-rule-Memory-0", "process-value-Memory-0", cx);
    right_aligned("process-rule-Network-0", "process-value-Network-0", cx);
    right_aligned("process-rule-Disk-0", "process-value-Disk-0", cx);
    let memory = cx.debug_bounds("process-rule-Memory-0").unwrap();
    assert_eq!(memory.size.width, px(76.));
}

#[gpui::test]
fn every_process_column_has_information_that_leaves_sorting_alone(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(uneven()));
    let usual = names(&view, cx);
    let column = |id, cx: &mut VisualTestContext| cx.debug_bounds(id).expect(id);
    let cpu_from_age = |cx: &mut VisualTestContext| {
        column("head-info-CPU", cx).right() - column("head-info-Age", cx).right()
    };
    assert!(cpu_from_age(cx) > px(110.), "CPU heads the chart");
    let panel = column("panel-Processes", cx);
    let disk = column("head-info-Disk", cx);
    assert!(
        panel.right() - disk.right() < px(48.),
        "Disk heads the rightmost chart"
    );
    assert!(column("head-info-Memory", cx).right() < column("head-info-Network", cx).left());
    assert!(column("head-info-Network", cx).right() < disk.left());
    for id in [
        "head-info-Name",
        "head-info-# procs",
        "head-info-Age",
        "head-info-CPU",
        "head-info-Memory",
        "head-info-Network",
        "head-info-Disk",
    ] {
        let info = cx.debug_bounds(id).expect(id);
        cx.simulate_click(info.center(), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(names(&view, cx), usual);
    }
    press("head-CPU", cx);
    assert_eq!(names(&view, cx), BY_CPU);
    cx.simulate_resize(size(px(620.), px(900.)));
    cx.run_until_parked();
    assert!(
        cpu_from_age(cx) < px(100.),
        "CPU heads the value without a chart"
    );
    assert!(column("head-info-CPU", cx).right() < column("head-info-Memory", cx).left());
}

#[gpui::test]
fn all_hosts_explain_their_cpu_columns_at_both_widths(cx: &mut TestAppContext) {
    let (_, cx) = fleet::open_all(cx);
    let column = |id, cx: &mut VisualTestContext| cx.debug_bounds(id).expect(id);
    let name = column("head-info-Name", cx);
    let count = column("head-info-# procs", cx);
    let age = column("head-info-Age", cx);
    let host = column("head-info-host-web", cx);
    assert!(name.right() < count.left());
    assert!(count.right() < age.left());
    assert!(age.right() < host.left());
    let memory = column("head-info-Memory", cx);
    assert!(host.right() < memory.left());
    let chart = column("fleet-line-Memory-0", cx);
    assert_eq!(chart.right() - memory.right(), px(6.));
    right_aligned("fleet-rule-Cpu(0)-0", "fleet-value-Cpu(0)-0", cx);
    right_aligned("fleet-rule-Memory-0", "fleet-value-Memory-0", cx);
    cx.simulate_resize(size(px(620.), px(900.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("head-info-host-web").is_none());
    assert!(column("head-info-Busiest CPU", cx).right() < column("head-info-Memory", cx).left());
}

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
fn the_oldest_rows_come_first_by_age(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(home.path().join("settings.json"));
    let (view, _, cx) = open(cx, Some(uneven_ages()));
    keep_in(&file, &view, cx);
    press("head-CPU", cx);
    press("head-Age", cx);
    assert_eq!(names(&view, cx), BY_MEMORY);
    assert_eq!(file.load().unwrap().sort, Sort::Age);
    press("head-Age", cx);
    assert_eq!(file.load().unwrap().sort, Sort::Tiers);
    cx.simulate_keystrokes("0");
    cx.run_until_parked();
    press("head-Age", cx);
    let rows = view.read_with(cx, |view, cx| {
        let rows = &view.fleet.read(cx).table().rows;
        rows.iter().map(|row| row.text()).collect::<Vec<_>>()
    });
    assert_eq!(rows, BY_MEMORY);
    assert_eq!(file.load().unwrap().all_hosts_sort.by, Sort::Age);
}

#[gpui::test]
fn rows_in_the_details_tell_their_age_where_names_have_room(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(home.path().join("settings.json"));
    let (view, _, cx) = open(cx, Some(uneven_ages()));
    keep_in(&file, &view, cx);
    let width = |width: f32, cx: &mut VisualTestContext| {
        let preferences = view.read_with(cx, |view, _| view.preferences.clone());
        preferences.update(cx, |preferences, cx| {
            preferences.set_details_width(px(width), cx);
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    };
    assert!(cx.debug_bounds("inside-age-0").is_some(), "at first");
    width(320., cx);
    assert!(cx.debug_bounds("inside-age-0").is_none(), "too narrow");
    width(500., cx);
    assert!(cx.debug_bounds("inside-age-0").is_some());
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

#[gpui::test]
fn network_and_disk_columns_sort_and_hide_on_narrow_windows(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(home.path().join("settings.json"));
    let mut snap = uneven();
    // procs[0..2] = repo00, procs[2..4] = repo01, procs[4..6] = repo02.
    snap.procs[0].net_rx_rate = Some(10_000.0);
    snap.procs[2].net_rx_rate = Some(500_000.0);
    snap.procs[2].net_tx_rate = Some(100_000.0);
    snap.procs[4].net_rx_rate = Some(100_000.0);
    snap.procs[0].io_write_rate = 900_000.0;
    snap.procs[2].io_read_rate = 50_000.0;
    snap.procs[4].io_read_rate = 200_000.0;

    let (view, monitor, cx) = open(cx, Some(snap.clone()));
    keep_in(&file, &view, cx);
    // Push a second sample so bandwidth history lines have two points to draw.
    snap.t += std::time::Duration::from_secs(15);
    monitor.update(cx, |monitor, cx| monitor.push(snap, cx));
    cx.run_until_parked();

    assert!(cx.debug_bounds("head-Network").is_some());
    assert!(cx.debug_bounds("head-Disk").is_some());

    press("head-Network", cx);
    assert_eq!(file.load().unwrap().sort, Sort::Network);
    assert_eq!(
        names(&view, cx),
        ["owner/repo01", "owner/repo02", "owner/repo00"]
    );

    press("head-Disk", cx);
    assert_eq!(file.load().unwrap().sort, Sort::Disk);
    assert_eq!(
        names(&view, cx),
        ["owner/repo00", "owner/repo02", "owner/repo01"]
    );

    press("head-Disk", cx);
    assert_eq!(file.load().unwrap().sort, Sort::Tiers);

    // Narrow below ROOM_FOR_IO hides Network and Disk readouts cleanly.
    cx.simulate_resize(size(px(640.), px(900.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("head-Network").is_none());
    assert!(cx.debug_bounds("head-Disk").is_none());
}
