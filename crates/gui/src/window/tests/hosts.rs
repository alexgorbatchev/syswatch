use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use syswatch_core::remote::askpass::{self, Question};
use syswatch_core::remote::{
    Connection, Event, Helpers, Measure, Measuring, Platform, Reply, Status,
};

use super::menu::{choose, item, kill, toasts, type_keys, wait};
use super::*;
use ely_core::theme::TextSize;

/// A helper that greets and sends one sample of a machine called `far`.
pub(super) fn helper() -> String {
    let mut snap = machine(2);
    snap.host.hostname = "far.example".into();
    snap.host.home = Some("/work".into());
    let sample = serde_json::to_string(&Reply::Sample(Box::new(snap))).unwrap();
    format!(
        "#!/bin/sh\ncase \"$*\" in *--check*) exit 0 ;; esac\n\
         printf '%s\\n' '{{\"hello\":{{\"version\":\"1\"}}}}' '{sample}'\n\
         while read -r line; do printf '%s\\n' \"$line\" >>\"$HOME/asked\"; done\n"
    )
}

/// Write a program. Another process does, as one that is started meanwhile would
/// inherit the open file, and what is open for writing cannot be run.
fn write_program(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let (source, whole) = (path.with_extension("text"), path.with_extension("whole"));
    fs::write(&source, text).unwrap();
    let mut copy = std::process::Command::new("cp");
    assert!(copy.arg(&source).arg(&whole).status().unwrap().success());
    fs::remove_file(&source).unwrap();
    fs::set_permissions(&whole, fs::Permissions::from_mode(0o755)).unwrap();
    fs::rename(&whole, path).unwrap();
}

/// A home with an SSH configuration, and the far end `ssh` reaches from it.
pub(super) struct Lab(tempfile::TempDir);

impl Lab {
    pub(super) fn new(config: &str) -> Self {
        let lab = Self(tempfile::tempdir().unwrap());
        let ssh =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src/remote/connection/fake-ssh.sh");
        std::os::unix::fs::symlink(ssh, lab.path("ssh")).unwrap();
        fs::create_dir_all(lab.path("home")).unwrap();
        lab.write(".ssh/config", config);
        lab
    }

    pub(super) fn path(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    pub(super) fn write(&self, path: &str, text: &str) {
        write_program(&self.path(path), text);
    }

    fn hosts(&self) -> Hosts {
        Hosts::new(
            Some(HostFile::new(self.path("hosts.json"))),
            Ssh {
                program: self.path("ssh"),
                askpass: None,
                helpers: Helpers::new([self.path("package")]),
                tick_ms: 1000,
            },
            Some(self.path("")),
        )
    }

    pub(super) fn open<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<MainWindow>, Entity<Hosts>, &'a mut VisualTestContext) {
        // Connections report from threads of their own.
        cx.executor().allow_parking();
        let hosts = cx.new(|_| self.hosts());
        let (view, cx) = open_with(cx, Some(machine(3)), hosts.clone());
        cx.update(|_, cx| crate::command::bind(cx));
        (view, hosts, cx)
    }

    fn saved(&self) -> Vec<String> {
        let saved = HostFile::new(self.path("hosts.json")).load().unwrap();
        saved.into_iter().map(|host| host.name).collect()
    }
}

const HELPED: Status = Status::Live(Measure::Helper);

pub(super) const CONFIG: &str = "Host web\n HostName 10.0.0.1\nHost db\nHost *\n User me\n";

/// GPUI paints a layer over the window with its own line height, whatever the
/// layer was laid out with, so any other sets labels off their middle.
#[gpui::test]
fn labels_over_the_window_keep_the_line_height_they_paint_with(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    let (_, _, cx) = lab.open(cx);
    let painted = cx.update(|window, cx| {
        let size = cx.theme().text_size(TextSize::Base);
        let rem = window.rem_size();
        (gpui::phi().to_pixels(size.into(), rem)).round()
    });
    cx.simulate_keystrokes(add_host_keys());
    cx.run_until_parked();
    for label in ["segment-label Custom", "segment-label SSH config"] {
        let bounds = cx.debug_bounds(label).expect(label);
        assert_eq!(bounds.size.height, painted, "{label}");
    }
}

