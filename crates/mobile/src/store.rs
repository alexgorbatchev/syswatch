//! What the app keeps: hosts, the keys they are known by and its own key.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use russh::keys::ssh_key::LineEnding;
use russh::keys::PrivateKey;
use serde::{Deserialize, Serialize};
use syswatch_core::config;
use syswatch_core::order::Sort;
use syswatch_core::remote::{Hop, Route};
use syswatch_pairing::Offer;

/// A host to watch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub route: Route,
    /// The computer it was taken from, where nobody typed it here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

impl Saved {
    pub fn name(&self) -> &str {
        &self.route.name
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    hosts: Vec<Saved>,
    /// The key of every host that people said is the right one, by its address.
    trusted: BTreeMap<String, String>,
    sort: Sort,
}

/// Shared by views and connections.
#[derive(Clone)]
pub struct Store(Arc<Inner>);

struct Inner {
    /// `None` keeps nothing.
    directory: Option<PathBuf>,
    kept: Mutex<Kept>,
    key: Arc<PrivateKey>,
}

impl Store {
    /// What `directory` holds, with a key of its own from now on.
    pub fn open(directory: &Path) -> io::Result<Self> {
        let kept = match std::fs::read(directory.join(HOSTS)) {
            Ok(text) => serde_json::from_slice(&text)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Kept::default(),
            Err(error) => return Err(error),
        };
        Ok(Self(Arc::new(Inner {
            key: Arc::new(key(&directory.join(KEY))?),
            directory: Some(directory.into()),
            kept: Mutex::new(kept),
        })))
    }

    /// Keeps nothing, for tests and made-up screens. Its key is always the same.
    pub fn in_memory() -> Self {
        Self(Arc::new(Inner {
            directory: None,
            kept: Mutex::default(),
            key: Arc::new(key_of(&[7; 32])),
        }))
    }

    /// What it signs in to hosts with.
    pub fn key(&self) -> Arc<PrivateKey> {
        Arc::clone(&self.0.key)
    }

    /// Its public half, as hosts are told of it.
    pub fn public_key(&self) -> String {
        let key = self.0.key.public_key().to_openssh();
        key.expect("a key of this kind has a text form")
    }

    pub fn hosts(&self) -> Vec<Saved> {
        self.read(|kept| kept.hosts.clone())
    }

    pub fn sort(&self) -> Sort {
        self.read(|kept| kept.sort)
    }

    pub fn set_sort(&self, sort: Sort) -> Result<(), String> {
        self.change(|kept| kept.sort = sort)
    }

    /// Keep a host that was typed, or say what is wrong.
    pub fn add(&self, route: Route) -> Result<(), String> {
        if self.read(|kept| kept.hosts.iter().any(|host| host.name() == route.name)) {
            return Err(format!("There is already a host called {}", route.name));
        }
        self.change(|kept| kept.hosts.push(Saved { route, from: None }))
    }

    pub fn remove(&self, name: &str) -> Result<(), String> {
        self.change(|kept| kept.hosts.retain(|host| host.name() != name))
    }

    /// Keep what a computer offers in place of what it offered before.
    pub fn take(&self, offer: Offer) -> Result<(), String> {
        let Offer {
            computer, routes, ..
        } = offer;
        self.change(|kept| {
            kept.hosts
                .retain(|host| host.from.as_ref() != Some(&computer));
            for mut route in routes {
                if kept.hosts.iter().any(|host| host.name() == route.name) {
                    route.name = format!("{} ({computer})", route.name);
                }
                kept.hosts.push(Saved {
                    route,
                    from: Some(computer.clone()),
                });
            }
        })
    }

    /// The keys a machine is known by, its kind before each.
    pub fn keys_of(&self, hop: &Hop) -> Vec<String> {
        let trusted = self.read(|kept| kept.trusted.get(&address(hop)).cloned());
        hop.keys.iter().cloned().chain(trusted).collect()
    }

    /// Know a machine by `key` from now on.
    pub fn trust(&self, hop: &Hop, key: &str) -> Result<(), String> {
        self.change(|kept| {
            kept.trusted.insert(address(hop), key.to_owned());
        })
    }

