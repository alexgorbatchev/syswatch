//! One connection to another machine.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStderr, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

use super::askpass::{Listener, Prompt, SOCKET};
use super::helper::{bootstrap, Helpers, Platform, MISSING, UNUSABLE};
use super::host::Host;
use super::protocol::{line, Reply, Request};
use crate::collect::{scrub_snapshot, scrubbed, Snapshot};
use crate::signal::{Refusal, Signal};

/// Far more than any snapshot, so a line that never ends is noticed.
const LONGEST_LINE: u64 = 64 * 1024 * 1024;
/// Lines a login shell may print before the far end speaks.
const MOST_NOISE: usize = 1000;
/// What is kept of what `ssh` says went wrong.
const MESSAGE_LINES: usize = 3;
const MESSAGE_CHARS: usize = 400;
/// How long what `ssh` says may trail its exit. A process it left behind can
/// hold its output open far longer.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// How to reach other machines.
#[derive(Debug, Clone)]
pub struct Ssh {
    /// The `ssh` program.
    pub program: PathBuf,
    /// The program that asks for passwords through [`super::askpass::run`].
    /// Without one, `ssh` asks nothing and fails instead.
    pub askpass: Option<PathBuf>,
    pub helpers: Helpers,
    pub tick_ms: u64,
}

/// Where a connection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Connecting,
    /// Connected, but SysWatch is not there.
    NeedsHelper {
        /// What the machine calls its platform.
        platform: String,
        /// Whether [`Connection::install`] can help.
        available: bool,
    },
    Installing,
    Live,
    /// Over, and why.
    Ended(String),
}

/// Something a connection reports besides snapshots.
#[derive(Debug)]
pub enum Event {
    Status(Status),
    /// `ssh` asks something.
    Prompt(Prompt),
    Signalled {
        signal: Signal,
        asked: usize,
        refusals: Vec<Refusal>,
    },
}

/// Ends with its handle.
pub struct Connection {
    snapshots: Receiver<Snapshot>,
    events: Receiver<Event>,
    /// Closed to end the far end's input.
    writes: mpsc::Sender<Outgoing>,
    helper: Arc<Mutex<Option<PathBuf>>>,
    child: Option<Arc<Mutex<Child>>>,
    _listener: Option<Listener>,
}

enum Outgoing {
    Line(Vec<u8>),
    File(PathBuf),
}

impl Connection {
    /// Start connecting. A failure to even start is the first event.
    pub fn open(ssh: &Ssh, host: &Host) -> Self {
        // The newest snapshot replaces one nobody has read yet.
        let (snapshot_tx, snapshots) = async_channel::bounded(1);
        let (event_tx, events) = async_channel::unbounded();
        let (writes, outgoing) = mpsc::channel();
        let helper = Arc::default();
        let _ = event_tx.try_send(Event::Status(Status::Connecting));
        let started = listen(ssh, &event_tx)
            .and_then(|listener| Ok((spawn(ssh, host, listener.as_ref())?, listener)));
        let (child, listener) = match started {
            Ok((mut child, listener)) => {
                let pipes = (
                    child.stdin.take().expect("stdin is piped"),
                    child.stdout.take().expect("stdout is piped"),
                    child.stderr.take().expect("stderr is piped"),
                );
                let child = Arc::new(Mutex::new(child));
                let (stdin, stdout, stderr) = pipes;
                let problems = Problems::of(stderr);
                let failed = event_tx.clone();
                // Ends when the handle is dropped, closing the far end's input.
                std::thread::spawn(move || write(stdin, &outgoing, &failed));
                let reader = Reader {
                    ssh: ssh.clone(),
                    snapshots: snapshot_tx,
                    events: event_tx,
                    helper: Arc::clone(&helper),
                };
                let running = Arc::clone(&child);
                // Ends with the process, which the handle ends.
                std::thread::spawn(move || {
                    let outcome = reader.read(BufReader::new(stdout));
                    reader.finish(outcome, &running, problems);
                });
                (Some(child), listener)
            }
            Err(error) => {
                let program = ssh.program.display();
                let message = format!("cannot run {program}: {error}");
                let _ = event_tx.try_send(Event::Status(Status::Ended(message)));
                (None, None)
            }
        };
        Self {
            snapshots,
            events,
            writes,
            helper,
            child,
            _listener: listener,
        }
    }

    /// The newest finished snapshot, awaitable from any executor.
    pub fn snapshots(&self) -> Receiver<Snapshot> {
        self.snapshots.clone()
    }

