//! `syswatch phone`: hands this computer, and the hosts saved on it, to the phone
//! app, as the desktop app's **Connect a Phone…** does, where there is no desktop.
//!
//! It listens only until a phone has taken them. Nothing is added to a list of keys
//! until that is asked for.

use std::io::{BufRead, Write};
use std::net::IpAddr;
use std::path::PathBuf;

use anyhow::{anyhow, Context as _};
use cli_command_kit::Mode;
use syswatch_core::remote::{
    authorize, authorize_here, Authorized, Helpers, Host, HostFile, SignIn, Ssh,
};
use syswatch_pairing::{
    own_address, this_computer, told, Announcement, Event, Listener, Offer, Phone, PORT,
};

use crate::{Environment, Failure};

/// What is handed over, and where things are.
pub struct Here {
    /// What phones are told this computer is called.
    pub computer: String,
    /// The address other devices on the network reach it at.
    pub address: Option<String>,
    /// The account phones sign in to.
    pub user: Option<String>,
    /// Its home, where the keys that may sign in are.
    pub home: Option<PathBuf>,
    /// Where the SSH server keeps its public host keys.
    pub host_keys: PathBuf,
    /// Other hosts, as the desktop app saved them here.
    pub hosts: Vec<Host>,
    pub ssh: Ssh,
    /// Whether devices on the local network are told of it.
    pub announce: bool,
}

impl Here {
    /// This computer, for the user running the command.
    pub fn of_this_computer() -> Result<Self, Failure> {
        let variable = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        Ok(Self {
            computer: syswatch_core::collect::host_name(),
            address: own_address().as_ref().map(IpAddr::to_string),
            user: variable("USER"),
            home: variable("HOME").map(PathBuf::from),
            host_keys: "/etc/ssh".into(),
            hosts: saved(HostFile::of_user())?,
            ssh: Ssh {
                program: "ssh".into(),
                askpass: None,
                helpers: Helpers::default(),
                tick_ms: 1000,
            },
            announce: true,
        })
    }
}

/// The hosts saved in `file`; none without one.
fn saved(file: Option<HostFile>) -> Result<Vec<Host>, Failure> {
    let Some(file) = file else {
        return Ok(Vec::new());
    };
    let path = file.path().display().to_string();
    Ok(file.load().context(format!("cannot read {path}"))?)
}

/// What was asked for on the command line.
pub struct Asked {
    /// Where phones reach this computer, unless its own address.
    pub address: Option<String>,
    /// The port of its SSH server.
    pub ssh_port: u16,
    /// Let the phone sign in without asking.
    pub let_in: bool,
}

/// Wait for a phone, hand it the hosts and, where agreed, let it sign in to them.
pub fn pair(
    here: Here,
    asked: Asked,
    environment: Environment,
    mut input: impl BufRead,
    out: &mut impl Write,
) -> Result<(), Failure> {
    let address = asked
        .address
        .or_else(|| here.address.clone())
        .ok_or_else(|| anyhow!("this computer has no network address; pass --address"))?;
    let user = here
        .user
        .clone()
        .ok_or_else(|| anyhow!("the account is unknown; set USER"))?;
    let home = here
        .home
        .clone()
        .ok_or_else(|| anyhow!("the home directory is unknown; set HOME"))?;
    let mut offer = Offer::of(here.computer.clone(), &here.hosts, &here.ssh.program);
    let route = this_computer(
        &here.computer,
        &address,
        asked.ssh_port,
        &user,
        &here.host_keys,
    );
    offer.routes.insert(0, route);
    let left_out = offer.left_out.clone();
    let count = offer.routes.len();
    let listener = Listener::open(offer).context("this computer cannot listen")?;
    let _announcement = match here.announce {
        true => Announcement::new(&here.computer, listener.port()),
        false => None,
    };
    let at = match address.parse::<IpAddr>() {
        Ok(ip) => told((ip, listener.port()).into()),
        Err(_) if listener.port() == PORT => address.clone(),
        Err(_) => format!("{address}:{}", listener.port()),
    };
    let say = Say {
        mode: environment.mode,
    };
    let events = listener.events();
    let mut first = true;
    let phone = loop {
        let Ok(event) = events.recv_blocking() else {
            return Err(anyhow!("this computer stopped listening").into());
        };
        match event {
            Event::Code(code) if first => {
                first = false;
                say.waiting(out, &here.computer, &at, &code, &left_out)?;
            }
            Event::Code(code) => say.code(out, &code)?,
            Event::WrongCode => say.wrong(out)?,
            Event::Taken(phone) => break phone,
        }
    };
    // Nobody else is waited for.
    drop(listener);
    say.taken(out, &phone, count)?;
    let agreed = asked.let_in || say.ask(out, &mut input)?;
    if !agreed {
        return Ok(say.declined(out)?);
    }
    let failed = let_in(&here, &home, &left_out, &phone, |name, outcome| {
        say.let_in(out, name, outcome)
    })?;
    match failed {
        0 => Ok(()),
        failed => Err(anyhow!("{failed} of {count} did not let {} in", phone.name).into()),
    }
}

