use std::cell::RefCell;
use std::time::Duration;

use async_channel::Sender;
use gpui::{px, size, Modifiers, TestAppContext, VisualTestContext};
use gpui_mobile_updater::{Notes, Update};

use super::*;
use crate::app::Phones;
use crate::tests::unreachable_hosts;

const MB: u64 = 1024 * 1024;

fn newer() -> Update {
    Update {
        version: "9.9.0".into(),
        notes: Notes::parse("Better:\n• Faster"),
        size: 20 * MB,
    }
}

type Asked = Rc<RefCell<Vec<Ask>>>;

fn open<'a>(
    hosts: &[&str],
    cx: &'a mut TestAppContext,
) -> (Sender<State>, Asked, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| crate::init(cx).unwrap());
    let hosts = unreachable_hosts(hosts, cx);
    let (reports, states) = async_channel::unbounded();
    let asked = Asked::default();
    let asks = Rc::clone(&asked);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let mut phones = Phones::new(hosts, "Pixel".into(), || None, window, cx);
        let updater = Updater {
            installed: "1.2.3".into(),
            states,
            ask: Rc::new(move |ask| asks.borrow_mut().push(ask)),
        };
        phones.update_with(updater, cx);
        phones
    });
    // Tall enough for everything.
    cx.simulate_resize(size(px(411.), px(2000.)));
    cx.run_until_parked();
    (reports, asked, cx)
}

fn report(reports: &Sender<State>, state: State, cx: &mut VisualTestContext) {
    reports.try_send(state).unwrap();
    cx.run_until_parked();
}

fn press(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn there(cx: &mut VisualTestContext) -> Vec<&'static str> {
    let parts = [
        "version-installed",
        "version-new",
        "update-text",
        "update-progress",
        "update-act",
        "update-wait",
        "update-cancel",
        "update-notes",
    ];
    parts
        .into_iter()
        .filter(|part| cx.debug_bounds(part).is_some())
        .collect()
}

#[gpui::test]
fn nothing_is_asked_until_the_button_is_pressed(cx: &mut TestAppContext) {
    let (_reports, asked, cx) = open(&[], cx);
    cx.executor().advance_clock(Duration::from_secs(3600));
    cx.run_until_parked();
    assert_eq!(there(cx), ["version-installed", "update-act"]);
    assert!(asked.borrow().is_empty());
    press("update-act", cx);
    assert_eq!(*asked.borrow(), [Ask::Check]);
}

#[gpui::test]
fn every_state_shows_the_versions_and_what_can_be_done(cx: &mut TestAppContext) {
    // Under hosts as well as where there are none.
    let (reports, asked, cx) = open(&["box"], cx);
    let new = newer;
    let failed = |reason| State::Failed(new(), reason);
    let cases: [(State, &[&str], Option<Ask>); 10] = [
        (State::Checking, &["update-wait"], None),
        (
            State::Current,
            &["update-text", "update-act"],
            Some(Ask::Check),
        ),
        (
            State::Unreachable,
            &["update-text", "update-act"],
            Some(Ask::Check),
        ),
        (
            State::Available(new()),
            &["version-new", "update-act", "update-notes"],
            Some(Ask::Install),
        ),
        // Releases from before notes were required.
        (
            State::Available(Update {
                notes: None,
                ..new()
            }),
            &["version-new", "update-act"],
            Some(Ask::Install),
        ),
        (
            State::Permission(new()),
            &["version-new", "update-text", "update-act", "update-cancel"],
            Some(Ask::Install),
        ),
        (
            State::Downloading {
                update: new(),
                done: 5 * MB,
            },
            &[
                "version-new",
                "update-text",
                "update-progress",
                "update-cancel",
            ],
            None,
        ),
        (
            State::Installing(new()),
            &["version-new", "update-text"],
            None,
        ),
        (
            State::Confirming(new()),
            &["version-new", "update-text", "update-act", "update-cancel"],
            Some(Ask::Install),
        ),
        (
            failed(Reason::Network),
            &["version-new", "update-text", "update-act", "update-cancel"],
            Some(Ask::Install),
        ),
    ];
    for (state, parts, act) in cases {
        let told = format!("{state:?}");
        report(&reports, state, cx);
        let shown = there(cx);
        assert_eq!(shown[0], "version-installed", "{told}");
        assert_eq!(shown[1..], *parts, "{told}");
        asked.borrow_mut().clear();
        if let Some(act) = act {
            press("update-act", cx);
            assert_eq!(asked.borrow_mut().split_off(0), [act], "{told}");
        }
        if parts.contains(&"update-cancel") {
            press("update-cancel", cx);
            assert_eq!(*asked.borrow(), [Ask::Cancel], "{told}");
        }
        if parts.contains(&"update-wait") {
            press("update-wait", cx);
            assert!(asked.borrow().is_empty(), "{told}");
        }
    }
}

#[test]
fn every_failure_has_its_own_words() {
    let reasons = [
        Reason::Network,
        Reason::Storage,
        Reason::Damaged,
        Reason::Rejected,
        Reason::Blocked,
        Reason::Incompatible,
        Reason::System,
    ];
    let mut words = std::collections::BTreeSet::new();
    for reason in reasons {
        let mut updates = Updates::new("1.2.3".into(), Rc::new(|_| {}));
        updates.report(State::Failed(newer(), reason));
        let (text, tint) = updates.told().text.unwrap();
        assert_eq!(tint, Tint::Wrong);
        words.insert(text);
    }
    assert_eq!(words.len(), reasons.len());
}