fn add_host_keys() -> &'static str {
    crate::command::ADD_HOST_KEYS
}

fn press(selector: &str, cx: &mut VisualTestContext) {
    let selector: &'static str = selector.to_owned().leak();
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn machines(cx: &mut VisualTestContext) {
    press("machines", cx);
}

fn status(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Option<Status> {
    view.read_with(cx, |view, cx| view.monitor().read(cx).status().cloned())
}

fn name(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| view.name(cx))
}

fn covered(view: &Entity<MainWindow>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.covered)
}

#[gpui::test]
fn hosts_are_added_from_the_ssh_configuration(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    let (view, _, cx) = lab.open(cx);
    machines(cx);
    choose("Add Host…", cx);
    assert!(covered(&view, cx));
    assert!(cx.debug_bounds("alias-*").is_none(), "a pattern is no host");
    cx.simulate_keystrokes("p");
    assert!(covered(&view, cx), "keys are the dialog's");
    press("alias-web", cx);
    press("alias-db", cx);
    press("host-save", cx);
    assert_eq!(lab.saved(), ["db", "web"]);
    assert!(!covered(&view, cx));
    assert_eq!(name(&view, cx), "box", "several are there to choose from");

    // They are not offered twice.
    cx.simulate_keystrokes(add_host_keys());
    cx.run_until_parked();
    press("alias-web", cx);
    press("host-save", cx);
    assert!(covered(&view, cx), "nothing is chosen");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(lab.saved(), ["db", "web"]);
    cx.simulate_keystrokes("3");
    assert_eq!(shown(&view, cx), View::Memory, "keys come back");
}

#[gpui::test]
fn long_configurations_can_be_filtered(cx: &mut TestAppContext) {
    let config: String = (0..20).map(|n| format!("Host node{n:02}\n")).collect();
    let lab = Lab::new(&config);
    let (_, _, cx) = lab.open(cx);
    cx.simulate_keystrokes(add_host_keys());
    cx.run_until_parked();
    assert!(cx.debug_bounds("alias-node00").is_some());
    press("host-filter", cx);
    cx.simulate_input("node07");
    cx.run_until_parked();
    assert!(cx.debug_bounds("alias-node00").is_none());
    press("alias-node07", cx);
    press("host-save", cx);
    assert_eq!(lab.saved(), ["node07"]);
}

#[gpui::test]
fn details_can_be_typed_and_changed(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    let (view, hosts, cx) = lab.open(cx);
    cx.simulate_keystrokes(add_host_keys());
    cx.run_until_parked();
    press("segment Custom", cx);
    // The host is what is asked for first.
    cx.simulate_input("-bad");
    press("host-save", cx);
    assert!(covered(&view, cx));
    assert_eq!(lab.saved(), Vec::<String>::new());
    press("field-host-address", cx);
    cx.simulate_keystrokes("backspace backspace backspace backspace");
    cx.simulate_input("far.example");
    press("field-host-user", cx);
    cx.simulate_input("deploy");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(lab.saved(), ["deploy@far.example"]);
    assert_eq!(name(&view, cx), "deploy@far.example", "one host is shown");
    assert!(!covered(&view, cx));

    // Changed details connect anew, under a name of their own.
    machines(cx);
    choose("Manage Hosts…", cx);
    press("change-deploy@far.example", cx);
    press("field-host-name", cx);
    cx.simulate_input("Far");
    press("host-save", cx);
    assert_eq!(lab.saved(), ["Far"]);
    let host = hosts.read_with(cx, |hosts, _| hosts.get("Far").cloned().unwrap());
    assert_eq!(host.destination.to_string(), "deploy@far.example");
    assert_eq!(name(&view, cx), "Far");

    // The same name with other details is another connection.
    let before = view.read_with(cx, |view, _| view.monitor().entity_id());
    machines(cx);
    choose("Manage Hosts…", cx);
    press("change-Far", cx);
    press("field-host-user", cx);
    cx.simulate_input("2");
    press("host-save", cx);
    assert_eq!(name(&view, cx), "Far");
    let after = view.read_with(cx, |view, _| view.monitor().entity_id());
    assert_ne!(before, after);
}

