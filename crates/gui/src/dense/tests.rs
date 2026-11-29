use gpui::{point, px, size, Modifiers, TestAppContext, VisualTestContext};
use syswatch_core::collect::{
    DiskUsageTick, FanTick, InterfaceTick, MemPressureLevel, PressureTick, ProcTick,
    ProjectIdentity, Snapshot, ThermalZone,
};
use syswatch_core::process_tree::Step;

use super::*;

const GIB: u64 = 1024 * 1024 * 1024;

fn process(pid: u32, ppid: u32, name: &str, repo: &str, cpu: f32) -> ProcTick {
    ProcTick {
        pid,
        ppid,
        name: name.into(),
        exe: Some(format!("/usr/bin/{name}")),
        cwd: Some(format!("/work/{repo}")),
        project: Some(ProjectIdentity {
            host: "github.com".into(),
            repo: format!("owner/{repo}"),
            checkout: format!("/work/{repo}"),
        }),
        cpu_pct: cpu,
        mem_rss: 2 * GIB,
        state: 'S',
        ..Default::default()
    }
}

/// A machine with every reading present.
fn machine(repos: u32) -> Snapshot {
    let mut snap = Snapshot::default();
    snap.host.hostname = "box".into();
    snap.cpu.usage_pct = 43.7;
    snap.cpu.per_core = vec![50.0; 32];
    snap.mem.total_bytes = 124 * GIB;
    snap.mem.used_bytes = 34 * GIB;
    snap.mem.pressure_level = Some(MemPressureLevel::Warning);
    snap.pressure = Some(PressureTick {
        cpu_some: 12.0,
        ..Default::default()
    });
    snap.power.thermal_zones = vec![ThermalZone {
        name: "cpu".into(),
        temp_c: 91.0,
    }];
    snap.power.fans = vec![FanTick {
        rpm: 900,
        ..Default::default()
    }];
    snap.power.system_power_w = Some(80.0);
    snap.power.thermal_throttle_pct = Some(80);
    snap.net = vec![InterfaceTick {
        name: "lan0".into(),
        is_up: true,
        rx_rate: 900.0,
        ..Default::default()
    }];
    snap.disk_io.write_rate = 900.0;
    snap.disks = (0..8)
        .map(|index| DiskUsageTick {
            mount_point: format!("/mnt/storage/volume{index}"),
            device: "nvme0".into(),
            total_bytes: 100 * GIB,
            used_bytes: 80 * GIB,
            usage_pct: 80.0,
            ..Default::default()
        })
        .collect();
    snap.procs = (0..repos)
        .flat_map(|index| {
            let repo = format!("repo{index:02}");
            let pid = 100 + index * 2;
            [
                process(pid, 1, "zed", &repo, 0.0),
                process(pid + 1, pid, "helper", &repo, 0.0),
            ]
        })
        .collect();
    snap
}

fn open(
    cx: &mut TestAppContext,
    snapshot: Option<Snapshot>,
) -> (Entity<DenseView>, Entity<Monitor>, &mut VisualTestContext) {
    cx.update(|cx| crate::init(cx).unwrap());
    let monitor = cx.new(|_| Monitor::default());
    if let Some(snapshot) = snapshot {
        monitor.update(cx, |monitor, cx| monitor.push(snapshot, cx));
    }
    let root = monitor.clone();
    let (view, cx) = cx.add_window_view(|window, cx| DenseView::new(root, window, cx));
    cx.simulate_resize(size(px(1400.), px(940.)));
    cx.run_until_parked();
    (view, monitor, cx)
}

fn selected(view: &Entity<DenseView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| {
        let table = view.processes().read(cx).table();
        table.rows[table.selected.expect("a selection")].text()
    })
}

fn row_count(view: &Entity<DenseView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| view.processes().read(cx).table().rows.len())
}

fn zoom(view: &Entity<DenseView>, cx: &mut VisualTestContext) -> Option<PanelId> {
    view.read_with(cx, |view, _| view.zoom())
}

