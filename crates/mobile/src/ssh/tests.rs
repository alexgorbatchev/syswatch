use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use russh::keys::PrivateKey;
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Response, VerifiedPublicKey};
use russh::{Channel, ChannelId, MethodSet, Pty};
use syswatch_core::collect::Snapshot;
use syswatch_core::remote::askpass::Prompt;
use syswatch_core::remote::{Event, Measure, Status};
use tokio::net::TcpListener;
use tokio::process::{ChildStdin, Command};
use tokio::sync::oneshot;

use super::*;

/// What a machine takes to let someone in.
#[derive(Clone, Default)]
struct Machine {
    /// A public key.
    key: Option<String>,
    password: Option<&'static str>,
    /// What it asks one by one, with the answers.
    asks: &'static [(&'static str, &'static str)],
    /// Who signed in, in order.
    users: Arc<Mutex<Vec<String>>>,
    open: Arc<AtomicUsize>,
    forwarded: Arc<Mutex<Vec<String>>>,
    no_commands: bool,
}

/// Runs commands here for whoever is let in.
struct Guest {
    machine: Machine,
    inputs: HashMap<ChannelId, ChildStdin>,
}

impl Drop for Guest {
    fn drop(&mut self) {
        self.machine.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Guest {
    fn let_in(&self, user: &str, so: bool) -> Auth {
        if !so {
            return Auth::reject();
        }
        lock(&self.machine.users).push(user.into());
        Auth::Accept
    }
}

impl server::Handler for Guest {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        let text = key.public_key.to_openssh().unwrap();
        let blob = |text: &str| text.split(' ').nth(1).map(str::to_owned);
        let known = self.machine.key.as_deref().and_then(blob);
        Ok(self.let_in(user, known.is_some() && known == blob(&text)))
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        let right = self.machine.password == Some(password);
        Ok(self.let_in(user, right))
    }

    async fn auth_keyboard_interactive(
        &mut self,
        user: &str,
        _: &str,
        response: Option<Response<'_>>,
    ) -> Result<Auth, Self::Error> {
        let Some(response) = response else {
            let prompts = self.machine.asks.iter();
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: prompts
                    .map(|(text, _)| ((*text).into(), false))
                    .collect::<Vec<_>>()
                    .into(),
            });
        };
        let answers: Vec<_> = response.map(|answer| answer.to_vec()).collect();
        let right: Vec<_> = self
            .machine
            .asks
            .iter()
            .map(|(_, a)| a.as_bytes())
            .collect();
        Ok(self.let_in(user, answers == right))
    }

    async fn channel_open_session(
        &mut self,
        _: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        _: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        panic!("a terminal was asked for");
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if self.machine.no_commands {
            return session.channel_failure(channel);
        }
        session.channel_success(channel)?;
        // The shell-only host must not discover the developer's cached or installed helper.
        let home = tempfile::tempdir()?;
        std::os::unix::fs::symlink("/usr/bin/false", home.path().join("syswatch"))?;
        let search = std::env::var_os("PATH").unwrap_or_default();
        let paths =
            std::iter::once(home.path().to_path_buf()).chain(std::env::split_paths(&search));
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(std::str::from_utf8(command).unwrap())
            .env("HOME", home.path())
            .env("PATH", std::env::join_paths(paths).unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        self.inputs.insert(channel, child.stdin.take().unwrap());
        let mut output = child.stdout.take().unwrap();
        let handle = session.handle();
        tokio::spawn(async move {
            let _home = home;
            let mut bytes = vec![0; 32 * 1024];
            while let Ok(count) = output.read(&mut bytes).await {
                if count == 0 || handle.data(channel, bytes[..count].to_vec()).await.is_err() {
                    break;
                }
            }
            let status = child.wait().await.unwrap().code().unwrap_or(255);
            let _ = handle.exit_status_request(channel, status as u32).await;
            let _ = handle.close(channel).await;
        });
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(input) = self.inputs.get_mut(&channel) {
            let _ = input.write_all(data).await;
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.inputs.remove(&channel);
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        lock(&self.machine.forwarded).push(format!("{host}:{port}"));
        let Ok(mut stream) = TcpStream::connect((host, port as u16)).await else {
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut channel = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut channel, &mut stream).await;
        });
        Ok(())
    }
}

