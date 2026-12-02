//! On-demand, allocated usage for one directory on one machine.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::{self, ReadDir};
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::{
    ffi::{OsStrExt, OsStringExt},
    fs::MetadataExt,
};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::collect::scrubbed;
use crate::remote::askpass::{Listener, Prompt};
use crate::remote::{connection, Host, Ssh};

const BATCH_INTERVAL: Duration = Duration::from_millis(100);
const MAX_BATCH: usize = 4096;
const MAX_RECORD: u64 = 64 * 1024;
const REMOTE_TIMEOUT: Duration = Duration::from_secs(600);
const LOCAL_WORKERS: usize = 4;

#[derive(Debug, Default)]
pub struct Usage {
    pub entries: Vec<Entry>,
    pub partial: bool,
    pub bytes: u64,
    ranked: Vec<usize>,
}

#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub component: OsString,
    pub directory: bool,
    pub bytes: u64,
    pub modified: i64,
}

pub struct Tile {
    pub entry: Option<usize>,
    pub bytes: u64,
    pub bounds: [f32; 4],
}

#[derive(Debug, Default)]
pub struct Update {
    entries: Vec<Entry>,
    growth: HashMap<usize, Growth>,
    bytes: u64,
    partial: bool,
}

#[derive(Debug, Default)]
struct Growth {
    bytes: u64,
    modified: Option<i64>,
}

impl Usage {
    pub fn apply(&mut self, update: Update) {
        self.entries.extend(update.entries);
        for (at, growth) in update.growth {
            let entry = &mut self.entries[at];
            entry.bytes = entry.bytes.saturating_add(growth.bytes);
            if let Some(modified) = growth.modified {
                entry.modified = entry.modified.max(modified);
            }
        }
        self.bytes = self.bytes.saturating_add(update.bytes);
        self.partial |= update.partial;
        self.ranked.clear();
    }

    pub fn rank(&mut self, limit: usize) {
        let limit = limit.min(self.entries.len());
        if self.ranked.len() >= limit {
            return;
        }
        self.ranked.clear();
        self.ranked.extend(0..self.entries.len());
        let compare = |&a: &usize, &b: &usize| {
            self.entries[b]
                .bytes
                .cmp(&self.entries[a].bytes)
                .then_with(|| self.entries[a].name.cmp(&self.entries[b].name))
                .then_with(|| a.cmp(&b))
        };
        if limit < self.ranked.len() {
            self.ranked.select_nth_unstable_by(limit, compare);
            self.ranked.truncate(limit);
        }
        self.ranked.sort_unstable_by(compare);
    }

    pub fn ranked(&self) -> &[usize] {
        &self.ranked
    }