    fn read<T>(&self, of: impl FnOnce(&Kept) -> T) -> T {
        of(&self.0.kept.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Have it otherwise, or as it was where that cannot be kept.
    fn change(&self, change: impl FnOnce(&mut Kept)) -> Result<(), String> {
        let mut kept = self.0.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let mut changed = kept.clone();
        change(&mut changed);
        if let Some(directory) = &self.0.directory {
            serde_json::to_vec_pretty(&changed)
                .map_err(io::Error::from)
                .and_then(|text| config::write(&directory.join(HOSTS), &text))
                .map_err(|error| format!("Cannot be saved: {error}"))?;
        }
        *kept = changed;
        Ok(())
    }
}

const HOSTS: &str = "hosts.json";
const KEY: &str = "id_ed25519";

fn address(hop: &Hop) -> String {
    format!("{} {}", hop.host, hop.port)
}

fn new_key() -> PrivateKey {
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).expect("the system has random numbers");
    key_of(&seed)
}

fn key_of(seed: &[u8; 32]) -> PrivateKey {
    let pair = KeypairData::Ed25519(Ed25519Keypair::from_seed(seed));
    PrivateKey::new(pair, "syswatch").expect("it needs no password")
}

fn key(path: &Path) -> io::Result<PrivateKey> {
    let broken = |error: russh::keys::ssh_key::Error| io::Error::other(error.to_string());
    match std::fs::read(path) {
        Ok(text) => return PrivateKey::from_openssh(text).map_err(broken),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let key = new_key();
    let text = key.to_openssh(LineEnding::LF).map_err(broken)?;
    // Readable by its owner alone.
    config::write(path, text.as_bytes())?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    pub fn route(name: &str) -> Route {
        Route {
            name: name.into(),
            hops: vec![hop()],
        }
    }

    fn hop() -> Hop {
        Hop {
            host: "10.0.0.5".into(),
            port: 22,
            user: "alex".into(),
            keys: vec!["ssh-ed25519 AAAA".into()],
        }
    }

    fn offer(computer: &str, names: &[&str]) -> Offer {
        Offer {
            computer: computer.into(),
            routes: names.iter().map(|name| route(name)).collect(),
            left_out: Vec::new(),
        }
    }

    fn names(store: &Store) -> Vec<String> {
        let hosts = store.hosts();
        hosts.iter().map(|host| host.name().to_owned()).collect()
    }

    #[test]
    fn what_is_kept_is_there_again() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(directory.path()).unwrap();
        store.add(route("box")).unwrap();
        store.set_sort(Sort::Cpu).unwrap();
        store.trust(&hop(), "ecdsa BBBB").unwrap();
        let again = Store::open(directory.path()).unwrap();
        assert_eq!(names(&again), ["box"]);
        assert_eq!(again.sort(), Sort::Cpu);
        assert_eq!(again.keys_of(&hop()), ["ssh-ed25519 AAAA", "ecdsa BBBB"]);
        assert_eq!(again.public_key(), store.public_key());
        assert!(store.public_key().starts_with("ssh-ed25519 AAAA"));
        let mode = std::fs::metadata(directory.path().join(KEY)).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        assert_ne!(Store::in_memory().public_key(), store.public_key());
    }

    #[test]
    fn a_computer_replaces_only_what_it_offered() {
        let store = Store::in_memory();
        store.add(route("own")).unwrap();
        store.take(offer("desk", &["a", "b"])).unwrap();
        store.take(offer("laptop", &["b", "own"])).unwrap();
        let all = ["own", "a", "b", "b (laptop)", "own (laptop)"];
        assert_eq!(names(&store), all);
        store.take(offer("desk", &["c"])).unwrap();
        assert_eq!(names(&store), ["own", "b (laptop)", "own (laptop)", "c"]);
        let twice = store.add(route("c")).unwrap_err();
        assert!(twice.contains("already"), "{twice}");
        store.remove("own").unwrap();
        assert_eq!(names(&store), ["b (laptop)", "own (laptop)", "c"]);
    }

    #[test]
    fn what_cannot_be_read_or_written_is_said() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join(HOSTS), "{").unwrap();
        assert!(Store::open(directory.path()).is_err());
        std::fs::remove_file(directory.path().join(HOSTS)).unwrap();
        std::fs::write(directory.path().join(KEY), "no key").unwrap();
        assert!(Store::open(directory.path()).is_err());
        std::fs::remove_file(directory.path().join(KEY)).unwrap();
        let store = Store::open(directory.path()).unwrap();
        std::fs::create_dir(directory.path().join(HOSTS)).unwrap();
        let error = store.add(route("box")).unwrap_err();
        assert!(error.starts_with("Cannot be saved"), "{error}");
        assert!(store.hosts().is_empty(), "as it was");
        assert!(Store::open(directory.path()).is_err());
    }
}