#[gpui::test]
fn a_taken_name_is_refused(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap()
    });
    cx.simulate_keystrokes(add_host_keys());
    cx.run_until_parked();
    press("segment Custom", cx);
    cx.simulate_input("web");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(covered(&view, cx));
    assert_eq!(lab.saved(), ["web"]);
}

#[gpui::test]
fn without_a_configuration_details_are_typed(cx: &mut TestAppContext) {
    let lab = Lab::new("");
    let (_, _, cx) = lab.open(cx);
    cx.simulate_keystrokes(add_host_keys());
    cx.run_until_parked();
    assert!(cx.debug_bounds("field-host-address").is_some());
    press("segment SSH config", cx);
    assert!(cx.debug_bounds("state-root").is_some(), "it says so");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    // One that cannot be read says why.
    fs::remove_file(lab.path(".ssh/config")).unwrap();
    fs::create_dir(lab.path(".ssh/config")).unwrap();
    cx.simulate_keystrokes(add_host_keys());
    cx.run_until_parked();
    assert!(cx.debug_bounds("inline-message-text").is_some());
}

#[gpui::test]
fn a_host_shows_its_own_machine(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    lab.write("bin/syswatch", &helper());
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap()
    });
    cx.simulate_keystrokes("down down");
    machines(cx);
    choose("web", cx);
    assert_eq!(name(&view, cx), "web");
    wait("sample", cx, |cx| row_count(&view, cx) == 2);
    assert_eq!(status(&view, cx), Some(HELPED));
    assert_eq!(selected(&view, cx), "owner/repo00");
    assert!(view.read_with(cx, |view, cx| view.shown(cx).uptime.is_none()));

    // Its files are not here, so none are opened.
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    assert!(item("Copy Name", cx).is_some());
    assert!(item("Open Folder", cx).is_none());
    kill("2 Processes", "Force Quit", cx);
    type_keys("enter", cx);
    cx.simulate_keystrokes("p");
    wait("requests", cx, |_| {
        let asked = fs::read_to_string(lab.path("home/asked")).unwrap_or_default();
        asked.contains("\"kill\"") && asked.contains("{\"pause\":true}")
    });

    // This machine kept its place meanwhile.
    machines(cx);
    choose("This Computer", cx);
    assert_eq!(name(&view, cx), "box");
    assert!(view.read_with(cx, |view, cx| view.shown(cx).uptime.is_some()));
    assert_eq!(selected(&view, cx), "owner/repo02");
    assert!(!view.read_with(cx, |view, cx| view.monitor().read(cx).paused()));
    machines(cx);
    choose("web", cx);
    assert_eq!(status(&view, cx), Some(HELPED), "it stayed connected");

    machines(cx);
    choose("Disconnect", cx);
    assert!(matches!(status(&view, cx), Some(Status::Ended(_))));
    assert_eq!(row_count(&view, cx), 2, "what was measured is still shown");
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    choose("Kill 2 Processes", cx);
    let signal = item("Force Quit", cx);
    assert!(signal.is_none(), "it cannot be told anything");
    cx.simulate_keystrokes("escape");
    machines(cx);
    choose("Connect", cx);
    wait("connection", cx, |cx| status(&view, cx) == Some(HELPED));
    // Paused before, so the far end is told again.
    wait("pause", cx, |_| {
        let asked = fs::read_to_string(lab.path("home/asked")).unwrap_or_default();
        asked.matches("{\"pause\":true}").count() == 2
    });
}