    /// Partition the canvas in proportion to allocated bytes. The smallest
    /// entries and the current directory's own blocks share one tile.
    pub fn tiles(&self, aspect: f32) -> Vec<Tile> {
        let mut tiles: Vec<_> = self
            .ranked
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
        if let Some(bytes) = self.bytes.checked_sub(shown).filter(|&bytes| bytes > 0) {
            tiles.push(Tile {
                entry: None,
                bytes,
                bounds: [0.; 4],
            });
        }
        if !tiles.is_empty() {
            partition(&mut tiles, [0., 0., 1., 1.], aspect, self.bytes as f64);
        }
        tiles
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

struct Rollup<Publish> {
    publish: Publish,
    update: Update,
    last_batch: Instant,
    directories: HashMap<OsString, usize>,
    links: HashSet<(u64, u64)>,
    device: Option<u64>,
    children: usize,
    changed: bool,
}

struct Blocks {
    device: u64,
    inode: u64,
    links: u64,
    directory: bool,
    count: u64,
    modified: i64,
}

impl From<fs::Metadata> for Blocks {
    fn from(meta: fs::Metadata) -> Self {
        Self {
            device: meta.dev(),
            inode: meta.ino(),
            links: meta.nlink(),
            directory: meta.is_dir(),
            count: meta.blocks(),
            modified: meta.mtime(),
        }
    }
}

impl<Publish: FnMut(Update)> Rollup<Publish> {
    fn new(publish: Publish) -> Self {
        Self {
            publish,
            update: Update::default(),
            last_batch: Instant::now(),
            directories: HashMap::new(),
            links: HashSet::new(),
            device: None,
            children: 0,
            changed: false,
        }
    }

    fn add(&mut self, path: &Path, blocks: Blocks) -> io::Result<bool> {
        if self.device.is_none() {
            if path != Path::new(".") || !blocks.directory {
                return Err(io::Error::other("Scan target is not a directory"));
            }
            self.device = Some(blocks.device);
        }
        if self.device != Some(blocks.device) {
            return Ok(false);
        }
        let bytes = if !blocks.directory
            && blocks.links > 1
            && !self.links.insert((blocks.device, blocks.inode))
        {
            0
        } else {
            blocks.count.saturating_mul(512)
        };
        let relative = path.strip_prefix(".").map_err(io::Error::other)?;
        let mut parts = relative.components();
        if let Some(Component::Normal(name)) = parts.next() {
            if parts
                .clone()
                .any(|part| !matches!(part, Component::Normal(_)))
            {
                return Err(io::Error::other("Unexpected path in scan"));
            }
            if parts.next().is_none() {
                if blocks.directory {
                    self.directories.insert(name.to_owned(), self.children);
                }
                self.children += 1;
                self.update.entries.push(Entry {
                    name: scrubbed(name.to_string_lossy().into_owned()),
                    component: name.to_owned(),
                    bytes,
                    directory: blocks.directory,
                    modified: blocks.modified,
                });
            } else {
                let Some(&at) = self.directories.get(name) else {
                    self.partial();
                    return Ok(false);
                };
                self.add_growth(at, bytes, Some(blocks.modified));
            }
        } else if !relative.as_os_str().is_empty() {
            return Err(io::Error::other("Unexpected path in scan"));
        }
        self.update.bytes = self.update.bytes.saturating_add(bytes);
        self.changed = true;
        if (self.children == 1 && self.update.entries.len() == 1)
            || self.update.entries.len() == MAX_BATCH
        {
            self.flush();
        } else {
            self.publish_due();
        }
        Ok(true)
    }

    fn partial(&mut self) {
        self.update.partial = true;
        self.changed = true;
    }

    fn grow(&mut self, row: usize, device: u64, batch: LocalBatch) {
        let mut blocks = batch.blocks;
        for (inode, count) in batch.links {
            if self.links.insert((device, inode)) {
                blocks = blocks.saturating_add(count);
            }
        }
        let bytes = blocks.saturating_mul(512);
        self.add_growth(row, bytes, batch.modified);
        self.update.bytes = self.update.bytes.saturating_add(bytes);
        self.update.partial |= batch.partial;
        self.changed = true;
        self.publish_due();
    }

    fn add_growth(&mut self, row: usize, bytes: u64, modified: Option<i64>) {
        let growth = self.update.growth.entry(row).or_default();
        growth.bytes = growth.bytes.saturating_add(bytes);
        growth.modified = growth.modified.max(modified);
    }

    fn publish_due(&mut self) {
        if self.last_batch.elapsed() >= BATCH_INTERVAL {
            self.flush();
        }
    }

    fn flush(&mut self) {
        self.last_batch = Instant::now();
        if self.changed && self.device.is_some() {
            (self.publish)(std::mem::take(&mut self.update));
            self.changed = false;
        }
    }

    fn finish(&mut self) -> io::Result<()> {
        if self.device.is_none() {
            return Err(io::Error::other("Could not read the scan folder"));
        }
        self.flush();
        Ok(())
    }
}

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "Scan cancelled")
}

pub fn local(scope: &Path, stop: &AtomicBool, publish: impl FnMut(Update)) -> io::Result<()> {
    local_with_workers(scope, stop, LOCAL_WORKERS, publish)
}

fn local_with_workers(
    scope: &Path,
    stop: &AtomicBool,
    workers: usize,
    publish: impl FnMut(Update),
) -> io::Result<()> {
    let root = match scope {
        scope if scope.is_absolute() => scope.to_owned(),
        scope => dirs::home_dir()
            .ok_or_else(|| io::Error::other("No home directory"))?
            .join(home_suffix(scope)?),
    };
    let root = root.canonicalize()?;
    let blocks = Blocks::from(fs::symlink_metadata(&root)?);
    let device = blocks.device;
    let mut rollup = Rollup::new(publish);
    rollup.add(Path::new("."), blocks)?;
    let mut branches = Vec::new();
    for entry in fs::read_dir(root)? {
        if stop.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        let Ok(entry) = entry else {
            rollup.partial();
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            rollup.partial();
            continue;
        };
        let row = rollup.children;
        let directory = meta.is_dir();
        if rollup.add(&Path::new(".").join(entry.file_name()), meta.into())? && directory {
            branches.push((row, entry.path()));
        }
    }
    rollup.flush();
    if workers <= 1 || branches.is_empty() {
        for (row, path) in &branches {
            walk_branch(path, device, stop, Some, |batch| {
                rollup.grow(*row, device, batch)
            });
        }
    } else {
        let work = WalkQueue {
            state: Mutex::new(WalkState {
                pending: branches.into(),
                active: 0,
            }),
            ready: Condvar::new(),
            ahead: workers * 2,
        };
        std::thread::scope(|scope| {
            let (send, receive) = mpsc::sync_channel(workers);
            for _ in 0..workers {
                let send = send.clone();
                let work = &work;
                scope.spawn(move || {
                    while let Some((row, path)) = work.take(stop) {
                        walk_branch(
                            &path,
                            device,
                            stop,
                            |path| work.share(row, path),
                            |batch| {
                                let _ = send.send((row, batch));
                            },
                        );
                        work.done();
                    }
                });
            }
            drop(send);
            for (row, batch) in receive {
                rollup.grow(row, device, batch);
            }
        });
    }
    rollup.finish()?;
    if stop.load(Ordering::Relaxed) {
        return Err(cancelled());
    }
    Ok(())
}

