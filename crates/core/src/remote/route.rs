//! The way to a host, for a device that has neither this user's SSH configuration
//! nor `ssh`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use super::host::{Custom, Destination, Host};

/// How many hosts may be gone through, one after another.
const MOST_JUMPS: usize = 8;

/// The machines a connection goes to, one through the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    /// What the host is called.
    pub name: String,
    /// The last of them is the host.
    pub hops: Vec<Hop>,
}

/// A machine to sign in to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hop {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// The keys it is known by, as in a list of known hosts but without names.
    #[serde(default)]
    pub keys: Vec<String>,
}

impl Route {
    /// The way `ssh` would take to `host`, or why another device cannot.
    pub fn to(ssh: &Path, host: &Host) -> Result<Self, String> {
        Ok(Self {
            name: host.name.clone(),
            hops: hops(ssh, host, 0)?,
        })
    }

    pub fn host(&self) -> Option<&Hop> {
        self.hops.last()
    }
}

impl std::fmt::Display for Hop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let custom = Custom {
            host: self.host.clone(),
            user: Some(self.user.clone()),
            port: Some(self.port).filter(|port| *port != 22),
            ..Custom::default()
        };
        custom.fmt(f)
    }
}

fn hops(ssh: &Path, host: &Host, depth: usize) -> Result<Vec<Hop>, String> {
    if depth > MOST_JUMPS {
        return Err("It is reached through too many other hosts".into());
    }
    let settings = Settings::of(ssh, host)?;
    let mut route = Vec::new();
    for jump in settings.jumps()? {
        route.extend(hops(ssh, &jump, depth + 1)?);
    }
    route.push(settings.hop(ssh)?);
    Ok(route)
}

/// The hosts that are gone through on the way to `host`, as `ssh` is told of them.
pub(super) fn jumps(ssh: &Path, host: &Host) -> Result<Vec<Host>, String> {
    let mut found = Vec::new();
    let mut open = vec![(host.clone(), 0)];
    while let Some((host, depth)) = open.pop() {
        if depth > MOST_JUMPS {
            return Err("It is reached through too many other hosts".into());
        }
        for jump in Settings::of(ssh, &host)?.jumps()? {
            open.push((jump.clone(), depth + 1));
            found.push(jump);
        }
    }
    Ok(found)
}

/// What `ssh` would do, by its configuration.
struct Settings(Vec<(String, String)>);

impl Settings {
    fn of(ssh: &Path, host: &Host) -> Result<Self, String> {
        if let Some((_, problem)) = host.problems().into_iter().next() {
            return Err(problem);
        }
        let told = Command::new(ssh)
            .arg("-G")
            .args(host.arguments())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|error| format!("cannot run {}: {error}", ssh.display()))?;
        if !told.status.success() {
            return Err("SSH does not know how to reach it".into());
        }
        let text = String::from_utf8_lossy(&told.stdout);
        let settings = text.lines().filter_map(|line| line.split_once(' '));
        Ok(Self(
            settings
                .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
                .collect(),
        ))
    }

    fn get(&self, name: &str) -> Option<&str> {
        let found = self.0.iter().find(|(known, _)| known == name)?;
        Some(found.1.as_str()).filter(|value| !value.is_empty() && *value != "none")
    }

    fn jumps(&self) -> Result<Vec<Host>, String> {
        if self.get("proxycommand").is_some() {
            return Err("It is reached through a proxy command".into());
        }
        let jumps = self.get("proxyjump").unwrap_or_default().split(',');
        jumps.filter(|jump| !jump.is_empty()).map(jump).collect()
    }

    fn hop(&self, ssh: &Path) -> Result<Hop, String> {
        let unknown = || "SSH does not know how to reach it".to_owned();
        let host = self.get("hostname").ok_or_else(unknown)?.to_owned();
        let port = self.get("port").and_then(|port| port.parse().ok());
        let port = port.ok_or_else(unknown)?;
        let name = match (self.get("hostkeyalias"), port) {
            (Some(alias), _) => alias.to_owned(),
            (None, 22) => host.clone(),
            (None, port) => format!("[{host}]:{port}"),
        };
        Ok(Hop {
            keys: self.known(&keygen(ssh), &name),
            user: self.get("user").ok_or_else(unknown)?.to_owned(),
            host,
            port,
        })
    }

    /// The keys `name` is known by.
    fn known(&self, keygen: &Path, name: &str) -> Vec<String> {
        let files = ["userknownhostsfile", "globalknownhostsfile"];
        let files = files.iter().filter_map(|setting| self.get(setting));
        let mut keys = Vec::new();
        for file in files.flat_map(str::split_whitespace) {
            let file = match (file.strip_prefix("~/"), dirs::home_dir()) {
                (Some(rest), Some(home)) => home.join(rest),
                _ => PathBuf::from(file),
            };
            // Names in it may be hashed, which the program sees through.
            let found = Command::new(keygen)
                .arg("-F")
                .arg(name)
                .arg("-f")
                .arg(file)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output();
            let found = found.map(|found| found.stdout).unwrap_or_default();
            let found = String::from_utf8_lossy(&found);
            keys.extend(found.lines().filter_map(key));
        }
        keys.sort();
        keys.dedup();
        keys
    }
}