    pub fn events(&self) -> Receiver<Event> {
        self.events.clone()
    }

    /// Put this package's helper where the machine's user keeps caches and
    /// start it. Only [`Status::NeedsHelper`] waits for this.
    pub fn install(&self) {
        let helper = self
            .helper
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(helper) = helper {
            let _ = self.writes.send(Outgoing::File(helper));
        }
    }

    pub fn send(&self, request: &Request) {
        if let Ok(line) = line(request) {
            let _ = self.writes.send(Outgoing::Line(line));
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(child) = &self.child {
            let _ = child.lock().unwrap_or_else(PoisonError::into_inner).kill();
        }
    }
}

fn listen(ssh: &Ssh, events: &Sender<Event>) -> io::Result<Option<Listener>> {
    if ssh.askpass.is_none() {
        return Ok(None);
    }
    let events = events.clone();
    Listener::new(move |prompt| {
        let _ = events.try_send(Event::Prompt(prompt));
    })
    .map(Some)
}

fn spawn(ssh: &Ssh, host: &Host, listener: Option<&Listener>) -> io::Result<Child> {
    if let Some((_, problem)) = host.problems().into_iter().next() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
    }
    let mut command = Command::new(&ssh.program);
    command.args(["-T", "-C"]);
    for option in [
        "ConnectTimeout=20",
        // A machine that went away is noticed within a minute.
        "ServerAliveInterval=15",
        "ServerAliveCountMax=3",
        // Nothing the configuration sets up for a login belongs here.
        "ClearAllForwardings=yes",
        "ForwardAgent=no",
        "ForwardX11=no",
        "PermitLocalCommand=no",
        "RemoteCommand=none",
        "RequestTTY=no",
        // Use a shared connection, but never become one: it would outlive this.
        "ControlMaster=no",
    ] {
        command.args(["-o", option]);
    }
    match (&ssh.askpass, listener) {
        (Some(askpass), Some(listener)) => {
            command
                .env("SSH_ASKPASS", askpass)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env(SOCKET, listener.socket());
        }
        _ => {
            command.args(["-o", "BatchMode=yes"]);
        }
    }
    command
        .args(host.arguments())
        .arg(bootstrap(ssh.tick_ms))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// Send what is asked until the handle is gone. Closing the input then ends the
/// far end.
fn write(mut stdin: ChildStdin, outgoing: &mpsc::Receiver<Outgoing>, events: &Sender<Event>) {
    while let Ok(next) = outgoing.recv() {
        let sent = match next {
            Outgoing::Line(line) => stdin.write_all(&line),
            Outgoing::File(path) => {
                let _ = events.try_send(Event::Status(Status::Installing));
                std::fs::read(&path).and_then(|bytes| {
                    writeln!(stdin, "{}", bytes.len())?;
                    stdin.write_all(&bytes)
                })
            }
        };
        // The reader reports why the connection ended.
        if sent.and_then(|()| stdin.flush()).is_err() {
            return;
        }
    }
}

/// How the far end's output ended.
enum Outcome {
    /// It stopped, after being live or not.
    Closed { was_live: bool },
    /// The helper that was installed does not run there.
    Unusable,
    /// Nothing reads the snapshots any more.
    Dropped,
    /// It said something no helper says.
    Unreadable(String),
}

struct Reader {
    ssh: Ssh,
    snapshots: Sender<Snapshot>,
    events: Sender<Event>,
    helper: Arc<Mutex<Option<PathBuf>>>,
}

impl Reader {
    fn status(&self, status: Status) {
        let _ = self.events.try_send(Event::Status(status));
    }

    fn read(&self, mut out: impl BufRead) -> Outcome {
        let mut live = false;
        let mut noise = 0;
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            match (&mut out).take(LONGEST_LINE).read_until(b'\n', &mut bytes) {
                Ok(0) | Err(_) => return Outcome::Closed { was_live: live },
                Ok(_) if bytes.last() != Some(&b'\n') => {
                    return match bytes.len() as u64 == LONGEST_LINE {
                        true => Outcome::Unreadable("a line without end".into()),
                        false => Outcome::Closed { was_live: live },
                    };
                }
                Ok(_) => {}
            }
            if live {
                match serde_json::from_slice(&bytes).map(|reply| self.pass_on(reply)) {
                    Ok(true) => continue,
                    Ok(false) => return Outcome::Dropped,
                    Err(error) => return Outcome::Unreadable(error.to_string()),
                }
            }
            if let Ok(Reply::Hello { .. }) = serde_json::from_slice(&bytes) {
                live = true;
                self.status(Status::Live);
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let text = text.trim_end();
            if let Some(uname) = text.strip_prefix(MISSING) {
                self.missing(uname);
            } else if text == UNUSABLE {
                return Outcome::Unusable;
            } else {
                // A login shell's own output.
                noise += 1;
                if noise > MOST_NOISE {
                    return Outcome::Unreadable("a login shell that does not stop".into());
                }
            }
        }
    }

