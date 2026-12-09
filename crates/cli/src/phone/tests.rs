use std::io::{self, Cursor};
use std::sync::mpsc;
use std::thread;

use syswatch_core::remote::Destination;
use syswatch_pairing::{take, typed, Offer, Problem};

use super::*;

const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1+/= phone";

/// Lines written to it reach a channel, so that a phone can read the code.
struct Lines {
    buffer: Vec<u8>,
    lines: mpsc::Sender<String>,
}

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(bytes);
        while let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let _ = self
                .lines
                .send(String::from_utf8_lossy(&line).trim_end().to_owned());
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // A question is asked without a line's end.
        if !self.buffer.is_empty() {
            let line = String::from_utf8_lossy(&self.buffer).into_owned();
            self.buffer.clear();
            let _ = self.lines.send(line);
        }
        Ok(())
    }
}

struct Place {
    home: tempfile::TempDir,
    keys: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        let keys = tempfile::tempdir().unwrap();
        let key = keys.path().join("ssh_host_ed25519_key.pub");
        std::fs::write(key, "ssh-ed25519 AAAAhost root@box\n").unwrap();
        Self {
            home: tempfile::tempdir().unwrap(),
            keys,
        }
    }

    fn here(&self) -> Here {
        Here {
            computer: "box".into(),
            address: Some("127.0.0.1".into()),
            user: Some("alex".into()),
            home: Some(self.home.path().into()),
            host_keys: self.keys.path().into(),
            // A host no `ssh` can tell the way to.
            hosts: vec![Host {
                name: "web".into(),
                destination: Destination::Alias("web".into()),
            }],
            ssh: Ssh {
                program: "/nonexistent/ssh".into(),
                askpass: None,
                helpers: Helpers::default(),
                tick_ms: 1000,
            },
            announce: false,
        }
    }

    fn authorized(&self) -> Option<String> {
        std::fs::read_to_string(self.home.path().join(".ssh/authorized_keys")).ok()
    }
}

fn asked(let_in: bool) -> Asked {
    Asked {
        address: Some("127.0.0.1".into()),
        ssh_port: 2222,
        let_in,
    }
}

fn phone() -> Phone {
    Phone {
        name: "Pixel 7".into(),
        key: KEY.into(),
    }
}

/// Pair in the background; its lines, and what is left of it.
fn pairing(
    here: Here,
    asked: Asked,
    mode: Mode,
    answer: &'static str,
) -> (
    mpsc::Receiver<String>,
    thread::JoinHandle<Result<(), Failure>>,
) {
    let (tx, lines) = mpsc::channel();
    let environment = Environment { mode, color: false };
    let paired = thread::spawn(move || {
        let mut out = Lines {
            buffer: Vec::new(),
            lines: tx,
        };
        pair(here, asked, environment, Cursor::new(answer), &mut out)
    });
    (lines, paired)
}

/// Where and what to type, from an agent's first line.
fn told_to(line: &str) -> (String, u16, String) {
    let word = |name: &str| {
        let found = line.split(' ').find_map(|word| word.strip_prefix(name));
        found
            .unwrap_or_else(|| panic!("{name} in {line}"))
            .to_owned()
    };
    let (host, port) = typed(&word("at:")).unwrap();
    (host, port, word("code:"))
}

fn take_with(host: &str, port: u16, code: &str) -> Result<Offer, Problem> {
    take(host, port, code, &phone())
}

#[test]
fn an_agent_pairs_a_phone_that_signs_in_here_after_agreeing() {
    let place = Place::new();
    let (lines, paired) = pairing(place.here(), asked(false), Mode::Agent, "y\n");
    let first = lines.recv().unwrap();
    assert!(first.starts_with("computer:box at:127.0.0.1"), "{first}");
    let left_out = lines.recv().unwrap();
    assert!(left_out.starts_with("left-out:web why:"), "{left_out}");
    let (host, port, code) = told_to(&first);
    let offer = take_with(&host, port, &code).unwrap();
    assert_eq!(offer.computer, "box");
    assert_eq!(offer.routes.len(), 1);
    let hop = offer.routes[0].host().unwrap();
    assert_eq!(
        (hop.host.as_str(), hop.port, hop.user.as_str()),
        ("127.0.0.1", 2222, "alex")
    );
    assert_eq!(hop.keys, ["ssh-ed25519 AAAAhost"]);
    assert_eq!(offer.left_out.len(), 1);
    paired.join().unwrap().unwrap();
    let rest: Vec<String> = lines.iter().collect();
    assert_eq!(
        rest,
        [
            "taken:Pixel 7 hosts:1",
            "ask:let-in y/N",
            "let-in:box added"
        ]
    );
    let authorized = place.authorized().unwrap();
    assert!(
        authorized.starts_with("restrict ssh-ed25519 AAAAC3NzaC1lZDI1+/= syswatch-Pixel-7"),
        "{authorized}"
    );
}

