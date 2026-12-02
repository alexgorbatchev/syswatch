use syswatch_pairing::{take, Offer, Phone, Problem};

use super::hosts::Lab;
use super::menu::wait;
use super::*;
use crate::window::phone::PhoneDialog;

/// Tells the way to hosts, and adds keys in a home of each.
const SSH: &str = r#"#!/bin/sh
here=$(dirname "$0")
for last; do :; done
if [ "$1" = -G ]; then
  [ "$last" != odd ] || exit 1
  [ "$last" != web ] || jump='proxyjump door'
  printf 'user me\nhostname %s.example\nport 22\nuserknownhostsfile /known\n%s\n' "$last" "$jump"
  exit 0
fi
for word; do host=$before; before=$word; done
[ "$host" != db ] || { echo 'Permission denied' >&2; exit 255; }
export HOME="$here/home-$host"
mkdir -p "$HOME"
eval "$last"
"#;

fn lab(hosts: &str) -> Lab {
    let lab = Lab::new("");
    std::fs::remove_file(lab.path("ssh")).unwrap();
    lab.write("ssh", SSH);
    lab.write("ssh-keygen", "#!/bin/sh\necho 'h ssh-ed25519 AAAAhost'\n");
    lab.write("hosts.json", hosts);
    lab
}

const HOSTS: &str = r#"{"hosts": [
    {"name": "web", "destination": {"alias": "web"}},
    {"name": "db", "destination": {"alias": "db"}},
    {"name": "odd", "destination": {"alias": "odd"}}
]}"#;

fn phone(key: &str) -> Phone {
    Phone {
        name: "Pixel 7".into(),
        key: key.into(),
    }
}

fn press(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn dialog(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Option<Entity<PhoneDialog>> {
    view.read_with(cx, |view, _| view.phone().cloned())
}

/// Open the dialog and wait for its code.
fn open(
    view: &Entity<MainWindow>,
    cx: &mut VisualTestContext,
) -> (Entity<PhoneDialog>, u16, String) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.run(Command::ManageHosts, window, cx));
    });
    cx.run_until_parked();
    press("hosts-phone", cx);
    let dialog = dialog(view, cx).expect("the dialog");
    let waiting = |cx: &mut VisualTestContext| dialog.read_with(cx, |d, _| d.waiting());
    wait("code", cx, |cx| waiting(cx).is_some());
    let (port, code) = waiting(cx).unwrap();
    (dialog, port, code)
}

fn taken(port: u16, code: &str, phone: &Phone) -> Result<Offer, Problem> {
    take("127.0.0.1", port, code, phone)
}

#[gpui::test]
fn a_phone_takes_the_hosts_and_is_let_in(cx: &mut TestAppContext) {
    let lab = lab(HOSTS);
    let (view, _, cx) = lab.open(cx);
    let (dialog, port, code) = open(&view, cx);
    assert!(cx.debug_bounds("phone-code").is_some());
    let offer = taken(port, &code, &phone("ssh-ed25519 AAAAphone")).unwrap();
    assert_eq!(offer.computer, "box");
    let names: Vec<_> = offer.routes.iter().map(|route| &route.name).collect();
    assert_eq!(names, ["web", "db"]);
    let door = &offer.routes[0].hops[0];
    assert_eq!((door.host.as_str(), door.keys.len()), ("door.example", 1));
    assert_eq!(offer.left_out[0].0, "odd");
    wait("phone", cx, |cx| {
        dialog.read_with(cx, |d, _| d.let_in_so_far().is_some())
    });
    cx.run_until_parked();
    // Nothing is listened to any more, and no host was told. The listener
    // closes on its own thread: one that comes while it does is cut off,
    // never let in.
    wait("the door closed", cx, |_| {
        match taken(port, &code, &phone("k")) {
            Err(Problem::Unreachable(_)) => true,
            Ok(offer) => panic!("let in after the dialog: {offer:?}"),
            Err(_) => false,
        }
    });
    assert!(!lab.path("home-web").exists());
    press("phone-let-in", cx);
    let so_far = |cx: &mut VisualTestContext| {
        dialog.read_with(cx, |d, _| {
            d.let_in_so_far().map(|(told, all)| (told.to_vec(), all))
        })
    };
    wait("end", cx, |cx| so_far(cx).unwrap().1);
    let (let_in, _) = so_far(cx).unwrap();
    let outcomes: Vec<_> = let_in
        .iter()
        .map(|(name, outcome)| (name.as_str(), outcome.is_ok()))
        .collect();
    assert_eq!(outcomes, [("web", true), ("db", false), ("door", true)]);
    assert!(!lab.path("home-odd").exists(), "it was left out");
    let keys = std::fs::read_to_string(lab.path("home-web/.ssh/authorized_keys")).unwrap();
    assert_eq!(keys, "restrict ssh-ed25519 AAAAphone syswatch-Pixel-7\n");
    cx.run_until_parked();
    press("phone-close", cx);
    assert!(view.read_with(cx, |view, _| view.dialog.is_none()));
}

#[gpui::test]
fn another_code_is_told_and_takes_nothing(cx: &mut TestAppContext) {
    let lab = lab(HOSTS);
    let (view, _, cx) = lab.open(cx);
    let (dialog, port, code) = open(&view, cx);
    let wrong = if code == "000000" { "000001" } else { "000000" };
    let outcome = taken(port, wrong, &phone("ssh-ed25519 AAAA"));
    assert_eq!(outcome.unwrap_err(), Problem::WrongCode);
    cx.run_until_parked();
    assert!(dialog.read_with(cx, |d, _| d.waiting()).is_some());
    // Closed, it is not there.
    press("phone-close", cx);
    drop(dialog);
    cx.update(|_, _| {});
    wait("end", cx, |_| {
        matches!(
            taken(port, &code, &phone("k")),
            Err(Problem::Unreachable(_))
        )
    });
}

#[gpui::test]
fn a_key_that_is_none_is_not_passed_on(cx: &mut TestAppContext) {
    let lab = lab(HOSTS);
    let (view, _, cx) = lab.open(cx);
    let (dialog, port, code) = open(&view, cx);
    taken(port, &code, &phone("'; rm -rf ~")).unwrap();
    wait("phone", cx, |cx| {
        dialog.read_with(cx, |d, _| d.let_in_so_far().is_some())
    });
    cx.run_until_parked();
    press("phone-let-in", cx);
    assert!(dialog.read_with(cx, |d, _| d.let_in_so_far().is_none()));
    assert!(!lab.path("home-web").exists());
    press("phone-close", cx);
}

#[gpui::test]
fn without_hosts_there_is_nothing_to_hand_over(cx: &mut TestAppContext) {
    let (view, _, cx) = super::open(cx, Some(machine(3)));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.run(Command::ManageHosts, window, cx));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("hosts-phone").is_none());
}