    /// Returns whether anyone is still listening.
    fn pass_on(&self, reply: Reply) -> bool {
        match reply {
            Reply::Hello { .. } => true,
            Reply::Sample(mut snapshot) => {
                // Nothing from another machine is shown unscrubbed.
                scrub_snapshot(&mut snapshot);
                self.snapshots.force_send(*snapshot).is_ok()
            }
            Reply::Signalled {
                signal,
                asked,
                mut refusals,
            } => {
                for refusal in &mut refusals {
                    refusal.target.name = scrubbed(std::mem::take(&mut refusal.target.name));
                    refusal.reason = scrubbed(std::mem::take(&mut refusal.reason));
                }
                let event = Event::Signalled {
                    signal,
                    asked,
                    refusals,
                };
                self.events.try_send(event).is_ok()
            }
        }
    }

    fn missing(&self, uname: &str) {
        let platform = Platform::from_uname(uname);
        let found = platform.and_then(|platform| self.ssh.helpers.find(platform));
        let available = found.is_some();
        *self.helper.lock().unwrap_or_else(PoisonError::into_inner) = found;
        self.status(Status::NeedsHelper {
            platform: shortened(uname),
            available,
        });
    }

    fn finish(&self, outcome: Outcome, child: &Mutex<Child>, problems: Problems) {
        // Its output is over or of no use; `ssh` may still have to be told.
        if !matches!(outcome, Outcome::Closed { .. }) {
            let _ = child.lock().unwrap_or_else(PoisonError::into_inner).kill();
        }
        let exit = reap(child);
        let said = problems.said();
        let reason = match outcome {
            Outcome::Dropped => return,
            Outcome::Unusable => "The installed helper does not run on this host".into(),
            Outcome::Unreadable(why) => {
                format!("Unexpected data from the host: {}", shortened(&why))
            }
            Outcome::Closed { .. } if !said.is_empty() => said,
            Outcome::Closed { was_live: true } => "The connection was lost".into(),
            Outcome::Closed { was_live: false } => match exit.and_then(|exit| exit.code()) {
                Some(code) => format!("SSH ended with status {code}"),
                None => "SSH ended".into(),
            },
        };
        self.status(Status::Ended(reason));
    }
}

/// Wait for the process without holding it, so the handle can always end it.
fn reap(child: &Mutex<Child>) -> Option<ExitStatus> {
    loop {
        match child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_wait()
        {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(_) => return None,
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The last of what `ssh` says.
struct Problems {
    lines: Arc<Mutex<VecDeque<String>>>,
    reader: JoinHandle<()>,
}

impl Problems {
    /// Reads until the output ends, from a thread of its own.
    fn of(stderr: ChildStderr) -> Self {
        let lines = Arc::default();
        let kept = Arc::clone(&lines);
        let reader = std::thread::spawn(move || tail(stderr, &kept));
        Self { lines, reader }
    }

    fn said(self) -> String {
        let waited = Instant::now();
        while !self.reader.is_finished() && waited.elapsed() < LAST_WORDS {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        Vec::from(std::mem::take(&mut *lines)).join(" · ")
    }
}

fn tail(stderr: ChildStderr, lines: &Mutex<VecDeque<String>>) {
    let mut stderr = BufReader::new(stderr);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match (&mut stderr)
            .take(MESSAGE_CHARS as u64 * 4)
            .read_until(b'\n', &mut bytes)
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let line = shortened(&String::from_utf8_lossy(&bytes));
        if line.is_empty() {
            continue;
        }
        let mut lines = lines.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() == MESSAGE_LINES {
            lines.pop_front();
        }
        lines.push_back(line);
    }
}

/// Text from elsewhere, fit to show.
fn shortened(text: &str) -> String {
    let mut text = scrubbed(text.trim().to_owned());
    if let Some((end, _)) = text.char_indices().nth(MESSAGE_CHARS) {
        text.truncate(end);
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests;