/// A machine that runs, and the key it is known by.
struct Running {
    machine: Machine,
    port: u16,
    key: String,
    server: Option<(oneshot::Sender<()>, JoinHandle<()>)>,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some((stop, server)) = self.server.take() {
            let _ = stop.send(());
            let _ = server.join();
        }
    }
}

impl Running {
    fn hop(&self, user: &str) -> Hop {
        Hop {
            host: "127.0.0.1".into(),
            port: self.port,
            user: user.into(),
            keys: vec![self.key.clone()],
        }
    }

    fn route(&self) -> Route {
        Route {
            name: "box".into(),
            hops: vec![self.hop("alex")],
        }
    }
}

fn start(machine: Machine) -> Running {
    let host_key = Store::in_memory().key();
    let key = host_key.public_key().to_openssh().unwrap();
    let mut words = key.split(' ');
    let key = format!("{} {}", words.next().unwrap(), words.next().unwrap());
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let serving = machine.clone();
    let (stop, mut stopped) = oneshot::channel();
    let server = std::thread::spawn(move || {
        let runtime = Builder::new_multi_thread().enable_all().build().unwrap();
        runtime.block_on(async move {
            let mut config = server::Config::default();
            config.keys = vec![PrivateKey::clone(&host_key)];
            config.auth_rejection_time = Duration::ZERO;
            config.methods = methods(&serving);
            config.preferred = preferred(&[]);
            let config = Arc::new(config);
            let listener = TcpListener::from_std(listener).unwrap();
            loop {
                let accepted = tokio::select! {
                    _ = &mut stopped => break,
                    accepted = listener.accept() => accepted,
                };
                let Ok((stream, _)) = accepted else {
                    break;
                };
                serving.open.fetch_add(1, Ordering::SeqCst);
                let guest = Guest {
                    machine: serving.clone(),
                    inputs: HashMap::new(),
                };
                let config = Arc::clone(&config);
                tokio::spawn(async move {
                    if let Ok(session) = server::run_stream(config, stream, guest).await {
                        let _ = session.await;
                    }
                });
            }
        });
    });
    Running {
        machine,
        port,
        key,
        server: Some((stop, server)),
    }
}

fn methods(machine: &Machine) -> MethodSet {
    let mut methods = MethodSet::empty();
    methods.push(MethodKind::PublicKey);
    if machine.password.is_some() {
        methods.push(MethodKind::Password);
    }
    if !machine.asks.is_empty() {
        methods.push(MethodKind::KeyboardInteractive);
    }
    methods
}

fn within_time<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn event(connection: &Connection) -> Event {
    within_time("event", || connection.events().try_recv().ok())
}

fn prompt(connection: &Connection) -> Prompt {
    loop {
        match event(connection) {
            Event::Prompt(prompt) => return prompt,
            Event::Status(Status::Connecting) => {}
            other => panic!("{other:?}"),
        }
    }
}

fn ended(connection: &Connection) -> String {
    loop {
        match event(connection) {
            Event::Status(Status::Ended(why)) => return why,
            Event::Status(_) => {}
            other => panic!("{other:?}"),
        }
    }
}