/// Add the phone's key here and to the hosts it was handed; how many did not take it.
fn let_in(
    here: &Here,
    home: &std::path::Path,
    left_out: &[(String, String)],
    phone: &Phone,
    mut told: impl FnMut(&str, &Result<Authorized, String>) -> std::io::Result<()>,
) -> Result<usize, Failure> {
    let sign_in = SignIn::new(&phone.key, &phone.name)
        .ok_or_else(|| anyhow!("the phone has no key that hosts know"))?;
    let mut failed = 0;
    let outcome = authorize_here(home, &sign_in);
    failed += usize::from(outcome.is_err());
    told(&here.computer, &outcome)?;
    let reached = |host: &&Host| !left_out.iter().any(|(name, _)| *name == host.name);
    let hosts: Vec<_> = here.hosts.iter().filter(reached).cloned().collect();
    let mut written = Ok(());
    authorize(&here.ssh, &hosts, &sign_in, |host, outcome| {
        failed += usize::from(outcome.is_err());
        written = told(&host.name, &outcome);
        written.is_ok()
    });
    written?;
    Ok(failed)
}

/// How it is said, for people or for agents.
struct Say {
    mode: Mode,
}

impl Say {
    fn agent(&self) -> bool {
        matches!(self.mode, Mode::Agent)
    }

    fn waiting(
        &self,
        out: &mut impl Write,
        computer: &str,
        at: &str,
        code: &str,
        left_out: &[(String, String)],
    ) -> std::io::Result<()> {
        if self.agent() {
            writeln!(out, "computer:{computer} at:{at} code:{code}")?;
            for (name, why) in left_out {
                writeln!(out, "left-out:{name} why:{why}")?;
            }
        } else {
            writeln!(
                out,
                "Open SysWatch on an Android phone in the same network, choose {computer} \
                 under From your computer or type {at}, then type the code."
            )?;
            writeln!(out, "Code: {}", spaced(code))?;
            for (name, why) in left_out {
                writeln!(out, "{name} is left out. {why}.")?;
            }
            writeln!(out, "Listening until a phone takes it; Ctrl-C stops.")?;
        }
        out.flush()
    }

    fn code(&self, out: &mut impl Write, code: &str) -> std::io::Result<()> {
        match self.agent() {
            true => writeln!(out, "code:{code}")?,
            false => writeln!(out, "The code is another now: {}", spaced(code))?,
        }
        out.flush()
    }

    fn wrong(&self, out: &mut impl Write) -> std::io::Result<()> {
        match self.agent() {
            true => writeln!(out, "wrong-code")?,
            false => writeln!(out, "A phone tried another code.")?,
        }
        out.flush()
    }

    fn taken(&self, out: &mut impl Write, phone: &Phone, count: usize) -> std::io::Result<()> {
        let name = &phone.name;
        match self.agent() {
            true => writeln!(out, "taken:{name} hosts:{count}")?,
            false => {
                let hosts = match count {
                    1 => "1 host".to_owned(),
                    count => format!("{count} hosts"),
                };
                writeln!(out, "{name} has {hosts} now.")?;
                writeln!(
                    out,
                    "To sign in there it needs a key of its own on each of them, also on those \
                     that lead there. Its key only lets it run commands: it gets no terminal, \
                     and forwards nothing but through hosts that lead to others. It is added \
                     to ~/.ssh/authorized_keys."
                )?;
            }
        }
        out.flush()
    }

    /// Whether the person agrees; no answer is no.
    fn ask(&self, out: &mut impl Write, input: &mut impl BufRead) -> std::io::Result<bool> {
        match self.agent() {
            true => writeln!(out, "ask:let-in y/N")?,
            false => write!(out, "Let it sign in? [y/N] ")?,
        }
        out.flush()?;
        let mut answer = String::new();
        input.read_line(&mut answer)?;
        Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
    }

    fn declined(&self, out: &mut impl Write) -> std::io::Result<()> {
        match self.agent() {
            true => writeln!(out, "let-in:none")?,
            false => writeln!(out, "Nothing was added.")?,
        }
        out.flush()
    }

    fn let_in(
        &self,
        out: &mut impl Write,
        name: &str,
        outcome: &Result<Authorized, String>,
    ) -> std::io::Result<()> {
        let (agent, person) = match outcome {
            Ok(Authorized::Added) => ("added".to_owned(), "✓ Added".to_owned()),
            Ok(Authorized::Known) => ("known".to_owned(), "✓ It could sign in before".to_owned()),
            Err(why) => (format!("failed why:{why}"), format!("✗ {why}")),
        };
        match self.agent() {
            true => writeln!(out, "let-in:{name} {agent}")?,
            false => writeln!(out, "{name}: {person}")?,
        }
        out.flush()
    }
}

/// A code as it is easier to read: `123 456`.
fn spaced(code: &str) -> String {
    match code.split_at_checked(3) {
        Some((first, last)) => format!("{first} {last}"),
        None => code.to_owned(),
    }
}

#[cfg(test)]
mod tests;
