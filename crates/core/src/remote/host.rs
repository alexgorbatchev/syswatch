//! Machines to reach, and the saved ones.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A machine reachable over SSH. Its name is unique among the saved ones.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Host {
    pub name: String,
    pub destination: Destination,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    /// A host the SSH configuration names; everything else is read from there.
    Alias(String),
    Custom(Custom),
}

/// Connection details. What is left out is up to the SSH configuration.
/// Passwords and passphrases are never part of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Custom {
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// A private key file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// Hosts to go through, as `ssh -J` takes them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump: Option<String>,
}

/// A detail someone typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Host,
    User,
    Port,
    Identity,
    Jump,
}

impl Field {
    pub const ALL: [Self; 6] = [
        Self::Name,
        Self::Host,
        Self::User,
        Self::Port,
        Self::Identity,
        Self::Jump,
    ];
}

impl Host {
    pub fn alias(alias: impl Into<String>) -> Self {
        let alias = alias.into();
        Self {
            name: alias.clone(),
            destination: Destination::Alias(alias),
        }
    }

    /// A host from what was typed into each field, or what is wrong with it.
    /// `name` may be empty.
    pub fn typed(text: impl Fn(Field) -> String) -> Result<Self, Vec<(Field, String)>> {
        let mut wrong = Vec::new();
        let given = |field| Some(text(field).trim().to_owned()).filter(|text| !text.is_empty());
        let port = given(Field::Port).and_then(|port| match port.parse() {
            Ok(port) if port > 0 => Some(port),
            _ => {
                wrong.push((Field::Port, "Use a number from 1 to 65535".into()));
                None
            }
        });
        let custom = Custom {
            host: given(Field::Host).unwrap_or_default(),
            user: given(Field::User),
            port,
            identity: given(Field::Identity),
            jump: given(Field::Jump),
        };
        let name = given(Field::Name);
        let named = name.is_some();
        let name = name.unwrap_or_else(|| custom.to_string());
        let host = Self {
            name,
            destination: Destination::Custom(custom),
        };
        // A name taken from the other fields is only as wrong as they are.
        let problems = host.problems().into_iter();
        wrong.extend(problems.filter(|(field, _)| named || *field != Field::Name));
        if wrong.is_empty() {
            Ok(host)
        } else {
            Err(wrong)
        }
    }

    /// What keeps it from being passed to `ssh`. Its details end up on a command
    /// line and, for some, in a proxy command's shell, so anything that could
    /// read as an option or as shell syntax is refused.
    pub fn problems(&self) -> Vec<(Field, String)> {
        let mut wrong = Vec::new();
        if self.name.trim().is_empty() || self.name.chars().any(char::is_control) {
            wrong.push((Field::Name, "Use a name without control characters".into()));
        }
        let Destination::Custom(custom) = &self.destination else {
            let Destination::Alias(alias) = &self.destination else {
                return wrong;
            };
            if !is_alias(alias) {
                wrong.push((Field::Host, "Not a host SSH can be given".into()));
            }
            return wrong;
        };
        if custom.host.is_empty() {
            wrong.push((Field::Host, "Enter a host name or address".into()));
        } else if !plain(&custom.host, ".-_:%[]") {
            wrong.push((Field::Host, "Use a host name or address".into()));
        }
        let mut check = |field, value: &Option<String>, also: &str, message: &str| {
            if value.as_deref().is_some_and(|value| !plain(value, also)) {
                wrong.push((field, message.into()));
            }
        };
        check(
            Field::User,
            &custom.user,
            ".-_@+",
            "Use letters, numbers and . - _ @ +",
        );
        check(
            Field::Jump,
            &custom.jump,
            ".-_:%[]@+,",
            "Use hosts as user@host:port, with commas between them",
        );
        if custom
            .identity
            .as_deref()
            .is_some_and(|path| path.starts_with('-') || path.chars().any(char::is_control))
        {
            wrong.push((Field::Identity, "Use the path of a private key".into()));
        }
        wrong
    }