#[test]
fn a_person_who_does_not_answer_lets_nothing_in() {
    let place = Place::new();
    let (lines, paired) = pairing(place.here(), asked(false), Mode::Human, "");
    let first = lines.recv().unwrap();
    assert!(first.contains("choose box under From your computer or type 127.0.0.1"));
    let code_line = lines.recv().unwrap();
    let code: String = code_line.chars().filter(char::is_ascii_digit).collect();
    assert_eq!(code.len(), 6, "{code_line}");
    assert!(lines.recv().unwrap().starts_with("web is left out."));
    assert!(lines.recv().unwrap().contains("Ctrl-C"));
    let port = port_of(&first);
    let wrong = if code == "000000" { "000001" } else { "000000" };
    assert_eq!(take_with("127.0.0.1", port, wrong), Err(Problem::WrongCode));
    assert_eq!(lines.recv().unwrap(), "A phone tried another code.");
    take_with("127.0.0.1", port, &code).unwrap();
    paired.join().unwrap().unwrap();
    let rest: Vec<String> = lines.iter().collect();
    assert_eq!(rest[0], "Pixel 7 has 1 host now.");
    assert!(rest[1].contains("~/.ssh/authorized_keys"));
    assert_eq!(rest[2..], ["Let it sign in? [y/N] ", "Nothing was added."]);
    assert_eq!(place.authorized(), None);
}

/// The port a person is told, the usual one where none is.
fn port_of(line: &str) -> u16 {
    let at = line.split(" or type ").nth(1).unwrap();
    let at = at.split(", then").next().unwrap();
    typed(at).unwrap().1
}

#[test]
fn let_in_asks_nothing_and_a_host_that_refuses_fails_the_command() {
    let place = Place::new();
    // Where .ssh cannot be made.
    std::fs::write(place.home.path().join(".ssh"), "").unwrap();
    let (lines, paired) = pairing(place.here(), asked(true), Mode::Human, "");
    let first = lines.recv().unwrap();
    let code_line = lines.recv().unwrap();
    let code: String = code_line.chars().filter(char::is_ascii_digit).collect();
    take_with("127.0.0.1", port_of(&first), &code).unwrap();
    let failure = paired.join().unwrap().unwrap_err();
    let message = failure.message(Mode::Human);
    assert!(
        message.contains("1 of 1 did not let Pixel 7 in"),
        "{message}"
    );
    let rest: Vec<String> = lines.iter().collect();
    assert!(!rest.iter().any(|line| line.contains("[y/N]")), "{rest:?}");
    let last = rest.last().unwrap();
    assert!(last.starts_with("box: ✗ "), "{last}");
}

#[test]
fn a_phone_without_a_key_is_refused() {
    let place = Place::new();
    let mut said = Vec::new();
    let refused = let_in(
        &place.here(),
        place.home.path(),
        &[],
        &Phone {
            name: "Pixel".into(),
            key: "none".into(),
        },
        |name, outcome| {
            said.push((name.to_owned(), outcome.clone()));
            Ok(())
        },
    );
    assert!(refused.is_err());
    assert!(said.is_empty());
}

#[test]
fn saved_hosts_that_are_reached_are_let_in_too() {
    let place = Place::new();
    let mut said = Vec::new();
    let failed = let_in(
        &place.here(),
        place.home.path(),
        &[],
        &phone(),
        |name, outcome| {
            said.push((name.to_owned(), outcome.is_ok()));
            Ok(())
        },
    )
    .unwrap();
    // `ssh` is missing, so the saved host does not take it.
    assert_eq!(failed, 1);
    assert_eq!(said, [("box".to_owned(), true), ("web".to_owned(), false)]);
}

#[test]
fn what_is_needed_is_asked_for() {
    let place = Place::new();
    let environment = Environment {
        mode: Mode::Agent,
        color: false,
    };
    let attempt = |here: Here| {
        let failure = pair(
            here,
            asked(false),
            environment,
            io::empty(),
            &mut Vec::new(),
        );
        failure.unwrap_err().message(Mode::Agent)
    };
    let without_user = Here {
        user: None,
        ..place.here()
    };
    assert!(attempt(without_user).contains("set USER"));
    let without_home = Here {
        home: None,
        ..place.here()
    };
    assert!(attempt(without_home).contains("set HOME"));
    let nowhere = Here {
        address: None,
        ..place.here()
    };
    let asked = Asked {
        address: None,
        ..asked(false)
    };
    let failure = pair(nowhere, asked, environment, io::empty(), &mut Vec::new());
    let message = failure.unwrap_err().message(Mode::Agent);
    assert!(message.contains("pass --address"), "{message}");
}