#[gpui::test]
fn the_helper_is_installed_after_a_press(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    lab.write(&format!("package/syswatch-{}", Platform::LOCAL), &helper());
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap()
    });
    view.update(cx, |view, cx| view.show_host("web", cx));
    wait("sample", cx, |cx| row_count(&view, cx) > 0);
    let bare = Status::Live(Measure::Shell { installable: true });
    assert_eq!(status(&view, cx), Some(bare.clone()), "nothing is needed");
    machines(cx);
    choose("Install SysWatch on web…", cx);
    assert!(covered(&view, cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(status(&view, cx), Some(bare), "it was declined");
    machines(cx);
    choose("Install SysWatch on web…", cx);
    press("install-ok", cx);
    wait("helper", cx, |cx| status(&view, cx) == Some(HELPED));
    wait("sample", cx, |cx| row_count(&view, cx) == 2);
    // It cannot be installed twice.
    machines(cx);
    assert!(item("Install SysWatch on web…", cx).is_none());
    cx.simulate_keystrokes("escape");
    let monitor = view.read_with(cx, |view, _| view.monitor().clone());
    monitor.update(cx, |monitor, cx| monitor.take(Event::NotInstalled, cx));
    assert_eq!(toasts(&view, cx), ["SysWatch does not run on web"]);
}

#[gpui::test]
fn failures_are_shown_and_tried_again(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    lab.write("login", "#!/bin/sh\necho refused >&2\nexit 1\n");
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap()
    });
    view.update(cx, |view, cx| view.show_host("web", cx));
    wait("failure", cx, |cx| {
        status(&view, cx) == Some(Status::Ended("refused".into()))
    });
    assert!(
        cx.debug_bounds("host-change").is_none(),
        "it is in the config"
    );
    press("host-leave", cx);
    assert_eq!(name(&view, cx), "box");
    view.update(cx, |view, cx| view.show_host("web", cx));
    cx.run_until_parked();
    // Keys still work, though there is nothing to show.
    cx.simulate_keystrokes("2 down shift-f10");
    lab.write("bin/syswatch", &helper());
    fs::remove_file(lab.path("login")).unwrap();
    press("host-connect", cx);
    cx.simulate_keystrokes("1");
    wait("sample", cx, |cx| row_count(&view, cx) == 2);
    cx.simulate_keystrokes("2");
    cx.run_until_parked();
    // A connection that is lost keeps what it showed.
    let monitor = view.read_with(cx, |view, _| view.monitor().clone());
    monitor.update(cx, |monitor, cx| {
        let reason = "Read from remote host: Operation timed out\nclient_loop: Broken pipe";
        monitor.take(Event::Status(Status::Ended(reason.into())), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("panel-Cores").is_some());
    assert!(cx.debug_bounds("host-loss-reason").is_none());
    let notice = cx.debug_bounds("host-loss-notice").expect("loss notice");
    cx.simulate_mouse_move(notice.center(), None, gpui::Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("host-loss-reason").is_some());
    press("host-connect", cx);
    wait("reconnected", cx, |cx| status(&view, cx) == Some(HELPED));
    assert!(cx.debug_bounds("host-loss-reason").is_none());
    monitor.update(cx, |monitor, cx| {
        monitor.take(Event::Status(Status::Connecting), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("panel-Cores").is_some());
    monitor.update(cx, |monitor, cx| {
        monitor.take(Event::Status(Status::Installing), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("panel-Cores").is_some());
    machines(cx);
    choose("Disconnect", cx);
    assert!(matches!(status(&view, cx), Some(Status::Ended(_))));
}

#[gpui::test]
fn quitting_ends_the_connections(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    lab.write("bin/syswatch", &helper());
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap()
    });
    view.update(cx, |view, cx| view.show_host("web", cx));
    wait("sample", cx, |cx| row_count(&view, cx) == 2);
    // The system may end the process without dropping anything.
    let monitor = view.read_with(cx, |view, _| view.monitor().clone());
    let cx: &mut TestAppContext = cx;
    cx.update(|cx| cx.shutdown());
    let status = monitor.read_with(cx, |monitor, _| monitor.status().cloned());
    assert!(matches!(status, Some(Status::Ended(_))), "{status:?}");
}

#[gpui::test]
fn a_typed_host_that_fails_can_be_changed(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    lab.write("login", "#!/bin/sh\nexit 1\n");
    let (view, hosts, cx) = lab.open(cx);
    let typed = Host::typed(|field| match field {
        syswatch_core::remote::Field::Host => "far".into(),
        _ => String::new(),
    });
    hosts.update(cx, |hosts, cx| hosts.add(vec![typed.unwrap()], cx).unwrap());
    view.update(cx, |view, cx| view.show_host("far", cx));
    wait("failure", cx, |cx| {
        matches!(status(&view, cx), Some(Status::Ended(_)))
    });
    press("host-change", cx);
    assert!(covered(&view, cx));
    assert!(cx.debug_bounds("field-host-address").is_some());
}

#[gpui::test]
fn hosts_are_removed_with_a_way_back(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        let both = vec![Host::alias("web"), Host::alias("db")];
        hosts.add(both, cx).unwrap()
    });
    view.update(cx, |view, cx| view.show_host("web", cx));
    cx.run_until_parked();
    cx.dispatch_action(ManageHosts);
    cx.run_until_parked();
    press("remove-web", cx);
    assert_eq!(lab.saved(), ["db"]);
    assert_eq!(name(&view, cx), "box", "it is no longer shown");
    assert_eq!(toasts(&view, cx), ["Removed web"]);
    press("show-db", cx);
    assert_eq!(name(&view, cx), "db");
    assert!(!covered(&view, cx));
    view.update(cx, |view, cx| view.restore_host(Host::alias("web"), cx));
    assert_eq!(lab.saved(), ["db", "web"]);
    view.update(cx, |view, cx| view.restore_host(Host::alias("web"), cx));
    assert!(toasts(&view, cx)[1].contains("already"));
    view.update(cx, |view, cx| {
        view.remove_host("nobody", cx);
        view.show_host("nobody", cx);
    });
    assert_eq!(name(&view, cx), "db");
}

#[gpui::test]
fn saved_hosts_that_cannot_be_read_are_left_alone(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    lab.write("hosts.json", "{");
    let (view, hosts, cx) = lab.open(cx);
    cx.dispatch_action(ManageHosts);
    cx.run_until_parked();
    assert!(cx.debug_bounds("inline-message-text").is_some());
    let added = hosts.update(cx, |hosts, cx| hosts.add(vec![Host::alias("web")], cx));
    assert!(added.unwrap_err().contains("hosts.json"));
    assert_eq!(fs::read_to_string(lab.path("hosts.json")).unwrap(), "{");
    // Adding starts from there too.
    press("hosts-add", cx);
    assert!(cx.debug_bounds("alias-web").is_some());
    assert!(covered(&view, cx));
}

#[gpui::test]
fn saving_can_fail(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap()
    });
    fs::remove_file(lab.path("hosts.json")).unwrap();
    fs::create_dir_all(lab.path("hosts.json/in-the-way")).unwrap();
    view.update(cx, |view, cx| view.remove_host("web", cx));
    assert!(toasts(&view, cx)[0].contains("Cannot write"));
    assert_eq!(hosts.read_with(cx, |hosts, _| hosts.saved().len()), 1);
}