struct WalkQueue {
    state: Mutex<WalkState>,
    ready: Condvar,
    ahead: usize,
}

struct WalkState {
    pending: VecDeque<(usize, PathBuf)>,
    active: usize,
}

impl WalkQueue {
    fn take(&self, stop: &AtomicBool) -> Option<(usize, PathBuf)> {
        let mut state = self.state.lock().unwrap();
        while !stop.load(Ordering::Relaxed) {
            if let Some(job) = state.pending.pop_front() {
                state.active += 1;
                return Some(job);
            }
            if state.active == 0 {
                break;
            }
            state = self.ready.wait(state).unwrap();
        }
        None
    }

    // Return the path for inline traversal if the other workers have enough
    // jobs already. A deep or wide directory cannot create an unbounded queue.
    fn share(&self, row: usize, path: PathBuf) -> Option<PathBuf> {
        let mut state = self.state.lock().unwrap();
        if state.pending.len() >= self.ahead {
            return Some(path);
        }
        state.pending.push_back((row, path));
        self.ready.notify_one();
        None
    }

    fn done(&self) {
        let mut state = self.state.lock().unwrap();
        state.active -= 1;
        if state.active == 0 {
            self.ready.notify_all();
        }
    }
}

#[derive(Default)]
struct LocalBatch {
    blocks: u64,
    links: Vec<(u64, u64)>,
    partial: bool,
    modified: Option<i64>,
}

fn walk_branch(
    path: &Path,
    device: u64,
    stop: &AtomicBool,
    mut share: impl FnMut(PathBuf) -> Option<PathBuf>,
    mut publish: impl FnMut(LocalBatch),
) {
    let Ok(root) = fs::read_dir(path) else {
        publish(LocalBatch {
            partial: true,
            ..LocalBatch::default()
        });
        return;
    };
    let mut stack: Vec<ReadDir> = vec![root];
    let mut batch = LocalBatch::default();
    let mut start = Instant::now();
    let mut count = 0;
    while let Some(children) = stack.last_mut() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match children.next() {
            Some(Ok(entry)) => match entry.metadata() {
                Ok(meta) if meta.dev() != device => {}
                Ok(meta) => {
                    batch.modified = batch.modified.max(Some(meta.mtime()));
                    if !meta.is_dir() && meta.nlink() > 1 {
                        batch.links.push((meta.ino(), meta.blocks()));
                    } else {
                        batch.blocks = batch.blocks.saturating_add(meta.blocks());
                    }
                    if meta.is_dir() {
                        if let Some(path) = share(entry.path()) {
                            match fs::read_dir(path) {
                                Ok(children) => stack.push(children),
                                Err(_) => batch.partial = true,
                            }
                        }
                    }
                }
                Err(_) => batch.partial = true,
            },
            Some(Err(_)) => batch.partial = true,
            None => {
                stack.pop();
                continue;
            }
        }
        count += 1;
        if count == MAX_BATCH || (count % 64 == 0 && start.elapsed() >= BATCH_INTERVAL) {
            publish(std::mem::take(&mut batch));
            start = Instant::now();
            count = 0;
        }
    }
    if count != 0 {
        publish(batch);
    }
}

pub fn ssh(
    ssh: &Ssh,
    host: &Host,
    scope: &Path,
    stop: &AtomicBool,
    publish: impl FnMut(Update),
    prompt: impl Fn(Prompt) + Clone + Send + 'static,
) -> io::Result<()> {
    let listener = ssh
        .askpass
        .as_ref()
        .map(|_| Listener::new(prompt))
        .transpose()?;
    let command = connection::authenticated_command(ssh, host, listener.as_ref())?;
    scan_shell(command, scope, stop, publish)
}

