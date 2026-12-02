//! On-demand, allocated usage for one directory on one machine.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, ReadDir};
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::{ffi::OsStringExt, fs::MetadataExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::collect::scrubbed;
use crate::remote::askpass::{Listener, Prompt};
use crate::remote::{connection, Host, Ssh};

const MAX_ENTRIES: usize = 2_000_000;
const MAX_RECORD: u64 = 64 * 1024;
const REMOTE_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug)]
pub struct Usage {
    pub entries: Vec<Entry>,
    pub partial: bool,
}

#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub directory: bool,
    pub bytes: u64,
}

pub struct Tile {
    pub entry: Option<usize>,
    pub bytes: u64,
    pub bounds: [f32; 4],
}

impl Usage {
    /// Partition the canvas in proportion to allocated bytes. The smallest
    /// entries and the current directory's own blocks share one tile.
    pub fn tiles(&self, at: usize, aspect: f32) -> Vec<Tile> {
        let entry = &self.entries[at];
        let mut tiles: Vec<_> = entry
            .children
            .iter()
            .take(12)
            .filter_map(|&child| {
                let bytes = self.entries[child].bytes;
                (bytes > 0).then_some(Tile {
                    entry: Some(child),
                    bytes,
                    bounds: [0.; 4],
                })
            })
            .collect();
        let shown = tiles
            .iter()
            .map(|tile| tile.bytes)
            .fold(0, u64::saturating_add);
        if let Some(bytes) = entry.bytes.checked_sub(shown).filter(|&bytes| bytes > 0) {
            tiles.push(Tile {
                entry: None,
                bytes,
                bounds: [0.; 4],
            });
        }
        if !tiles.is_empty() {
            partition(&mut tiles, [0., 0., 1., 1.], aspect, entry.bytes as f64);
        }
        tiles
    }

    pub fn path(&self, mut at: usize, scope: &str) -> String {
        let mut parts = Vec::new();
        while let Some(parent) = self.entries[at].parent {
            parts.push(self.entries[at].name.as_str());
            at = parent;
        }
        let mut path = scope.to_owned();
        for part in parts.into_iter().rev() {
            if !path.ends_with('/') {
                path.push('/');
            }
            path.push_str(part);
        }
        path
    }
}

fn partition(tiles: &mut [Tile], bounds: [f32; 4], aspect: f32, total: f64) {
    if tiles.len() == 1 {
        tiles[0].bounds = bounds;
        return;
    }
    let mut split = 1;
    let mut left = tiles[0].bytes as f64;
    while split < tiles.len() - 1 && left + (tiles[split].bytes as f64) / 2. < total / 2. {
        left += tiles[split].bytes as f64;
        split += 1;
    }
    let fraction = (left / total) as f32;
    let axis = usize::from(bounds[2] * aspect < bounds[3]);
    let mut first = bounds;
    let mut second = bounds;
    first[axis + 2] *= fraction;
    second[axis] += first[axis + 2];
    second[axis + 2] -= first[axis + 2];
    let (before, after) = tiles.split_at_mut(split);
    partition(before, first, aspect, left);
    partition(after, second, aspect, total - left);
}

struct Builder {
    usage: Usage,
    directories: HashMap<PathBuf, usize>,
    links: HashSet<(u64, u64)>,
    device: Option<u64>,
}

struct Blocks {
    device: u64,
    inode: u64,
    links: u64,
    mode: u32,
    count: u64,
}

impl Builder {
    fn new() -> Self {
        Self {
            usage: Usage {
                entries: Vec::new(),
                partial: false,
            },
            directories: HashMap::new(),
            links: HashSet::new(),
            device: None,
        }
    }