#[gpui::test]
fn it_waits_for_the_first_sample_then_lists_projects(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, None);
    assert_eq!(row_count(&view, cx), 0);
    cx.simulate_keystrokes("down enter pagedown");
    monitor.update(cx, |monitor, cx| monitor.push(machine(3), cx));
    cx.run_until_parked();
    assert_eq!(row_count(&view, cx), 3);
    assert_eq!(selected(&view, cx), "owner/repo00");
}

#[gpui::test]
fn keys_move_and_expand_the_selection(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(40)));
    cx.simulate_keystrokes("down j");
    assert_eq!(selected(&view, cx), "owner/repo02");
    cx.simulate_keystrokes("k enter");
    assert_eq!(row_count(&view, cx), 41);
    cx.simulate_keystrokes("right");
    assert_eq!(row_count(&view, cx), 41, "already open");
    cx.simulate_keystrokes("down right down right down");
    assert_eq!(selected(&view, cx), "helper", "siblings rank by name");
    cx.simulate_keystrokes("up up up left");
    assert_eq!(row_count(&view, cx), 40);
    cx.simulate_keystrokes("left");
    assert_eq!(row_count(&view, cx), 40, "already closed");
    cx.simulate_keystrokes("end");
    assert_eq!(selected(&view, cx), "owner/repo39");
    cx.simulate_keystrokes("pageup");
    let paged = selected(&view, cx);
    assert!(
        paged.as_str() < "owner/repo35" && paged.as_str() > "owner/repo20",
        "{paged}"
    );
    cx.simulate_keystrokes("home pagedown");
    let paged = selected(&view, cx);
    assert!(paged.as_str() > "owner/repo05", "{paged}");
}

#[gpui::test]
fn selection_follows_its_row_between_samples(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(machine(5)));
    cx.simulate_keystrokes("down down");
    let mut busier = machine(5);
    busier.procs[8].cpu_pct = 3000.0;
    monitor.update(cx, |monitor, cx| monitor.push(busier, cx));
    cx.run_until_parked();
    assert_eq!(selected(&view, cx), "owner/repo02");
    view.read_with(cx, |view, cx| {
        let table = view.processes().read(cx).table();
        assert_eq!(table.rows[0].text(), "owner/repo04");
        assert_eq!(table.selected, Some(3));
    });
}

#[gpui::test]
fn every_panel_zooms_and_comes_back(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    for panel in PanelId::ALL {
        let key = panel.digit().to_string();
        cx.simulate_keystrokes(&key);
        assert_eq!(zoom(&view, cx), Some(panel));
        cx.simulate_keystrokes(&key);
        assert_eq!(zoom(&view, cx), None);
    }
    cx.simulate_keystrokes("2 escape");
    assert_eq!(zoom(&view, cx), None);
}

#[gpui::test]
fn clicking_a_panel_number_zooms_it(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    let metrics = cx.update(|window, _| Metrics::measure(window));
    // The number sits at the top left of each panel's border.
    let x = metrics.cells(4);
    cx.simulate_click(
        point(x, metrics.cell + metrics.line / 2.),
        Modifiers::none(),
    );
    assert_eq!(zoom(&view, cx), Some(PanelId::Cpu));
    cx.simulate_keystrokes("escape");
    let procs = metrics.cell + metrics.lines(32) + metrics.line / 2.;
    cx.simulate_click(point(x, procs), Modifiers::none());
    assert_eq!(zoom(&view, cx), Some(PanelId::Procs));
}

fn double_click(position: gpui::Point<Pixels>, cx: &mut VisualTestContext) {
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position,
            button: gpui::MouseButton::Left,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position,
            button: gpui::MouseButton::Left,
            click_count,
            ..Default::default()
        });
    }
}

#[gpui::test]
fn clicking_selects_a_row_and_double_clicking_opens_it(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    let metrics = cx.update(|window, _| Metrics::measure(window));
    let third = point(
        metrics.cells(20),
        metrics.cell + metrics.lines(32 + 1 + 3 + 2) + metrics.line / 2.,
    );
    cx.simulate_click(third, Modifiers::none());
    assert_eq!(selected(&view, cx), "owner/repo02");
    assert_eq!(row_count(&view, cx), 4);
    double_click(third, cx);
    assert_eq!(row_count(&view, cx), 5);
    assert!(
        drawn("column-tree-guide-", 3, "-0", &view, cx).is_some(),
        "the tree opened it too"
    );
}

