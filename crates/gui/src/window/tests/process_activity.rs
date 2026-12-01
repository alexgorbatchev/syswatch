use std::time::Duration;

use super::*;

#[gpui::test]
fn process_activity_follows_closed_branches_and_stops_requesting_frames(cx: &mut TestAppContext) {
    let initial = machine(2);
    let (view, monitor, cx) = open(cx, Some(initial.clone()));
    let tint = |cx: &mut VisualTestContext| cx.debug_bounds("process-activity-0");
    assert!(tint(cx).is_none());

    let mut after = initial.clone();
    after.t += Duration::from_secs(1);
    after.procs.push(process(120, 100, "worker", "repo00", 0.));
    monitor.update(cx, |monitor, cx| monitor.push(after, cx));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    let frames = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(frames > 0, "a sample should start the animation");
    cx.run_until_parked();
    let row = drawn("column-tree-row-", 0, "", &view, cx).unwrap();
    assert_eq!(tint(cx), Some(row));
    assert!(cx.debug_bounds("process-activity-1").is_none());
    assert_eq!(row_count(&view, cx), 2, "the branch stays closed");

    cx.executor().advance_clock(Duration::from_secs(5));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(tint(cx).is_none());
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}