    fn add(&mut self, path: &Path, blocks: Blocks) -> io::Result<Option<usize>> {
        if blocks.device != *self.device.get_or_insert(blocks.device) {
            return Ok(None);
        }
        let entries = &mut self.usage.entries;
        if entries.len() == MAX_ENTRIES {
            return Err(io::Error::other(
                "Scan exceeded two million entries. Choose a smaller folder.",
            ));
        }
        let at = entries.len();
        let directory = blocks.mode & 0o170000 == 0o040000;
        let (parent, name) = if path == Path::new(".") && at == 0 && directory {
            (None, String::new())
        } else {
            let path = path.strip_prefix(".").map_err(io::Error::other)?;
            if !path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
            {
                return Err(io::Error::other("Unexpected path in scan"));
            }
            let parent = path.parent().and_then(|parent| {
                self.directories.get(if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                })
            });
            let Some(&parent) = parent else {
                self.usage.partial = true;
                return Ok(None);
            };
            let name = path
                .file_name()
                .ok_or_else(|| io::Error::other("Empty scan path"))?;
            entries[parent].children.push(at);
            (Some(parent), scrubbed(name.to_string_lossy().into_owned()))
        };
        let bytes = if !directory
            && blocks.links > 1
            && !self.links.insert((blocks.device, blocks.inode))
        {
            0
        } else {
            blocks.count.saturating_mul(512)
        };
        entries.push(Entry {
            name,
            parent,
            children: Vec::new(),
            directory,
            bytes,
        });
        if directory {
            let key = if parent.is_none() {
                Path::new(".")
            } else {
                path.strip_prefix(".").map_err(io::Error::other)?
            };
            self.directories.insert(key.to_owned(), at);
        }
        Ok(Some(at))
    }

    fn finish(mut self) -> io::Result<Usage> {
        let entries = &mut self.usage.entries;
        if entries.is_empty() {
            return Err(io::Error::other("Could not read the scan folder"));
        }
        for at in (0..entries.len()).rev() {
            let entry = &entries[at];
            if let Some(parent) = entry.parent {
                entries[parent].bytes = entries[parent].bytes.saturating_add(entry.bytes);
            }
            let mut children = std::mem::take(&mut entries[at].children);
            children.sort_unstable_by(|&a, &b| {
                entries[b]
                    .bytes
                    .cmp(&entries[a].bytes)
                    .then_with(|| entries[a].name.cmp(&entries[b].name))
            });
            entries[at].children = children;
        }
        Ok(self.usage)
    }
}

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "Scan cancelled")
}

pub fn local(scope: &str, stop: &AtomicBool) -> io::Result<Usage> {
    let root = match scope {
        scope if Path::new(scope).is_absolute() => PathBuf::from(scope),
        scope => dirs::home_dir()
            .ok_or_else(|| io::Error::other("No home directory"))?
            .join(home_suffix(scope)?),
    };
    let root = root.canonicalize()?;
    let mut builder = Builder::new();
    let mut stack: Vec<ReadDir> = Vec::new();
    let mut next = Some(root.clone());
    while let Some(path) = next.take() {
        if stop.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        let metadata = fs::symlink_metadata(&path);
        match metadata {
            Ok(meta) => {
                let relative =
                    PathBuf::from(".").join(path.strip_prefix(&root).map_err(io::Error::other)?);
                let blocks = Blocks {
                    device: meta.dev(),
                    inode: meta.ino(),
                    links: meta.nlink(),
                    mode: meta.mode(),
                    count: meta.blocks(),
                };
                if builder.add(&relative, blocks)?.is_some() && meta.is_dir() {
                    match fs::read_dir(&path) {
                        Ok(children) => stack.push(children),
                        Err(error) if path == root => return Err(error),
                        Err(_) => builder.usage.partial = true,
                    }
                }
            }
            Err(error) if path == root => return Err(error),
            Err(_) => builder.usage.partial = true,
        }
        while let Some(children) = stack.last_mut() {
            match children.next() {
                Some(Ok(child)) => {
                    next = Some(child.path());
                    break;
                }
                Some(Err(_)) => builder.usage.partial = true,
                None => {
                    stack.pop();
                }
            }
        }
    }
    builder.finish()
}