/// `ssh-keygen` beside `ssh`, wherever that is looked for.
fn keygen(ssh: &Path) -> PathBuf {
    ssh.with_file_name("ssh-keygen")
}

/// The key of a line of known hosts. One that is revoked or signs others is none.
fn key(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    let names = words.next()?;
    if names.starts_with(['#', '@']) {
        return None;
    }
    Some(format!("{} {}", words.next()?, words.next()?))
}

/// A host to go through, as `ProxyJump` takes it: `[user@]host[:port]` or an URI.
fn jump(text: &str) -> Result<Host, String> {
    let wrong = || format!("SSH would go through {text}, which is not understood");
    let rest = text.strip_prefix("ssh://").unwrap_or(text);
    let (user, rest) = match rest.rsplit_once('@') {
        Some((user, rest)) => (Some(user.to_owned()), rest),
        None => (None, rest),
    };
    let (host, port) = match rest.strip_prefix('[') {
        Some(rest) => {
            let (host, port) = rest.split_once(']').ok_or_else(wrong)?;
            (host, port.strip_prefix(':'))
        }
        None => match rest.split_once(':') {
            Some((host, port)) if !port.contains(':') => (host, Some(port)),
            _ => (rest, None),
        },
    };
    let port = port.map(str::parse).transpose().map_err(|_| wrong())?;
    let custom = Custom {
        host: host.into(),
        user,
        port,
        ..Custom::default()
    };
    Ok(Host {
        name: text.into(),
        destination: Destination::Custom(custom),
    })
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A directory with programs in place of `ssh` and `ssh-keygen`.
    pub fn programs(ssh: &str, keygen: &str) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        for (name, text) in [("ssh", ssh), ("ssh-keygen", keygen)] {
            let path = directory.path().join(name);
            // Written by another process, as in the connection's tests.
            let source = path.with_extension("text");
            fs::write(&source, format!("#!/bin/sh\n{text}\n")).unwrap();
            fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
            let mut copy = Command::new("cp");
            assert!(copy
                .arg("-p")
                .arg(&source)
                .arg(&path)
                .status()
                .unwrap()
                .success());
        }
        directory
    }

    const SETTINGS: &str = r#"
[ "$1" = -G ] || exit 9
shift
for last; do :; done
case "$last" in
box) printf 'host box\nuser alex\nhostname 10.0.0.5\nport 2222\nproxyjump hop,me@[fe80::1]:23\nuserknownhostsfile /known /more\n' ;;
hop) printf 'user root\nhostname hop.example\nport 22\nproxycommand none\nproxyjump none\n' ;;
fe80::1) printf 'user me\nhostname fe80::1\nport 23\nhostkeyalias inner\nuserknownhostsfile /known\n' ;;
tunnel) printf 'user me\nhostname t\nport 22\nproxycommand nc %%h %%p\n' ;;
loop) printf 'user me\nhostname t\nport 22\nproxyjump loop\n' ;;
partial) printf 'user me\nhostname t\n' ;;
*) exit 255 ;;
esac"#;
    const KEYGEN: &str = r#"