#[test]
fn its_own_address_is_told_unless_another_is_asked_for() {
    let place = Place::new();
    let asked = Asked {
        address: None,
        ..asked(true)
    };
    let (lines, paired) = pairing(place.here(), asked, Mode::Agent, "");
    let (host, port, code) = told_to(&lines.recv().unwrap());
    assert_eq!(host, "127.0.0.1");
    take_with(&host, port, &code).unwrap();
    paired.join().unwrap().unwrap();
}

#[test]
fn saved_hosts_are_read_and_a_broken_file_is_refused() {
    assert!(saved(None).unwrap().is_empty());
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("hosts.json");
    assert!(saved(Some(HostFile::new(&path))).unwrap().is_empty());
    std::fs::write(
        &path,
        r#"{"hosts":[{"name":"web","destination":{"alias":"web"}}]}"#,
    )
    .unwrap();
    let hosts = saved(Some(HostFile::new(&path))).unwrap();
    assert_eq!(hosts, [Host::alias("web")]);
    std::fs::write(&path, "{").unwrap();
    let message = saved(Some(HostFile::new(&path)))
        .unwrap_err()
        .message(Mode::Human);
    assert!(message.contains("cannot read"), "{message}");
}

#[test]
fn the_command_pairs_with_what_it_was_told() {
    let place = Place::new();
    let here = place.here();
    let (tx, lines) = mpsc::channel();
    let paired = thread::spawn(move || {
        let mut out = Lines {
            buffer: Vec::new(),
            lines: tx,
        };
        let args = [
            "syswatch",
            "phone",
            "--address",
            "127.0.0.1",
            "--ssh-port",
            "2200",
            "--let-in",
        ];
        let environment = Environment {
            mode: Mode::Agent,
            color: false,
        };
        crate::run(
            args,
            environment,
            |_| unreachable!("nothing is sampled"),
            move || Ok(here),
            io::empty(),
            &mut out,
        )
    });
    let (host, port, code) = told_to(&lines.recv().unwrap());
    let offer = take_with(&host, port, &code).unwrap();
    assert_eq!(offer.routes[0].host().unwrap().port, 2200);
    paired.join().unwrap().unwrap();
    let rest: Vec<String> = lines.iter().collect();
    assert_eq!(rest.last().unwrap(), "let-in:box added");
}

#[test]
fn wrong_codes_bring_another_and_a_known_key_is_said_to_be() {
    let place = Place::new();
    let sign_in = SignIn::new(KEY, "Pixel 7").unwrap();
    authorize_here(place.home.path(), &sign_in).unwrap();
    let here = Here {
        hosts: Vec::new(),
        ..place.here()
    };
    let (lines, paired) = pairing(here, asked(true), Mode::Agent, "");
    let (host, port, code) = told_to(&lines.recv().unwrap());
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for _ in 0..3 {
        assert_eq!(take_with(&host, port, wrong), Err(Problem::WrongCode));
        assert_eq!(lines.recv().unwrap(), "wrong-code");
    }
    let next = lines.recv().unwrap();
    let next = next.strip_prefix("code:").unwrap();
    take_with(&host, port, next).unwrap();
    paired.join().unwrap().unwrap();
    let rest: Vec<String> = lines.iter().collect();
    assert_eq!(rest, ["taken:Pixel 7 hosts:1", "let-in:box known"]);
}

#[test]
fn people_are_told_of_another_code_and_of_a_known_key() {
    let place = Place::new();
    let sign_in = SignIn::new(KEY, "Pixel 7").unwrap();
    authorize_here(place.home.path(), &sign_in).unwrap();
    let here = Here {
        hosts: Vec::new(),
        ..place.here()
    };
    let (lines, paired) = pairing(here, asked(false), Mode::Human, "yes\n");
    let first = lines.recv().unwrap();
    let port = port_of(&first);
    let code: String = lines
        .recv()
        .unwrap()
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    lines.recv().unwrap();
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for _ in 0..3 {
        assert_eq!(take_with("127.0.0.1", port, wrong), Err(Problem::WrongCode));
        lines.recv().unwrap();
    }
    let next = lines.recv().unwrap();
    let next = next.strip_prefix("The code is another now: ").unwrap();
    take_with("127.0.0.1", port, &next.replace(' ', "")).unwrap();
    paired.join().unwrap().unwrap();
    let rest: Vec<String> = lines.iter().collect();
    assert_eq!(rest.last().unwrap(), "box: ✓ It could sign in before");
}

#[test]
fn this_computer_is_described_from_its_surroundings() {
    let here = Here::of_this_computer().unwrap();
    assert!(!here.computer.is_empty());
    assert_eq!(here.host_keys, PathBuf::from("/etc/ssh"));
    assert_eq!(here.ssh.program, PathBuf::from("ssh"));
    assert!(here.announce);
}

#[test]
fn codes_are_spaced_for_people() {
    assert_eq!(spaced("123456"), "123 456");
    assert_eq!(spaced("12"), "12");
}