/// Something `ssh` asks, and who waits for the answer.
fn question(
    question: Question,
    view: &Entity<MainWindow>,
    cx: &mut VisualTestContext,
) -> async_channel::Receiver<String> {
    let mut answer = None;
    let measuring = Measuring {
        helpers: Helpers::default(),
        tick_ms: 1000,
    };
    let connection = Connection::through(measuring, |questions| {
        answer = Some(questions.ask(question));
        Err(std::io::Error::other("only asks"))
    });
    let events = connection.events();
    assert!(matches!(
        events.try_recv().unwrap(),
        Event::Status(Status::Connecting)
    ));
    let Event::Prompt(prompt) = events.try_recv().unwrap() else {
        panic!("expected an SSH prompt");
    };
    let monitor = view.read_with(cx, |view, _| view.machines[1].monitor.clone());
    monitor.update(cx, |monitor, cx| monitor.take(Event::Prompt(prompt), cx));
    cx.run_until_parked();
    answer.unwrap()
}

#[gpui::test]
fn what_ssh_asks_is_answered_in_the_window(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let lab = Lab::new(CONFIG);
    lab.write("login", "#!/bin/sh\nexec sleep 10\n");
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        hosts.add(vec![Host::alias("web")], cx).unwrap()
    });
    view.update(cx, |view, cx| view.show_host("web", cx));
    // Whatever is shown, the question is.
    view.update(cx, |view, cx| view.show_this_computer(cx));
    cx.run_until_parked();

    let answer = question(Question::secret("Password:"), &view, cx);
    assert!(covered(&view, cx));
    cx.simulate_input("pä ss");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(answer.try_recv().as_deref(), Ok("pä ss"));
    assert!(!covered(&view, cx));

    // Nothing typed for one question is left for the next.
    let answer = question(Question::secret("Password:"), &view, cx);
    press("prompt-ok", cx);
    assert_eq!(answer.try_recv().as_deref(), Ok(""));

    let answer = question(Question::confirm("Continue connecting?"), &view, cx);
    press("prompt-ok", cx);
    assert_eq!(answer.try_recv().as_deref(), Ok("yes"));

    let answer = question(Question::secret("Password:"), &view, cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(answer.try_recv(), Err(async_channel::TryRecvError::Closed));

    // A question ends with its connection.
    let answer = question(Question::secret("Password:"), &view, cx);
    let monitor = view.read_with(cx, |view, _| view.machines[1].monitor.clone());
    monitor.update(cx, |monitor, cx| {
        monitor.take(Event::Status(Status::Ended("gone".into())), cx);
    });
    cx.run_until_parked();
    assert_eq!(answer.try_recv(), Err(async_channel::TryRecvError::Closed));
    assert!(!covered(&view, cx));
    cx.simulate_keystrokes("3");
    assert_eq!(shown(&view, cx), View::Memory, "keys come back");
    view.update(cx, |view, cx| {
        view.accept(cx);
        view.answer(None, cx);
    });
}

