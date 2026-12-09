//! Letting another device sign in to a host.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use super::carrier::{Carrier, Way};
use super::connection::{shortened, spawn, Ssh};
use super::host::Host;
use super::route;

/// How long a host may take.
const PATIENCE: Duration = Duration::from_secs(60);
/// And how much it may say.
const MOST_SAID: u64 = 64 * 1024;

/// Adds `key` to the keys that may sign in, unless it is there. Everything it
/// prints is on lines that begin with the token.
const SCRIPT: &str = r#"umask 077
keys=$HOME/.ssh/authorized_keys
say() { printf '%s %s\n' "$token" "$1"; }
mkdir -p "$HOME/.ssh" || exit 1
if [ -f "$keys" ] && grep -qF "$blob" "$keys"; then
  say known
  exit 0
fi
if [ -s "$keys" ] && [ -n "$(tail -c 1 "$keys")" ]; then
  echo >> "$keys" || exit 1
fi
printf '%s\n' "$line" >> "$keys" && say added
"#;

/// A device's key, as it may sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    kind: String,
    blob: String,
    device: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authorized {
    Added,
    /// It could sign in before.
    Known,
}

impl SignIn {
    /// `key` is a public key, its kind before it. `None` where it is none.
    pub fn new(key: &str, device: &str) -> Option<Self> {
        let mut words = key.split_whitespace();
        let (kind, blob) = (words.next()?, words.next()?);
        let plain = |text: &str, also: &str| {
            let fine = |c: char| c.is_ascii_alphanumeric() || also.contains(c);
            (1..=1024).contains(&text.len()) && text.chars().all(fine)
        };
        if !plain(kind, "-@.") || !plain(blob, "+/=") {
            return None;
        }
        let device: String = device
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(40)
            .collect();
        Some(Self {
            kind: kind.into(),
            blob: blob.into(),
            device,
        })
    }

    /// The line for the list of keys that may sign in: no terminal, and no
    /// forwarding but through hosts that lead to others.
    fn line(&self, leads: bool) -> String {
        let forwarding = if leads { ",port-forwarding" } else { "" };
        let Self { kind, blob, device } = self;
        format!("restrict{forwarding} {kind} {blob} syswatch-{device}")
    }
}

/// Hosts to let a device sign in to, so that it reaches `hosts`: those and the
/// ones they are reached through, each once. The latter lead to others.
fn doors(ssh: &Ssh, hosts: &[Host]) -> Vec<(Host, bool)> {
    let mut doors: Vec<(Host, bool)> = hosts.iter().map(|host| (host.clone(), false)).collect();
    for host in hosts {
        for jump in route::jumps(&ssh.program, host).unwrap_or_default() {
            let same = |known: &&mut (Host, bool)| {
                known.0.destination == jump.destination || known.0.name == jump.name
            };
            match doors.iter_mut().find(same) {
                Some(known) => known.1 = true,
                None => doors.push((jump, true)),
            }
        }
    }
    doors
}

/// Let a device sign in to `hosts` and those they are reached through, and say
/// what became of each, until `told` wants to know no more. Nothing is asked: a host
/// that would ask is refused.
pub fn authorize(
    ssh: &Ssh,
    hosts: &[Host],
    sign_in: &SignIn,
    mut told: impl FnMut(&Host, Result<Authorized, String>) -> bool,
) {
    let quiet = Ssh {
        askpass: None,
        ..ssh.clone()
    };
    for (host, leads) in doors(ssh, hosts) {
        if !told(&host, let_in(&quiet, &host, sign_in, leads)) {
            return;
        }
    }
}

/// What the lines it prints begin with.
const TOKEN: &str = "@@syswatch";

fn script(sign_in: &SignIn, leads: bool) -> String {
    format!(
        "token={TOKEN}\nblob='{}'\nline='{}'\n{SCRIPT}",
        sign_in.blob,
        sign_in.line(leads)
    )
}