/// Where Ely drew something for a row, by its debug selector.
fn drawn(
    prefix: &str,
    row: usize,
    suffix: &str,
    view: &Entity<DenseView>,
    cx: &mut VisualTestContext,
) -> Option<gpui::Bounds<Pixels>> {
    let key = view.read_with(cx, |view, cx| {
        format!("{:?}", view.processes().read(cx).table().rows[row].key)
    });
    cx.debug_bounds(format!("{prefix}{key}{suffix}").leak())
}

/// The top of the first process row.
fn list_top(metrics: &Metrics) -> Pixels {
    metrics.cell.round() + metrics.lines(32 + 1 + 3)
}

#[gpui::test]
fn the_tree_and_the_columns_share_rows(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    let metrics = cx.update(|window, _| Metrics::measure(window));
    cx.simulate_keystrokes("down enter down enter");
    for row in 0..6 {
        let chevron = drawn("column-tree-chevron-", row, "", &view, cx).expect("a drawn row");
        let middle = list_top(&metrics) + metrics.lines(row) + metrics.line / 2.;
        assert!(
            (chevron.center().y - middle).abs() < px(1.5),
            "row {row}: {chevron:?}, not {middle:?}"
        );
    }
    // Every ancestor draws a guide through the rows under it.
    assert!(drawn("column-tree-guide-", 3, "-1", &view, cx).is_some());
    assert!(drawn("column-tree-guide-", 4, "-0", &view, cx).is_none());
}

#[gpui::test]
fn clicking_a_chevron_opens_and_closes_its_row(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    let click = |row: usize, cx: &mut VisualTestContext| {
        let chevron = drawn("column-tree-chevron-", row, "", &view, cx).expect("a drawn row");
        cx.simulate_click(chevron.center(), Modifiers::none());
    };
    click(2, cx);
    assert_eq!(row_count(&view, cx), 5);
    assert_eq!(selected(&view, cx), "owner/repo02");
    assert!(drawn("column-tree-guide-", 3, "-0", &view, cx).is_some());
    click(3, cx);
    assert_eq!(row_count(&view, cx), 6, "deeper chevrons follow the indent");
    click(2, cx);
    assert_eq!(row_count(&view, cx), 4);
    let chevron = drawn("column-tree-chevron-", 2, "", &view, cx).expect("a drawn row");
    double_click(chevron.center(), cx);
    assert_eq!(row_count(&view, cx), 4, "opened, then closed");
    assert!(drawn("column-tree-guide-", 3, "-0", &view, cx).is_none());
}

#[gpui::test]
fn losing_rows_while_scrolled_to_the_end_keeps_the_list_full(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(machine(60)));
    cx.simulate_keystrokes("end");
    let before = drawn("column-tree-chevron-", 59, "", &view, cx).expect("a drawn row");
    monitor.update(cx, |monitor, cx| monitor.push(machine(40), cx));
    cx.run_until_parked();
    let after = drawn("column-tree-chevron-", 39, "", &view, cx).expect("a drawn row");
    assert!((before.center().y - after.center().y).abs() < px(0.5));
    let metrics = cx.update(|window, _| Metrics::measure(window));
    let above = after.center() - point(px(0.), metrics.line);
    cx.simulate_click(above + point(metrics.cells(30), px(0.)), Modifiers::none());
    assert_eq!(
        selected(&view, cx),
        "owner/repo38",
        "columns follow the tree"
    );
}

#[gpui::test]
fn paging_moves_the_view_only_when_the_selection_leaves_it(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(60)));
    let top = |view: &Entity<DenseView>, cx: &mut VisualTestContext| {
        drawn("column-tree-chevron-", 0, "", view, cx).map(|row| row.top())
    };
    let start = top(&view, cx);
    cx.simulate_keystrokes("down down");
    assert_eq!(top(&view, cx), start);
    cx.simulate_keystrokes("end home");
    assert_eq!(top(&view, cx), start);
}

