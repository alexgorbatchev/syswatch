use super::*;
use gpui::{point, TestAppContext};
use std::time::{Duration, Instant};

#[gpui::test]
fn launching_opens_one_window_and_samples_this_machine(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| launch(cx).unwrap());
    assert_eq!(cx.windows().len(), 1);
    let window = cx.windows()[0].downcast::<DenseView>().unwrap();
    let started = Instant::now();
    loop {
        cx.run_until_parked();
        let rows = window
            .read_with(cx, |view, cx| view.processes().read(cx).table().rows.len())
            .unwrap();
        if rows > 0 {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "no sample");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[gpui::test]
fn the_application_menu_quits(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| launch(cx).unwrap());
    cx.update(|cx| {
        let menus = cx.get_menus().unwrap();
        assert_eq!(menus.len(), 1);
        assert_eq!(menus[0].name, "SysWatch");
        assert!(matches!(
            &menus[0].items[..],
            [gpui::OwnedMenuItem::Action { name, action, .. }]
                if name == "Quit SysWatch" && action.partial_eq(&Quit)
        ));
        assert!(cx.is_action_available(&Quit));
    });
}

#[gpui::test]
fn a_live_monitor_pauses_its_collector(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let monitor = cx.new(|cx| Monitor::live(1000, cx));
    monitor.update(cx, |monitor, cx| monitor.toggle_pause(cx));
    assert!(monitor.read_with(cx, |monitor, _| monitor.paused()));
}

#[test]
fn the_window_opens_within_the_display() {
    for (display, expected) in [
        ((2560., 1440.), (580., 230., 1400., 940.)),
        ((1400., 980.), (0., 0., 1400., 940.)),
        ((1024., 668.), (0., 0., 1024., 628.)),
    ] {
        let menu_bar = point(px(0.), px(30.));
        let visible = Bounds::new(menu_bar, size(px(display.0), px(display.1)));
        let (x, y, width, height) = expected;
        assert_eq!(
            opening_bounds(visible),
            Bounds::new(menu_bar + point(px(x), px(y)), size(px(width), px(height))),
            "{display:?}"
        );
    }
    let tiny = Bounds::new(Default::default(), size(px(320.), px(240.)));
    assert_eq!(opening_bounds(tiny).size, WINDOW_MIN_SIZE);
}

#[test]
fn bundled_fonts_carry_the_family_the_views_ask_for() {
    let fonts = [
        &include_bytes!("../assets/fonts/MapleMonoNormal-NF-Regular.ttf")[..],
        include_bytes!("../assets/fonts/MapleMonoNormal-NF-Bold.ttf"),
    ];
    for font in fonts {
        // Name records store the family as UTF-16BE.
        let family: Vec<u8> = FONT.encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert!(font.windows(family.len()).any(|bytes| bytes == family));
    }
}
