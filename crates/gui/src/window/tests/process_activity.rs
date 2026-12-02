use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use super::*;

#[gpui::test]
fn process_activity_follows_closed_branches_and_paces_redraws(cx: &mut TestAppContext) {
    let initial = machine(2);
    let (view, monitor, cx) = open(cx, Some(initial.clone()));
    let tint = |cx: &mut VisualTestContext| cx.debug_bounds("process-activity-0");
    assert!(tint(cx).is_none());

    let notifies = Rc::new(Cell::new(0usize));
    let seen = notifies.clone();
    let processes = view.read_with(cx, |view, _| view.processes().clone());
    let _obs = cx.update(|_, cx| cx.observe(&processes, move |_, _| seen.set(seen.get() + 1)));

    let mut after = initial.clone();
    after.t += Duration::from_secs(1);
    after.procs.push(process(120, 100, "worker", "repo00", 0.));
    monitor.update(cx, |monitor, cx| monitor.push(after, cx));
    cx.run_until_parked();

    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    let row = drawn("column-tree-row-", 0, "", &view, cx).unwrap();
    assert_eq!(tint(cx), Some(row));
    assert!(cx.debug_bounds("process-activity-1").is_none());
    assert_eq!(row_count(&view, cx), 2, "the branch stays closed");

    // Drain any one-shot layout callbacks, then verify an active pulse does not
    // keep scheduling on_next_frame redraws at display refresh rate.
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert_eq!(tint(cx), Some(row));
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "active pulse must not lock GPUI into 60 Hz on_next_frame redraws"
    );

    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(tint(cx).is_none());
    assert!(
        notifies.get() <= 10,
        "single-process pulse should trigger bounded paced redraws, got {}",
        notifies.get()
    );
    let settled = notifies.get();
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(
        notifies.get(),
        settled,
        "settled pulse must not keep waking"
    );
}

#[gpui::test]
fn offscreen_process_activity_does_not_schedule_redraws(cx: &mut TestAppContext) {
    let initial = machine(80);
    let (view, monitor, cx) = open(cx, Some(initial.clone()));
    let processes = view.read_with(cx, |view, _| view.processes().clone());

    let mut after = initial.clone();
    after.t += Duration::from_secs(1);
    after
        .procs
        .push(process(9_999, 258, "worker", "repo79", 0.));
    monitor.update(cx, |monitor, cx| monitor.push(after, cx));
    cx.run_until_parked();

    let notifies = Rc::new(Cell::new(0usize));
    let seen = notifies.clone();
    let _obs = cx.update(|_, cx| cx.observe(&processes, move |_, _| seen.set(seen.get() + 1)));

    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(
        notifies.get(),
        0,
        "off-screen process churn should not wake the view"
    );
}

#[gpui::test]
fn fleet_process_activity_paces_redraws_and_stops_when_hidden(cx: &mut TestAppContext) {
    let (view, cx) = super::fleet::open_all(cx);
    let tint = |cx: &mut VisualTestContext| cx.debug_bounds("process-activity-0");
    assert!(tint(cx).is_none());

    let fleet = view.read_with(cx, |view, _| view.fleet.clone());
    let local = view.read_with(cx, |view, _| view.machines[0].monitor.clone());

    let notifies = Rc::new(Cell::new(0usize));
    let seen = notifies.clone();
    let _obs = cx.update(|_, cx| cx.observe(&fleet, move |_, _| seen.set(seen.get() + 1)));

    let mut after = local.read_with(cx, |monitor, _| (**monitor.latest().unwrap()).clone());
    after.t += Duration::from_secs(1);
    after.procs.push(process(555, 100, "worker", "repo00", 0.));
    local.update(cx, |monitor, cx| monitor.push(after, cx));
    cx.run_until_parked();

    // Fleet coalesces samples up to TOGETHER (1s) before rebuilding if it just drew.
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    assert!(tint(cx).is_some(), "fleet row tints on local churn");

    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "fleet pulse must not re-arm 60 Hz on_next_frame callbacks"
    );

    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(tint(cx).is_none());
    assert!(
        notifies.get() <= 12,
        "fleet pulse should pace redraws, got {}",
        notifies.get()
    );

    // Switching away from All Hosts cancels any active activity wake timer.
    let mut more = local.read_with(cx, |monitor, _| (**monitor.latest().unwrap()).clone());
    more.t += Duration::from_secs(10);
    more.procs.push(process(556, 100, "worker2", "repo00", 0.));
    local.update(cx, |monitor, cx| monitor.push(more, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("1");
    cx.run_until_parked();
    let hidden = notifies.get();
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(
        notifies.get(),
        hidden,
        "hidden fleet must not wake for process activity"
    );
}
