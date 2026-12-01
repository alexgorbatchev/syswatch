//! One connection to another machine.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

use super::askpass::{Listener, Prompt, SOCKET};
use super::carrier::{Carrier, Questions, Way};
use super::helper::{checksum, Helpers, Platform};
use super::host::Host;
use super::protocol::{line, Reply, Request, PROTOCOL};
use super::shell::{Answer, Asks, Measured, System, SCRIPT};
use crate::collect::{scrub_snapshot, scrubbed, Snapshot};
use crate::signal::{Refusal, Signal};

/// Far more than any snapshot, so a line that never ends is noticed.
const LONGEST_LINE: u64 = 64 * 1024 * 1024;
/// Lines a login shell may print before the far end speaks.
const MOST_NOISE: usize = 1000;
/// What is kept of what `ssh` says went wrong.
const MESSAGE_LINES: usize = 3;
const MESSAGE_CHARS: usize = 400;
/// What the first readings are measured over.
const BASELINE: Duration = Duration::from_millis(500);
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

/// How machines that are reached are measured.
#[derive(Debug, Clone)]
pub struct Measuring {
    /// The copies that can be installed there.
    pub helpers: Helpers,
    pub tick_ms: u64,
}

/// Where a connection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Connecting,
    /// Putting this package's copy on the machine, or a newer one.
    Installing,
    Live(Measure),
    /// Over, and why.
    Ended(String),
}

/// What measures a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    /// The commands it already has.
    Shell {
        /// Whether [`Connection::install`] can give full detail.
        installable: bool,
    },
    /// The `syswatch` command there.
    Helper,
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
    /// The copy that was asked for does not run there.
    NotInstalled,
}

/// Ends with its handle.
pub struct Connection {
    snapshots: Receiver<Snapshot>,
    events: Receiver<Event>,
    /// Closed to end the far end's input.
    controls: mpsc::Sender<Control>,
    way: Option<Arc<dyn Way>>,
    _listener: Option<Listener>,
}

enum Control {
    Ask(Request),
    Install,
}

impl Connection {
    /// Start connecting. A failure to even start is the first event.
    pub fn open(ssh: &Ssh, host: &Host) -> Self {
        let mut listening = None;
        let measuring = Measuring {
            helpers: ssh.helpers.clone(),
            tick_ms: ssh.tick_ms,
        };
        let mut this = Self::through(measuring, |questions| {
            let started = listen(ssh, questions).and_then(|listener| {
                let child = spawn(ssh, host, listener.as_ref())?;
                listening = listener;
                Ok(Carrier::process(child))
            });
            let program = ssh.program.display();
            started.map_err(|error| {
                io::Error::new(error.kind(), format!("cannot run {program}: {error}"))
            })
        });
        this._listener = listening;
        this
    }

    /// Connect by what `carry` makes run [`BOOTSTRAP`] on the other machine, or
    /// end with why it does not.
    pub fn through(
        measuring: Measuring,
        carry: impl FnOnce(&Questions) -> io::Result<Carrier>,
    ) -> Self {
        // The newest snapshot replaces one nobody has read yet.
        let (snapshot_tx, snapshots) = async_channel::bounded(1);
        let (event_tx, events) = async_channel::unbounded();
        let (controls, asked) = mpsc::channel();
        let _ = event_tx.try_send(Event::Status(Status::Connecting));
        let way = match carry(&Questions(event_tx.clone())) {
            Ok(carrier) => {
                let way: Arc<dyn Way> = Arc::from(carrier.way);
                let problems = Problems::of(carrier.problems);
                let reporter = Reporter {
                    snapshots: snapshot_tx,
                    events: event_tx,
                };
                let far = Far {
                    measuring,
                    token: token(),
                    stdin: carrier.input,
                    stdout: BufReader::new(carrier.output),
                };
                let running = Arc::clone(&way);
                // Ends with the way there, which the handle ends.
                std::thread::spawn(move || {
                    let outcome = drive(far, &reporter, asked);
                    finish(&reporter, outcome, &*running, problems);
                });
                Some(way)
            }
            Err(error) => {
                let _ = event_tx.try_send(Event::Status(Status::Ended(error.to_string())));
                None
            }
        };
        Self {
            snapshots,
            events,
            controls,
            way,
            _listener: None,
        }
    }

    /// The newest finished snapshot, awaitable from any executor.
    pub fn snapshots(&self) -> Receiver<Snapshot> {
        self.snapshots.clone()
    }

    pub fn events(&self) -> Receiver<Event> {
        self.events.clone()
    }

