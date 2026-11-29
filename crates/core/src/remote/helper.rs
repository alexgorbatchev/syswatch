//! The copies of the `syswatch` command that can be installed on other machines.

use std::fmt;
use std::path::{Path, PathBuf};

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

/// A file's checksum and size, as POSIX `cksum` computes them, joined by a colon.
pub(super) fn checksum(bytes: &[u8]) -> String {
    let step = |mut crc: u32, byte: u8| {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc >> 31 == 1 { 0x04c1_1db7 } else { 0 };
        }
        crc
    };
    let crc = bytes.iter().fold(0, |crc, byte| step(crc, *byte));
    // Its length follows it, least significant byte first.
    let mut length = bytes.len() as u64;
    let mut crc = crc;
    while length > 0 {
        crc = step(crc, length as u8);
        length >>= 8;
    }
    format!("{}:{}", !crc, bytes.len())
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
    fn checksums_are_those_of_the_tool() {
        let directory = tempfile::tempdir().unwrap();
        for bytes in [&b""[..], b"a", b"hello\n", &[0xff; 3000]] {
            let path = directory.path().join("file");
            std::fs::write(&path, bytes).unwrap();
            let output = std::process::Command::new("cksum")
                .stdin(std::fs::File::open(&path).unwrap())
                .output()
                .unwrap();
            let said = String::from_utf8(output.stdout).unwrap();
            assert_eq!(checksum(bytes), said.trim().replace(' ', ":"));
        }
    }
}