/// What became of it, by what the script said and what went wrong.
fn outcome(said: &str, problems: &str) -> Result<Authorized, String> {
    let mark = |line: &str| line.strip_prefix(TOKEN).map(|rest| rest.trim().to_owned());
    match said.lines().find_map(mark).as_deref() {
        Some("added") => Ok(Authorized::Added),
        Some("known") => Ok(Authorized::Known),
        _ => Err(match problems.lines().last().map(shortened) {
            Some(problem) if !problem.is_empty() => problem,
            _ => "It did not take the key".into(),
        }),
    }
}

/// Let a device sign in to this computer, as the user whose home is `home`. It leads
/// nowhere else.
pub fn authorize_here(home: &Path, sign_in: &SignIn) -> Result<Authorized, String> {
    let told = Command::new("sh")
        .arg("-c")
        .arg(script(sign_in, false))
        .env("HOME", home)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run sh: {error}"))?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    outcome(&text(&told.stdout), &text(&told.stderr))
}

fn let_in(ssh: &Ssh, host: &Host, sign_in: &SignIn, leads: bool) -> Result<Authorized, String> {
    let script = script(sign_in, leads);
    let child = spawn(ssh, host, None).map_err(|error| error.to_string())?;
    let Carrier {
        mut input,
        output,
        problems,
        way,
    } = Carrier::process(child);
    let way: Arc<dyn Way> = way.into();
    let (done, waited) = mpsc::channel::<()>();
    let ending = Arc::clone(&way);
    // Until the process is done, or longer than it may take.
    std::thread::spawn(move || {
        if waited.recv_timeout(PATIENCE) == Err(mpsc::RecvTimeoutError::Timeout) {
            ending.end();
        }
    });
    // One that ends early says why itself.
    let _ = input.write_all(format!("{}\n{script}", script.len()).as_bytes());
    drop(input);
    let problems = std::thread::spawn(move || read(problems));
    let said = read(output);
    let problems = problems.join().unwrap_or_default();
    // It may say more than is read.
    way.end();
    way.wait();
    drop(done);
    outcome(&said, &problems)
}

fn read(from: Box<dyn Read + Send>) -> String {
    let mut bytes = Vec::new();
    // What there is of it until it fails.
    let _ = from.take(MOST_SAID).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::super::helper::Helpers;
    use super::super::route::tests::programs;
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1+/= phone";

    /// `-G` tells the ways, and the rest runs here with a home of its own.
    const SSH: &str = r#"
here=$(dirname "$0")
for last; do :; done
if [ "$1" = -G ]; then
  shift
  for last; do :; done
  case "$last" in
  box|web) printf 'user a\nhostname h\nport 22\nproxyjump door\n' ;;
  *) printf 'user a\nhostname h\nport 22\n' ;;
  esac
  exit 0
