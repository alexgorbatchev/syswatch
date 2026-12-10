use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant, SystemTime};

use gpui::{point, size, Modifiers, PlatformInput, TestAppContext, VisualTestContext};
use syswatch_core::collect::{ProcTick, ProjectIdentity, Snapshot};
use syswatch_core::order::Sort;
use syswatch_core::remote::askpass::{Prompt, Question};
use syswatch_core::remote::{Carrier, Connection, Event, Field, Measure, Measuring, Way};
use syswatch_core::signal::Refusal;
use syswatch_gui::monitor::Signalled;
use syswatch_pairing::{Event as Told, Found, Listener, Offer};

use super::*;
use crate::tests::{route, unreachable_hosts};

const GIB: u64 = 1024 * 1024 * 1024;

fn process(pid: u32, name: &str, repo: &str) -> ProcTick {
    ProcTick {
        pid,
        ppid: 1,
        name: name.into(),
        cmd: format!("{name} --serve"),
        exe: Some(format!("/usr/bin/{name}")),
        cwd: Some(format!("/work/{repo}")),
        start_time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
        project: Some(ProjectIdentity {
            host: "github.com".into(),
            repo: format!("owner/{repo}"),
            checkout: format!("/work/{repo}"),
        }),
        mem_rss: u64::from(pid) * GIB / 1000,
        state: 'S',
        ..Default::default()
    }
}

fn machine(pids: &[(u32, &str, &str)]) -> Snapshot {
    let mut snap = Snapshot {
        t: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_003_600),
        ..Snapshot::default()
    };
    snap.host.hostname = "box".into();
    snap.host.os = "Ubuntu 24.04".into();
    snap.cpu.usage_pct = 43.7;
    snap.cpu.per_core = vec![50.0; 8];
    snap.mem.total_bytes = 124 * GIB;
    snap.mem.used_bytes = 34 * GIB;
    let procs = pids.iter();
    snap.procs = procs
        .map(|(pid, name, repo)| process(*pid, name, repo))
        .collect();
    snap
}

const PIDS: [(u32, &str, &str); 4] = [
    (100, "zed", "api"),
    (101, "helper", "api"),
    (200, "node", "shop"),
    (201, "caddy", "shop"),
];

fn no_finder() -> Option<Finder> {
    None
}

fn open<'a>(
    names: &[&str],
    cx: &'a mut TestAppContext,
) -> (Entity<Phones>, Entity<Hosts>, &'a mut VisualTestContext) {
    // Connections report from threads of their own.
    cx.executor().allow_parking();
    cx.update(|cx| crate::init(cx).unwrap());
    let hosts = unreachable_hosts(names, cx);
    let shown = hosts.clone();
    let (view, cx) =
        cx.add_window_view(|window, cx| Phones::new(shown, "Pixel".into(), no_finder, window, cx));
    cx.simulate_resize(size(px(411.), px(915.)));
    cx.run_until_parked();
    (view, hosts, cx)
}

fn monitor(hosts: &Entity<Hosts>, name: &str, cx: &mut VisualTestContext) -> Entity<Monitor> {
    hosts.read_with(cx, |hosts, _| hosts.get(name).unwrap().monitor.clone())
}

/// Have a host measured.
fn measure(hosts: &Entity<Hosts>, name: &str, snap: Snapshot, cx: &mut VisualTestContext) {
    let live = Status::Live(Measure::Shell { installable: false });
    monitor(hosts, name, cx).update(cx, |monitor, cx| {
        monitor.take(Event::Status(live), cx);
        monitor.push(snap, cx);
    });
    cx.run_until_parked();
}

fn end(hosts: &Entity<Hosts>, name: &str, why: &str, cx: &mut VisualTestContext) {
    let ended = Event::Status(Status::Ended(why.into()));
    monitor(hosts, name, cx).update(cx, |monitor, cx| monitor.take(ended, cx));
    cx.run_until_parked();
}

fn there(selector: &str, cx: &mut VisualTestContext) -> bool {
    let selector: &'static str = selector.to_owned().leak();
    cx.debug_bounds(selector).is_some()
}

