use gpui::{point, px, size, Modifiers, Pixels, TestAppContext, VisualTestContext};
use syswatch_core::collect::{
    DiskUsageTick, FanTick, InterfaceTick, MemPressureLevel, PressureTick, ProcTick,
    ProjectIdentity, Snapshot, ThermalZone,
};
use syswatch_core::process_tree::Step;
use syswatch_core::remote::{HostFile, Ssh};

use super::*;
use crate::layout::ROW;

mod drill;
mod edge;
mod find;
mod fleet;
mod history;
mod hosts;
mod menu;
mod phone;
mod process_activity;
mod sections;
mod selection;
mod self_use;
mod sort;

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

/// Reaches nothing and saves nowhere.
fn no_hosts() -> Hosts {
    let ssh = Ssh {
        program: "/nonexistent".into(),
        askpass: None,
        helpers: Default::default(),
        tick_ms: 1000,
    };
    Hosts::new(None, ssh, None)
}

fn open(
    cx: &mut TestAppContext,
    snapshot: Option<Snapshot>,
) -> (Entity<MainWindow>, Entity<Monitor>, &mut VisualTestContext) {
    let hosts = cx.new(|_| no_hosts());
    let (view, cx) = open_with(cx, snapshot, hosts);
    let monitor = view.read_with(cx, |view, _| view.monitor().clone());
    (view, monitor, cx)
}

fn open_with(
    cx: &mut TestAppContext,
    snapshot: Option<Snapshot>,
    hosts: Entity<Hosts>,
) -> (Entity<MainWindow>, &mut VisualTestContext) {
    cx.update(|cx| crate::init(cx).unwrap());
    let monitor = cx.new(|_| Monitor::default());
    if let Some(snapshot) = snapshot {
        monitor.update(cx, |monitor, cx| monitor.push(snapshot, cx));
    }
    let preferences = cx.new(|_| Preferences::new(None));
    let (view, cx) =
        cx.add_window_view(|window, cx| MainWindow::new(monitor, hosts, preferences, window, cx));
    cx.simulate_resize(size(px(1400.), px(940.)));
    cx.run_until_parked();
    (view, cx)
}

fn selected(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| {
        let table = view.processes().read(cx).table();
        table.rows[table.selected.expect("a selection")].text()
    })
}

fn row_count(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| view.processes().read(cx).table().rows.len())
}

fn shown(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> View {
    view.read_with(cx, |view, _| view.view())
}

fn click_on(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    // A card's header, clear of anything inside it.
    let at = bounds.origin + point(bounds.size.width / 2., px(6.));
    cx.simulate_click(at, Modifiers::none());
}

#[gpui::test]
fn disk_space_scans_a_folder_and_drills_at_narrow_width(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let folder = fixture.path().join("Projects");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("archive"), vec![1; 8192]).unwrap();
    cx.executor().allow_parking();
    let (_, _, cx) = open(cx, Some(machine(1)));
    cx.simulate_resize(size(px(700.), px(800.)));
    cx.simulate_keystrokes("5");
    let press = |id, cx: &mut VisualTestContext| {
        let center = cx.debug_bounds(id).expect(id).center();
        cx.simulate_click(center, Modifiers::none());
        cx.run_until_parked();
    };
    press("analyze-space", cx);
    press("space-input", cx);
    cx.simulate_keystrokes("end backspace");
    cx.simulate_input(fixture.path().to_str().unwrap());
    press("space-action", cx);
    menu::wait("allocated-space results", cx, |cx| {
        cx.debug_bounds("space-directory").is_some() && cx.debug_bounds("space-cancel").is_none()
    });
    let modified = cx.debug_bounds("space-modified-header").unwrap();
    assert!(modified.left() > px(0.) && modified.right() < px(700.));
    press("space-directory", cx);
    menu::wait("folder contents", cx, |cx| {
        cx.debug_bounds("space-file").is_some() && cx.debug_bounds("space-cancel").is_none()
    });
    std::fs::write(fixture.path().join("new-sibling"), vec![1; 8192]).unwrap();
    press("space-up", cx);
    assert!(
        cx.debug_bounds("space-directory").is_some(),
        "parent restores immediately"
    );
    assert!(
        cx.debug_bounds("space-file").is_none(),
        "parent shows the saved rows"
    );
    assert!(cx.debug_bounds("space-cancel").is_none());
    press("space-action", cx);
    menu::wait("refreshed parent contents", cx, |cx| {
        cx.debug_bounds("space-file").is_some() && cx.debug_bounds("space-cancel").is_none()
    });
    press("space-directory", cx);
    menu::wait("reopened child", cx, |cx| {
        cx.debug_bounds("space-file").is_some() && cx.debug_bounds("space-cancel").is_none()
    });
    press("space-action", cx);
    menu::wait("refreshed child", cx, |cx| {
        cx.debug_bounds("space-file").is_some()
            && cx.debug_bounds("space-up").is_some()
            && cx.debug_bounds("space-cancel").is_none()
    });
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
        paged.as_str() < "owner/repo35" && paged.as_str() > "owner/repo15",
        "{paged}"
    );
    cx.simulate_keystrokes("home pagedown");
    let paged = selected(&view, cx);
    assert!(paged.as_str() > "owner/repo05", "{paged}");
}

