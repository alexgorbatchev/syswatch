use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use super::fleet::open_all;
use super::*;

#[gpui::test]
fn self_usage_shows_in_top_right_updates_across_views_and_hides_when_narrow(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open_all(cx);
    // Without a tracked self PID, the toolbar omits the readout.
    assert!(cx.debug_bounds("self-usage").is_none());

    let local = view.read_with(cx, |view, _| view.machines[0].monitor.clone());
    let mut base = machine(2);
    let mut own = process(4242, 1, "syswatch-gui", "repo00", 2.4);
    own.mem_rss = 256 * 1024 * 1024;
    base.procs.push(own);

    local.update(cx, |monitor, cx| {
        monitor.track_self(4242);
        monitor.push(base.clone(), cx);
    });
    cx.run_until_parked();

    let usage = cx.debug_bounds("self-usage").expect("shown on All Hosts");
    let machines = cx.debug_bounds("machines").expect("machines dropdown");
    assert!(
        usage.left() > machines.right(),
        "self usage should sit at the far right of the toolbar: {usage:?} vs {machines:?}"
    );
    assert!(usage.right() <= px(1400.), "{usage:?}");

    // Hovering displays the tooltip without error.
    cx.simulate_mouse_move(usage.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("self-usage-tip").is_some());

    // Switching to a remote host keeps local self-usage visible and only wakes
    // MainWindow when the formatted readout actually changes.
    view.update(cx, |view, cx| view.show_host("web", cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("self-usage").is_some());

    let wakes = Rc::new(Cell::new(0usize));
    let seen = wakes.clone();
    let _obs = cx.update(|_, cx| cx.observe(&view, move |_, _| seen.set(seen.get() + 1)));

    // Same self CPU and RSS: MainWindow stays quiet while showing another host.
    let mut same = base.clone();
    same.t += Duration::from_secs(1);
    local.update(cx, |monitor, cx| monitor.push(same, cx));
    cx.run_until_parked();
    assert_eq!(
        wakes.get(),
        0,
        "unchanged self-usage must not redraw remote view"
    );

    // Busy self CPU + high RSS exercises warning/critical tones and updates the toolbar.
    let mut busy = base.clone();
    busy.t += Duration::from_secs(2);
    let own = busy.procs.last_mut().unwrap();
    own.cpu_pct = 35.0;
    own.mem_rss = 2 * GIB;
    local.update(cx, |monitor, cx| monitor.push(busy, cx));
    cx.run_until_parked();
    assert_eq!(wakes.get(), 1, "changed self-usage updates the toolbar");
    let shown = view.read_with(cx, |view, cx| view.shown(cx).self_use.unwrap());
    assert_eq!(shown.cpu, "35.0%");
    assert_eq!(shown.memory, "2.0 GB");

    // Narrow windows hide the readout below 760px.
    cx.simulate_resize(size(px(760.), px(940.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("self-usage").is_some());
    cx.simulate_resize(size(px(740.), px(940.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("self-usage").is_none());
}