[ "$4" = /known ] || exit 1
case "$2" in
'[10.0.0.5]:2222') printf '# Host found: line 1\n|1|x|y= ssh-ed25519 AAAAbox comment\n@revoked box ssh-rsa AAAAold\nbox ecdsa AAAAother\nbox ssh-ed25519 AAAAbox\n' ;;
inner) echo 'inner ssh-ed25519 AAAAinner' ;;
*) exit 1 ;;
esac"#;

    fn to(alias: &str) -> Result<Route, String> {
        let programs = programs(SETTINGS, KEYGEN);
        Route::to(&programs.path().join("ssh"), &Host::alias(alias))
    }

    fn hop(user: &str, host: &str, port: u16, keys: &[&str]) -> Hop {
        Hop {
            host: host.into(),
            port,
            user: user.into(),
            keys: keys.iter().map(|key| (*key).into()).collect(),
        }
    }

    #[test]
    fn a_route_is_what_ssh_would_do() {
        let route = to("box").unwrap();
        assert_eq!(route.name, "box");
        let keys = ["ecdsa AAAAother", "ssh-ed25519 AAAAbox"];
        let expected = [
            hop("root", "hop.example", 22, &[]),
            hop("me", "fe80::1", 23, &["ssh-ed25519 AAAAinner"]),
            hop("alex", "10.0.0.5", 2222, &keys),
        ];
        assert_eq!(route.hops, expected);
        assert_eq!(route.host().unwrap().to_string(), "alex@10.0.0.5:2222");
        assert_eq!(expected[0].to_string(), "root@hop.example");
        let text = serde_json::to_string(&route).unwrap();
        assert_eq!(serde_json::from_str::<Route>(&text).unwrap(), route);
    }

    #[test]
    fn what_another_device_cannot_do_is_refused() {
        for (alias, why) in [
            ("tunnel", "proxy command"),
            ("loop", "too many"),
            ("partial", "does not know"),
            ("elsewhere", "does not know"),
            ("-oProxyCommand=id", "Not a host"),
        ] {
            let problem = to(alias).unwrap_err();
            assert!(problem.contains(why), "{alias}: {problem}");
        }
        let problem = Route::to(Path::new("/nonexistent/ssh"), &Host::alias("box")).unwrap_err();
        assert!(
            problem.starts_with("cannot run /nonexistent/ssh"),
            "{problem}"
        );
    }

    #[test]
    fn jumps_are_told_as_they_are_configured() {
        let programs = programs(SETTINGS, KEYGEN);
        let ssh = programs.path().join("ssh");
        let found = jumps(&ssh, &Host::alias("box")).unwrap();
        let names: Vec<_> = found.iter().map(|host| host.name.as_str()).collect();
        assert_eq!(names, ["hop", "me@[fe80::1]:23"]);
        assert!(jumps(&ssh, &Host::alias("hop")).unwrap().is_empty());
        assert!(jumps(&ssh, &Host::alias("loop")).is_err());
    }

    #[test]
    fn jumps_are_read_in_every_form() {
        for (text, user, host, port) in [
            ("hop", None, "hop", None),
            ("me@hop", Some("me"), "hop", None),
            ("me@hop:23", Some("me"), "hop", Some(23)),
            ("ssh://me@hop:23", Some("me"), "hop", Some(23)),
            ("[::1]:23", None, "::1", Some(23)),
            ("[::1]", None, "::1", None),
            ("fe80::1", None, "fe80::1", None),
        ] {
            let Destination::Custom(custom) = jump(text).unwrap().destination else {
                panic!("{text}");
            };
            assert_eq!(custom.user.as_deref(), user, "{text}");
            assert_eq!((custom.host.as_str(), custom.port), (host, port), "{text}");
        }
        for wrong in ["hop:x", "[::1", "[::1]:x"] {
            assert!(jump(wrong).is_err(), "{wrong}");
        }
    }
}
