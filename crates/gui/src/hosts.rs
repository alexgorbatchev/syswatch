//! The other machines people saved, and how to reach them.

use std::path::{Path, PathBuf};

use gpui::Context;
use syswatch_core::remote::{aliases, Alias, Connection, Helpers, Host, HostFile, Ssh};

use crate::TICK_MS;

pub struct Hosts {
    saved: Vec<Host>,
    file: Option<HostFile>,
    /// Why the saved hosts could not be read. They are not written over.
    broken: Option<String>,
    ssh: Ssh,
    /// Holds `.ssh/config`.
    home: Option<PathBuf>,
}

impl Hosts {
    /// This user's.
    pub fn of_user() -> Self {
        // Both programs `ssh` may need are parts of this package.
        let program = std::env::current_exe().ok();
        let ssh = Ssh {
            program: "ssh".into(),
            helpers: program
                .as_deref()
                .map_or_else(Helpers::default, Helpers::with),
            askpass: program,
            tick_ms: TICK_MS,
        };
        Self::new(HostFile::of_user(), ssh, dirs::home_dir())
    }

    pub fn new(file: Option<HostFile>, ssh: Ssh, home: Option<PathBuf>) -> Self {
        let (saved, broken) = match file.as_ref().map(HostFile::load) {
            None => (Vec::new(), None),
            Some(Ok(saved)) => (saved, None),
            Some(Err(error)) => (Vec::new(), Some(error.to_string())),
        };
        Self {
            broken: broken
                .zip(file.as_ref())
                .map(|(error, file)| format!("Cannot read {}: {error}", file.path().display())),
            saved,
            file,
            ssh,
            home,
        }
    }

    pub fn saved(&self) -> &[Host] {
        &self.saved
    }

    /// How they are reached.
    pub fn ssh(&self) -> &Ssh {
        &self.ssh
    }

    pub fn broken(&self) -> Option<&str> {
        self.broken.as_deref()
    }

    pub fn get(&self, name: &str) -> Option<&Host> {
        self.saved.iter().find(|host| host.name == name)
    }

    /// The hosts the SSH configuration names, or why it cannot be read.
    pub fn aliases(&self) -> Result<Vec<Alias>, String> {
        let Some(home) = &self.home else {
            return Err("This user has no home directory".into());
        };
        let config = home.join(".ssh/config");
        aliases(&config, home).map_err(|error| format!("Cannot read {}: {error}", config.display()))
    }

    /// Save `hosts` with the others.
    pub fn add(&mut self, hosts: Vec<Host>, cx: &mut Context<Self>) -> Result<(), String> {
        let mut saved = self.saved.clone();
        saved.extend(hosts);
        self.save(saved, cx)
    }

    /// Save `host` in place of the one called `name`.
    pub fn replace(
        &mut self,
        name: &str,
        host: Host,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut saved = self.saved.clone();
        match saved.iter_mut().find(|saved| saved.name == name) {
            Some(saved) => *saved = host,
            None => saved.push(host),
        }
        self.save(saved, cx)
    }

    pub fn remove(&mut self, name: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let mut saved = self.saved.clone();
        saved.retain(|host| host.name != name);
        self.save(saved, cx)
    }

    fn save(&mut self, hosts: Vec<Host>, cx: &mut Context<Self>) -> Result<(), String> {
        if let Some(broken) = &self.broken {
            return Err(broken.clone());
        }
        let mut names: Vec<_> = hosts.iter().map(|host| host.name.as_str()).collect();
        names.sort_unstable();
        if let Some(twice) = names.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(format!("There is already a host called {}", twice[0]));
        }
        if let Some(file) = &self.file {
            file.save(&hosts)
                .map_err(|error| format!("Cannot write {}: {error}", Path::display(file.path())))?;
        }
        self.saved = hosts;
        cx.notify();
        Ok(())
    }

    #[cfg(test)]
    pub fn ask_with(&mut self, program: PathBuf) {
        self.ssh.askpass = Some(program);
    }

    /// Connect to a host, asking people what `ssh` asks, or failing where it
    /// would ask.
    pub fn connect(&self, host: &Host, ask: bool) -> Connection {
        let quiet = Ssh {
            askpass: None,
            ..self.ssh.clone()
        };
        Connection::open(if ask { &self.ssh } else { &quiet }, host)
    }
}
