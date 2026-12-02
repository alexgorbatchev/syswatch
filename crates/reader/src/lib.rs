//! Readings of every process of a Mac, which macOS gives only to root.
//!
//! SysWatch runs without privileges, so macOS refuses it the CPU, memory,
//! working folder and command line of other users' processes, and tells it
//! nothing of `kernel_task`. This reader runs as root, either installed as a
//! launchd daemon or started for one session with an administrator's password.
//! It answers on a socket in `/var/run`, where only root can create one, only
//! the user it was started for, and only with readings: it changes nothing.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub mod install;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(unix)]
pub mod serve;

/// Raised with any change that a reader of the previous version would answer
/// wrongly, so that the app offers to replace an installed copy.
pub const VERSION: u32 = 1;

/// Where the installed reader answers.
pub const DAEMON_SOCKET: &str = "/var/run/syswatch-reader.sock";

/// The most PIDs one question may name, more than a Mac runs.
pub const MAX_PIDS: usize = 1 << 16;

/// How long a question may take before the app reads without the reader.
pub const TIMEOUT: Duration = Duration::from_millis(1500);

/// The user this process runs as, whom readers it starts answer.
pub fn own_uid() -> u32 {
    #[cfg(unix)]
    // SAFETY: getuid cannot fail.
    return unsafe { libc::getuid() };
    #[cfg(not(unix))]
    0
}

/// Where a reader started for one session of `uid` answers.
pub fn session_socket(uid: u32) -> PathBuf {
    PathBuf::from(format!("/var/run/syswatch-reader-{uid}.sock"))
}

/// What root reads of one process.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub user: String,
    /// The letter `ps` gives its state.
    pub state: char,
    /// CPU time used, user and system, in nanoseconds.
    pub cpu_ns: u64,
    /// Resident and virtual bytes.
    pub resident: u64,
    pub size: u64,
    pub threads: u32,
    /// Microseconds from 1970 to its start.
    pub start_micros: u64,
    /// Bytes read from and written to disks since it started.
    pub disk_read: u64,
    pub disk_written: u64,
    pub exe: Option<String>,
    pub cwd: Option<String>,
    /// Its arguments, the program first.
    pub cmd: Vec<String>,
}

/// What the app asks: the processes to read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub pids: Vec<u32>,
}

/// What the reader answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub version: u32,
    pub readings: Vec<Reading>,
}

/// Which reader answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Elevation {
    /// The daemon installed on the machine.
    Installed,
    /// A reader started for this session.
    Session,
}

/// Ask the reader at `socket` about `pids`.
#[cfg(unix)]
pub fn ask(socket: &Path, pids: &[u32], timeout: Duration) -> io::Result<Answer> {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let mut question = serde_json::to_vec(&Question {
        pids: pids.to_vec(),
    })?;
    question.push(b'\n');
    stream.write_all(&question)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut answer = Vec::new();
    // A reading is well under 64 KiB, even with a long command.
    let limit = (pids.len() as u64 + 1) * 65_536;
    stream.take(limit).read_to_end(&mut answer)?;
    Ok(serde_json::from_slice(&answer)?)
}

#[cfg(not(unix))]
pub fn ask(_socket: &Path, _pids: &[u32], _timeout: Duration) -> io::Result<Answer> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Ask the installed reader, then one started for this session of `uid`, and
/// take the first answer of this version.
pub fn ask_any(uid: u32, pids: &[u32]) -> Option<(Elevation, Answer)> {
    ask_at(
        &[
            (Elevation::Installed, Path::new(DAEMON_SOCKET)),
            (Elevation::Session, &session_socket(uid)),
        ],
        pids,
    )
}

fn ask_at(sockets: &[(Elevation, &Path)], pids: &[u32]) -> Option<(Elevation, Answer)> {
    sockets.iter().find_map(|(elevation, socket)| {
        ask(socket, pids, TIMEOUT)
            .ok()
            .filter(|answer| answer.version == VERSION)
            .map(|answer| (*elevation, answer))
    })
}

/// What the app can tell the person about the readers of `uid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// The daemon is installed.
    pub installed: bool,
    /// The installed daemon answers, and is of this version.
    pub current: bool,
    /// A reader started for this session answers.
    pub session: bool,
}

/// Which readers of `uid` are there and answer.
pub fn status(uid: u32) -> Status {
    status_at(
        Path::new(install::PLIST),
        Path::new(DAEMON_SOCKET),
        &session_socket(uid),
    )
}

fn status_at(plist: &Path, daemon: &Path, session: &Path) -> Status {
    let answers =
        |socket: &Path| ask(socket, &[], TIMEOUT).is_ok_and(|answer| answer.version == VERSION);
    Status {
        installed: plist.exists(),
        current: answers(daemon),
        session: answers(session),
    }
}

#[cfg(test)]
mod tests;