#[gpui::test]
fn vim_keys_navigate_the_process_tree(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(60)));
    for key in ["1", "6"] {
        cx.simulate_keystrokes(key);
        cx.simulate_keystrokes("home j l");
        assert_eq!(selected(&view, cx), "owner/repo01");
        assert_eq!(row_count(&view, cx), 61);
        cx.simulate_keystrokes("h k");
        assert_eq!(row_count(&view, cx), 60);
        assert_eq!(selected(&view, cx), "owner/repo00");

        cx.simulate_keystrokes("G g");
        assert_eq!(selected(&view, cx), "owner/repo59", "a single g waits");
        cx.simulate_keystrokes("k g");
        assert_eq!(selected(&view, cx), "owner/repo58", "k breaks the sequence");
        cx.simulate_keystrokes("g");
        assert_eq!(
            selected(&view, cx),
            "owner/repo00",
            "g twice jumps to the top"
        );

        let at = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| {
                view.processes().read(cx).table().selected.unwrap()
            })
        };
        cx.simulate_keystrokes("pagedown");
        let page = at(cx);
        cx.simulate_keystrokes("home ctrl-d");
        assert!(page > 1);
        assert_eq!(at(cx), page / 2);
        cx.simulate_keystrokes("ctrl-u");
        assert_eq!(at(cx), 0);
    }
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
fn every_view_shows_by_key_and_by_toolbar(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    assert_eq!(shown(&view, cx), View::Overview);
    for expected in View::ALL {
        cx.simulate_keystrokes(&expected.digit().to_string());
        assert_eq!(shown(&view, cx), expected);
        cx.simulate_keystrokes("escape");
        assert_eq!(shown(&view, cx), View::Overview);
    }
    for (expected, segment) in [
        (View::Disk, "toggle Disk"),
        (View::Processes, "toggle Processes"),
        (View::Overview, "toggle Overview"),
    ] {
        let segment = cx.debug_bounds(segment).expect(segment);
        cx.simulate_click(segment.center(), Modifiers::none());
        assert_eq!(shown(&view, cx), expected);
    }
}

#[gpui::test]
fn menu_shortcuts_show_views(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    cx.update(|_, cx| crate::command::bind(cx));
    let keys = if cfg!(target_os = "macos") {
        "cmd-4"
    } else {
        "ctrl-4"
    };
    cx.simulate_keystrokes(keys);
    assert_eq!(shown(&view, cx), View::Network);
    cx.dispatch_action(Show(View::Memory));
    assert_eq!(shown(&view, cx), View::Memory);
}

