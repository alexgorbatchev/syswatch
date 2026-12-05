use super::*;
use crate::demo;

fn fixture() -> Monitor {
    let mut monitor = Monitor::new(&Settings::default());
    for second in 0..=20 {
        monitor.push(demo::at(second));
    }
    monitor
}

#[test]
fn finder_reveals_a_process_without_losing_the_tree() {
    let mut monitor = fixture();
    let start = monitor.table("").unwrap();
    let match_row = monitor
        .table("codex")
        .unwrap()
        .table
        .rows
        .into_iter()
        .find(|row| row.pid.is_some())
        .unwrap();
    assert_eq!(
        monitor.table("").unwrap().table.details,
        start.table.details
    );

    monitor.reveal(match_row.key.clone());
    let revealed = monitor.table("").unwrap();
    let index = revealed.indices[&match_row.key];
    assert_eq!(revealed.table.selected, Some(index));
    assert!(revealed.table.rows[index].depth > 0);

    monitor.sort(Sort::Cpu);
    let sorted = monitor.table("").unwrap().table;
    assert_eq!(sorted.rows[sorted.selected.unwrap()].key, match_row.key);
}

#[test]
fn history_stays_selected_while_new_samples_arrive() {
    let mut monitor = fixture();
    let present = monitor.shown().unwrap().0.t;
    monitor.step(1);
    assert!(!monitor.is_historical());
    monitor.step(-1);
    let historical = monitor.shown().unwrap().0.t;
    assert!(historical < present);
    monitor.push(demo::at(21));
    assert_eq!(monitor.shown().unwrap().0.t, historical);
    monitor.live();
    assert_eq!(monitor.shown().unwrap().0.t, demo::at(21).t);
}

#[test]
fn process_rows_can_expand_and_collapse_without_changing_totals() {
    let mut monitor = fixture();
    let before = monitor.table("").unwrap().table;
    let branch = before.rows.iter().find(|row| row.expandable).unwrap();
    monitor.expand(branch.key.clone());
    let after = monitor.table("").unwrap().table;
    assert!(after.rows.len() > before.rows.len());
    assert_eq!(after.pids, before.pids);
    monitor.expand(branch.key.clone());
    assert_eq!(monitor.table("").unwrap().table.rows, before.rows);
}

#[test]
fn range_selection_survives_sorting_and_search() {
    let mut monitor = fixture();
    let table = monitor.table("").unwrap().table;
    let first = table.rows[0].key.clone();
    let last = table.rows[2].key.clone();
    monitor.choose(first.clone(), false, false, false);
    monitor.choose(last.clone(), false, true, false);
    assert_eq!(monitor.table("").unwrap().table.chosen.len(), 3);

    monitor.sort(Sort::Age);
    let sorted = monitor.table("").unwrap();
    assert!(sorted.table.chosen.contains(&sorted.indices[&first]));
    assert!(sorted.table.chosen.contains(&sorted.indices[&last]));
    assert!(monitor.table("codex").is_some());
    monitor.choose(last, false, false, true);
    assert_eq!(monitor.table("").unwrap().table.chosen.len(), 2);
}

#[test]
fn hiding_system_rows_updates_the_tree_and_finder() {
    let mut monitor = fixture();
    monitor.hide_system(false);
    let initial = monitor.table("").unwrap().table.pids;
    let found = monitor.table("systemd").unwrap().table.rows.len();
    assert!(found > 0);

    monitor.hide_system(true);
    assert!(monitor.table("").unwrap().table.pids < initial);
    assert!(monitor.table("systemd").unwrap().table.rows.is_empty());
}

#[test]
fn connectors_end_at_last_sibling_and_continue_past_descendants() {
    assert_eq!(
        super::guide_paths([0, 1, 2, 2, 1, 0].into_iter()),
        vec![
            vec![],
            vec![true],
            vec![true, true],
            vec![true, false],
            vec![false],
            vec![]
        ]
    );
}

#[test]
fn toolbar_reads_latest_host_even_when_viewing_history() {
    let mut monitor = fixture();
    monitor.step(-1);
    assert!(monitor.host().unwrap().t > monitor.shown().unwrap().0.t);
    let usage = monitor.self_usage(true).unwrap();
    assert!(!usage.cpu.is_empty() && !usage.memory.is_empty());
}

#[test]
fn disabling_history_restores_live_and_stops_recording() {
    let mut monitor = fixture();
    monitor.step(-1);
    assert!(monitor.is_historical());
    monitor.set_history(syswatch_core::config::HistorySettings {
        keep_secs: 0,
        ..Default::default()
    });
    assert!(!monitor.is_historical());
    monitor.push(demo::at(21));
    monitor.step(-1);
    assert_eq!(monitor.shown().unwrap().0.t, demo::at(21).t);
    assert!(monitor.history_estimate().contains("off"));
}