fi
for word; do before=$host; host=$last_word; last_word=$word; done
echo "$host" >> "$here/asked"
case "$*" in *BatchMode=yes*) ;; *) exit 8 ;; esac
if [ "$host" = shut ]; then echo 'Permission denied (publickey).' >&2; exit 255; fi
if [ "$host" = odd ]; then exit 0; fi
export HOME="$here/home-$host"
mkdir -p "$HOME"
echo 'Welcome!'
eval "$last_word""#;

    fn ssh(directory: &Path) -> Ssh {
        Ssh {
            program: directory.join("ssh"),
            askpass: Some("/nonexistent".into()),
            helpers: Helpers::default(),
            tick_ms: 1000,
        }
    }

    fn run(directory: &Path, hosts: &[&str]) -> Vec<(String, Result<Authorized, String>)> {
        let hosts: Vec<_> = hosts.iter().map(|host| Host::alias(*host)).collect();
        let sign_in = SignIn::new(KEY, "Pixel 7").unwrap();
        let mut told = Vec::new();
        authorize(&ssh(directory), &hosts, &sign_in, |host, outcome| {
            told.push((host.name.clone(), outcome));
            true
        });
        told
    }

    #[test]
    fn a_key_is_added_once_and_to_the_doors_that_lead_there() {
        let programs = programs(SSH, "exit 1");
        let directory = programs.path();
        let keys = |host: &str| {
            fs::read_to_string(directory.join(format!("home-{host}/.ssh/authorized_keys"))).unwrap()
        };
        let home = directory.join("home-web/.ssh");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("authorized_keys"), "ssh-rsa AAAAother me").unwrap();
        let added = |name: &str| (name.to_owned(), Ok(Authorized::Added));
        assert_eq!(
            run(directory, &["box", "web"]),
            [added("box"), added("web"), added("door")]
        );
        let line = "restrict ssh-ed25519 AAAAC3NzaC1lZDI1+/= syswatch-Pixel-7\n";
        assert_eq!(keys("box"), line);
        assert_eq!(keys("web"), format!("ssh-rsa AAAAother me\n{line}"));
        assert!(keys("door").starts_with("restrict,port-forwarding ssh-ed25519 "));
        let known = run(directory, &["box"]);
        let expected = Ok(Authorized::Known);
        assert!(
            known.iter().all(|(_, outcome)| *outcome == expected),
            "{known:?}"
        );
        assert_eq!(keys("box"), line);
    }

    #[test]
    fn a_saved_host_that_leads_to_others_is_one_door() {
        let programs = programs(SSH, "exit 1");
        let told = run(programs.path(), &["door", "box"]);
        assert_eq!(told.len(), 2, "{told:?}");
        let keys = programs.path().join("home-door/.ssh/authorized_keys");
        let keys = fs::read_to_string(keys).unwrap();
        assert!(keys.starts_with("restrict,port-forwarding "), "{keys}");
    }

    #[test]
    fn a_host_that_does_not_take_it_says_why() {
        let programs = programs(SSH, "exit 1");
        let told = run(programs.path(), &["shut", "odd", "-x"]);
        let why = |at: usize| told[at].1.clone().unwrap_err();
        assert_eq!(why(0), "Permission denied (publickey).");
        assert_eq!(why(1), "It did not take the key");
        assert_eq!(why(2), "Not a host SSH can be given");
    }

    #[test]
    fn it_stops_when_nobody_wants_to_know_more() {
        let programs = programs(SSH, "exit 1");
        let hosts = [Host::alias("one"), Host::alias("two")];
        let sign_in = SignIn::new(KEY, "Pixel 7").unwrap();
        let mut told = 0;
        authorize(&ssh(programs.path()), &hosts, &sign_in, |_, _| {
            told += 1;
            false
        });
        assert_eq!(told, 1);
        assert!(!programs.path().join("home-two").exists());
    }

    #[test]
    fn this_computer_lets_a_key_in_once() {
        let home = tempfile::tempdir().unwrap();
        let sign_in = SignIn::new(KEY, "Pixel 7").unwrap();
        assert_eq!(authorize_here(home.path(), &sign_in), Ok(Authorized::Added));
        assert_eq!(authorize_here(home.path(), &sign_in), Ok(Authorized::Known));
        let keys = home.path().join(".ssh/authorized_keys");
        let line = "restrict ssh-ed25519 AAAAC3NzaC1lZDI1+/= syswatch-Pixel-7\n";
        assert_eq!(fs::read_to_string(&keys).unwrap(), line);
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&keys).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn this_computer_says_why_it_did_not() {
        let home = tempfile::tempdir().unwrap();
        // Where .ssh cannot be a directory.
        fs::write(home.path().join(".ssh"), "").unwrap();
        let sign_in = SignIn::new(KEY, "Pixel 7").unwrap();
        let why = authorize_here(home.path(), &sign_in).unwrap_err();
        // Each system words it its own way, without the path.
        assert!(why.starts_with("mkdir"), "{why}");
    }

    #[test]
    fn only_a_key_is_a_key() {
        for wrong in ["", "ssh-ed25519", "ssh-ed25519 AA'; rm -rf ~", "a$b AAAA"] {
            assert_eq!(SignIn::new(wrong, "x"), None, "{wrong}");
        }
        let odd = SignIn::new(KEY, "Al's\n\"phone\"").unwrap();
        assert!(
            odd.line(false).ends_with(" syswatch-Al-s--phone-"),
            "{odd:?}"
        );
    }
}