#[gpui::test]
fn the_tree_never_closes_a_row_by_itself(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    cx.simulate_keystrokes("enter");
    let before = drawn("column-tree-chevron-", 3, "", &view, cx).expect("a drawn row");
    let chevron = drawn("column-tree-chevron-", 0, "", &view, cx).expect("a drawn row");
    // Pressed and dragged away is not a click.
    cx.simulate_mouse_down(chevron.center(), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(
        point(px(700.), px(20.)),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    cx.run_until_parked();
    assert_eq!(row_count(&view, cx), 5);
    assert_eq!(
        drawn("column-tree-chevron-", 3, "", &view, cx),
        Some(before)
    );
}

#[gpui::test]
fn the_wheel_scrolls_the_tree_and_its_columns_together(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(60)));
    let metrics = cx.update(|window, _| Metrics::measure(window));
    let position = point(
        metrics.cells(30),
        list_top(&metrics) + metrics.lines(2) + metrics.line / 2.,
    );
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), -metrics.lines(10))),
        ..Default::default()
    });
    cx.run_until_parked();
    let chevron = drawn("column-tree-chevron-", 12, "", &view, cx).expect("a drawn row");
    assert!((chevron.center().y - position.y).abs() < px(1.5));
    cx.simulate_click(position, Modifiers::none());
    assert_eq!(selected(&view, cx), "owner/repo12");
}

#[gpui::test]
fn escape_closes_the_key_list_before_the_zoom(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    cx.simulate_keystrokes("4 shift-/");
    assert!(view.read_with(cx, |view, _| view.keys_shown()));
    cx.simulate_keystrokes("escape");
    assert!(!view.read_with(cx, |view, _| view.keys_shown()));
    assert_eq!(zoom(&view, cx), Some(PanelId::Cores));
    cx.simulate_keystrokes("x");
    assert_eq!(zoom(&view, cx), Some(PanelId::Cores));
}

#[gpui::test]
fn pausing_is_shared_through_the_monitor(cx: &mut TestAppContext) {
    let (_, monitor, cx) = open(cx, Some(machine(3)));
    cx.simulate_keystrokes("p");
    assert!(monitor.read_with(cx, |monitor, _| monitor.paused()));
    cx.simulate_keystrokes("p");
    assert!(!monitor.read_with(cx, |monitor, _| monitor.paused()));
}

#[gpui::test]
fn sparse_machines_and_small_windows_still_draw(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(Snapshot::default()));
    for (width, height) in [(200., 150.), (640., 400.), (3000., 2000.)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        for panel in PanelId::ALL {
            cx.simulate_keystrokes(&format!("{0} {0}", panel.digit()));
        }
    }
    let mut calm = machine(1);
    calm.mem.pressure_level = Some(MemPressureLevel::Normal);
    calm.power.thermal_throttle_pct = Some(100);
    calm.power.thermal_zones[0].temp_c = 40.0;
    calm.cpu.per_core = vec![95.0; 2];
    monitor.update(cx, |monitor, cx| monitor.push(calm, cx));
    let mut critical = machine(1);
    critical.mem.pressure_level = Some(MemPressureLevel::Critical);
    monitor.update(cx, |monitor, cx| monitor.push(critical, cx));
    cx.run_until_parked();
    assert_eq!(row_count(&view, cx), 1);
}

#[gpui::test]
fn the_process_list_shows_only_whole_rows(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(40)));
    let metrics = cx.update(|window, _| Metrics::measure(window));
    let height = view.read_with(cx, |view, cx| view.processes().read(cx).list_height());
    let lines = height / metrics.line;
    assert!(
        lines >= 5.0 && (lines - lines.round()).abs() < 0.01,
        "{lines}"
    );
}

#[gpui::test]
fn quitting_and_unrelated_commands_leave_the_tree_alone(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    view.update(cx, |view, cx| {
        let processes = view.processes().clone();
        processes.update(cx, |processes, cx| processes.run(Command::Pause, cx));
        view.run(Command::Move(Step::Last), cx);
    });
    assert_eq!(selected(&view, cx), "owner/repo02");
    cx.simulate_keystrokes("q");
}
