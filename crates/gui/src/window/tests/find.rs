use super::*;

fn names(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, cx| {
        let rows = &view.processes().read(cx).table().rows;
        rows.iter().map(|row| row.text()).collect()
    })
}

fn at(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Option<usize> {
    view.read_with(cx, |view, cx| view.processes().read(cx).table().selected)
}

fn open_field(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("finder").is_some()
}

/// A machine with eight repositories, each with a tool and its helper.
fn open_list(cx: &mut TestAppContext) -> (Entity<MainWindow>, &mut VisualTestContext) {
    let (view, _, cx) = open(cx, Some(machine(8)));
    (view, cx)
}

#[gpui::test]
fn rows_are_found_at_every_depth_as_they_are_typed(cx: &mut TestAppContext) {
    let (view, cx) = open_list(cx);
    let all = names(&view, cx);
    assert!(cx.debug_bounds("find").is_some() && !open_field(cx));
    let header = cx.debug_bounds("panel-Processes").unwrap();
    let row = cx.debug_bounds("section-0").or(cx.debug_bounds("held-0"));
    cx.simulate_keystrokes("/");
    cx.run_until_parked();
    assert!(open_field(cx));
    assert_eq!(names(&view, cx), all, "nothing is looked for yet");
    assert_eq!(cx.debug_bounds("panel-Processes"), Some(header));
    let moved = cx.debug_bounds("section-0").or(cx.debug_bounds("held-0"));
    assert_eq!(moved, row, "the list stays where it is");
    cx.simulate_input("rp3 ork");
    cx.run_until_parked();
    let found = names(&view, cx);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().all(|row| row.contains("repo03")), "{found:?}");
    assert!(found[0].starts_with("owner/repo03 › "), "{found:?}");
    assert_eq!(at(&view, cx), Some(0), "the best");
    view.read_with(cx, |view, cx| {
        let table = view.processes().read(cx).table();
        assert_eq!(table.of, Some(16));
        assert!(table.rows.iter().all(|row| !row.marks.is_empty()));
        assert!(table
            .rows
            .iter()
            .all(|row| row.depth == 0 && row.pid.is_some()));
        assert!(!table.details.title.contains('›'), "its own name");
        assert_eq!(table.subject.as_ref().unwrap().open, None);
    });
    // What is typed is no shortcut.
    cx.simulate_input("p1[");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), View::Overview);
    assert!(!view.read_with(cx, |view, cx| view.paused(cx)));
    assert!(names(&view, cx).is_empty());
    assert!(cx.debug_bounds("found-none").is_some());
    assert_eq!(at(&view, cx), None);
    // Enter has nothing to show.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!open_field(cx));
    assert_eq!(names(&view, cx), all);
}

#[gpui::test]
fn vim_keys_are_text_while_finding(cx: &mut TestAppContext) {
    let mut snap = machine(8);
    snap.procs[0].name = "hjklggG".into();
    let (view, _, cx) = open(cx, Some(snap));
    cx.simulate_keystrokes("end g /");
    assert!(open_field(cx));
    cx.simulate_input("hjklggG");
    assert_eq!(names(&view, cx).len(), 1);
    assert!(names(&view, cx)[0].ends_with("hjklggG"));
    cx.simulate_keystrokes("escape end g");
    assert_eq!(
        selected(&view, cx),
        "owner/repo07",
        "the finder broke the sequence"
    );
}

#[gpui::test]
fn the_row_that_was_found_is_shown_where_it_is(cx: &mut TestAppContext) {
    let (view, cx) = open_list(cx);
    cx.simulate_keystrokes("down down");
    cx.simulate_keystrokes(&format!("{}-f", secondary()));
    cx.run_until_parked();
    cx.simulate_input("repo0");
    cx.run_until_parked();
    let found = names(&view, cx);
    cx.simulate_keystrokes("down down ctrl-n ctrl-p ctrl-j ctrl-k");
    assert_eq!(at(&view, cx), Some(2));
    let key = view.read_with(cx, |view, cx| {
        view.processes().read(cx).table().rows[2].key.clone()
    });
    assert!(found.len() > 2, "{found:?}");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!open_field(cx));
    let (selected, depth, rows) = view.read_with(cx, |view, cx| {
        let table = view.processes().read(cx).table();
        let row = &table.rows[table.selected.unwrap()];
        (row.key.clone(), row.depth, table.rows.len())
    });
    assert_eq!(selected, key);
    assert!(depth > 0, "in the tree");
    assert_eq!(rows, 12, "only the selected process's branch is open");
    // The keys are the window's again.
    cx.simulate_keystrokes("6");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), View::Processes);
}

fn secondary() -> &'static str {
    match cfg!(target_os = "macos") {
        true => "cmd",
        false => "ctrl",
    }
}