fn press(selector: &str, cx: &mut VisualTestContext) {
    let selector: &'static str = selector.to_owned().leak();
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn back(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
}

fn screen(view: &Entity<Phones>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |view, _| view.screen().clone())
}

fn notice(view: &Entity<Phones>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |view, _| {
        view.notice.as_ref().map(|(text, _)| text.clone())
    })
}

fn names(hosts: &Entity<Hosts>, cx: &mut VisualTestContext) -> Vec<String> {
    hosts.read_with(cx, |hosts, _| {
        let machines = hosts.machines().iter();
        machines.map(|machine| machine.name().to_owned()).collect()
    })
}

fn rows(list: &Entity<List>, cx: &mut VisualTestContext) -> Vec<String> {
    list.read_with(cx, |list, _| {
        let rows = list.table().rows.iter();
        rows.map(|row| row.text()).collect()
    })
}

fn wait(
    what: &str,
    cx: &mut VisualTestContext,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let started = Instant::now();
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Open a host that is measured.
fn at_host(
    cx: &mut TestAppContext,
) -> (
    Entity<Phones>,
    Entity<Hosts>,
    Entity<List>,
    &mut VisualTestContext,
) {
    let (view, hosts, cx) = open(&["box"], cx);
    measure(&hosts, "box", machine(&PIDS), cx);
    press("host-box", cx);
    let Screen::Host(_, list) = screen(&view, cx) else {
        panic!("the host");
    };
    (view, hosts, list, cx)
}

#[gpui::test]
fn hosts_tell_where_they_stand(cx: &mut TestAppContext) {
    let (view, hosts, cx) = open(&["box", "web"], cx);
    assert!(!there("way-pair", cx), "there are hosts");
    measure(&hosts, "box", machine(&PIDS), cx);
    end(&hosts, "web", "web does not answer", cx);
    assert!(!there("connect-box", cx) && there("connect-web", cx));
    press("connect-web", cx);
    let status = monitor(&hosts, "web", cx).read_with(cx, |m, _| m.status().cloned());
    assert_eq!(status, Some(Status::Connecting));
    assert!(
        matches!(screen(&view, cx), Screen::Hosts),
        "the tile was not pressed"
    );
}

#[gpui::test]
fn without_hosts_there_are_ways_to_them(cx: &mut TestAppContext) {
    let (view, _, cx) = open(&[], cx);
    press("way-key", cx);
    assert!(there("key", cx));
    press("copy-key", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert!(copied.unwrap().starts_with("restrict ssh-ed25519 "));
    assert_eq!(notice(&view, cx).as_deref(), Some("Copied"));
    assert!(!there("key", cx));
    press("notice", cx);
    assert_eq!(notice(&view, cx), None);
    press("way-form", cx);
    assert!(matches!(screen(&view, cx), Screen::Form(_)));
    back(cx);
    press("add", cx);
    assert!(there("over-body", cx));
    back(cx);
    assert!(!there("over-body", cx));
    assert!(matches!(screen(&view, cx), Screen::Hosts));
}

#[gpui::test]
fn what_is_said_goes_by_itself(cx: &mut TestAppContext) {
    let (view, _, cx) = open(&[], cx);
    view.update(cx, |view, cx| view.tell("Well".into(), cx));
    cx.run_until_parked();
    assert!(there("notice", cx));
    cx.executor().advance_clock(NOTICE);
    cx.run_until_parked();
    assert!(!there("notice", cx));
}

#[gpui::test]
fn a_container_name_and_id_fit_one_touch_row(cx: &mut TestAppContext) {
    let (_, hosts, cx) = open(&["box"], cx);
    let mut snap = machine(&[(100, "postgres", "api")]);
    let id = "a".repeat(64);
    snap.procs[0].docker_container = Some(id.clone());
    snap.containers.insert(
        id,
        syswatch_core::collect::DockerMetadata {
            name: "storefront-db-1".into(),
            ..Default::default()
        },
    );
    measure(&hosts, "box", snap, cx);
    press("host-box", cx);
    press("open-Docker", cx);
    let row = cx
        .debug_bounds("row-storefront-db-1 · aaaaaaaaaaaa")
        .unwrap();
    let name = cx.debug_bounds("container-name").expect("container name");
    let id = cx.debug_bounds("container-id").expect("container ID");
    assert_eq!(row.size.height, crate::parts::TOUCH);
    assert!(row.top() <= name.top() && name.bottom() <= id.top() && id.bottom() <= row.bottom());
    assert_eq!(name.left(), id.left());
}

#[gpui::test]
fn a_host_shows_its_processes(cx: &mut TestAppContext) {
    let (view, _, list, cx) = at_host(cx);
    assert_eq!(rows(&list, cx), ["owner/api", "owner/shop"]);
    assert!(there("tile-CPU", cx) && there("tile-Memory", cx));
    press("open-owner/api", cx);
    assert_eq!(rows(&list, cx).len(), 3, "its checkout");
    assert!(matches!(screen(&view, cx), Screen::Host(..)), "only opened");
    press("open-owner/api", cx);
    assert_eq!(rows(&list, cx).len(), 2);
    press("sort-Memory", cx);
    assert_eq!(rows(&list, cx), ["owner/shop", "owner/api"]);
    press("sort-Memory", cx);
    assert_eq!(rows(&list, cx), ["owner/api", "owner/shop"]);
    press("sort-Age", cx);
    assert!(!there("sort-Memory", cx), "ages are told in its place");
    let kept = view.read_with(cx, |view, cx| view.hosts.read(cx).store().sort());
    assert_eq!(kept, Sort::Age);
    press("sort-Default", cx);
    assert!(there("sort-Memory", cx));
    press("sort-CPU", cx);
    back(cx);
    assert!(matches!(screen(&view, cx), Screen::Hosts));
}

#[gpui::test]
fn a_row_tells_what_is_known(cx: &mut TestAppContext) {
    let (view, hosts, _, cx) = at_host(cx);
    press("row-owner/api", cx);
    assert!(matches!(screen(&view, cx), Screen::Row(..)));
    press("copy", cx);
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap();
    assert!(copied.starts_with("owner/api (Repository)"), "{copied}");
    // Its processes end while it is shown: what was known stays, with a word over it.
    measure(&hosts, "box", machine(&PIDS[2..]), cx);
    assert!(there("row-gone", cx) && there("tile-CPU", cx));
    let title = |cx: &mut VisualTestContext| {
        let Screen::Row(_, list, _) = screen(&view, cx) else {
            panic!("the row");
        };
        list.read_with(cx, |list, _| list::title(list).unwrap().0)
    };
    assert_eq!(title(cx), "owner/api");
    press("gone", cx);
    assert!(!there("row-gone", cx));
    assert!(matches!(screen(&view, cx), Screen::Host(..)));
    press("row-owner/shop", cx);
    assert!(!there("row-gone", cx));
    measure(&hosts, "box", machine(&PIDS[..2]), cx);
    back(cx);
    assert!(
        matches!(screen(&view, cx), Screen::Host(..)),
        "back goes as far"
    );
}

#[gpui::test]
fn a_row_that_was_ended_here_is_left_at_once(cx: &mut TestAppContext) {
    let (view, hosts, _, cx) = at_host(cx);
    let (connection, _asked) = helper();
    let monitor = monitor(&hosts, "box", cx);
    monitor.update(cx, |monitor, cx| monitor.connect(connection, cx));
    wait("connection", cx, |cx| {
        let status = monitor.read_with(cx, |monitor, _| monitor.status().cloned());
        status == Some(Status::Live(Measure::Helper))
    });
    press("row-owner/api", cx);
    press("kill", cx);
    press("signal-TERM", cx);
    press("signal-confirm", cx);
    monitor.update(cx, |monitor, cx| monitor.push(machine(&PIDS), cx));
    cx.run_until_parked();
    assert!(
        matches!(screen(&view, cx), Screen::Row(..)),
        "it still runs"
    );
    monitor.update(cx, |monitor, cx| monitor.push(machine(&PIDS[2..]), cx));
    cx.run_until_parked();
    assert!(matches!(screen(&view, cx), Screen::Host(..)));
    assert!(!there("row-gone", cx));
}

#[gpui::test]
fn a_host_that_was_never_measured_has_no_screen(cx: &mut TestAppContext) {
    let (view, hosts, cx) = open(&["box"], cx);
    press("host-box", cx);
    assert!(matches!(screen(&view, cx), Screen::Hosts));
    assert!(there("over-body", cx) && there("host-remove", cx));
    assert!(!there("host-key", cx));
    end(&hosts, "box", &format!("box {}", ssh::UNKNOWN), cx);
    press("host-key", cx);
    assert!(there("key", cx));
    press("cancel", cx);
    press("key-box", cx);
    assert!(there("key", cx));
    back(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.show_host("box", window, cx)));
    cx.run_until_parked();
    press("host-connect", cx);
    let status = monitor(&hosts, "box", cx).read_with(cx, |m, _| m.status().cloned());
    assert_eq!(status, Some(Status::Connecting));
    assert!(!there("over-body", cx));
}

struct Nowhere;

impl Way for Nowhere {
    fn end(&self) {}

    fn wait(&self) -> Option<i32> {
        None
    }
}

#[gpui::test]
fn processes_are_signalled_once_that_is_confirmed(cx: &mut TestAppContext) {
    let (view, hosts, _, cx) = at_host(cx);
    press("row-owner/api", cx);
    press("kill", cx);
    assert!(there("over-body", cx));
    press("signal-TERM", cx);
    let asked = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| match &view.over {
            Some(Over::Signal(signal, targets)) => Some((*signal, targets.len())),
            _ => None,
        })
    };
    assert_eq!(asked(cx), Some((Signal::Terminate, 2)));
    press("cancel", cx);
    assert_eq!(asked(cx), None);
    press("kill", cx);
    // Beside it.
    cx.simulate_click(point(px(200.), px(60.)), Modifiers::none());
    cx.run_until_parked();
    assert!(!there("over-body", cx));
    press("kill", cx);
    back(cx);
    assert!(!there("over-body", cx) && there("kill", cx));
    let monitor = monitor(&hosts, "box", cx);
    let (connection, asked) = helper();
    monitor.update(cx, |monitor, cx| monitor.connect(connection, cx));
    wait("connection", cx, |cx| {
        let status = monitor.read_with(cx, |monitor, _| monitor.status().cloned());
        status == Some(Status::Live(Measure::Helper))
    });
    press("kill", cx);
    press("signal-KILL", cx);
    press("signal-confirm", cx);
    assert!(!there("over-body", cx));
    let request = asked.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(
        request.contains("\"kill\"") && request.contains("101"),
        "{request}"
    );
    // One that went meanwhile is not told.
    press("kill", cx);
    press("signal-KILL", cx);
    hosts.update(cx, |hosts, cx| hosts.leave("box", cx));
    cx.run_until_parked();
    press("signal-confirm", cx);
    assert!(asked.recv_timeout(Duration::from_millis(50)).is_err());
}

