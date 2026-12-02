//! Answering on a socket, only the user the reader was started for.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use super::{Answer, Question, Reading, MAX_PIDS, VERSION};

/// The longest question: every PID a Mac could run, in decimal.
const MAX_QUESTION: u64 = MAX_PIDS as u64 * 12 + 64;

/// How long one connection may take to ask and to read its answer.
const PATIENCE: Duration = Duration::from_secs(2);

/// Listen at `path`, replacing what was there. Everyone may connect; who is
/// answered is decided by the user at the other end.
pub fn listen(path: &Path) -> io::Result<UnixListener> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    Ok(listener)
}

/// The user at the other end of `stream`.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn peer(stream: &UnixStream) -> io::Result<u32> {
    let mut credentials = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED writes a ucred of at most `size` bytes for a
    // connected Unix socket.
    let done = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut size,
        )
    };
    if done != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(credentials.uid)
}

/// The user at the other end of `stream`.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn peer(stream: &UnixStream) -> io::Result<u32> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: getpeereid writes the two IDs of a connected socket.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(uid)
}

/// Answer everyone who connects to `listener`, with `read` for each process.
pub fn serve(listener: &UnixListener, allowed: u32, read: impl Fn(u32) -> Option<Reading>) {
    for stream in listener.incoming().flatten() {
        let _ = answer(&stream, allowed, &read);
    }
}

/// Answer one connection, when it comes from `allowed` or root.
pub fn answer(
    stream: &UnixStream,
    allowed: u32,
    read: impl Fn(u32) -> Option<Reading>,
) -> io::Result<()> {
    let uid = peer(stream)?;
    if uid != allowed && uid != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut line = String::new();
    BufReader::new(stream.take(MAX_QUESTION)).read_line(&mut line)?;
    let question: Question = serde_json::from_str(&line)?;
    if question.pids.len() > MAX_PIDS {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let answer = Answer {
        version: VERSION,
        readings: question.pids.into_iter().filter_map(read).collect(),
    };
    let mut text = serde_json::to_vec(&answer)?;
    text.push(b'\n');
    (&*stream).write_all(&text)
}