#[gpui::test]
fn pressing_a_card_shows_its_view(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    for (expected, card) in [
        (View::Cpu, "panel-CPU"),
        (View::Memory, "panel-Memory"),
        (View::Network, "panel-Network"),
        (View::Disk, "panel-Disk"),
    ] {
        // Its chart is pressed for something else.
        let bounds = cx.debug_bounds(card).expect(card);
        let head = point(bounds.center().x, bounds.top() + px(24.));
        cx.simulate_click(head, Modifiers::none());
        assert_eq!(shown(&view, cx), expected);
        cx.simulate_keystrokes("escape");
    }
}

#[gpui::test]
fn cards_and_processes_fill_the_window(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx, Some(machine(3)));
    let cards = ["panel-CPU", "panel-Memory", "panel-Network", "panel-Disk"];
    for (width, across) in [(1400., 4), (900., 2)] {
        cx.simulate_resize(size(px(width), px(940.)));
        cx.run_until_parked();
        let bounds = cards.map(|card| cx.debug_bounds(card).expect(card));
        let first = bounds[0];
        for card in bounds {
            assert_eq!(card.size, first.size, "{width}");
        }
        assert!(bounds[..across]
            .iter()
            .all(|card| card.top() == first.top()));
        let right = bounds[across - 1].right();
        assert!(
            (right - px(width) + GAP).abs() < px(1.),
            "{width} {right:?}"
        );
    }
    cx.simulate_resize(size(px(1400.), px(940.)));
    cx.run_until_parked();
    let processes = cx.debug_bounds("panel-Processes").expect("processes");
    assert!((processes.bottom() - px(940.) + GAP).abs() < px(1.));
    assert!(processes.size.height > px(500.), "{processes:?}");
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
    let chevron = drawn("column-tree-chevron-", 2, "", &view, cx).expect("a drawn row");
    let third = chevron.center() + point(px(200.), px(0.));
    cx.simulate_click(third, Modifiers::none());
    assert_eq!(selected(&view, cx), "owner/repo02");
    assert_eq!(row_count(&view, cx), 4);
    double_click(third, cx);
    assert_eq!(row_count(&view, cx), 5);
    assert!(
        drawn("column-tree-last-", 3, "-0", &view, cx).is_some(),
        "the tree opened it too"
    );
}

/// Where Ely drew something for a row, by its debug selector.
fn drawn(
    prefix: &str,
    row: usize,
    suffix: &str,
    view: &Entity<MainWindow>,
    cx: &mut VisualTestContext,
) -> Option<gpui::Bounds<Pixels>> {
    let key = view.read_with(cx, |view, cx| {
        format!("{:?}", view.processes().read(cx).table().rows[row].key)
    });
    cx.debug_bounds(format!("{prefix}{key}{suffix}").leak())
}

#[gpui::test]
fn the_tree_and_the_columns_share_rows(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(4)));
    cx.simulate_keystrokes("down enter down enter");
    let first = drawn("column-tree-chevron-", 0, "", &view, cx).expect("a drawn row");
    for row in 0..6 {
        let chevron = drawn("column-tree-chevron-", row, "", &view, cx).expect("a drawn row");
        let middle = first.center().y + ROW * row as f32;
        assert!(
            (chevron.center().y - middle).abs() < px(1.5),
            "row {row}: {chevron:?}, not {middle:?}"
        );
    }
    // Each row joins its parent's line, which ends at the last row under it.
    for (line, row, level) in [
        ("stem", 1, 0),
        ("last", 2, 0),
        ("stem", 2, 1),
        ("last", 3, 1),
    ] {
        let prefix = format!("column-tree-{line}-");
        assert!(
            drawn(&prefix, row, &format!("-{level}"), &view, cx).is_some(),
            "{line} in row {row}"
        );
    }
    assert!(drawn("column-tree-through-", 3, "-0", &view, cx).is_none());
    assert!(drawn("column-tree-last-", 4, "-0", &view, cx).is_none());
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
    assert!(drawn("column-tree-last-", 3, "-0", &view, cx).is_some());
    click(3, cx);
    assert_eq!(row_count(&view, cx), 6, "deeper chevrons follow the indent");
    click(2, cx);
    assert_eq!(row_count(&view, cx), 4);
    let chevron = drawn("column-tree-chevron-", 2, "", &view, cx).expect("a drawn row");
    double_click(chevron.center(), cx);
    assert_eq!(row_count(&view, cx), 4, "opened, then closed");
    assert!(drawn("column-tree-last-", 3, "-0", &view, cx).is_none());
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
    let above = after.center() + point(px(240.), -ROW);
    cx.simulate_click(above, Modifiers::none());
    assert_eq!(
        selected(&view, cx),
        "owner/repo38",
        "columns follow the tree"
    );
}