#[test]
fn picking_a_recorded_moment_moves_the_displayed_sample() {
    let mut monitor = fixture();
    monitor.seek(0.);
    let start = monitor.shown().unwrap().0.t;
    monitor.seek(0.5);
    assert!(monitor.shown().unwrap().0.t > start);
    assert!((monitor.history_position() - 0.5).abs() < 0.1);
    monitor.seek(1.);
    assert_eq!(monitor.shown().unwrap().0.t, monitor.host().unwrap().t);
}

#[test]
fn keyboard_navigation_extends_the_visible_selection() {
    let mut monitor = fixture();
    assert!(monitor.navigate("Home", false));
    assert!(monitor.navigate("ArrowDown", true));
    let table = monitor.table("").unwrap().table;
    assert_eq!(table.selected, Some(1));
    assert_eq!(table.chosen.len(), 2);
}

#[test]
fn chart_click_between_recordings_picks_the_nearest_sample() {
    let mut monitor = fixture();
    let first = demo::at(0).t;
    monitor.look(first + std::time::Duration::from_millis(10));
    assert!(monitor.is_historical());
    assert_eq!(monitor.shown().unwrap().0.t, first);
}

#[test]
fn expanding_a_branch_recursively_and_paging_keep_the_selection_visible_in_the_tree() {
    let mut monitor = fixture();
    let table = monitor.table("").unwrap().table;
    let root = table
        .rows
        .iter()
        .find(|r| r.expandable)
        .unwrap()
        .key
        .clone();
    monitor.choose(root.clone(), false, false, false);
    monitor.branch_selected(true);
    let expanded = monitor.table("").unwrap().table;
    assert!(expanded.rows.iter().any(|r| r.depth > 1));
    monitor.page_rows(true, 3);
    assert_eq!(
        monitor.table("").unwrap().table.selected,
        Some(expanded.selected.unwrap() + 3)
    );
    monitor.set_branch(root, false, true);
    assert_eq!(
        monitor.table("").unwrap().table.rows.len(),
        table.rows.len()
    );
}

#[test]
fn moving_back_again_keeps_the_chart_window_frozen() {
    let mut monitor = fixture();
    let first = demo::at(0).t;
    monitor.look(first);
    let frozen = monitor.shown().unwrap().1.newest();
    monitor.push(demo::at(600));
    monitor.look(first);
    assert_eq!(monitor.shown().unwrap().1.newest(), frozen);
}

#[test]
fn collapsed_group_tracks_termination_until_the_process_exits() {
    use syswatch_core::signal::{termination::Termination, Refusal};
    let mut monitor = fixture();
    let table = monitor.table("").unwrap().table;
    let key = table.rows[table.selected.unwrap()].key.clone();
    let target = table.subject.unwrap().targets.into_iter().next().unwrap();
    let attempt = monitor.mark_termination(std::slice::from_ref(&target));
    assert_eq!(monitor.terminations.get(&key), Some(&Termination::Sending));
    let refusal = Refusal {
        target: target.clone(),
        reason: "Permission denied".into(),
    };
    monitor
        .terminations
        .finish(attempt, &[refusal], std::time::Instant::now());
    assert!(
        matches!(monitor.terminations.get(&key), Some(Termination::Failed {reason, ..}) if reason == "Permission denied")
    );
    let mut snapshot = demo::at(21);
    snapshot.procs.retain(|p| p.pid != target.pid);
    monitor.push(snapshot);
    assert_eq!(monitor.terminations.get(&key), None);
}

#[test]
fn holding_cpu_order_keeps_rows_in_place_as_samples_change() {
    let mut monitor = fixture();
    monitor.sort(Sort::Cpu);
    let rows = |m: &mut Monitor| {
        m.table("")
            .unwrap()
            .table
            .rows
            .into_iter()
            .map(|row| row.key)
            .collect::<Vec<_>>()
    };
    let original = rows(&mut monitor);
    let target = monitor.table("").unwrap().table.subject.unwrap().targets[0].pid;
    monitor.hold(Some(Sort::Cpu));
    let mut sample = demo::at(21);
    for p in &mut sample.procs {
        p.cpu_pct = if p.pid == target { 0. } else { 99. };
    }
    monitor.push(sample);
    assert_eq!(rows(&mut monitor), original);
    monitor.hold(None);
    assert_ne!(rows(&mut monitor), original);
}