    /// Put this package's copy where the machine's user keeps caches and measure
    /// with it. Only [`Measure::Shell`] takes this.
    pub fn install(&self) {
        let _ = self.controls.send(Control::Install);
    }

    pub fn send(&self, request: Request) {
        let _ = self.controls.send(Control::Ask(request));
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(way) = &self.way {
            way.end();
        }
    }
}

fn listen(ssh: &Ssh, questions: &Questions) -> io::Result<Option<Listener>> {
    if ssh.askpass.is_none() {
        return Ok(None);
    }
    let Questions(events) = questions.clone();
    Listener::new(move |prompt| {
        let _ = events.try_send(Event::Prompt(prompt));
    })
    .map(Some)
}

fn command(program: &std::path::Path, host: &Host) -> io::Result<Command> {
    if let Some((_, problem)) = host.problems().into_iter().next() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
    }
    let mut command = Command::new(program);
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
    Ok(command)
}

pub(crate) fn authenticated_command(
    ssh: &Ssh,
    host: &Host,
    listener: Option<&Listener>,
) -> io::Result<Command> {
    let mut command = command(&ssh.program, host)?;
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
    command.args(host.arguments());
    Ok(command)
}

/// Have [`BOOTSTRAP`] run on a host.
pub(super) fn spawn(ssh: &Ssh, host: &Host, listener: Option<&Listener>) -> io::Result<Child> {
    authenticated_command(ssh, host, listener)?
        .arg(BOOTSTRAP)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// What the far end's login shell passes on to `sh`, which reads the script it
/// is to run: its size on a line, then its bytes. It is one word in single
/// quotes, on one line, so that any shell passes it on unread.
pub const BOOTSTRAP: &str = r#"exec sh -c 'read -r n && s=$(head -c "$n") && eval "$s"'"#;

/// Something no process of the other machine can know.
pub(crate) fn token() -> String {
    let mut bytes = [0; 16];
    // Without it, a line cannot be told from one a process made up.
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut bytes))
        .expect("the system has random numbers");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// How a connection ended.
enum Outcome {
    /// The far end stopped, after being live or not.
    Closed { was_live: bool },
    /// Nothing listens any more.
    Dropped,
    /// It said something it never says, or cannot be measured.
    Unusable(String),
}

struct Reporter {
    snapshots: Sender<Snapshot>,
    events: Sender<Event>,
}

impl Reporter {
    fn status(&self, status: Status) {
        self.event(Event::Status(status));
    }

    /// Nobody may be left to hear it.
    fn event(&self, event: Event) {
        let _ = self.events.try_send(event);
    }

    /// Returns whether anyone is still listening.
    fn snapshot(&self, mut snapshot: Snapshot) -> bool {
        // Nothing from another machine is shown unscrubbed.
        scrub_snapshot(&mut snapshot);
        self.snapshots.force_send(snapshot).is_ok()
    }

    fn signalled(&self, signal: Signal, asked: usize, mut refusals: Vec<Refusal>) {
        for refusal in &mut refusals {
            refusal.target.name = scrubbed(std::mem::take(&mut refusal.target.name));
            refusal.reason = shortened(&refusal.reason);
        }
        self.event(Event::Signalled {
            signal,
            asked,
            refusals,
        });
    }
}

/// The far end and what is said to and by it.
struct Far {
    measuring: Measuring,
    token: String,
    stdin: Box<dyn Write + Send>,
    stdout: BufReader<Box<dyn Read + Send>>,
}

/// What a line of the far end is.
enum Line {
    /// The script's own.
    Mark(String),
    Text(Vec<u8>),
}

impl Far {
    fn write(&mut self, text: &str) -> io::Result<()> {
        self.stdin.write_all(text.as_bytes())?;
        self.stdin.flush()
    }

    fn line(&mut self) -> io::Result<Line> {
        let bytes = self.bytes()?;
        let mark = bytes
            .strip_prefix(b"@@")
            .and_then(|rest| rest.strip_prefix(self.token.as_bytes()))
            .and_then(|rest| rest.strip_prefix(b" "));
        Ok(match mark {
            Some(mark) => Line::Mark(String::from_utf8_lossy(mark).trim_end().to_owned()),
            None => Line::Text(bytes),
        })
    }

