//! The hosts an SSH configuration names.
//!
//! Only names are needed: `ssh` itself resolves everything else when it
//! connects. A strict parser would reject files OpenSSH accepts over an option
//! that does not matter here, so this reads `Host`, `HostName`, `User`, `Port`
//! and `Include` and passes over the rest.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use super::host::is_alias;

/// How deep `Include` may nest, as in OpenSSH.
const DEPTH: usize = 16;

/// A host an SSH configuration names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alias {
    pub name: String,
    /// Where its own section says it leads, when it says.
    pub leads_to: Option<String>,
}

/// The hosts `config` and the files it includes name, in order, without
/// patterns. Relative includes are in `home`'s `.ssh`. None where there is no
/// such file.
pub fn aliases(config: &Path, home: &Path) -> io::Result<Vec<Alias>> {
    let mut reader = Reader {
        home,
        found: Vec::new(),
        section: Vec::new(),
    };
    match reader.read(config, 0) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
        Ok(()) => Ok(reader.finish()),
    }
}

#[derive(Default)]
struct Section {
    name: String,
    host_name: Option<String>,
    user: Option<String>,
    port: Option<String>,
}

struct Reader<'a> {
    home: &'a Path,
    found: Vec<Section>,
    /// Where in `found` the section being read is.
    section: Vec<usize>,
}

impl Reader<'_> {
    fn read(&mut self, path: &Path, depth: usize) -> io::Result<()> {
        let text = std::fs::read(path)?;
        for line in String::from_utf8_lossy(&text).lines() {
            let Some((keyword, values)) = words(line) else {
                continue;
            };
            match keyword.to_ascii_lowercase().as_str() {
                "host" => self.open(&values),
                // Its conditions are for `ssh` to decide.
                "match" => self.section.clear(),
                "include" => self.include(&values, depth),
                "hostname" => self.set(&values, |section| &mut section.host_name),
                "user" => self.set(&values, |section| &mut section.user),
                "port" => self.set(&values, |section| &mut section.port),
                _ => {}
            }
        }
        Ok(())
    }

    fn open(&mut self, names: &[String]) {
        self.section.clear();
        for name in names.iter().filter(|name| is_alias(name)) {
            self.section.push(self.found.len());
            self.found.push(Section {
                name: name.clone(),
                ..Section::default()
            });
        }
    }

    /// The first value counts, as in OpenSSH.
    fn set(&mut self, values: &[String], field: impl Fn(&mut Section) -> &mut Option<String>) {
        for &at in &self.section {
            let field = field(&mut self.found[at]);
            if field.is_none() {
                *field = values.first().cloned();
            }
        }
    }

    /// A section an included file opens ends with the file. One that cannot be
    /// read is left out, as `ssh` leaves it out.
    fn include(&mut self, patterns: &[String], depth: usize) {
        if depth >= DEPTH {
            return;
        }
        for pattern in patterns {
            let pattern = match pattern.strip_prefix("~/") {
                Some(rest) => self.home.join(rest),
                None => self.home.join(".ssh").join(pattern),
            };
            for path in expand(&pattern) {
                let outer = self.section.clone();
                let _ = self.read(&path, depth + 1);
                self.section = outer;
            }
        }
    }

    fn finish(self) -> Vec<Alias> {
        let mut seen = HashSet::new();
        self.found
            .into_iter()
            .filter(|section| seen.insert(section.name.clone()))
            .map(|section| {
                let given =
                    section.host_name.is_some() || section.user.is_some() || section.port.is_some();
                let leads_to = given.then(|| {
                    let host = section.host_name.as_deref().unwrap_or(&section.name);
                    let user = section.user.map_or_else(String::new, |user| user + "@");
                    let port = section
                        .port
                        .filter(|port| port != "22")
                        .map_or_else(String::new, |port| format!(":{port}"));
                    crate::collect::scrubbed(format!("{user}{host}{port}"))
                });
                Alias {
                    name: section.name,
                    leads_to,
                }
            })
            .collect()
    }
}