/// A host whose helper measures nothing, and what it is asked.
fn helper() -> (Connection, std::sync::mpsc::Receiver<String>) {
    let (near, far) = UnixStream::pair().unwrap();
    let (tx, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut from = BufReader::new(far.try_clone().unwrap());
        let mut to = far;
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        let mut script = vec![0; line.trim().parse().unwrap()];
        from.read_exact(&mut script).unwrap();
        let script = String::from_utf8(script).unwrap();
        let token = script.lines().find_map(|line| line.strip_prefix("token="));
        writeln!(to, "@@{} host - yes Linux x86_64", token.unwrap()).unwrap();
        line.clear();
        from.read_line(&mut line).unwrap();
        writeln!(to, "{{\"hello\":{{\"version\":\"1\"}}}}").unwrap();
        for line in from.lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let measuring = Measuring {
        helpers: Default::default(),
        tick_ms: 1000,
    };
    let connection = Connection::through(measuring, move |_| {
        Ok(Carrier {
            input: Box::new(near.try_clone()?),
            output: Box::new(near),
            problems: Box::new(std::io::empty()),
            way: Box::new(Nowhere),
        })
    });
    (connection, asked)
}

#[gpui::test]
fn a_row_that_changed_meanwhile_is_not_signalled(cx: &mut TestAppContext) {
    let (view, hosts, _, cx) = at_host(cx);
    press("row-owner/api", cx);
    press("kill", cx);
    measure(&hosts, "box", machine(&PIDS[2..]), cx);
    assert!(there("row-gone", cx) && !there("signal-TERM", cx));
    // Not even by one who was asked before.
    view.update(cx, |view, cx| view.ask_to_signal(Signal::Terminate, cx));
    assert!(view.read_with(cx, |view, _| view.over.is_none()));
}

#[gpui::test]
fn what_became_of_a_signal_is_told(cx: &mut TestAppContext) {
    let (view, hosts, cx) = open(&["box"], cx);
    let target = Target {
        pid: 7,
        start: None,
        name: "zed".into(),
    };
    let refused = Refusal {
        target,
        reason: "not permitted".into(),
    };
    for (refusals, expected) in [
        (Vec::new(), "Asked 1 process to exit"),
        (
            vec![refused],
            "The process was not signalled: zed (7): not permitted",
        ),
    ] {
        monitor(&hosts, "box", cx).update(cx, |_, cx| {
            cx.emit(Signalled {
                signal: Signal::Terminate,
                asked: 1,
                refusals,
            });
        });
        cx.run_until_parked();
        assert_eq!(notice(&view, cx).as_deref(), Some(expected));
    }
}

#[gpui::test]
fn a_host_is_left_and_removed(cx: &mut TestAppContext) {
    let (view, hosts, _, cx) = at_host(cx);
    press("more", cx);
    press("host-connect", cx);
    let status = |cx: &mut VisualTestContext| {
        monitor(&hosts, "box", cx).read_with(cx, |m, _| m.status().cloned())
    };
    assert_eq!(status(cx), Some(Status::Ended("Disconnected".into())));
    // Nobody wants it until they say so.
    cx.executor().advance_clock(Duration::from_secs(300));
    cx.run_until_parked();
    assert_eq!(status(cx), Some(Status::Ended("Disconnected".into())));
    hosts.update(cx, |hosts, cx| {
        hosts.rest(cx);
        hosts.wake(cx);
    });
    assert_eq!(status(cx), Some(Status::Ended("Disconnected".into())));
    press("more", cx);
    press("host-connect", cx);
    assert_eq!(status(cx), Some(Status::Connecting));
    press("more", cx);
    press("host-remove", cx);
    press("cancel", cx);
    assert_eq!(names(&hosts, cx), ["box"]);
    press("more", cx);
    press("host-remove", cx);
    press("remove-confirm", cx);
    assert!(names(&hosts, cx).is_empty());
    assert!(matches!(screen(&view, cx), Screen::Hosts));
}

#[gpui::test]
fn a_host_that_fails_is_tried_again_for_a_while(cx: &mut TestAppContext) {
    let (_, hosts, cx) = open(&["box"], cx);
    let connecting = |cx: &mut VisualTestContext| {
        let status = monitor(&hosts, "box", cx).read_with(cx, |m, _| m.status().cloned());
        status == Some(Status::Connecting)
    };
    for after in [3, 5, 10, 20, 30, 60] {
        end(&hosts, "box", "no route", cx);
        cx.executor().advance_clock(Duration::from_secs(after - 1));
        cx.run_until_parked();
        assert!(!connecting(cx), "too early");
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert!(connecting(cx), "after {after}");
    }
    end(&hosts, "box", "no route", cx);
    cx.executor().advance_clock(Duration::from_secs(600));
    cx.run_until_parked();
    assert!(!connecting(cx), "people have to say so");
    press("connect-box", cx);
    assert!(connecting(cx));
    // Live, it begins anew.
    measure(&hosts, "box", machine(&PIDS), cx);
    end(&hosts, "box", "lost", cx);
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert!(connecting(cx));
}

/// Have a host ask something, and tell the answer.
fn ask(
    hosts: &Entity<Hosts>,
    question: Question,
    cx: &mut VisualTestContext,
) -> async_channel::Receiver<String> {
    let (tx, answers) = std::sync::mpsc::channel();
    let measuring = Measuring {
        helpers: Default::default(),
        tick_ms: 1000,
    };
    let connection = Connection::through(measuring, move |questions| {
        let _ = tx.send(questions.ask(question));
        Err(std::io::Error::other("only asks"))
    });
    let answers = answers.recv().unwrap();
    let prompt: Prompt = loop {
        match connection.events().recv_blocking().unwrap() {
            Event::Prompt(prompt) => break prompt,
            _ => continue,
        }
    };
    let monitor = monitor(hosts, "box", cx);
    monitor.update(cx, |monitor, cx| monitor.take(Event::Prompt(prompt), cx));
    cx.run_until_parked();
    answers
}

#[gpui::test]
fn what_a_host_asks_is_answered(cx: &mut TestAppContext) {
    let (_, hosts, cx) = open(&["box"], cx);
    let answers = ask(&hosts, Question::secret("Password:"), cx);
    assert!(there("question-body", cx) && there("answer", cx));
    cx.simulate_input("sesame");
    press("accept", cx);
    assert_eq!(answers.recv_blocking().unwrap(), "sesame");
    assert!(!there("question-body", cx));
    let answers = ask(&hosts, Question::secret("Password:"), cx);
    cx.simulate_input("again");
    cx.simulate_keystrokes("enter");
    assert_eq!(answers.recv_blocking().unwrap(), "again");
    let answers = ask(&hosts, Question::confirm("Is that right?"), cx);
    assert!(!there("answer", cx), "there is nothing to type");
    press("accept", cx);
    assert_eq!(answers.recv_blocking().unwrap(), "yes");
    let answers = ask(&hosts, Question::confirm("Is that right?"), cx);
    press("decline", cx);
    assert!(answers.recv_blocking().is_err());
    let answers = ask(&hosts, Question::secret("Password:"), cx);
    back(cx);
    assert!(answers.recv_blocking().is_err());
    assert!(!there("question-body", cx));
}

#[gpui::test]
fn a_question_outlives_a_look_elsewhere(cx: &mut TestAppContext) {
    let (_, hosts, cx) = open(&["box"], cx);
    let _answers = ask(&hosts, Question::secret("Password:"), cx);
    hosts.update(cx, |hosts, cx| hosts.rest(cx));
    let status = monitor(&hosts, "box", cx).read_with(cx, |m, _| m.status().cloned());
    assert_eq!(status, Some(Status::Connecting));
    cx.run_until_parked();
    assert!(there("question-body", cx));
}

#[gpui::test]
fn a_host_is_typed(cx: &mut TestAppContext) {
    let (view, hosts, cx) = open(&["box"], cx);
    press("add", cx);
    press("way-form", cx);
    let Screen::Form(form) = screen(&view, cx) else {
        panic!("the form");
    };
    let type_in = |field, text: &str, cx: &mut VisualTestContext| {
        form.update(cx, |form, cx| {
            let input = form.field(field).clone();
            input.update(cx, |input, cx| input.set_text(text, cx));
        });
        cx.run_until_parked();
    };
    press("save", cx);
    assert!(
        matches!(screen(&view, cx), Screen::Form(_)),
        "it needs a host"
    );
    type_in(Field::Host, "10.0.0.9", cx);
    press("save", cx);
    assert!(matches!(screen(&view, cx), Screen::Form(_)), "and a user");
    type_in(Field::User, "alex", cx);
    type_in(Field::Port, "nine", cx);
    press("save", cx);
    assert!(matches!(screen(&view, cx), Screen::Form(_)), "and a port");
    type_in(Field::Port, "2222", cx);
    type_in(Field::Name, "box", cx);
    press("save", cx);
    assert!(
        matches!(screen(&view, cx), Screen::Form(_)),
        "that name is taken"
    );
    type_in(Field::Name, "", cx);
    let field = cx.debug_bounds("field-Host").unwrap();
    cx.simulate_click(field.center(), Modifiers::none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(matches!(screen(&view, cx), Screen::Hosts));
    assert_eq!(names(&hosts, cx), ["box", "alex@10.0.0.9:2222"]);
    let hop = hosts.read_with(cx, |hosts, _| {
        hosts.machines()[1].saved.route.hops[0].clone()
    });
    assert_eq!(
        (hop.host.as_str(), hop.port, hop.user.as_str()),
        ("10.0.0.9", 2222, "alex")
    );
}

fn offer() -> Offer {
    Offer {
        computer: "desk".into(),
        routes: vec![route("one"), route("two")],
        left_out: vec![("odd".into(), "It is reached through a proxy command".into())],
    }
}

fn code(listener: &Listener) -> String {
    loop {
        if let Told::Code(code) = listener.events().recv_blocking().unwrap() {
            return code;
        }
    }
}

#[gpui::test]
fn hosts_are_taken_from_a_computer_that_is_found(cx: &mut TestAppContext) {
    let (view, hosts, cx) = open(&[], cx);
    let listener = Listener::open(offer()).unwrap();
    let code = code(&listener);
    press("way-pair", cx);
    let Screen::Pair(pair) = screen(&view, cx) else {
        panic!("the screen");
    };
    let found = Found {
        name: "desk".into(),
        host: "127.0.0.1".into(),
        port: listener.port(),
    };
    pair.update(cx, |pair, cx| pair.show(vec![found], cx));
    cx.run_until_parked();
    press("computer-desk", cx);
    assert!(there("code-sheet-body", cx) && there("code", cx));
    // Back to the computers, and here again.
    press("code-cancel", cx);
    assert!(!there("code", cx) && there("computer-desk", cx));
    press("computer-desk", cx);
    let wrong = if code == "000000" { "000001" } else { "000000" };
    cx.simulate_input(wrong);
    wait("word", cx, |cx| {
        pair.read_with(cx, |pair, _| pair.said().is_some())
    });
    assert!(names(&hosts, cx).is_empty());
    press("take", cx);
    press("code", cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let said = pair.read_with(cx, |pair, _| pair.said().map(str::to_owned));
    assert!(said.unwrap().contains("6 digits"));
    cx.simulate_input(&code);
    wait("hosts", cx, |cx| !names(&hosts, cx).is_empty());
    assert_eq!(names(&hosts, cx), ["one", "two"]);
    assert!(matches!(screen(&view, cx), Screen::Hosts));
    let said = notice(&view, cx).unwrap();
    assert_eq!(said, "2 hosts from desk, without odd");
    let from = hosts.read_with(cx, |hosts, _| hosts.machines()[0].saved.from.clone());
    assert_eq!(from.as_deref(), Some("desk"));
    press("host-one", cx);
    assert!(there("over-body", cx));
    let way = hosts.read_with(cx, |hosts, _| way(&hosts.machines()[0]));
    assert_eq!(way, "alex@192.0.2.1 · from desk");
}

#[gpui::test]
fn hosts_are_taken_from_a_computer_whose_address_is_typed(cx: &mut TestAppContext) {
    let (view, hosts, cx) = open(&[], cx);
    let listener = Listener::open(Offer {
        routes: vec![route("one")],
        left_out: Vec::new(),
        ..offer()
    })
    .unwrap();
    let code = code(&listener);
    press("way-pair", cx);
    let Screen::Pair(pair) = screen(&view, cx) else {
        panic!("the screen");
    };
    let field = cx.debug_bounds("address").unwrap();
    cx.simulate_click(field.center(), Modifiers::none());
    cx.simulate_input("not an address");
    cx.simulate_keystrokes("enter");
    assert!(pair.read_with(cx, |pair, _| pair.said().unwrap().contains("address")));
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input(&format!("127.0.0.1:{}", listener.port()));
    press("address-next", cx);
    cx.simulate_input(&code[..5]);
    cx.simulate_input(&code[5..]);
    wait("hosts", cx, |cx| !names(&hosts, cx).is_empty());
    assert_eq!(notice(&view, cx).as_deref(), Some("1 host from desk"));
}

#[gpui::test]
fn raw_keys_are_typed_once(cx: &mut TestAppContext) {
    let (view, _, cx) = open(&[], cx);
    press("way-pair", cx);
    let field = cx.debug_bounds("address").unwrap();
    cx.simulate_click(field.center(), Modifiers::none());
    let Screen::Pair(pair) = screen(&view, cx) else {
        panic!("the screen");
    };
    let key = |key: &str, cx: &mut VisualTestContext| {
        let keystroke = gpui::Keystroke {
            key: key.into(),
            key_char: Some(key.into()),
            ..Default::default()
        };
        let event = KeyDownEvent {
            keystroke,
            is_held: false,
            prefer_character_input: false,
        };
        cx.update(|window, cx| window.dispatch_event(PlatformInput::KeyDown(event), cx));
        cx.run_until_parked();
    };
    let typed = |cx: &mut VisualTestContext| pair.read_with(cx, |pair, cx| pair.typed(cx));
    key("4", cx);
    assert_eq!(typed(cx), "", "other platforms type them");
    view.update(cx, |view, _| view.type_raw_keys());
    for digit in ["4", "2"] {
        key(digit, cx);
    }
    assert_eq!(typed(cx), "42");
}

#[gpui::test]
fn what_lies_over_the_edges_is_kept_clear_of(cx: &mut TestAppContext) {
    let (view, _, cx) = open(&[], cx);
    let top = |cx: &mut VisualTestContext| cx.debug_bounds("add").unwrap().top();
    let before = top(cx);
    let (tx, insets) = async_channel::bounded(1);
    view.update(cx, |view, cx| view.keep_clear_of(insets, cx));
    let scale = cx.update(|window, _| window.scale_factor());
    tx.try_send(Edges {
        top: 40. * scale,
        ..Edges::default()
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(top(cx), before + px(40.));
    drop(tx);
    cx.run_until_parked();
}

#[gpui::test]
fn a_host_that_is_not_connected_says_so(cx: &mut TestAppContext) {
    let (_, hosts, _, cx) = at_host(cx);
    let told = |cx: &mut VisualTestContext| {
        monitor(&hosts, "box", cx).read_with(cx, |monitor, _| about(monitor))
    };
    assert!(told(cx).starts_with("Ubuntu 24.04 · up "), "{}", told(cx));
    end(&hosts, "box", "lost", cx);
    assert!(
        told(cx).starts_with("not connected · Ubuntu"),
        "{}",
        told(cx)
    );
    assert!(there("connect-box", cx), "with a way back");
    assert!(there("tile-CPU", cx), "what was measured stays");
    press("row-owner/api", cx);
    assert!(!there("kill", cx) && there("copy", cx));
    press("back", cx);
    press("connect-box", cx);
    assert!(told(cx).starts_with("connecting · "));
}

#[gpui::test]
fn the_window_rests_and_wakes_the_hosts(cx: &mut TestAppContext) {
    let (_, hosts, cx) = open(&["box"], cx);
    let status = |cx: &mut VisualTestContext| {
        monitor(&hosts, "box", cx).read_with(cx, |m, _| m.status().cloned())
    };
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.deactivate_window();
    cx.run_until_parked();
    assert_eq!(status(cx), Some(Status::Ended("Disconnected".into())));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(status(cx), Some(Status::Connecting));
}

#[gpui::test]
fn the_way_back_from_the_first_screen_leaves(cx: &mut TestAppContext) {
    let (view, _, cx) = open(&["box"], cx);
    view.update(cx, |view, _| {
        view.leave_with(|cx| cx.write_to_clipboard(ClipboardItem::new_string("left".into())));
    });
    press("add", cx);
    let left = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|item| item.text());
    back(cx);
    assert_eq!(left(cx), None, "there was a screen to go back to");
    back(cx);
    assert_eq!(left(cx).as_deref(), Some("left"));
}
