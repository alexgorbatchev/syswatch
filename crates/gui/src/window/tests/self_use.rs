use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use super::fleet::open_all;
use super::*;

#[gpui::test]
fn self_usage_shows_beside_uptime_updates_across_views_and_hides_when_narrow(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open_all(cx);
    // Without a tracked self PID, the toolbar omits the readout.
    assert!(cx.debug_bounds("self-usage").is_none());

    let local = view.read_with(cx, |view, _| view.machines[0].monitor.clone());
    let mut base = machine(2);
    let mut own = process(4242, 1, "syswatch-gui", "repo00", 2.4);
    own.mem_rss = 256 * 1024 * 1024;
    let mut helper = process(4243, 4242, "nettop", "repo00", 320.0);
    helper.mem_rss = 8 * (1 << 20);
    base.procs.push(helper);
    base.procs.push(own);

    local.update(cx, |monitor, cx| {
        monitor.track_self(4242);
        monitor.push(base.clone(), cx);
    });
    cx.run_until_parked();

    let readout = local.read_with(cx, |monitor, _| monitor.self_use().unwrap().clone());
    assert_eq!(readout.cpu, "10%");
    assert_eq!(readout.memory, "264.0 MB");

    let usage = cx.debug_bounds("self-usage").expect("shown on All Hosts");
    let machines = cx.debug_bounds("machines").expect("machines dropdown");
    let group = cx
        .debug_bounds("toolbar-navigation")
        .expect("navigation group");
    let processes = cx.debug_bounds("toggle Processes").expect("last view");
    assert!(group.contains(&machines.center()));
    assert_eq!(
        processes.right(),
        machines.left(),
        "adjacent buttons in one group"
    );
    assert_eq!(machines.top(), processes.top());
    assert_eq!(machines.bottom(), processes.bottom());
    assert!(usage.left() - group.right() > px(100.));
    assert!(usage.right() <= px(1400.), "{usage:?}");

    let said = cx.debug_bounds("toolbar-said").expect("connected count");
    let own = cx.debug_bounds("divider-self").expect("line before uptime");
    let after = cx
        .debug_bounds("divider-said")
        .expect("line before actions");
    assert!(usage.right() <= own.left() && own.right() <= said.left());
    assert!(said.left() - usage.right() <= px(32.));
    assert!(said.right() <= after.left());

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
    assert_eq!(shown.cpu, "11%");
    assert_eq!(shown.memory, "2.0 GB");

    // Narrow windows hide the readout below 760px.
    cx.simulate_resize(size(px(760.), px(940.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("self-usage").is_some());
    // Without the uptime, one line is left before the actions.
    assert!(cx.debug_bounds("divider-self").is_none());
    assert!(cx.debug_bounds("divider-said").is_some());
    cx.simulate_resize(size(px(740.), px(940.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("self-usage").is_none());
    assert!(cx.debug_bounds("divider-said").is_none());
}

struct TooltipExample(std::sync::mpsc::Sender<gpui::SharedString>);

impl Render for TooltipExample {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let seen = self.0.clone();
        div()
            .size(px(100.))
            .id("font-example")
            .tooltip(ely_core::primitives::Tooltip::rich(move |_, _| {
                let seen = seen.clone();
                gpui::canvas(
                    move |_, window, _| seen.send(window.text_style().font_family),
                    |_, _, _, _| (),
                )
                .into_any_element()
            }))
    }
}

#[gpui::test]
fn ely_tooltip_uses_the_app_font(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx).expect("the app"));
    let (seen, found) = std::sync::mpsc::channel();
    let (_, cx) = cx.add_window_view(|_, _| TooltipExample(seen));
    cx.run_until_parked();
    cx.simulate_mouse_move(point(px(30.), px(30.)), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(found.try_recv().expect("a rendered tooltip"), crate::FONT);
}