#[gpui::test]
fn escape_goes_back_to_what_was_selected(cx: &mut TestAppContext) {
    let (view, cx) = open_list(cx);
    cx.simulate_keystrokes("down down");
    let all = names(&view, cx);
    cx.simulate_keystrokes("/");
    cx.simulate_input("repo07");
    cx.run_until_parked();
    assert_eq!(at(&view, cx), Some(0));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!((names(&view, cx), at(&view, cx)), (all.clone(), Some(2)));
    // Its button does the same, and opens it.
    let find = cx.debug_bounds("find").unwrap().center();
    cx.simulate_click(find, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_input("repo07");
    cx.run_until_parked();
    assert_ne!(names(&view, cx), all);
    let field = cx.debug_bounds("finder").unwrap();
    let close = cx.debug_bounds("unfind").unwrap();
    assert!(field.contains(&close.origin) && field.contains(&close.bottom_right()));
    let close = close.center();
    cx.simulate_click(close, Modifiers::none());
    cx.run_until_parked();
    assert_eq!((names(&view, cx), at(&view, cx)), (all, Some(2)));
    cx.simulate_keystrokes("6");
    assert_eq!(shown(&view, cx), View::Processes);
}

#[gpui::test]
fn rows_that_were_found_are_pressed_and_have_a_menu(cx: &mut TestAppContext) {
    let (view, cx) = open_list(cx);
    cx.simulate_keystrokes("/");
    cx.simulate_input("repo0");
    cx.run_until_parked();
    cx.simulate_keystrokes("shift-down shift-down");
    let chosen = view.read_with(cx, |view, cx| {
        view.processes().read(cx).table().chosen.clone()
    });
    assert_eq!(chosen, [0, 1, 2]);
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    assert!(
        menu::item("Kill 3 Processes", cx).is_some(),
        "each selected result targets one process"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(open_field(cx), "the menu's");
    cx.simulate_keystrokes("pagedown");
    assert!(at(&view, cx) > Some(2));
    // A press leaves the field open, and the keys then act on the rows.
    cx.simulate_keystrokes("pageup pageup pageup");
    cx.run_until_parked();
    let row = drawn("column-tree-row-", 1, "", &view, cx).expect("a row");
    let place = row.center();
    cx.simulate_click(place, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(at(&view, cx), Some(1));
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert!(!open_field(cx), "it is shown where it is");
    cx.simulate_keystrokes("/");
    cx.run_until_parked();
    cx.dispatch_action(crate::command::Show(View::Cpu));
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), View::Cpu);
    // Another view has the keys, and looking there leads to the list.
    cx.simulate_keystrokes("3");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), View::Memory);
    cx.simulate_keystrokes("/");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), View::Processes);
    assert!(open_field(cx));
}

#[gpui::test]
fn what_is_found_follows_the_samples(cx: &mut TestAppContext) {
    let (view, monitor, cx) = open(cx, Some(machine(2)));
    cx.simulate_keystrokes("/");
    cx.simulate_input("repo05");
    cx.run_until_parked();
    assert!(names(&view, cx).is_empty());
    monitor.update(cx, |monitor, cx| monitor.push(machine(8), cx));
    cx.run_until_parked();
    let found = names(&view, cx);
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|row| row.starts_with("owner/repo05 › ")));
    // Back to everything when nothing is looked for.
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace backspace");
    cx.run_until_parked();
    assert_eq!(names(&view, cx).len(), 8);
    assert!(open_field(cx));
}

#[gpui::test]
fn rows_of_all_hosts_are_found_too(cx: &mut TestAppContext) {
    let (view, cx) = fleet::open_all(cx);
    let rows = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| view.fleet.read(cx).table().clone())
    };
    let all = rows(cx);
    cx.simulate_keystrokes("/");
    cx.simulate_input("web zed");
    cx.run_until_parked();
    let found = rows(cx);
    assert!(found.of.is_some_and(|all| all > found.rows.len()));
    let place = found
        .rows
        .iter()
        .position(|row| row.depth == 0 && row.own[1].is_some());
    assert_eq!(place, Some(0), "{:?}", found.rows);
    assert!(found.rows[0].text().contains("web ›"), "{:?}", found.rows);
    let key = found.rows[0].key.clone();
    assert!(!found.details.title.contains('›'));
    assert!(!found.subject.unwrap().label.contains('›'));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let shown = rows(cx);
    assert_eq!(shown.of, None);
    let at = shown.rows.iter().position(|row| row.key == key);
    assert!(at.is_some() && shown.selected == at, "it is in the tree");
    assert!(shown.rows[at.unwrap()].depth >= 2);
    // And back.
    cx.simulate_keystrokes("/");
    cx.simulate_input("zzz");
    cx.run_until_parked();
    assert!(rows(cx).rows.is_empty());
    assert!(cx.debug_bounds("found-none").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(rows(cx).selected, at);
    assert!(rows(cx).rows.len() > all.rows.len());
}