    /// What tells `ssh` where to go, the destination last.
    pub(super) fn arguments(&self) -> Vec<OsString> {
        let custom = match &self.destination {
            Destination::Alias(alias) => return vec!["--".into(), alias.into()],
            Destination::Custom(custom) => custom,
        };
        let mut arguments = Vec::new();
        let mut option = |flag: &str, value: Option<OsString>| {
            if let Some(value) = value {
                arguments.extend([flag.into(), value]);
            }
        };
        option("-l", custom.user.as_ref().map(Into::into));
        option("-p", custom.port.map(|port| port.to_string().into()));
        option("-i", custom.identity.as_ref().map(Into::into));
        option("-J", custom.jump.as_ref().map(Into::into));
        arguments.extend(["--".into(), custom.host.as_str().into()]);
        arguments
    }
}

impl fmt::Display for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Alias(alias) => f.write_str(alias),
            Self::Custom(custom) => custom.fmt(f),
        }
    }
}

impl fmt::Display for Custom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(user) = &self.user {
            write!(f, "{user}@")?;
        }
        match (self.port, self.host.contains(':')) {
            (Some(port), true) => write!(f, "[{}]:{port}", self.host),
            (Some(port), false) => write!(f, "{}:{port}", self.host),
            (None, _) => f.write_str(&self.host),
        }
    }
}

/// Whether a host an SSH configuration names can be passed to `ssh`.
pub(super) fn is_alias(alias: &str) -> bool {
    !alias.is_empty()
        && !alias.starts_with('-')
        && !alias
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "*?!\"'`$\\;&|<>(){}".contains(c))
}

fn plain(text: &str, also: &str) -> bool {
    !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || also.contains(c))
}

/// The file that keeps saved hosts.
#[derive(Debug, Clone)]
pub struct HostFile(PathBuf);

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    hosts: Vec<Host>,
}

