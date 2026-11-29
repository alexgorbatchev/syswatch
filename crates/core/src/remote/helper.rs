//! The `syswatch` command at the far end: how it is started, and the copies
//! that can be installed where it is missing.

use std::fmt;
use std::path::{Path, PathBuf};

use super::protocol::PROTOCOL;

/// Printed by [`bootstrap`] before the platform, when no helper was found.
pub(super) const MISSING: &str = "SYSWATCH-MISSING ";
/// Printed by [`bootstrap`] when an installed helper would not start.
pub(super) const UNUSABLE: &str = "SYSWATCH-UNUSABLE";

/// What a program is built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Platform {
    os: &'static str,
    arch: &'static str,
}

impl Platform {
    /// This program's own.
    pub const LOCAL: Self = Self {
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    };

    /// From `uname -s` and `uname -m`.
    pub fn from_uname(text: &str) -> Option<Self> {
        let (system, machine) = text.trim().split_once(' ')?;
        Some(Self {
            os: match system {
                "Linux" => "linux",
                "Darwin" => "macos",
                _ => return None,
            },
            arch: match machine.trim() {
                "x86_64" | "amd64" => "x86_64",
                "aarch64" | "arm64" => "aarch64",
                _ => return None,
            },
        })
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.os, self.arch)
    }
}

/// Where the helpers that can be installed are.
#[derive(Debug, Clone, Default)]
pub struct Helpers(Vec<PathBuf>);

impl Helpers {
    pub fn new(directories: impl IntoIterator<Item = PathBuf>) -> Self {
        Self(directories.into_iter().collect())
    }

    /// Those that come with `program`: beside it, or where its package puts
    /// them.
    pub fn with(program: &Path) -> Self {
        let beside = program.parent().unwrap_or(Path::new("."));
        Self::new([
            beside.to_path_buf(),
            beside.join("../Resources/hosts"),
            beside.join("../lib/syswatch/hosts"),
        ])
    }

    /// The helper for `platform`. The command built with this program fits its
    /// own platform.
    pub fn find(&self, platform: Platform) -> Option<PathBuf> {
        let own = (platform == Platform::LOCAL).then(|| "syswatch".to_owned());
        std::iter::once(format!("syswatch-{platform}"))
            .chain(own)
            .flat_map(|name| self.0.iter().map(move |directory| directory.join(&name)))
            .find(|path| path.is_file())
    }
}

/// What the far end's shell runs. It starts the installed helper, or one on the
/// `PATH`, if it speaks this protocol. Otherwise it names its platform and waits
/// for a helper: its size on a line, then its bytes.
///
/// It is one word in single quotes, so it holds none, and one line, so that
/// any login shell passes it on to `sh` unread.
pub(super) fn bootstrap(tick_ms: u64) -> String {
    let script = [
        r#"h="$HOME/.cache/syswatch/syswatch""#,
        &format!(
            r#"run() {{ "$1" serve --protocol {PROTOCOL} --check >/dev/null 2>&1 </dev/null && exec "$1" serve --protocol {PROTOCOL} --interval {tick_ms}; }}"#
        ),
        r#"run "$h""#,
        "run syswatch",
        &format!(r#"echo "{MISSING}$(uname -s) $(uname -m)""#),
        "read -r n || exit 1",
        "umask 077",
        r#"n="$n" && mkdir -p "${h%/*}" && head -c "$n" >"$h.$$" && test "$(wc -c <"$h.$$")" -eq "$n" && chmod 700 "$h.$$" && mv -f "$h.$$" "$h" || { rm -f "$h.$$"; exit 1; }"#,
        r#"run "$h""#,
        &format!("echo {UNUSABLE}"),
        "exit 1",
    ]
    .join("; ");
    format!("sh -c '{script}'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platforms_are_read_from_uname() {
        let read = |text| Platform::from_uname(text).map(|p| p.to_string());
        for (text, platform) in [
            ("Linux x86_64", "linux-x86_64"),
            ("Linux aarch64\r\n", "linux-aarch64"),
            ("Darwin arm64", "macos-aarch64"),
            ("Darwin x86_64", "macos-x86_64"),
        ] {
            assert_eq!(read(text).as_deref(), Some(platform));
        }
        for text in ["", "Linux", "FreeBSD amd64", "Linux riscv64"] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn a_helper_is_found_by_platform() {
        let package = tempfile::tempdir().unwrap();
        let place = |path: &str| {
            let path = package.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        };
        let helpers = Helpers::with(&package.path().join("bin/syswatch-gui"));
        std::fs::create_dir_all(package.path().join("bin")).unwrap();
        let linux = Platform::from_uname("Linux aarch64").unwrap();
        let mac = Platform::from_uname("Darwin arm64").unwrap();
        assert_eq!(helpers.find(linux), None);
        place("lib/syswatch/hosts/syswatch-linux-aarch64");
        place("Resources/hosts/syswatch-macos-aarch64");
        for (platform, name) in [(linux, "linux-aarch64"), (mac, "macos-aarch64")] {
            let found = helpers.find(platform).unwrap();
            assert!(found.ends_with(format!("syswatch-{name}")), "{found:?}");
        }
        assert_eq!(Helpers::default().find(Platform::LOCAL), None);
        let other = if Platform::LOCAL.os == "linux" {
            Platform::from_uname("Darwin x86_64")
        } else {
            Platform::from_uname("Linux x86_64")
        };
        std::fs::remove_dir_all(package.path()).unwrap();
        place("bin/syswatch");
        let own = helpers.find(Platform::LOCAL).unwrap();
        assert!(own.ends_with("bin/syswatch"), "{own:?}");
        assert_eq!(helpers.find(other.unwrap()), None);
    }

    #[test]
    fn any_shell_passes_the_script_on_whole() {
        let command = bootstrap(1000);
        let script = command
            .strip_prefix("sh -c '")
            .and_then(|rest| rest.strip_suffix('\''))
            .expect("one quoted word");
        assert!(!script.contains(['\'', '\n', '!']), "{script}");
        let checked = std::process::Command::new("sh")
            .args(["-n", "-c", script])
            .status()
            .unwrap();
        assert!(checked.success(), "sh cannot read it: {script}");
    }
}
