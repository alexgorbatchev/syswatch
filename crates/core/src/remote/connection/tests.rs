use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Instant;

use super::*;
use crate::remote::askpass::Question;
use crate::remote::{Custom, Destination};
use crate::signal::Target;

/// A helper that greets, then does `then`.
fn helper(then: &str) -> String {
    format!(
        "#!/bin/sh\ncase \"$*\" in\n\"serve --protocol 2 --check\") exit 0 ;;\n\
         \"serve --protocol 2 --interval 500\") ;;\n*) exit 2 ;;\nesac\n\
         echo '{{\"hello\":{{\"version\":\"1\"}}}}'\n{then}\n"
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

/// The far end: a directory with its own home and programs.
struct Remote(tempfile::TempDir);

impl Remote {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let ssh = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/remote/connection/fake-ssh.sh");
        std::os::unix::fs::symlink(ssh, directory.path().join("ssh")).unwrap();
        fs::create_dir_all(directory.path().join("home")).unwrap();
        Self(directory)
    }

    fn program(self, path: &str, text: &str) -> Self {
        write_program(&self.0.path().join(path), text);
        self
    }

    fn ssh(&self) -> Ssh {
        Ssh {
            program: self.0.path().join("ssh"),
            askpass: None,
            helpers: Helpers::new([self.0.path().join("package")]),
            tick_ms: 500,
        }
    }

    /// Where the copy to install would be found.
    fn package(self, text: &str) -> Self {
        self.program(&format!("package/syswatch-{}", Platform::LOCAL), text)
    }

    fn installed(self, text: &str) -> Self {
        self.program("home/.cache/syswatch/syswatch", text)
    }

    fn home(&self, path: &str) -> std::path::PathBuf {
        self.0.path().join("home").join(path)
    }

    fn open(&self) -> Connection {
        Connection::open(&self.ssh(), &Host::alias("box"))
    }

    fn arguments(&self) -> Vec<String> {
        let text = fs::read_to_string(self.0.path().join("arguments")).unwrap();
        text.lines().map(Into::into).collect()
    }
}

#[test]
fn fake_ssh_does_not_recreate_a_removed_fixture() {
    let remote = Remote::new().program("login", "#!/bin/sh\nrm -rf -- \"$(dirname \"$0\")\"\n");
    let status = Command::new(remote.ssh().program)
        .arg("true")
        .status()
        .unwrap();
    assert!(!remote.0.path().exists());
    assert_eq!(status.code(), Some(255));
}

/// What is read is what was written to it.
struct Loop(Arc<Mutex<bool>>);

impl Way for Loop {
    fn end(&self) {
        *self.0.lock().unwrap() = true;
    }

    fn wait(&self) -> Option<i32> {
        Some(3)
    }
}

#[test]
fn other_ways_carry_a_connection() {
    let ended = Arc::default();
    let measuring = Measuring {
        helpers: Helpers::default(),
        tick_ms: 500,
    };
    let way = Loop(Arc::clone(&ended));
    let connection = Connection::through(measuring.clone(), |questions| {
        let answer = questions.ask(Question::secret("Word?\u{1b}\nNow"));
        std::thread::spawn(move || assert_eq!(answer.recv_blocking().unwrap(), "sesame"));
        Ok(Carrier {
            input: Box::new(io::sink()),
            output: Box::new(io::empty()),
            problems: Box::new(io::empty()),
            way: Box::new(way),
        })
    });
    assert_eq!(status(&connection), Status::Connecting);
    let Event::Prompt(prompt) = event(&connection) else {
        panic!("no question");
    };
    assert!(!prompt.question.confirm && !prompt.question.text.contains('\u{1b}'));
    assert_eq!(prompt.question.text.lines().count(), 2);
    prompt.answer("sesame");
    let ended_with = Status::Ended("SSH ended with status 3".into());
    assert_eq!(status(&connection), ended_with);
    drop(connection);
    assert!(*ended.lock().unwrap());

    let failing = Connection::through(measuring, |_| Err(io::Error::other("no way there")));
    assert_eq!(status(&failing), Status::Connecting);
    assert_eq!(status(&failing), Status::Ended("no way there".into()));
    assert!(Question::confirm("Trust it?").confirm);
}

fn within<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = found() {
            return found;
        }
        // A busy machine takes seconds to start each of the many commands.
        assert!(started.elapsed() < Duration::from_secs(60), "no {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn event(connection: &Connection) -> Event {
    within("event", || connection.events().try_recv().ok())
}

fn status(connection: &Connection) -> Status {
    match event(connection) {
        Event::Status(status) => status,
        other => panic!("{other:?}"),
    }
}

/// The far end's copy of a snapshot of this machine.
fn sample(name: &str) -> String {
    let mut snap = Snapshot::default();
    snap.host.hostname = name.into();
    let sample = Reply::Sample(Box::new(snap));
    String::from_utf8(line(&sample).unwrap()).unwrap()
}

#[test]
fn an_installed_helper_streams_until_the_handle_goes() {
    let remote = Remote::new().installed(&helper(&format!(
        "echo '{}'\ncat >/dev/null",
        sample("far").trim()
    )));
    let connection = remote.open();
    assert_eq!(status(&connection), Status::Connecting);
    assert_eq!(status(&connection), Status::Live(Measure::Helper));
    let snapshot = within("snapshot", || connection.snapshots().try_recv().ok());
    assert_eq!(snapshot.host.hostname, "far");
    let events = connection.events();
    drop(connection);
    let ended = within("end", || match events.try_recv() {
        Ok(Event::Status(Status::Ended(reason))) => Some(reason),
        _ => None,
    });
    assert_eq!(ended, "The connection was lost");
}

#[test]
fn a_command_on_the_path_will_do_behind_a_noisy_login() {
    let remote = Remote::new()
        .program("login", "#!/bin/sh\necho welcome\necho '{\"motd\":1}'\n")
        .program("bin/syswatch", &helper("cat >/dev/null"));
    let connection = remote.open();
    assert_eq!(status(&connection), Status::Connecting);
    assert_eq!(status(&connection), Status::Live(Measure::Helper));
}

fn shell(installable: bool) -> Status {
    Status::Live(Measure::Shell { installable })
}

fn snapshot(connection: &Connection) -> Snapshot {
    within("snapshot", || connection.snapshots().try_recv().ok())
}

#[test]
fn a_machine_is_measured_with_what_it_has() {
    let remote = Remote::new().program("login", "#!/bin/sh\necho welcome\n");
    let connection = remote.open();
    assert_eq!(status(&connection), Status::Connecting);
    assert_eq!(status(&connection), shell(false));
    let first = snapshot(&connection);
    assert!(first.procs.iter().any(|p| p.pid == std::process::id()));
    assert!(first.mem.total_bytes > 0);
    snapshot(&connection);
    connection.install();
    assert!(!remote.home(".cache").exists(), "left something behind");
    let events = connection.events();
    drop(connection);
    // Nothing is left to report, nor anything that could.
    within("end", || events.is_closed().then_some(()));
}

#[test]
fn a_pause_and_a_signal_reach_a_machine_without_a_helper() {
    let mut sleeper = Command::new("sleep").arg("60").spawn().unwrap();
    let remote = Remote::new();
    let connection = remote.open();
    status(&connection);
    status(&connection);
    let seen = snapshot(&connection);
    let process = seen.procs.iter().find(|p| p.pid == sleeper.id()).unwrap();
    let target = Target {
        pid: process.pid,
        start: process.start_time,
        name: process.name.clone(),
    };
    connection.send(Request::Pause(true));
    connection.send(Request::Signal {
        signal: Signal::Kill,
        targets: vec![target],
    });
    let Event::Signalled { refusals, .. } = event(&connection) else {
        panic!("another event");
    };
    assert_eq!(refusals, []);
    assert!(!sleeper.wait().unwrap().success());
    while connection.snapshots().try_recv().is_ok() {}
    std::thread::sleep(Duration::from_millis(1200));
    assert!(connection.snapshots().try_recv().is_err(), "it went on");
    connection.send(Request::Pause(false));
    snapshot(&connection);
}

#[test]
fn a_helper_is_installed_only_when_told_to() {
    let remote = Remote::new().package(&helper(
        "echo '{\"signalled\":{\"signal\":\"kill\",\"asked\":3,\"refusals\":[]}}'\ncat >>\"$HOME/asked\"",
    ));
    let connection = remote.open();
    assert_eq!(status(&connection), Status::Connecting);
    assert_eq!(status(&connection), shell(true));
    snapshot(&connection);
    assert!(
        !remote.home(".cache").exists(),
        "installed without being asked"
    );
    connection.send(Request::Pause(true));
    connection.install();
    assert_eq!(status(&connection), Status::Installing);
    assert_eq!(status(&connection), Status::Live(Measure::Helper));
    assert!(matches!(
        event(&connection),
        Event::Signalled { asked: 3, .. }
    ));
    let installed: Vec<_> = fs::read_dir(remote.home(".cache/syswatch"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .collect();
    assert_eq!(installed.len(), 1, "a part was left behind");
    let mode = installed[0].metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    // It is as paused as the machine was.
    within("pause", || {
        let asked = fs::read_to_string(remote.home("asked")).unwrap_or_default();
        asked.contains("{\"pause\":true}").then_some(())
    });
}

#[test]
fn an_installed_copy_is_kept_the_same_as_this_one() {
    let remote = Remote::new()
        .installed(&helper("echo old; exit 0"))
        .package(&helper("cat >/dev/null"));
    let connection = remote.open();
    assert_eq!(status(&connection), Status::Connecting);
    assert_eq!(status(&connection), Status::Installing);
    assert_eq!(status(&connection), Status::Live(Measure::Helper));
    drop(connection);
    let package = remote
        .0
        .path()
        .join(format!("package/syswatch-{}", Platform::LOCAL));
    assert_eq!(
        fs::read(remote.home(".cache/syswatch/syswatch")).unwrap(),
        fs::read(package).unwrap()
    );
    // Once it is, it is only started.
    let connection = remote.open();
    assert_eq!(status(&connection), Status::Connecting);
    assert_eq!(status(&connection), Status::Live(Measure::Helper));
}

#[test]
fn a_copy_that_does_not_run_there_leaves_the_machine_measured() {
    let remote = Remote::new().package("#!/bin/sh\nexit 126\n");
    let connection = remote.open();
    status(&connection);
    assert_eq!(status(&connection), shell(true));
    connection.install();
    assert_eq!(status(&connection), Status::Installing);
    assert!(matches!(event(&connection), Event::NotInstalled));
    assert_eq!(status(&connection), shell(true));
    while connection.snapshots().try_recv().is_ok() {}
    snapshot(&connection);
    // Nor does one found there, which is as it should be.
    drop(connection);
    let connection = remote.open();
    assert_eq!(status(&connection), Status::Connecting);
    assert_eq!(status(&connection), shell(true));
}

#[test]
fn a_machine_that_cannot_be_measured_says_so() {
    let remote = Remote::new().program("bin/uname", "#!/bin/sh\necho Plan9\n");
    let connection = remote.open();
    status(&connection);
    assert_eq!(
        status(&connection),
        Status::Ended("SysWatch cannot measure Plan9 Plan9".into())
    );
}

#[test]
fn requests_reach_the_helper() {
    let remote = Remote::new().program(
        "bin/syswatch",
        &helper("read -r line\nprintf '%s' \"$line\" >\"$HOME/asked\"\nexit 0"),
    );
    let connection = remote.open();
    status(&connection);
    status(&connection);
    connection.send(Request::Pause(true));
    assert!(matches!(status(&connection), Status::Ended(_)));
    let asked = fs::read_to_string(remote.0.path().join("home/asked")).unwrap();
    assert_eq!(asked, "{\"pause\":true}");
}

#[test]
fn what_ssh_says_is_the_reason_it_ended() {
    let failing = |login: &str| {
        let remote = Remote::new().program("login", &format!("#!/bin/sh\n{login}\n"));
        let connection = remote.open();
        assert_eq!(status(&connection), Status::Connecting);
        match status(&connection) {
            Status::Ended(reason) => reason,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        failing("printf 'a\\nb\\nc\\n\\nme@box: Permission \\033[1mdenied\\n' >&2; exit 1"),
        "b · c · me@box: Permission ·[1mdenied"
    );
    assert_eq!(failing("exit 1"), "SSH ended with status 255");
    assert_eq!(failing("kill -9 $PPID"), "SSH ended");
    let long = failing("printf '%02000d' 0 >&2; exit 1");
    assert!(long.chars().count() < 2000, "{}", long.len());
}

#[test]
fn data_no_helper_sends_ends_it() {
    for (then, reason) in [
        ("echo nonsense; sleep 5", "Unexpected data"),
        ("printf 'half a line'", "The connection was lost"),
    ] {
        let remote = Remote::new().program("bin/syswatch", &helper(then));
        let connection = remote.open();
        status(&connection);
        status(&connection);
        let Status::Ended(said) = status(&connection) else {
            panic!("it went on");
        };
        assert!(said.starts_with(reason), "{said}");
    }
    let remote = Remote::new().program("login", "#!/bin/sh\nyes hello | head -2000\n");
    let connection = remote.open();
    status(&connection);
    assert!(matches!(status(&connection), Status::Ended(_)));
}

#[test]
fn nothing_from_the_far_end_is_shown_unscrubbed() {
    let refused = "{\"signalled\":{\"signal\":\"kill\",\"asked\":1,\"refusals\":[{\"target\":\
                   {\"pid\":1,\"start\":null,\"name\":\"a\\u001bb\"},\"reason\":\"c\\u001bd\"}]}}";
    let sample = sample("e\u{1b}f");
    let remote = Remote::new().program(
        "bin/syswatch",
        &helper(&format!(
            "printf '%s\\n' '{refused}' '{}'\ncat >/dev/null",
            sample.trim()
        )),
    );
    let connection = remote.open();
    status(&connection);
    status(&connection);
    let Event::Signalled { refusals, .. } = event(&connection) else {
        panic!("another event");
    };
    assert_eq!(refusals[0].target.name, "a·b");
    assert_eq!(refusals[0].reason, "c·d");
    let snapshot = within("snapshot", || connection.snapshots().try_recv().ok());
    assert_eq!(snapshot.host.hostname, "e·f");
}

#[test]
fn a_login_asks_through_the_prompt() {
    let remote = Remote::new()
        .program(
            "login",
            "#!/bin/sh\ntest \"$SSH_ASKPASS_REQUIRE\" = force && \"$SSH_ASKPASS\" 'Password:'\n",
        )
        .program("bin/syswatch", &helper("cat >/dev/null"));
    // Stands in for this application: its socket must be there to ask through.
    let remote = remote.program(
        "askpass",
        "#!/bin/sh\ntest -S \"$SYSWATCH_ASKPASS\" && exec sleep 0.2\n",
    );
    let ssh = Ssh {
        askpass: Some(remote.0.path().join("askpass")),
        ..remote.ssh()
    };
    let connection = Connection::open(&ssh, &Host::alias("box"));
    assert_eq!(status(&connection), Status::Connecting);
    assert_eq!(status(&connection), Status::Live(Measure::Helper));
    assert!(!remote.arguments().contains(&"BatchMode=yes".into()));
}

#[test]
fn questions_become_events() {
    let (tx, rx) = async_channel::unbounded();
    let ssh = Ssh {
        askpass: Some("askpass".into()),
        ..Remote::new().ssh()
    };
    let listener = listen(&ssh, &Questions(tx)).unwrap().unwrap();
    let socket = listener.socket();
    let asked = std::thread::spawn(move || super::super::askpass::ask(&socket, "Password:", None));
    let Ok(Event::Prompt(prompt)) = rx.recv_blocking() else {
        panic!("no question");
    };
    prompt.answer("secret");
    assert_eq!(asked.join().unwrap().unwrap().as_deref(), Some("secret"));
}

#[test]
fn the_command_line_keeps_the_connection_to_itself() {
    let remote = Remote::new().program("bin/syswatch", &helper("exit 0"));
    let host = Host {
        name: "x".into(),
        destination: Destination::Custom(Custom {
            host: "far.example".into(),
            port: Some(2222),
            ..Custom::default()
        }),
    };
    let connection = Connection::open(&remote.ssh(), &host);
    within("end", || {
        matches!(status(&connection), Status::Ended(_)).then_some(())
    });
    let arguments = remote.arguments();
    for option in [
        "BatchMode=yes",
        "ClearAllForwardings=yes",
        "ForwardAgent=no",
        "ControlMaster=no",
        "RemoteCommand=none",
    ] {
        assert!(arguments.contains(&option.to_owned()), "{option}");
    }
    let end = arguments.len();
    assert_eq!(
        arguments[end - 5..end - 1],
        ["-p", "2222", "--", "far.example"]
    );
}

#[test]
fn any_shell_passes_the_script_on() {
    assert!(!BOOTSTRAP.contains(['\n', '!']), "{BOOTSTRAP}");
    assert_eq!(BOOTSTRAP.matches('\'').count(), 2, "{BOOTSTRAP}");
    assert_ne!(token(), token());
    assert_eq!(token().len(), 32);
}

#[test]
fn a_connection_that_cannot_start_ends_at_once() {
    let mut ssh = Remote::new().ssh();
    ssh.program = "/nonexistent/ssh".into();
    let connection = Connection::open(&ssh, &Host::alias("box"));
    assert_eq!(status(&connection), Status::Connecting);
    let Status::Ended(reason) = status(&connection) else {
        panic!("it started");
    };
    assert!(
        reason.starts_with("cannot run /nonexistent/ssh"),
        "{reason}"
    );
    let connection = Connection::open(&Remote::new().ssh(), &Host::alias("-oProxyCommand=id"));
    status(&connection);
    assert!(matches!(status(&connection), Status::Ended(_)));
    connection.send(Request::Signal {
        signal: Signal::Kill,
        targets: vec![Target {
            pid: 1,
            start: None,
            name: String::new(),
        }],
    });
}