#[gpui::test]
fn disk_space_uses_the_remote_home_after_an_ssh_prompt(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    fs::rename(lab.path("ssh"), lab.path("collector-ssh")).unwrap();
    fs::create_dir(lab.path("home/remote-folder")).unwrap();
    lab.write(
        "find",
        r#"#!/bin/sh
case "$*" in
    '. -prune -printf ') exit 0 ;;
    *-prune*)
        if test "${PWD##*/}" = remote-folder; then
            printf '0 1 2 1 d 8 1700000000 .\0000 1 3 1 f 8 1700000000 ./late-file\000'
        else
            printf '0 1 1 1 d 8 1700000000 .\0000 1 2 1 d 8 1700000000 ./remote-folder\0000 1 4 1 f 8 1700000000 ./sibling\000'
        fi
        exit 0 ;;
esac
test "${PWD##*/}" != remote-folder || exit 0
for attempt in $(seq 100); do
    if test -f "$SYSWATCH_DISK_LAB/release"; then
        printf '0 1 3 1 f 8 1700000000 ./remote-folder/late-file\000'
        exit 0
    fi
    sleep 0.05
done
exit 1
"#,
    );
    lab.write(
        "ssh",
        r#"#!/bin/sh
here=$(dirname "$0")
for command; do :; done
case "$command" in
    *'root='*)
        test -n "$SSH_ASKPASS" || exit 255
        printf '%s\n' "$SYSWATCH_ASKPASS" >>"$here/scans"
        printf '%s\n' "$SYSWATCH_ASKPASS" >"$here/socket.tmp"
        mv "$here/socket.tmp" "$here/socket"
        for attempt in $(seq 100); do
            test ! -f "$here/accepted" || PATH="$here:$PATH" HOME="$here/home" SYSWATCH_DISK_LAB="$here" exec sh -c "$command"
            sleep 0.05
        done
        exit 255 ;;