fn snapshot(connection: &Connection) -> Snapshot {
    loop {
        if let Ok(snapshot) = connection.snapshots().try_recv() {
            return snapshot;
        }
        if let Ok(Event::Status(Status::Ended(why))) = connection.events().try_recv() {
            panic!("{why}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn phone() -> (Store, Ssh) {
    let store = Store::in_memory();
    let ssh = Ssh::new(store.clone(), 500).unwrap();
    (store, ssh)
}

fn knowing(store: &Store) -> Machine {
    Machine {
        key: Some(store.public_key()),
        ..Machine::default()
    }
}

#[test]
fn a_host_is_measured_with_its_own_commands() {
    let (store, ssh) = phone();
    let host = start(knowing(&store));
    let connection = ssh.connect(&host.route(), false);
    let live = Status::Live(Measure::Shell { installable: false });
    let is_live = |event: &Event| matches!(event, Event::Status(status) if *status == live);
    while !is_live(&event(&connection)) {}
    let first = snapshot(&connection);
    assert!(first.mem.total_bytes > 0 && !first.procs.is_empty());
    let second = snapshot(&connection);
    assert!(second.t > first.t);
    assert_eq!(*lock(&host.machine.users), ["alex"]);
    drop(connection);
    within_time("end", || {
        (host.machine.open.load(Ordering::SeqCst) == 0).then_some(())
    });
    let port = host.port;
    drop(host);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn a_host_is_reached_through_others() {
    let (store, ssh) = phone();
    let (door, host) = (start(knowing(&store)), start(knowing(&store)));
    let route = Route {
        name: "box".into(),
        hops: vec![door.hop("gate"), host.hop("alex")],
    };
    let connection = ssh.connect(&route, false);
    assert!(snapshot(&connection).mem.total_bytes > 0);
    assert_eq!(*lock(&door.machine.users), ["gate"]);
    assert_eq!(
        *lock(&door.machine.forwarded),
        [format!("127.0.0.1:{}", host.port)]
    );
    assert_eq!(*lock(&host.machine.users), ["alex"]);
    drop(connection);
    let none = |running: &Running| running.machine.open.load(Ordering::SeqCst) == 0;
    within_time("end", || (none(&door) && none(&host)).then_some(()));
}

#[test]
fn a_host_that_has_another_key_is_refused() {
    let (store, ssh) = phone();
    let host = start(knowing(&store));
    let mut route = host.route();
    route.hops[0].keys = vec!["ssh-ed25519 AAAAother".into()];
    let why = ended(&ssh.connect(&route, true));
    assert!(why.contains("another key than it is known by"), "{why}");
    assert!(lock(&host.machine.users).is_empty());
}

#[test]
fn an_unknown_host_is_trusted_once_people_say_so() {
    let (store, ssh) = phone();
    let host = start(knowing(&store));
    let mut route = host.route();
    route.hops[0].keys.clear();
    let why = ended(&ssh.connect(&route, false));
    assert!(why.ends_with("is not known yet"), "{why}");
    let refused = ssh.connect(&route, true);
    let question = prompt(&refused);
    assert!(question.question.confirm && question.question.text.contains("SHA256:"));
    drop(question);
    let why = ended(&refused);
    assert!(why.ends_with("was not trusted"), "{why}");
    let trusting = ssh.connect(&route, true);
    prompt(&trusting).answer("yes");
    snapshot(&trusting);
    drop(trusting);
    // From then on it is known.
    snapshot(&ssh.connect(&route, false));
    assert_eq!(
        store.keys_of(&route.hops[0]),
        std::slice::from_ref(&host.key)
    );
}

#[test]
fn passwords_are_asked_for_when_people_connect() {
    let (_, ssh) = phone();
    let host = start(Machine {
        password: Some("sesame"),
        ..Machine::default()
    });
    let why = ended(&ssh.connect(&host.route(), false));
    assert!(why.ends_with("does not know this phone's key"), "{why}");
    let connection = ssh.connect(&host.route(), true);
    let asked = prompt(&connection);
    assert!(!asked.question.confirm && asked.question.text.ends_with("password:"));
    asked.answer("wrong");
    prompt(&connection).answer("sesame");
    snapshot(&connection);
    let declined = ssh.connect(&host.route(), true);
    drop(prompt(&declined));
    assert_eq!(ended(&declined), "Nothing was answered");
    let wrong = ssh.connect(&host.route(), true);
    for _ in 0..TRIES {
        prompt(&wrong).answer("wrong");
    }
    let why = ended(&wrong);
    assert!(why.ends_with("does not accept that"), "{why}");
}

#[test]
fn what_a_host_asks_is_answered() {
    let (_, ssh) = phone();
    let host = start(Machine {
        asks: &[("Password: ", "sesame"), ("Token: ", "42")],
        ..Machine::default()
    });
    let connection = ssh.connect(&host.route(), true);
    let first = prompt(&connection);
    assert!(first.question.text.ends_with(" asks: Password:"));
    first.answer("sesame");
    prompt(&connection).answer("42");
    snapshot(&connection);
    let other = ssh.connect(&host.route(), true);
    prompt(&other).answer("sesame");
    drop(prompt(&other));
    assert_eq!(ended(&other), "Nothing was answered");
}

#[test]
fn what_keeps_a_host_from_being_reached_is_said() {
    let (store, ssh) = phone();
    let key_only = start(Machine::default());
    let why = ended(&ssh.connect(&key_only.route(), true));
    assert!(why.ends_with("does not know this phone's key"), "{why}");
    let closed = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mut route = key_only.route();
    route.hops[0].port = closed.local_addr().unwrap().port();
    drop(closed);
    let why = ended(&ssh.connect(&route, false));
    assert!(why.contains("cannot be reached"), "{why}");
    // Nor through a machine that does not get there.
    let door = start(knowing(&store));
    let route = Route {
        name: "box".into(),
        hops: vec![door.hop("gate"), route.hops[0].clone()],
    };
    let why = ended(&ssh.connect(&route, false));
    assert!(why.contains("cannot be reached"), "{why}");
    let nowhere = Route {
        name: "box".into(),
        hops: Vec::new(),
    };
    assert_eq!(
        ended(&ssh.connect(&nowhere, false)),
        "The way there is not known"
    );
    let mute = start(Machine {
        no_commands: true,
        ..knowing(&store)
    });
    assert_eq!(
        ended(&ssh.connect(&mute.route(), false)),
        "The host runs no commands"
    );
}

#[test]
fn a_machine_that_never_answers_is_given_up() {
    let runtime = Builder::new_current_thread().enable_all().build().unwrap();
    let hop = Hop {
        host: "h".into(),
        port: 22,
        user: "u".into(),
        keys: Vec::new(),
    };
    let never = std::future::pending::<Result<(), String>>();
    let given_up = runtime.block_on(within(Duration::from_millis(5), &hop, never));
    assert_eq!(given_up.unwrap_err(), "u@h does not answer");
}

#[test]
fn a_connection_that_is_left_ends_while_it_is_made() {
    let (_, ssh) = phone();
    let mute = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let route = Route {
        name: "box".into(),
        hops: vec![Hop {
            host: "127.0.0.1".into(),
            port: mute.local_addr().unwrap().port(),
            user: "alex".into(),
            keys: Vec::new(),
        }],
    };
    let connection = ssh.connect(&route, true);
    let (mut stream, _) = mute.accept().unwrap();
    drop(connection);
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let mut said = Vec::new();
    std::io::Read::read_to_end(&mut stream, &mut said).expect("it ends");
}

#[test]
fn the_kind_of_key_a_host_is_known_by_comes_first() {
    let first = |known: &str| preferred(&[known.to_owned()]).key[0].clone();
    assert_eq!(
        first("ecdsa-sha2-nistp256 AAAA").as_str(),
        "ecdsa-sha2-nistp256"
    );
    assert!(matches!(first("ssh-rsa AAAA"), Algorithm::Rsa { .. }));
    assert_eq!(preferred(&[]).key, Preferred::default().key);
}

#[test]
fn aes_and_supported_key_exchanges_are_offered() {
    let options = preferred(&[]);
    for cipher in ["aes256-gcm@openssh.com", "aes256-ctr"] {
        assert!(options.cipher.iter().any(|name| name.as_ref() == cipher));
    }
    for exchange in ["diffie-hellman-group14-sha256", "mlkem768x25519-sha256"] {
        assert!(options.kex.iter().any(|name| name.as_ref() == exchange));
    }
}