#[gpui::test]
fn scrollbars_keep_to_what_they_scroll(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(60)));
    let row = drawn("column-tree-row-", 0, "", &view, cx).expect("a drawn row");
    let held = cx.debug_bounds("column-tree-held").expect("a header");
    assert_eq!(held.bottom(), row.top());
    let thumb = cx
        .debug_bounds("scrollbar-thumb")
        .expect("the list's thumb");
    assert!(
        (thumb.top() - held.top()).abs() < px(1.),
        "under the titles: {thumb:?}, {row:?}"
    );
    cx.simulate_resize(size(px(700.), px(400.)));
    cx.simulate_keystrokes("2");
    cx.run_until_parked();
    // A new page's extent is known after its first frame.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let panel = cx.debug_bounds("panel-Cores").expect("cores");
    let thumb = cx
        .debug_bounds("scrollbar-thumb")
        .expect("the page's thumb");
    let (before, after) = (thumb.left() - panel.right(), px(700.) - thumb.right());
    assert!((before - after).abs() < px(0.5), "{before:?} {after:?}");
    assert!(before > px(1.));
}

#[gpui::test]
fn paging_moves_the_view_only_when_the_selection_leaves_it(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(60)));
    let top = |view: &Entity<MainWindow>, cx: &mut VisualTestContext| {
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
    let chevron = drawn("column-tree-chevron-", 2, "", &view, cx).expect("a drawn row");
    let position = chevron.center() + point(px(240.), px(0.));
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), -ROW * 10.)),
        ..Default::default()
    });
    cx.run_until_parked();
    let chevron = drawn("column-tree-chevron-", 12, "", &view, cx).expect("a drawn row");
    assert!((chevron.center().y - position.y).abs() < px(1.5));
    cx.simulate_click(position, Modifiers::none());
    assert_eq!(selected(&view, cx), "owner/repo12");
}

#[gpui::test]
fn escape_closes_the_shortcuts_before_the_view(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    cx.simulate_keystrokes("4 shift-/");
    assert!(view.read_with(cx, |view, _| view.shortcuts_shown()));
    cx.run_until_parked();
    cx.simulate_keystrokes("1 down p");
    assert_eq!(shown(&view, cx), View::Network, "the list takes the keys");
    cx.simulate_keystrokes("escape");
    assert!(!view.read_with(cx, |view, _| view.shortcuts_shown()));
    assert_eq!(shown(&view, cx), View::Network);
    cx.run_until_parked();
    cx.simulate_keystrokes("x");
    assert_eq!(shown(&view, cx), View::Network);
    cx.simulate_keystrokes("1");
    assert_eq!(shown(&view, cx), View::Overview, "keys come back");
    cx.dispatch_action(ShowShortcuts);
    assert!(view.read_with(cx, |view, _| view.shortcuts_shown()));
    cx.simulate_keystrokes("?");
    assert!(!view.read_with(cx, |view, _| view.shortcuts_shown()));
}

#[gpui::test]
fn pausing_is_shared_through_the_monitor(cx: &mut TestAppContext) {
    let (_, monitor, cx) = open(cx, Some(machine(3)));
    cx.simulate_keystrokes("p");
    assert!(monitor.read_with(cx, |monitor, _| monitor.paused()));
    cx.dispatch_action(TogglePause);
    assert!(!monitor.read_with(cx, |monitor, _| monitor.paused()));
}