    /// A whole line. Its end is how the far end ends.
    fn bytes(&mut self) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        (&mut self.stdout)
            .take(LONGEST_LINE)
            .read_until(b'\n', &mut bytes)?;
        if bytes.last() == Some(&b'\n') {
            return Ok(bytes);
        }
        Err(match bytes.len() as u64 == LONGEST_LINE {
            true => io::Error::new(io::ErrorKind::InvalidData, "a line without end"),
            false => io::ErrorKind::UnexpectedEof.into(),
        })
    }

    /// Start the script and read what it says of the machine.
    fn greet(&mut self) -> io::Result<Greeting> {
        let script = format!(
            "token={}\nprotocol={PROTOCOL}\ninterval={}\n{SCRIPT}",
            self.token, self.measuring.tick_ms
        );
        self.write(&format!("{}\n{script}", script.len()))?;
        // A login shell's own output comes first.
        for _ in 0..MOST_NOISE {
            let Line::Mark(mark) = self.line()? else {
                continue;
            };
            let words: Vec<_> = mark.split(' ').collect();
            if let ["host", installed, path, system, arch] = words.as_slice() {
                return Ok(Greeting {
                    installed: (*installed != "-").then(|| (*installed).to_owned()),
                    on_path: *path != "-",
                    system: (*system).to_owned(),
                    arch: (*arch).to_owned(),
                });
            }
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a login shell that does not stop",
        ))
    }

    /// Start the copy there, or say why it does not start.
    fn run_helper(&mut self, request: &str, bytes: &[u8]) -> io::Result<bool> {
        self.write(request)?;
        self.stdin.write_all(bytes)?;
        self.stdin.flush()?;
        loop {
            match self.line()? {
                Line::Mark(mark) if mark == "end" => return Ok(false),
                Line::Mark(_) => {}
                Line::Text(text) => {
                    if let Ok(Reply::Hello { .. }) = serde_json::from_slice(&text) {
                        return Ok(true);
                    }
                }
            }
        }
    }
}

impl Asks for Far {
    fn ask(&mut self, request: &str) -> io::Result<Answer> {
        self.write(&format!("{request}\n"))?;
        let mut answer = Answer::default();
        let mut size = 0;
        loop {
            match self.line()? {
                Line::Mark(mark) if mark == "end" => return Ok(answer),
                Line::Mark(mark) => answer.section(&mark),
                Line::Text(text) => {
                    size += text.len() as u64;
                    if size > LONGEST_LINE {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "an answer without end",
                        ));
                    }
                    answer.text(&text);
                }
            }
        }
    }
}

/// What the far end is.
struct Greeting {
    /// The checksum of the copy installed there.
    installed: Option<String>,
    /// Whether one on its `PATH` speaks this protocol.
    on_path: bool,
    system: String,
    arch: String,
}

/// Measure the machine until either end is gone.
fn drive(mut far: Far, reporter: &Reporter, controls: mpsc::Receiver<Control>) -> Outcome {
    let greeting = match far.greet() {
        Ok(greeting) => greeting,
        Err(error) => return ended(&error, false),
    };
    let uname = format!("{} {}", greeting.system, greeting.arch);
    let copy = Platform::from_uname(&uname)
        .and_then(|platform| far.measuring.helpers.find(platform))
        .and_then(|path| std::fs::read(path).ok());
    let started = match (&greeting.installed, &copy) {
        // Both ends are the same program, whatever either is called.
        (Some(installed), Some(copy)) if *installed != checksum(copy) => {
            reporter.status(Status::Installing);
            far.run_helper(&format!("install {}\n", copy.len()), copy)
        }
        (Some(_), _) => far.run_helper("run\n", &[]),
        (None, _) if greeting.on_path => far.run_helper("run\n", &[]),
        (None, _) => Ok(false),
    };
    match started {
        Ok(true) => return listen_to_helper(far, reporter, controls),
        Ok(false) => {}
        Err(error) => return ended(&error, false),
    }
    let Some(system) = System::named(&greeting.system) else {
        return Outcome::Unusable(format!("SysWatch cannot measure {}", shortened(&uname)));
    };
    let mut measured = match Measured::start(system, &greeting.arch, &mut far, BASELINE) {
        Ok(measured) => measured,
        Err(error) => return ended(&error, false),
    };
    let live = Status::Live(Measure::Shell {
        installable: copy.is_some(),
    });
    reporter.status(live.clone());
    let tick = Duration::from_millis(far.measuring.tick_ms);
    let mut paused = false;
    loop {
        if !paused {
            match measured.snapshot(&mut far) {
                Ok(snapshot) => {
                    if !reporter.snapshot(snapshot) {
                        return Outcome::Dropped;
                    }
                }
                Err(error) => return ended(&error, true),
            }
        }
        let next = Instant::now() + tick;
        loop {
            let wait = match paused {
                // Until something is asked.
                true => Duration::from_secs(3600),
                false => next.saturating_duration_since(Instant::now()),
            };
            let control = match controls.recv_timeout(wait) {
                Ok(control) => control,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Outcome::Dropped,
            };
            match control {
                Control::Ask(Request::Pause(pause)) => {
                    paused = pause;
                    if !paused {
                        break;
                    }
                }
                Control::Ask(Request::Signal { signal, targets }) => {
                    match measured.signal(signal, &targets, &mut far) {
                        Ok(refusals) => reporter.signalled(signal, targets.len(), refusals),
                        Err(error) => return ended(&error, true),
                    }
                }
                Control::Install => {
                    let Some(copy) = &copy else { continue };
                    reporter.status(Status::Installing);
                    match far.run_helper(&format!("install {}\n", copy.len()), copy) {
                        Ok(true) => {
                            if paused {
                                // A new helper does not know.
                                let pause = line(&Request::Pause(true)).unwrap_or_default();
                                let _ = far.stdin.write_all(&pause);
                            }
                            return listen_to_helper(far, reporter, controls);
                        }
                        Ok(false) => {
                            reporter.event(Event::NotInstalled);
                            reporter.status(live.clone());
                        }
                        Err(error) => return ended(&error, true),
                    }
                }
            }
        }
    }
}