impl HostFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// Where this user's saved hosts are.
    pub fn of_user() -> Option<Self> {
        Some(Self(dirs::config_dir()?.join("syswatch/hosts.json")))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The saved hosts; none where the file does not exist. One that could not
    /// be passed to `ssh` fails the read, so a broken file is never overwritten.
    pub fn load(&self) -> io::Result<Vec<Host>> {
        let text = match std::fs::read(&self.0) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let saved: Saved = serde_json::from_slice(&text)?;
        for host in &saved.hosts {
            if let Some((_, problem)) = host.problems().first() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("host {:?}: {problem}", host.name),
                ));
            }
        }
        Ok(saved.hosts)
    }

    /// Replace the saved hosts as a whole, or leave them as they were.
    pub fn save(&self, hosts: &[Host]) -> io::Result<()> {
        let directory = self.0.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(directory)?;
        let saved = Saved {
            hosts: hosts.to_vec(),
        };
        let mut text = serde_json::to_vec_pretty(&saved)?;
        text.push(b'\n');
        // Created readable by its owner alone.
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(&text)?;
        file.as_file().sync_all()?;
        file.persist(&self.0)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(fields: &[(Field, &str)]) -> Result<Host, Vec<(Field, String)>> {
        Host::typed(|field| {
            fields
                .iter()
                .find(|(given, _)| *given == field)
                .map_or_else(String::new, |(_, text)| (*text).into())
        })
    }

    fn words(host: &Host) -> Vec<String> {
        host.arguments()
            .into_iter()
            .map(|word| word.into_string().unwrap())
            .collect()
    }

    #[test]
    fn typed_details_become_arguments() {
        let host = typed(&[
            (Field::Host, " db.example.com "),
            (Field::User, "deploy"),
            (Field::Port, "2222"),
            (Field::Identity, "~/.ssh/id key"),
            (Field::Jump, "ops@bastion:22,edge"),
        ])
        .unwrap();
        assert_eq!(host.name, "deploy@db.example.com:2222");
        assert_eq!(
            words(&host),
            [
                "-l",
                "deploy",
                "-p",
                "2222",
                "-i",
                "~/.ssh/id key",
                "-J",
                "ops@bastion:22,edge",
                "--",
                "db.example.com"
            ]
        );
        let named = typed(&[(Field::Host, "::1"), (Field::Name, "Home")]).unwrap();
        assert_eq!(named.name, "Home");
        assert_eq!(words(&named), ["--", "::1"]);
        assert_eq!(words(&Host::alias("web")), ["--", "web"]);
    }

    #[test]
    fn destinations_read_as_ssh_writes_them() {
        let custom = |host: &str, port| Custom {
            host: host.into(),
            port,
            ..Custom::default()
        };
        let shown = |custom| Destination::Custom(custom).to_string();
        assert_eq!(shown(custom("a.example", None)), "a.example");
        assert_eq!(shown(custom("a.example", Some(22))), "a.example:22");
        assert_eq!(shown(custom("::1", Some(22))), "[::1]:22");
        assert_eq!(Host::alias("web").destination.to_string(), "web");
    }

    #[test]
    fn what_ssh_or_a_shell_could_misread_is_refused() {
        let cases = [
            (Field::Host, ""),
            (Field::Host, "-oProxyCommand=id"),
            (Field::Host, "a b"),
            (Field::Host, "a;id"),
            (Field::Host, "$(id)"),
            (Field::User, "-oProxyCommand=id"),
            (Field::User, "a`id`"),
            (Field::User, "a b"),
            (Field::Port, "0"),
            (Field::Port, "65536"),
            (Field::Port, "-1"),
            (Field::Port, "ssh"),
            (Field::Identity, "-F/tmp/x"),
            (Field::Identity, "a\nb"),
            (Field::Jump, "-x"),
            (Field::Jump, "a;id"),
            (Field::Name, "a\u{1b}b"),
        ];
        for (field, text) in cases {
            let mut fields = vec![(field, text)];
            if field != Field::Host {
                fields.push((Field::Host, "a.example"));
            }
            let wrong = typed(&fields).expect_err(text);
            assert_eq!(wrong.len(), 1, "{text}: {wrong:?}");
            assert_eq!(wrong[0].0, field, "{text}");
        }
        for alias in ["", "-x", "a b", "*.example", "a;b", "!a"] {
            assert!(!Host::alias(alias).problems().is_empty(), "{alias}");
        }
        assert!(Host::alias("web_1.example-2").problems().is_empty());
    }

    #[test]
    fn every_wrong_field_is_named_at_once() {
        let wrong = typed(&[(Field::Port, "x"), (Field::User, "a b")]).unwrap_err();
        let fields: Vec<_> = wrong.iter().map(|(field, _)| *field).collect();
        assert_eq!(fields, [Field::Port, Field::Host, Field::User], "{wrong:?}");
    }

    #[test]
    fn hosts_are_kept_between_runs() {
        let directory = tempfile::tempdir().unwrap();
        let file = HostFile::new(directory.path().join("new/hosts.json"));
        assert_eq!(file.load().unwrap(), []);
        let hosts = [
            Host::alias("web"),
            typed(&[(Field::Host, "a.example"), (Field::Port, "22")]).unwrap(),
        ];
        file.save(&hosts).unwrap();
        assert_eq!(file.load().unwrap(), hosts);
        file.save(&hosts[..1]).unwrap();
        assert_eq!(file.load().unwrap(), hosts[..1]);
        let left: Vec<_> = std::fs::read_dir(file.path().parent().unwrap())
            .unwrap()
            .collect();
        assert_eq!(left.len(), 1, "nothing but the file remains");
    }

    #[test]
    fn a_file_that_cannot_be_trusted_is_an_error() {
        let directory = tempfile::tempdir().unwrap();
        let file = HostFile::new(directory.path().join("hosts.json"));
        for text in [
            "{",
            r#"{"hosts":[{"name":"x","destination":{"alias":"-oProxyCommand=id"}}]}"#,
        ] {
            std::fs::write(file.path(), text).unwrap();
            assert!(file.load().is_err(), "{text}");
        }
        assert!(HostFile::new(directory.path()).load().is_err());
        assert!(HostFile::of_user().is_none_or(|file| file.path().ends_with("syswatch/hosts.json")));
    }
}