#[gpui::test]
fn sparse_machines_and_small_windows_still_draw(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(Snapshot::default()));
    for (width, height) in [(200., 150.), (640., 400.), (3000., 2000.)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        for view in View::ALL {
            cx.simulate_keystrokes(&format!("{} escape", view.digit()));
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
    for view in View::ALL {
        cx.simulate_keystrokes(&view.digit().to_string());
    }
    assert_eq!(row_count(&view, cx), 1);
}

#[gpui::test]
fn overview_cpu_headline_explains_usage_and_load_on_hover(cx: &mut TestAppContext) {
    let mut snapshot = machine(1);
    snapshot.cpu.usage_pct = 61.1;
    snapshot.cpu.load_1 = 10.17;
    let (_, _, cx) = open(cx, Some(snapshot));
    let headline = cx.debug_bounds("overview-cpu-usage").expect("CPU headline");
    let y = headline.bottom() - px(5.);
    let percent = "overview-cpu-percent-tip";
    let load = "overview-cpu-load-tip";
    for (x, expected, other) in [
        (headline.left() + px(8.), percent, load),
        (headline.right() - px(45.), load, percent),
        (headline.right() - px(8.), load, percent),
    ] {
        cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
        cx.simulate_mouse_move(point(x, y), None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds(expected).is_some(),
            "hover shows the {expected} explanation"
        );
        assert!(cx.debug_bounds(other).is_none());
    }
}

#[gpui::test]
fn overview_cpu_vitals_fit_below_cores_in_order(cx: &mut TestAppContext) {
    let mut snapshot = machine(1);
    snapshot.host.cpu_model = "AMD Ryzen Threadripper PRO 7995WX".into();
    snapshot.cpu.load_1 = 123.45;
    snapshot.power.system_power_w = Some(123.0);
    snapshot.power.thermal_zones[0].temp_c = 100.0;
    snapshot.pressure.as_mut().unwrap().cpu_some = 100.0;
    let (_, _, cx) = open(cx, Some(snapshot));
    for (width, wraps) in [
        (1400., false),
        (1170., true),
        (1120., true),
        (640., false),
        (560., true),
        (420., false),
    ] {
        cx.simulate_resize(size(px(width), px(940.)));
        cx.run_until_parked();
        let chart = cx.debug_bounds("cpu-chart").unwrap();
        let power = cx.debug_bounds("overview-cpu-power").expect("power");
        assert!(power.top() > chart.bottom(), "power is below the chart");
        let cores = cx.debug_bounds("overview-cpu-cores").expect("cores");
        let temp = cx.debug_bounds("overview-cpu-temp").expect("temperature");
        let pressure = cx.debug_bounds("overview-cpu-pressure").expect("pressure");
        assert!(cores.bottom() <= power.top(), "vitals are below the cores");
        assert!(power.right() < temp.left());
        assert_eq!(power.top(), temp.top());
        if wraps {
            assert!(pressure.top() >= temp.bottom(), "vitals wrap at {width}px");
            assert_eq!(pressure.left(), power.left());
        } else {
            assert!(temp.right() < pressure.left());
            assert_eq!(power.top(), pressure.top());
        }
        assert!(cores.size.height >= px(24.), "core bars fit at {width}px");
        assert!(
            pressure.right() <= chart.right(),
            "vitals fit at {width}px: {power:?} {temp:?} {pressure:?} {chart:?}"
        );
        let throttle = cx.debug_bounds("overview-cpu-throttle").expect("throttle");
        let usage = cx.debug_bounds("overview-cpu-usage").expect("CPU usage");
        assert!(throttle.top() >= usage.bottom(), "warning clears the load");
        assert!(throttle.bottom() < chart.top(), "warning clears the chart");
    }
}

#[gpui::test]
fn overview_cpu_vitals_explain_missing_readings_on_both_parts(cx: &mut TestAppContext) {
    let measured = machine(1);
    let mut snapshot = measured.clone();
    snapshot.power.system_power_w = None;
    snapshot.power.thermal_zones.clear();
    snapshot.pressure = None;
    let (_, monitor, cx) = open(cx, Some(snapshot));
    let metrics = [
        ("overview-cpu-power", "overview-cpu-power-tip"),
        ("overview-cpu-temp", "overview-cpu-temp-tip"),
        ("overview-cpu-pressure", "overview-cpu-pressure-tip"),
    ];
    for (metric, reason) in metrics {
        let reading = cx.debug_bounds(metric).expect(metric);
        for x in [reading.left() + px(3.), reading.right() - px(3.)] {
            cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
            cx.simulate_mouse_move(point(x, reading.center().y), None, Modifiers::none());
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
            assert!(cx.debug_bounds(reason).is_some(), "hover shows {reason}");
        }
    }

    monitor.update(cx, |monitor, cx| monitor.push(measured, cx));
    cx.run_until_parked();
    for (metric, reason) in metrics {
        let reading = cx.debug_bounds(metric).expect(metric);
        cx.simulate_mouse_move(reading.center(), None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert!(cx.debug_bounds(reason).is_none(), "{metric} has a reading");
    }
}

#[gpui::test]
fn a_page_taller_than_the_window_scrolls(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx, Some(machine(1)));
    cx.simulate_resize(size(px(700.), px(400.)));
    cx.simulate_keystrokes("2");
    cx.run_until_parked();
    let before = cx.debug_bounds("panel-Cores").expect("cores");
    assert!(before.bottom() > px(400.));
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(350.), px(200.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-5000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let after = cx.debug_bounds("panel-Cores").expect("cores");
    assert!(
        (after.bottom() - px(400.) + GAP).abs() < px(1.),
        "{after:?}"
    );
}

#[gpui::test]
fn colours_follow_the_system(cx: &mut TestAppContext) {
    use ely_core::theme::Mode;
    use gpui::WindowAppearance;
    let (_, _, cx) = open(cx, Some(machine(1)));
    for (appearance, mode) in [
        (WindowAppearance::Dark, Mode::Dark),
        (WindowAppearance::Light, Mode::Light),
    ] {
        cx.update(|_, cx| {
            use syswatch_core::config::ThemePreference;
            theme::appearance_changed(ThemePreference::System, appearance, cx)
        });
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| cx.theme().mode()), mode);
    }
    cx.update(|_, cx| {
        use syswatch_core::config::ThemePreference;
        theme::appearance_changed(ThemePreference::Dark, WindowAppearance::Light, cx);
    });
    assert_eq!(cx.update(|_, cx| cx.theme().mode()), Mode::Dark);
}