/// Pass on what a helper says, and to it what is asked.
fn listen_to_helper(far: Far, reporter: &Reporter, controls: mpsc::Receiver<Control>) -> Outcome {
    let Far {
        mut stdin, stdout, ..
    } = far;
    reporter.status(Status::Live(Measure::Helper));
    // Ends when the handle is dropped, closing the far end's input.
    std::thread::spawn(move || {
        while let Ok(control) = controls.recv() {
            let Control::Ask(request) = control else {
                continue;
            };
            let Ok(line) = line(&request) else { continue };
            if stdin.write_all(&line).and_then(|()| stdin.flush()).is_err() {
                return;
            }
        }
    });
    let mut out = stdout;
    loop {
        let mut bytes = Vec::new();
        match (&mut out).take(LONGEST_LINE).read_until(b'\n', &mut bytes) {
            Ok(_) if bytes.last() == Some(&b'\n') => {}
            Ok(_) if bytes.len() as u64 == LONGEST_LINE => {
                return Outcome::Unusable("a line without end".into())
            }
            Ok(_) | Err(_) => return Outcome::Closed { was_live: true },
        }
        let heard = match serde_json::from_slice(&bytes) {
            Ok(Reply::Hello { .. }) => true,
            Ok(Reply::Sample(snapshot)) => reporter.snapshot(*snapshot),
            Ok(Reply::Signalled {
                signal,
                asked,
                refusals,
            }) => {
                reporter.signalled(signal, asked, refusals);
                true
            }
            Err(error) => return Outcome::Unusable(unexpected(&error.to_string())),
        };
        if !heard {
            return Outcome::Dropped;
        }
    }
}

fn unexpected(what: &str) -> String {
    format!("Unexpected data from the host: {}", shortened(what))
}

fn ended(error: &io::Error, was_live: bool) -> Outcome {
    match error.kind() {
        io::ErrorKind::InvalidData => Outcome::Unusable(unexpected(&error.to_string())),
        _ => Outcome::Closed { was_live },
    }
}

/// Say why it is over.
fn finish(reporter: &Reporter, outcome: Outcome, way: &dyn Way, problems: Problems) {
    // Its output is over or of no use; the way there may still have to be told.
    if !matches!(outcome, Outcome::Closed { .. }) {
        way.end();
    }
    let exit = way.wait();
    let said = problems.said();
    let reason = match outcome {
        Outcome::Dropped => return,
        Outcome::Unusable(why) => why,
        Outcome::Closed { .. } if !said.is_empty() => said,
        Outcome::Closed { was_live: true } => "The connection was lost".into(),
        Outcome::Closed { was_live: false } => match exit {
            Some(code) => format!("SSH ended with status {code}"),
            None => "SSH ended".into(),
        },
    };
    reporter.status(Status::Ended(reason));
}

/// The last of what `ssh` says.
struct Problems {
    lines: Arc<Mutex<VecDeque<String>>>,
    reader: JoinHandle<()>,
}

impl Problems {
    /// Reads until the output ends, from a thread of its own.
    fn of(stderr: Box<dyn Read + Send>) -> Self {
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

fn tail(stderr: Box<dyn Read + Send>, lines: &Mutex<VecDeque<String>>) {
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
pub(super) fn shortened(text: &str) -> String {
    let mut text = scrubbed(text.trim().to_owned());
    if let Some((end, _)) = text.char_indices().nth(MESSAGE_CHARS) {
        text.truncate(end);
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests;
