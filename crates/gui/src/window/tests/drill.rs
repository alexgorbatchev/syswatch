use super::*;

/// The details' row with this text, pressed twice.
fn drill(text: &str, view: &Entity<MainWindow>, cx: &mut VisualTestContext) {
    let keys = view.read_with(cx, |view, cx| {
        let table = view.processes().read(cx).table().clone();
        let rows = table.details.tree;
        rows.iter()
            .filter(|row| row.text() == text)
            .map(|row| format!("column-tree-row-inside {:?}", row.key))
            .collect::<Vec<_>>()
    });
    let drawn = |key: &String, cx: &mut VisualTestContext| cx.debug_bounds(key.clone().leak());
    let row = keys.iter().find_map(|key| drawn(key, cx)).expect("a row");
    press_twice(row.center(), cx);
}

fn press_twice(at: gpui::Point<Pixels>, cx: &mut VisualTestContext) {
    for count in [1, 2] {
        let (button, modifiers) = (gpui::MouseButton::Left, Modifiers::none());
        cx.simulate_event(gpui::MouseDownEvent {
            button,
            position: at,
            modifiers,
            click_count: count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button,
            position: at,
            modifiers,
            click_count: count,
        });
    }
    cx.run_until_parked();
}

fn title(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| {
        view.processes().read(cx).table().details.title.clone()
    })
}

fn back(cx: &mut VisualTestContext) -> Option<gpui::Bounds<Pixels>> {
    cx.debug_bounds("details-back")
}

#[gpui::test]
fn a_row_of_the_details_is_drilled_down_to_and_back(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(3)));
    assert_eq!(title(&view, cx), "owner/repo00");
    assert!(back(cx).is_none());
    drill("/work/repo00", &view, cx);
    assert_eq!(title(&view, cx), "/work/repo00", "it is the details'");
    assert_eq!(selected(&view, cx), "/work/repo00", "and the list's");
    drill("zed", &view, cx);
    drill("helper", &view, cx);
    assert_eq!(title(&view, cx), "helper");
    for expected in ["zed", "/work/repo00", "owner/repo00"] {
        let button = back(cx).expect("a way back").center();
        cx.simulate_click(button, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(title(&view, cx), expected);
    }
    assert!(back(cx).is_none());
    // What is chosen another way was not come to.
    drill("/work/repo00", &view, cx);
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    assert!(back(cx).is_none());
}

#[gpui::test]
fn flat_inside_rows_start_at_the_details_content_edge(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(1)));
    drill("zed", &view, cx);
    let edge = cx.debug_bounds("details-CPU").unwrap().left();
    for label in ["inside-label-0", "inside-label-1"] {
        assert_eq!(cx.debug_bounds(label).unwrap().left(), edge);
    }
}

#[gpui::test]
fn a_found_pid_has_details_before_and_after_reveal(cx: &mut TestAppContext) {
    let mut snap = machine(3);
    snap.procs[4].cmd = "/usr/bin/zed".into();
    let (view, _, cx) = open(cx, Some(snap));
    cx.simulate_keystrokes("/");
    cx.simulate_input("104");
    cx.run_until_parked();
    assert_eq!(title(&view, cx), "zed");
    assert!(cx.debug_bounds("details-command").is_some());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("finder").is_none());
    assert_eq!(selected(&view, cx), "zed", "in the tree");
    assert!(cx.debug_bounds("details-command").is_some());
    cx.simulate_keystrokes("6");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), View::Processes, "keys are the window's");
}

#[gpui::test]
fn chevrons_still_open_and_close(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, Some(machine(1)));
    let (key, last) = view.read_with(cx, |view, cx| {
        let rows = &view.processes().read(cx).table().details.tree;
        let key = |at: usize| format!("{:?}", rows[at].key);
        (key(0), key(rows.len() - 1))
    });
    let place = |prefix: &str, key: &str, cx: &mut VisualTestContext| {
        cx.debug_bounds(format!("column-tree-{prefix}-inside {key}").leak())
    };
    assert!(place("row", &last, cx).is_some());
    let chevron = place("chevron", &key, cx).expect("a chevron").center();
    cx.simulate_click(chevron, Modifiers::none());
    cx.run_until_parked();
    assert!(place("row", &last, cx).is_none());
    assert_eq!(title(&view, cx), "owner/repo00");
}