#[gpui::test]
fn theme_can_be_changed_from_settings(cx: &mut TestAppContext) {
    use ely_core::theme::Mode;
    use syswatch_core::config::{SettingsFile, ThemePreference};

    fn open<'a>(
        cx: &'a mut TestAppContext,
        file: &SettingsFile,
    ) -> (Entity<MainWindow>, &'a mut VisualTestContext) {
        let hosts = cx.new(|_| no_hosts());
        let monitor = cx.new(|_| Monitor::default());
        let preferences = cx.new(|_| Preferences::new(Some(file.clone())));
        cx.add_window_view(|window, cx| MainWindow::new(monitor, hosts, preferences, window, cx))
    }
    let folder = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(folder.path().join("syswatch/settings.json"));
    cx.update(|cx| crate::init(cx).unwrap());
    let choose = |key, cx: &mut VisualTestContext| {
        let bounds = cx.debug_bounds(key).expect(key);
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    };
    let settings = |view: &Entity<MainWindow>, cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, cx| {
            view.run(Command::Settings, window, cx)
        });
        cx.run_until_parked();
    };

    let (view, window) = open(cx, &file);
    settings(&view, window);
    // Where they are saved shows under the title, before every choice.
    let path = window.debug_bounds("settings-path").expect("the path");
    assert!(path.bottom() <= window.debug_bounds("segment dark").unwrap().top());
    choose("segment dark", window);
    assert_eq!(window.update(|_, cx| cx.theme().mode()), Mode::Dark);
    assert_eq!(file.load().unwrap().theme, ThemePreference::Dark);
    window.update(|window, _| window.remove_window());

    let (reopened, window) = open(cx, &file);
    assert_eq!(window.update(|_, cx| cx.theme().mode()), Mode::Dark);
    settings(&reopened, window);
    choose("segment light", window);
    assert_eq!(window.update(|_, cx| cx.theme().mode()), Mode::Light);
    assert_eq!(file.load().unwrap().theme, ThemePreference::Light);
    choose("segment system", window);
    assert!(window.update(|_, cx| cx.theme().mode() == theme::mode(cx.window_appearance())));
    assert_eq!(file.load().unwrap().theme, ThemePreference::System);
}