esac
exec "$here/collector-ssh" "$@"
"#,
    );
    let (view, hosts, cx) = lab.open(cx);
    hosts.update(cx, |hosts, cx| {
        hosts.ask_with(lab.path("askpass"));
        hosts.add(vec![Host::alias("web")], cx).unwrap();
    });
    view.update(cx, |view, cx| view.show_host("web", cx));
    wait("remote sample", cx, |cx| {
        view.read_with(cx, |view, cx| view.monitor().read(cx).latest().is_some())
    });
    cx.simulate_keystrokes("5");
    cx.run_until_parked();
    press("analyze-space", cx);
    press("space-action", cx);
    wait("scan askpass socket", cx, |_| lab.path("socket").exists());
    let socket = fs::read_to_string(lab.path("socket")).unwrap();
    let accepted = lab.path("accepted");
    let answer = std::thread::spawn(move || {
        assert_eq!(
            askpass::ask(Path::new(socket.trim()), "Password:", None)
                .unwrap()
                .as_deref(),
            Some("test answer")
        );
        fs::write(accepted, "").unwrap();
    });
    wait("scan password prompt", cx, |cx| covered(&view, cx));
    cx.simulate_input("test answer");
    press("prompt-ok", cx);
    answer.join().unwrap();
    wait("remote disk usage", cx, |cx| {
        cx.debug_bounds("space-directory").is_some() && cx.debug_bounds("space-file").is_some()
    });
    assert!(cx.debug_bounds("space-cancel").is_some());
    assert!(!covered(&view, cx));
    let row = cx.debug_bounds("space-directory").unwrap();
    fs::write(lab.path("release"), "").unwrap();
    wait("completed disk scan", cx, |cx| {
        cx.debug_bounds("space-cancel").is_none()
    });
    assert_eq!(cx.debug_bounds("space-directory"), Some(row));

    fs::remove_file(lab.path("release")).unwrap();
    press("space-action", cx);
    wait("second scan streams rows", cx, |cx| {
        cx.debug_bounds("space-directory").is_some() && cx.debug_bounds("space-cancel").is_some()
    });
    press("space-action", cx);
    wait("cancelled scan keeps rows", cx, |cx| {
        cx.debug_bounds("space-directory").is_some() && cx.debug_bounds("space-cancel").is_none()
    });
    press("space-directory", cx);
    wait("remote folder contents", cx, |cx| {
        cx.debug_bounds("space-file").is_some()
            && cx.debug_bounds("space-up").is_some()
            && cx.debug_bounds("space-cancel").is_none()
    });
    assert_eq!(
        fs::read_to_string(lab.path("scans"))
            .unwrap()
            .lines()
            .count(),
        3
    );
    press("space-up", cx);
    assert!(cx.debug_bounds("space-directory").is_some());
    assert!(cx.debug_bounds("space-cancel").is_none());
    assert!(
        cx.debug_bounds("space-scan-error").is_some(),
        "parent was cancelled"
    );

    press("space-action", cx);
    wait("parent streams rows again", cx, |cx| {
        cx.debug_bounds("space-directory").is_some() && cx.debug_bounds("space-cancel").is_some()
    });
    press("space-directory", cx);
    wait("child completes", cx, |cx| {
        cx.debug_bounds("space-file").is_some() && cx.debug_bounds("space-cancel").is_none()
    });
    press("space-up", cx);
    assert!(cx.debug_bounds("space-directory").is_some());
    assert!(cx.debug_bounds("space-cancel").is_none());
    assert!(
        cx.debug_bounds("space-scan-error").is_some(),
        "parent was interrupted"
    );
    let sockets = fs::read_to_string(lab.path("scans")).unwrap();
    assert_eq!(sockets.lines().count(), 5);
    // Let the interrupted fixture finish, then wait for its worker to release SSH.
    fs::write(lab.path("release"), "").unwrap();
    view.update(cx, |view, cx| view.disconnect(cx));
    wait("scan sockets to close", cx, |_| {
        sockets.lines().all(|socket| !Path::new(socket).exists())
    });
}

#[gpui::test]
fn narrow_windows_keep_the_machine_menu(cx: &mut TestAppContext) {
    let lab = Lab::new(CONFIG);
    let (view, _, cx) = lab.open(cx);
    for (width, height, labels_fit) in [
        (1400., 940., true),
        (900., 700., true),
        (640., 400., false),
        (1400., 940., true),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        assert_eq!(
            cx.debug_bounds("labeled-views").is_some(),
            labels_fit,
            "{width}"
        );
        let disk = cx.debug_bounds("toggle Disk").unwrap();
        let processes = cx.debug_bounds("toggle Processes").unwrap();
        assert!((disk.right() - processes.left()).abs() <= px(1.));
        cx.simulate_click(processes.center(), Modifiers::none());
        assert_eq!(shown(&view, cx), View::Processes);
        let bounds = cx.debug_bounds("machines").expect("the machine menu");
        assert!(bounds.right() < px(width), "{width}: {bounds:?}");
        assert!(bounds.size.width > px(60.), "{width}: it names the machine");
        machines(cx);
        assert!(item("Add Host…", cx).is_some(), "{width}");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}