pub fn ssh(
    ssh: &Ssh,
    host: &Host,
    scope: &str,
    stop: &AtomicBool,
    prompt: impl Fn(Prompt) + Clone + Send + 'static,
) -> io::Result<Usage> {
    let listener = ssh
        .askpass
        .as_ref()
        .map(|_| Listener::new(prompt))
        .transpose()?;
    let command = connection::authenticated_command(ssh, host, listener.as_ref())?;
    scan_shell(command, scope, stop)
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\"'\"'"))
}

fn scan_shell(mut command: Command, scope: &str, stop: &AtomicBool) -> io::Result<Usage> {
    if stop.load(Ordering::Relaxed) {
        return Err(cancelled());
    }
    let scope = if scope.starts_with('/') {
        quote(scope)
    } else {
        format!(
            r#""${{HOME:?No home directory}}"/{}"#,
            quote(home_suffix(scope)?)
        )
    };
    let token = connection::token();
    let script = format!(
        "root={scope}\ntoken={token}\n{}",
        include_str!("disk_space/scan.sh")
    );
    let mut child = command
        .arg(format!("exec sh -c {}", quote(&script)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let reader = child.stdout.take().expect("stdout is piped");
    let (send, receive) = mpsc::sync_channel(64);
    let worker = std::thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        loop {
            let mut record = Vec::new();
            match (&mut reader).take(MAX_RECORD).read_until(0, &mut record) {
                Ok(_) if record.pop() == Some(0) => {
                    if send.send(record).is_err() {
                        break;
                    }
                }
                _ => break,
            }
        }
    });
    let result = receive_scan(&receive, &token, stop);
    drop(receive);
    let _ = child.kill();
    let _ = child.wait();
    let _ = worker.join();
    result
}

fn home_suffix(scope: &str) -> io::Result<&str> {
    match scope {
        "" | "~" => Ok(""),
        _ => scope
            .strip_prefix("~/")
            .map(|suffix| suffix.trim_start_matches('/'))
            .ok_or_else(|| {
                io::Error::other("Enter an absolute folder path or a path starting with ~/")
            }),
    }
}

fn receive_scan(
    receive: &mpsc::Receiver<Vec<u8>>,
    token: &str,
    stop: &AtomicBool,
) -> io::Result<Usage> {
    let mut builder = Builder::new();
    let started = Instant::now();
    let mut open = false;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        if started.elapsed() >= REMOTE_TIMEOUT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "SSH disk scan timed out",
            ));
        }
        match receive.recv_timeout(Duration::from_millis(100)) {
            Ok(record) if record == token.as_bytes() => open = true,
            Ok(record) if open && (record == b"done" || record == b"partial") => {
                builder.usage.partial |= record == b"partial";
                return builder.finish();
            }
            Ok(record) if open => {
                let (path, blocks) = parse(record)?;
                builder.add(&path, blocks)?;
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other(
                    "SSH scan ended before results arrived. Check SSH access and the folder path.",
                ));
            }
        }
    }
}

fn parse(record: Vec<u8>) -> io::Result<(PathBuf, Blocks)> {
    let bad = || io::Error::other("Invalid disk usage record from SSH host");
    let mut fields = record.splitn(7, |&byte| byte == b' ');
    let mut number = |base| {
        let value = std::str::from_utf8(fields.next().ok_or_else(bad)?).map_err(|_| bad())?;
        u64::from_str_radix(value, base).map_err(|_| bad())
    };
    let base = match number(10)? {
        8 => 8,
        16 => 16,
        _ => return Err(bad()),
    };
    let blocks = Blocks {
        device: number(10)?,
        inode: number(10)?,
        links: number(10)?,
        mode: number(base)?.try_into().map_err(|_| bad())?,
        count: number(10)?,
    };
    let path = PathBuf::from(OsString::from_vec(fields.next().ok_or_else(bad)?.to_vec()));
    Ok((path, blocks))
}

#[cfg(test)]
mod tests;