#[gpui::test]
fn charts_can_be_bars_from_settings(cx: &mut TestAppContext) {
    use syswatch_core::config::{ChartStyle, SettingsFile};

    fn open<'a>(
        cx: &'a mut TestAppContext,
        file: &SettingsFile,
    ) -> (Entity<MainWindow>, &'a mut VisualTestContext) {
        let hosts = cx.new(|_| no_hosts());
        let monitor = cx.new(|_| Monitor::default());
        // A few seconds, for the charts to have points to draw.
        let mut samples = vec![machine(3), machine(3), machine(3)];
        for (second, sample) in samples.iter_mut().enumerate() {
            sample.t += std::time::Duration::from_secs(second as u64);
        }
        for sample in samples {
            monitor.update(cx, |monitor, cx| monitor.push(sample, cx));
        }
        let preferences = cx.new(|_| Preferences::new(Some(file.clone())));
        let (view, cx) = cx
            .add_window_view(|window, cx| MainWindow::new(monitor, hosts, preferences, window, cx));
        cx.simulate_resize(size(px(1400.), px(940.)));
        cx.run_until_parked();
        (view, cx)
    }
    let folder = tempfile::tempdir().unwrap();
    let file = SettingsFile::new(folder.path().join("syswatch/settings.json"));
    cx.update(|cx| crate::init(cx).unwrap());
    let choose = |key, cx: &mut VisualTestContext| {
        let bounds = cx.debug_bounds(key).expect(key);
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    };
    let settings = |view: &Entity<MainWindow>, cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, cx| {
            view.run(Command::Settings, window, cx)
        });
        cx.run_until_parked();
    };
    let drawn = |cx: &mut VisualTestContext| cx.update(|_, cx| crate::components::style(cx));

    let (view, window) = open(cx, &file);
    assert_eq!(drawn(window), ChartStyle::Lines);
    settings(&view, window);
    choose("segment bars3", window);
    assert_eq!(drawn(window), ChartStyle::Bars3);
    assert_eq!(file.load().unwrap().charts, ChartStyle::Bars3);
    choose("segment bars5", window);
    assert_eq!(drawn(window), ChartStyle::Bars5);
    assert_eq!(file.load().unwrap().charts, ChartStyle::Bars5);
    window.update(|window, _| window.remove_window());

    // A new window draws them as they were left, and bars can be left again.
    let (reopened, window) = open(cx, &file);
    assert_eq!(drawn(window), ChartStyle::Bars5);
    settings(&reopened, window);
    choose("segment lines", window);
    assert_eq!(drawn(window), ChartStyle::Lines);
    assert_eq!(file.load().unwrap().charts, ChartStyle::Lines);
}

#[gpui::test]
fn closing_takes_the_shortcut_and_leaves_the_tree_alone(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    view.update_in(cx, |view, window, cx| {
        let processes = view.processes().clone();
        processes.update(cx, |processes, cx| processes.run(Command::Pause, cx));
        view.run(Command::Move(Step::Last), window, cx);
    });
    assert_eq!(selected(&view, cx), "owner/repo02");
    cx.simulate_keystrokes("q");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1, "a stray key must not close the app");
    cx.dispatch_action(CloseWindow);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 0);
}