/// The files a pattern names, sorted, as `ssh` reads them.
fn expand(pattern: &Path) -> Vec<PathBuf> {
    pattern
        .to_str()
        .and_then(|pattern| glob::glob(pattern).ok())
        .map(|paths| paths.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

/// A line's keyword and values. Values may be quoted, and an equals sign may
/// follow the keyword.
fn words(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    let (keyword, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let mut rest = rest.strip_prefix('=').unwrap_or(rest).trim_start();
    let mut values = Vec::new();
    while !rest.is_empty() && !rest.starts_with('#') {
        let (value, after) = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len())),
        };
        values.push(value.to_owned());
        rest = after.trim_start();
    }
    Some((keyword.to_owned(), values))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home(tempfile::TempDir);

    impl Home {
        fn new(files: &[(&str, &str)]) -> Self {
            let home = tempfile::tempdir().unwrap();
            for (path, text) in files {
                let path = home.path().join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            Self(home)
        }

        fn aliases(&self) -> Vec<Alias> {
            let home = self.0.path();
            aliases(&home.join(".ssh/config"), home).unwrap()
        }

        fn names(&self) -> Vec<String> {
            self.aliases().into_iter().map(|a| a.name).collect()
        }
    }

    #[test]
    fn hosts_are_listed_with_where_they_lead() {
        let home = Home::new(&[(
            ".ssh/config",
            "# mine\n\
             User everyone\n\
             Host web db\n\
             \x20 HostName 10.0.0.1 # inside\n\
             \x20 User deploy\n\
             \x20 User ignored\n\
             \x20 ConnectTimeout 5m\n\
             HOST=edge\n\
             \tport = 2222\n\
             Host plain\n\
             Host \"quoted\"\n\
             \x20 Port 22\n\
             \x20 HostName \"q.example\"\n",
        )]);
        let alias = |name: &str, leads_to: Option<&str>| Alias {
            name: name.into(),
            leads_to: leads_to.map(Into::into),
        };
        assert_eq!(
            home.aliases(),
            [
                alias("web", Some("deploy@10.0.0.1")),
                alias("db", Some("deploy@10.0.0.1")),
                alias("edge", Some("edge:2222")),
                alias("plain", None),
                alias("quoted", Some("q.example")),
            ]
        );
    }

    #[test]
    fn patterns_and_options_are_no_hosts() {
        let home = Home::new(&[(
            ".ssh/config",
            "Host * *.example !web -oProxyCommand=id a? real\n\
             Match host real\n User nobody\nHost real\n Port 1\n",
        )]);
        assert_eq!(home.names(), ["real"]);
        assert_eq!(home.aliases()[0].leads_to, None);
    }

    #[test]
    fn includes_are_followed_in_place() {
        let home = Home::new(&[
            (
                ".ssh/config",
                "Host first\n Include config.d/* ~/more missing\n User late\nHost last\n",
            ),
            (".ssh/config.d/b", "Host b\n"),
            (".ssh/config.d/a", "Host a\n User inner\n"),
            ("more", "Host more\n"),
        ]);
        assert_eq!(home.names(), ["first", "a", "b", "more", "last"]);
        let found = home.aliases();
        assert_eq!(found[0].leads_to.as_deref(), Some("late@first"));
        assert_eq!(found[1].leads_to.as_deref(), Some("inner@a"));
        assert_eq!(found[2].leads_to, None);
    }

    #[test]
    fn an_include_cycle_ends() {
        let home = Home::new(&[(".ssh/config", "Include config\nHost only\n")]);
        assert_eq!(home.names(), ["only"]);
    }

    #[test]
    fn a_missing_file_names_none_and_an_unreadable_one_fails() {
        let home = Home::new(&[]);
        assert_eq!(home.names(), Vec::<String>::new());
        assert!(aliases(home.0.path(), home.0.path()).is_err());
    }
}
