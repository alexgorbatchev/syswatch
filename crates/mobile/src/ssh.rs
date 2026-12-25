//! The way to hosts, in this process.
//!
//! What the core has the system's `ssh` do elsewhere: sign in, through other hosts
//! where the route says so, and run one command. Hosts are known by the keys the route
//! or people name; one that has another is refused.

use std::borrow::Cow;
use std::future::Future;
use std::io;
use std::os::unix::net::UnixStream as Blocking;
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::Duration;

use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{Algorithm, HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{compression, ChannelMsg, MethodKind, Preferred};
use syswatch_core::remote::askpass::Question;
use syswatch_core::remote::{
    Carrier, Connection, Helpers, Hop, Measuring, Questions, Route, Way, BOOTSTRAP,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};
use tokio::runtime::{Builder, Runtime};
use tokio::task::AbortHandle;

use crate::store::Store;

/// How long reaching a machine may take.
const PATIENCE: Duration = Duration::from_secs(20);
/// How long signing in may take, where people may be asked meanwhile.
const PATIENCE_WITH_PEOPLE: Duration = Duration::from_secs(180);
/// A machine that went away is noticed within a minute.
const ALIVE: Duration = Duration::from_secs(15);
/// What is said of a machine that has not been told of the key.
pub const UNKNOWN: &str = "does not know this phone's key";
/// How often a password is asked for.
const TRIES: usize = 3;

/// Reaches hosts.
#[derive(Clone)]
pub struct Ssh {
    runtime: Arc<Runtime>,
    store: Store,
    tick_ms: u64,
}

impl Ssh {
    pub fn new(store: Store, tick_ms: u64) -> io::Result<Self> {
        let mut builder = Builder::new_multi_thread();
        let runtime = builder.worker_threads(2).enable_all().build()?;
        Ok(Self {
            runtime: Arc::new(runtime),
            store,
            tick_ms,
        })
    }

    /// Connect to a host, asking people what has to be known, or failing where that
    /// would be asked.
    pub fn connect(&self, route: &Route, ask: bool) -> Connection {
        let measuring = Measuring {
            // Nothing is installed from a phone.
            helpers: Helpers::default(),
            tick_ms: self.tick_ms,
        };
        Connection::through(measuring, |questions| {
            self.carry(route.clone(), ask.then(|| questions.clone()))
        })
    }

    fn carry(&self, route: Route, people: Option<Questions>) -> io::Result<Carrier> {
        let (near, far) = Blocking::pair()?;
        let (problems, says) = Blocking::pair()?;
        far.set_nonblocking(true)?;
        says.set_nonblocking(true)?;
        let (ended, over) = mpsc::channel();
        let store = self.store.clone();
        let task = self.runtime.spawn(async move {
            let Ok(mut says) = UnixStream::from_std(says) else {
                return;
            };
            match run(&route, &store, people, far).await {
                Ok(status) => {
                    let _ = ended.send(status);
                }
                Err(problem) => {
                    // Nobody may be left to hear it.
                    let _ = says.write_all(problem.as_bytes()).await;
                }
            }
        });
        Ok(Carrier {
            input: Box::new(near.try_clone()?),
            output: Box::new(near),
            problems: Box::new(problems),
            way: Box::new(Session {
                task: task.abort_handle(),
                over: Mutex::new(over),
            }),
        })
    }
}

struct Session {
    task: AbortHandle,
    over: Mutex<mpsc::Receiver<Option<i32>>>,
}

impl Way for Session {
    fn end(&self) {
        self.task.abort();
    }

    fn wait(&self) -> Option<i32> {
        // The other half goes with the task.
        let over = self.over.lock().unwrap_or_else(PoisonError::into_inner);
        over.recv().ok().flatten()
    }
}

/// Run the command on the last machine of `route`, until it ends. Its status, or what
/// went wrong before.
async fn run(
    route: &Route,
    store: &Store,
    people: Option<Questions>,
    stream: Blocking,
) -> Result<Option<i32>, String> {
    let mut stream = UnixStream::from_std(stream).map_err(|error| error.to_string())?;
    // Each is the way to the next.
    let mut machines: Vec<Handle<Door>> = Vec::new();
    for hop in &route.hops {
        let patience = match people {
            Some(_) => PATIENCE_WITH_PEOPLE,
            None => PATIENCE,
        };
        let reached = within(patience, hop, reach(hop, store, &people, machines.last()));
        machines.push(reached.await?);
    }
    let machine = machines.last().ok_or("The way there is not known")?;
    let lost = |error: russh::Error| format!("The connection was lost: {error}");
    let channel = machine.channel_open_session().await.map_err(lost)?;
    channel.exec(true, BOOTSTRAP).await.map_err(lost)?;
    let (mut from, to) = channel.split();
    let (mut out, mut into) = stream.split();
    let input = async {
        let mut bytes = vec![0; 32 * 1024];
        loop {
            match out.read(&mut bytes).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    if to.data_bytes(bytes[..count].to_vec()).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = to.eof().await;
        // What the machine still says is heard.
        std::future::pending::<()>().await;
    };
    let output = async {
        let mut status = None;
        while let Some(message) = from.wait().await {
            match message {
                ChannelMsg::Data { data } => {
                    if into.write_all(&data).await.is_err() {
                        break;
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => status = i32::try_from(exit_status).ok(),
                ChannelMsg::Failure => return Err("The host runs no commands".to_owned()),
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        Ok(status)
    };
    tokio::select! {
        () = input => Ok(None),
        status = output => status,
    }
}

async fn within<T>(
    patience: Duration,
    hop: &Hop,
    reaching: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    match tokio::time::timeout(patience, reaching).await {
        Ok(reached) => reached,
        Err(_) => Err(format!("{hop} does not answer")),
    }
}

/// Sign in to a machine, through another or straight.
async fn reach(
    hop: &Hop,
    store: &Store,
    people: &Option<Questions>,
    through: Option<&Handle<Door>>,
) -> Result<Handle<Door>, String> {
    let known = store.keys_of(hop);
    let mut config = client::Config::default();
    config.keepalive_interval = Some(ALIVE);
    config.keepalive_max = 3;
    config.nodelay = true;
    config.preferred = preferred(&known);
    let config = Arc::new(config);
    let refused = Arc::default();
    let door = Door {
        hop: hop.clone(),
        known,
        store: store.clone(),
        people: people.clone(),
        refused: Arc::clone(&refused),
    };
    let unreachable = |error: &dyn std::fmt::Display| format!("{hop} cannot be reached: {error}");
    let greeted = match through {
        None => {
            let connecting = TcpStream::connect((hop.host.as_str(), hop.port));
            let stream = tokio::time::timeout(PATIENCE, connecting)
                .await
                .map_err(|_| format!("{hop} does not answer"))?
                .map_err(|error| unreachable(&error))?;
            let _ = stream.set_nodelay(true);
            client::connect_stream(config, stream, door).await
        }
        Some(machine) => {
            let (host, port) = (hop.host.as_str(), u32::from(hop.port));
            let channel = machine
                .channel_open_direct_tcpip(host, port, "127.0.0.1", 0)
                .await
                .map_err(|error| unreachable(&error))?;
            client::connect_stream(config, channel.into_stream(), door).await
        }
    };
    let mut machine = greeted.map_err(|error| {
        let refused: Option<String> = lock(&refused).take();
        refused.unwrap_or_else(|| unreachable(&error))
    })?;
    sign_in(&mut machine, hop, store, people).await?;
    Ok(machine)
}

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Less to send, and the kind of key a machine is known by rather than another.
fn preferred(known: &[String]) -> Preferred {
    let usual = Preferred::default();
    let mut kinds = usual.key.to_vec();
    // Stable, so the rest stay in their order.
    kinds.sort_by_key(|kind| !known.iter().any(|key| of_kind(key, kind)));
    Preferred {
        key: Cow::Owned(kinds),
        compression: Cow::Borrowed(&[
            compression::ZLIB_LEGACY,
            compression::ZLIB,
            compression::NONE,
        ]),
        ..usual
    }
}

/// An RSA key signs in several ways, which are several kinds here.
fn of_kind(key: &str, kind: &Algorithm) -> bool {
    let name = key.split(' ').next().unwrap_or_default();
    match kind {
        Algorithm::Rsa { .. } => name == "ssh-rsa",
        kind => name == kind.as_str(),
    }
}

async fn sign_in(
    machine: &mut Handle<Door>,
    hop: &Hop,
    store: &Store,
    people: &Option<Questions>,
) -> Result<(), String> {
    let lost = |error: russh::Error| format!("{hop} ended the connection: {error}");
    let key = PrivateKeyWithHashAlg::new(store.key(), None);
    let outcome = machine.authenticate_publickey(&hop.user, key).await;
    let mut offered = match outcome.map_err(lost)? {
        AuthResult::Success => return Ok(()),
        AuthResult::Failure {
            remaining_methods, ..
        } => remaining_methods,
    };
    let unknown = || format!("{hop} {UNKNOWN}");
    let Some(people) = people else {
        return Err(unknown());
    };
    for _ in 0..TRIES {
        // What it wants besides, where this much was right.
        let more = if offered.contains(&MethodKind::KeyboardInteractive) {
            match by_questions(machine, hop, people).await? {
                AuthResult::Success => return Ok(()),
                AuthResult::Failure {
                    remaining_methods,
                    partial_success,
                } => partial_success.then_some(remaining_methods),
            }
        } else if offered.contains(&MethodKind::Password) {
            let question = Question::secret(&format!("{hop}'s password:"));
            let answer = people.ask(question).recv().await;
            let password = answer.map_err(|_| declined())?;
            match machine.authenticate_password(&hop.user, password).await {
                Ok(AuthResult::Success) => return Ok(()),
                Ok(AuthResult::Failure {
                    remaining_methods,
                    partial_success,
                }) => partial_success.then_some(remaining_methods),
                Err(error) => return Err(lost(error)),
            }
        } else {
            return Err(unknown());
        };
        if let Some(more) = more {
            offered = more;
        }
    }
    Err(format!("{hop} does not accept that"))
}

fn declined() -> String {
    "Nothing was answered".into()
}

/// Answer what the machine asks.
async fn by_questions(
    machine: &mut Handle<Door>,
    hop: &Hop,
    people: &Questions,
) -> Result<AuthResult, String> {
    let lost = |error: russh::Error| format!("{hop} ended the connection: {error}");
    let mut asked = machine
        .authenticate_keyboard_interactive_start(&hop.user, None)
        .await
        .map_err(lost)?;
    loop {
        match asked {
            KeyboardInteractiveAuthResponse::Success => return Ok(AuthResult::Success),
            KeyboardInteractiveAuthResponse::Failure {
                remaining_methods,
                partial_success,
            } => {
                return Ok(AuthResult::Failure {
                    remaining_methods,
                    partial_success,
                })
            }
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let mut answers = Vec::new();
                for prompt in prompts {
                    let text = format!("{hop} asks: {}", prompt.prompt.trim());
                    let answer = people.ask(Question::secret(&text)).recv().await;
                    answers.push(answer.map_err(|_| declined())?);
                }
                asked = machine
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(lost)?;
            }
        }
    }
}

/// Lets in who is at a machine's door, if it is that machine.
struct Door {
    hop: Hop,
    known: Vec<String>,
    store: Store,
    people: Option<Questions>,
    /// Why nobody was.
    refused: Arc<Mutex<Option<String>>>,
}

impl Door {
    async fn is_known(&self, key: &PublicKey) -> Result<(), String> {
        let hop = &self.hop;
        let text = key.to_openssh().map_err(|error| error.to_string())?;
        let mut words = text.split(' ');
        let key_text = match (words.next(), words.next()) {
            (Some(kind), Some(blob)) => format!("{kind} {blob}"),
            _ => text,
        };
        if self.known.contains(&key_text) {
            return Ok(());
        }
        if !self.known.is_empty() {
            return Err(format!(
                "{hop} has another key than it is known by. It may have been set up anew, or \
                 something pretends to be it."
            ));
        }
        let Some(people) = &self.people else {
            return Err(format!("{hop} is not known yet"));
        };
        let question = Question::confirm(&format!(
            "{hop} is not known yet. This is its key:\n{}",
            key.fingerprint(HashAlg::Sha256)
        ));
        let answer = people.ask(question).recv().await;
        if answer.as_deref() != Ok("yes") {
            return Err(format!("{hop} was not trusted"));
        }
        self.store.trust(hop, &key_text)
    }
}

impl client::Handler for Door {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let outcome = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => self.is_known(key).await,
            // None was asked for.
            PublicKeyOrCertificate::Certificate(_) => Err("A certificate is not a key".into()),
        };
        let known = outcome.is_ok();
        *lock(&self.refused) = outcome.err();
        Ok(known)
    }
}

#[cfg(test)]
mod tests;