#[gpui::test]
fn rows_of_all_hosts_are_drilled_down_to(cx: &mut TestAppContext) {
    let (view, cx) = fleet::open_all(cx);
    let title = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.fleet.read(cx).table().details.title.clone()
        })
    };
    let (first, host) = view.read_with(cx, |view, cx| {
        let table = view.fleet.read(cx).table();
        (
            table.details.title.clone(),
            table.details.machines[0].id.clone(),
        )
    });
    let computer = cx
        .debug_bounds(format!("column-tree-row-inside-computer {host}").leak())
        .or_else(|| cx.debug_bounds(format!("column-tree-row-computer {host}").leak()))
        .expect("a computer");
    press_twice(computer.center(), cx);
    let (selected, depth) = view.read_with(cx, |view, cx| {
        let table = view.fleet.read(cx).table();
        let row = &table.rows[table.selected.unwrap()];
        (row.key.clone(), row.depth)
    });
    assert!(matches!(selected, syswatch_core::fleet::Key::Host(_, id) if id == host));
    assert_eq!(depth, 1);
    // And on into its own tree.
    let key = view.read_with(cx, |view, cx| {
        let row = &view.fleet.read(cx).table().details.tree[0];
        format!("column-tree-row-inside {:?}", row.key)
    });
    let inner = cx.debug_bounds(key.leak()).expect("its tree");
    press_twice(inner.center(), cx);
    let depth = view.read_with(cx, |view, cx| {
        let table = view.fleet.read(cx).table();
        table.rows[table.selected.unwrap()].depth
    });
    assert_eq!(depth, 2);
    for _ in 0..2 {
        let button = back(cx).expect("a way back").center();
        cx.simulate_click(button, Modifiers::none());
        cx.run_until_parked();
    }
    assert_eq!(title(cx), first);
    assert!(back(cx).is_none());
}

#[gpui::test]
fn a_container_shows_its_metadata_above_its_processes(cx: &mut TestAppContext) {
    let mut snap = machine(1);
    let id = "a".repeat(64);
    for p in &mut snap.procs {
        p.docker_container = Some(id.clone());
    }
    snap.containers.insert(
        id,
        syswatch_core::collect::DockerMetadata {
            name: "billing-db".into(),
            image: "postgres:17".into(),
            compose_project: "billing".into(),
            compose_service: "db".into(),
        },
    );
    let (view, _, cx) = open(cx, Some(snap));
    assert!(cx.debug_bounds("docker-metadata").is_none());
    drill("billing-db · aaaaaaaaaaaa", &view, cx);
    for width in [1400., 800.] {
        cx.simulate_resize(size(px(width), px(960.)));
        cx.run_until_parked();
        let fields = cx.debug_bounds("docker-metadata").expect("Docker metadata");
        let key = view.read_with(cx, |view, cx| {
            format!(
                "column-tree-row-inside {:?}",
                view.processes().read(cx).table().details.tree[0].key
            )
        });
        let member = cx.debug_bounds(key.leak()).expect("first process");
        assert!(fields.bottom() <= member.top());
    }
}

#[gpui::test]
fn the_command_of_a_process_is_in_the_details(cx: &mut TestAppContext) {
    let mut snap = machine(1);
    let long = format!("/usr/bin/zed {}", "--flag ".repeat(400));
    snap.procs[0].cmd = long.clone();
    snap.procs[1].cmd = "/usr/bin/helper".into();
    let (view, _, cx) = open(cx, Some(snap));
    assert!(
        cx.debug_bounds("details-command").is_none(),
        "of a repository"
    );
    drill("zed", &view, cx);
    let command = cx.debug_bounds("details-command").expect("the tool's");
    assert!(command.size.height < px(120.), "and room for what is in it");
    let copy = gpui::point(command.right() - px(10.), command.top() + px(10.));
    cx.simulate_click(copy, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(long)
    );
    drill("helper", &view, cx);
    let (command, tiles) = (
        cx.debug_bounds("details-command").expect("the process's"),
        cx.debug_bounds("details-CPU").unwrap(),
    );
    assert!(command.top() - tiles.bottom() < px(30.), "before all else");
    // Under the list there is less room.
    cx.simulate_resize(size(px(800.), px(1000.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("details-command").is_some());
}

#[gpui::test]
fn process_paths_take_one_line(cx: &mut TestAppContext) {
    let mut snap = machine(1);
    snap.procs[1].cwd = Some("/a/really/long/path/to/a/project/directory".repeat(3));
    let (view, _, cx) = open(cx, Some(snap));
    drill("zed", &view, cx);
    drill("helper", &view, cx);
    for field in ["details-copy-Folder-0", "details-copy-Program-0"] {
        let path = cx.debug_bounds(field).expect("a drawn path");
        assert!(path.size.height <= px(20.), "{field} wraps: {path:?}");
    }
}

#[gpui::test]
fn details_name_the_parent_account_separately(cx: &mut TestAppContext) {
    let mut snap = machine(1);
    snap.procs[0].user = "launcher".into();
    snap.procs[1].user = "worker".into();
    let (view, _, cx) = open(cx, Some(snap));
    drill("zed", &view, cx);
    drill("helper", &view, cx);
    view.read_with(cx, |view, cx| {
        let details = &view.processes().read(cx).table().details;
        assert_eq!(details.fact("Parent"), Some("zed (100)"));
        assert_eq!(details.fact("Parent User"), Some("launcher"));
        assert_eq!(details.fact("User"), Some("worker"));
    });
}