fn quote(text: &OsStr) -> OsString {
    let mut quoted = vec![b'\''];
    for &byte in text.as_bytes() {
        if byte == b'\'' {
            quoted.extend_from_slice(b"'\"'\"'");
        } else {
            quoted.push(byte);
        }
    }
    quoted.push(b'\'');
    OsString::from_vec(quoted)
}

fn scan_shell(
    mut command: Command,
    scope: &Path,
    stop: &AtomicBool,
    publish: impl FnMut(Update),
) -> io::Result<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(cancelled());
    }
    let mut script = OsString::from("root=");
    if scope.is_absolute() {
        script.push(quote(scope.as_os_str()));
    } else {
        script.push(r#""${HOME:?No home directory}"/"#);
        script.push(quote(home_suffix(scope)?.as_os_str()));
    }
    let token = connection::token();
    script.push(format!(
        "\ntoken={token}\n{}",
        include_str!("disk_space/scan.sh")
    ));
    let mut remote = OsString::from("exec sh -c ");
    remote.push(quote(&script));
    let mut child = command
        .arg(remote)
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
    let result = receive_scan(&receive, &token, stop, publish);
    drop(receive);
    let _ = child.kill();
    let _ = child.wait();
    let _ = worker.join();
    result
}

fn home_suffix(scope: &Path) -> io::Result<&Path> {
    let raw = scope.as_os_str().as_bytes();
    match raw {
        b"" | b"~" => Ok(Path::new("")),
        _ => {
            let suffix = raw.strip_prefix(b"~/").ok_or_else(|| {
                io::Error::other("Enter an absolute folder path or a path starting with ~/")
            })?;
            let start = suffix
                .iter()
                .position(|&byte| byte != b'/')
                .unwrap_or(suffix.len());
            Ok(Path::new(OsStr::from_bytes(&suffix[start..])))
        }
    }
}

fn receive_scan(
    receive: &mpsc::Receiver<Vec<u8>>,
    token: &str,
    stop: &AtomicBool,
    publish: impl FnMut(Update),
) -> io::Result<()> {
    let mut rollup = Rollup::new(publish);
    let mut last_record = Instant::now();
    let mut open = false;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        if last_record.elapsed() >= REMOTE_TIMEOUT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "SSH disk scan timed out",
            ));
        }
        match receive.recv_timeout(BATCH_INTERVAL) {
            Ok(record) if record == token.as_bytes() => {
                open = true;
                last_record = Instant::now();
            }
            Ok(record) if open && (record == b"done" || record == b"partial") => {
                if record == b"partial" {
                    rollup.partial();
                }
                return rollup.finish();
            }
            Ok(record) if open && record == b"children" => rollup.flush(),
            Ok(record) if open => {
                last_record = Instant::now();
                let (path, blocks) = parse(record)?;
                rollup.add(&path, blocks)?;
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => rollup.publish_due(),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other(
                    "SSH scan ended early. Check SSH access and the folder path.",
                ));
            }
        }
    }
}

fn parse(record: Vec<u8>) -> io::Result<(PathBuf, Blocks)> {
    let bad = || io::Error::other("Invalid disk usage record from SSH host");
    let mut fields = record.splitn(8, |&byte| byte == b' ');
    let number = |field: Option<&[u8]>, base| {
        let value = std::str::from_utf8(field.ok_or_else(bad)?).map_err(|_| bad())?;
        u64::from_str_radix(value, base).map_err(|_| bad())
    };
    let base = number(fields.next(), 10)?;
    let device = number(fields.next(), 10)?;
    let inode = number(fields.next(), 10)?;
    let links = number(fields.next(), 10)?;
    let kind = fields.next().ok_or_else(bad)?;
    let directory = match base {
        0 => kind == b"d",
        8 => number(Some(kind), 8)? & 0o170000 == 0o040000,
        _ => return Err(bad()),
    };
    let blocks = Blocks {
        device,
        inode,
        links,
        directory,
        count: number(fields.next(), 10)?,
        modified: std::str::from_utf8(fields.next().ok_or_else(bad)?)
            .map_err(|_| bad())?
            .parse()
            .map_err(|_| bad())?,
    };
    let path = PathBuf::from(OsString::from_vec(fields.next().ok_or_else(bad)?.to_vec()));
    Ok((path, blocks))
}

#[cfg(test)]
mod tests;
