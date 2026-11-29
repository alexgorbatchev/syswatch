//! What Linux tells through `/proc`.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::{df_rows, disk, rate, Answer, Processes, Rates};
use crate::collect::collector::{parse_psi_avg10, zfs};
use crate::collect::containers::{from_cgroup, from_shim};
use crate::collect::process_scope::classify_on;
use crate::collect::{CpuTick, DiskUsageTick, HostInfo, MemTick, PressureTick, ProcTick, Snapshot};

/// Kernel threads are no one's processes.
const KERNEL_THREAD: u64 = 0x0020_0000;

#[derive(Default)]
pub(super) struct Counters {
    /// Busy and all time of each core.
    cores: Vec<(u64, u64)>,
    /// Seconds after the epoch the machine booted.
    booted: u64,
    /// Time each process had used, and when it was read.
    used: (Option<f64>, HashMap<(u32, u64), u64>),
}

impl Counters {
    pub fn system(&mut self, answer: &Answer, rates: &mut Rates, snap: &mut Snapshot) {
        let uptime = seconds(&answer.get("uptime")).unwrap_or_default();
        let dt = rates.elapsed(uptime);
        self.cpu(&answer.get("stat"), &answer.get("loadavg"), &mut snap.cpu);
        snap.mem = memory(&answer.get("meminfo"), &answer.get("arc"));
        let up: HashSet<String> = answer
            .get("up")
            .lines()
            .filter_map(|path| path.strip_prefix("/sys/class/net/")?.split('/').next())
            .map(Into::into)
            .collect();
        snap.net = answer
            .get("net")
            .lines()
            .filter_map(interface)
            // Traffic that stays on the machine.
            .filter(|(name, _)| *name != "lo")
            .map(|(name, bytes)| rates.interface(name, up.contains(name), bytes, dt))
            .collect();
        snap.net.sort_by(|a, b| a.name.cmp(&b.name));
        snap.disk_io = rates.disk(disk_bytes(&answer.get("diskstats")), dt);
        let pressure = |resource: &str| {
            let text = answer.get(&format!("pressure {resource}")).into_owned();
            (!text.is_empty()).then(|| parse_psi_avg10(&text))
        };
        if let (Some(cpu), Some(mem), Some(io)) =
            (pressure("cpu"), pressure("memory"), pressure("io"))
        {
            snap.pressure = Some(PressureTick {
                cpu_some: cpu.0,
                mem_some: mem.0,
                mem_full: mem.1,
                io_some: io.0,
                io_full: io.1,
            });
        }
    }

    fn cpu(&mut self, stat: &str, loadavg: &str, cpu: &mut CpuTick) {
        let mut cores = Vec::new();
        for line in stat.lines() {
            if let Some(booted) = line.strip_prefix("btime ") {
                self.booted = booted.trim().parse().unwrap_or(self.booted);
            }
            let core = line.strip_prefix("cpu").unwrap_or_default();
            if !core.starts_with(|c: char| c.is_ascii_digit()) {
                continue;
            }
            let times: Vec<u64> = core
                .split_whitespace()
                .skip(1)
                .filter_map(|time| time.parse().ok())
                .collect();
            // The first eight; guests are within user time already.
            let all: u64 = times.iter().take(8).sum();
            let idle = times.iter().skip(3).take(2).sum::<u64>();
            cores.push((all.saturating_sub(idle), all));
        }
        cpu.per_core = cores
            .iter()
            .enumerate()
            .map(|(at, &(busy, all))| {
                let Some(&(busy_before, all_before)) = self.cores.get(at) else {
                    return 0.;
                };
                let all = all.saturating_sub(all_before);
                let busy = busy.saturating_sub(busy_before);
                if all == 0 {
                    0.
                } else {
                    (busy as f32 / all as f32 * 100.).min(100.)
                }
            })
            .collect();
        self.cores = cores;
        if !cpu.per_core.is_empty() {
            cpu.usage_pct = cpu.per_core.iter().sum::<f32>() / cpu.per_core.len() as f32;
        }
        let mut loads = loadavg.split_whitespace().map_while(|n| n.parse().ok());
        cpu.load_1 = loads.next().unwrap_or_default();
        cpu.load_5 = loads.next().unwrap_or_default();
        cpu.load_15 = loads.next().unwrap_or_default();
    }

    pub fn processes(
        &mut self,
        answer: &Answer,
        about: &Answer,
        users: &HashMap<u32, String>,
    ) -> Processes {
        let number = |title, otherwise: u64| {
            about
                .line(title)
                .and_then(|text| text.parse().ok())
                .filter(|number| *number > 0)
                .unwrap_or(otherwise)
        };
        let (hertz, page) = (number("hertz", 100), number("page", 4096));
        let now = seconds(&answer.get("uptime"));
        let dt = match (self.used.0, now) {
            (Some(before), Some(now)) if now > before => Some(now - before),
            _ => None,
        };
        let owners = owners(&answer.get("users"));
        let links = answer.get("links");
        let links = links_of(&links);
        let mut files = files(answer.bytes("files"));
        let mut used = HashMap::new();
        let mut began = HashMap::new();
        let mut list = Vec::new();
        for (pid, file) in &mut files {
            let Some(stat) = file.stat.take().and_then(|text| Stat::read(*pid, &text)) else {
                continue;
            };
            if stat.flags & KERNEL_THREAD != 0 {
                continue;
            }
            used.insert((*pid, stat.started), stat.time);
            began.insert(*pid, stat.started.to_string());
            let before = self.used.1.get(&(*pid, stat.started)).copied();
            let cpu = match (before, dt) {
                (Some(before), Some(dt)) => rate(before, stat.time, dt) / hertz as f64 * 100.,
                _ => 0.,
            };
            let args = arguments(file.cmdline.take().unwrap_or_default());
            let exe = links.get(&(*pid, "exe")).copied();
            let exe_path = exe.map(Path::new);
            list.push(ProcTick {
                pid: *pid,
                ppid: stat.parent,
                user: owners
                    .get(pid)
                    .map_or_else(|| "?".into(), |uid| name_of(*uid, users)),
                scope: classify_on(true, exe_path, OsStr::new(&stat.name)),
                cmd: args
                    .iter()
                    .map(|arg| arg.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" "),
                docker_container: file
                    .cgroup
                    .as_deref()
                    .and_then(|text| from_cgroup(&String::from_utf8_lossy(text)).map(str::to_owned))
                    .or_else(|| from_shim(exe_path, &args).map(str::to_owned)),
                exe: exe.map(str::to_owned),
                cwd: links.get(&(*pid, "cwd")).map(|path| (*path).to_owned()),
                cpu_pct: cpu as f32,
                mem_rss: stat.pages * page,
                mem_virt: stat.virtual_bytes,
                threads: Some(stat.threads),
                state: stat.state,
                start_time: Some(
                    SystemTime::UNIX_EPOCH
                        + Duration::from_secs(self.booted + stat.started / hertz),
                ),
                name: stat.name,
                ..ProcTick::default()
            });
        }
        self.used = (now, used);
        list.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct));
        Processes { list, began }
    }
}

pub(super) fn host(about: &Answer, system: &Answer) -> HostInfo {
    let os = about.get("os");
    let release = |key: &str| {
        let line = os.lines().find_map(|line| line.strip_prefix(key));
        line.unwrap_or_default()
            .trim_matches(['"', '\''])
            .to_owned()
    };
    let stat = system.get("stat");
    let is_core = |line: &&str| {
        line.strip_prefix("cpu")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    HostInfo {
        hostname: about.line("hostname").unwrap_or_default(),
        os: format!("{} {}", release("NAME="), release("VERSION_ID=")),
        uptime_secs: seconds(&system.get("uptime")).unwrap_or_default() as u64,
        cpu_model: about
            .line("cpuinfo")
            .and_then(|line| Some(line.split_once(':')?.1.trim().to_owned()))
            .unwrap_or_default(),
        cpu_cores: stat.lines().filter(is_core).count() as u32,
        home: None,
    }
}

/// The first number of a line.
fn seconds(text: &str) -> Option<f64> {
    text.split_whitespace().next()?.parse().ok()
}

fn memory(meminfo: &str, arc: &str) -> MemTick {
    let bytes = |key: &str| {
        meminfo
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
            .map_or(0, |kib| kib * 1024)
    };
    let total = bytes("MemTotal");
    let available = bytes("MemAvailable");
    let arc = zfs::parse_arcstats(arc).map_or(0, |(size, least)| size.saturating_sub(least));
    let (used, available) = zfs::arc_adjust(total.saturating_sub(available), available, total, arc);
    MemTick {
        total_bytes: total,
        used_bytes: used,
        available_bytes: available,
        swap_total_bytes: bytes("SwapTotal"),
        swap_used_bytes: bytes("SwapTotal").saturating_sub(bytes("SwapFree")),
        pressure_level: None,
    }
}

/// An interface's name and the bytes it received and sent.
fn interface(line: &str) -> Option<(&str, (u64, u64))> {
    let (name, counters) = line.split_once(':')?;
    let mut counters = counters.split_whitespace();
    let received = counters.next()?.parse().ok()?;
    let sent = counters.nth(7)?.parse().ok()?;
    Some((name.trim(), (received, sent)))
}

/// Bytes read and written by whole disks; what is built on them would count
/// twice. Partitions are counted as the local collector counts them.
fn disk_bytes(diskstats: &str) -> (u64, u64) {
    let mut total = (0, 0);
    for line in diskstats.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let (Some(name), true) = (fields.get(2), fields.len() >= 14) else {
            continue;
        };
        if ["loop", "ram", "dm-"]
            .iter()
            .any(|kind| name.starts_with(kind))
        {
            continue;
        }
        let sectors = |at: usize| fields[at].parse::<u64>().unwrap_or_default();
        total.0 += sectors(5) * 512;
        total.1 += sectors(9) * 512;
    }
    total
}

pub(super) fn disks(mounts: &str, df: &str) -> Vec<DiskUsageTick> {
    let sizes: HashMap<&str, (u64, u64)> = df_rows(df)
        .map(|(_, point, total, available)| (point, (total, available)))
        .collect();
    mounts
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let device = fields.next()?;
            let point = unescaped(fields.next()?);
            let kind = fields.next()?;
            let read_only = fields.next()?.split(',').any(|option| option == "ro");
            let size = *sizes.get(point.as_str())?;
            Some(disk(&point, device, kind, size, read_only))
        })
        .collect()
}

/// A path as `/proc/mounts` writes it.
fn unescaped(path: &str) -> String {
    path.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

fn name_of(uid: u32, users: &HashMap<u32, String>) -> String {
    users.get(&uid).cloned().unwrap_or_else(|| uid.to_string())
}

/// Who each process runs as: `1000 /proc/42`.
fn owners(text: &str) -> HashMap<u32, u32> {
    let owner = |line: &str| {
        let (uid, path) = line.split_once(' ')?;
        let pid = path.strip_prefix("/proc/")?.parse().ok()?;
        Some((pid, uid.parse().ok()?))
    };
    text.lines().filter_map(owner).collect()
}

/// Where each process's links lead: `… /proc/42/exe -> /bin/sh`. Other users'
/// are not listed.
fn links_of(text: &str) -> HashMap<(u32, &'static str), &str> {
    let link = |line: &'_ str| {
        let at = line.find(" /proc/")?;
        let (path, target) = line[at + 1..].split_once(" -> ")?;
        let (pid, name) = path.strip_prefix("/proc/")?.split_once('/')?;
        let name = match name {
            "exe" => "exe",
            "cwd" => "cwd",
            _ => return None,
        };
        Some((
            (pid.parse().ok()?, name),
            at + 1 + path.len() + 4,
            target.len(),
        ))
    };
    let mut found = HashMap::new();
    let mut twice = HashSet::new();
    for line in text.lines() {
        let Some((key, from, len)) = link(line) else {
            continue;
        };
        if found.insert(key, &line[from..from + len]).is_some() {
            twice.insert(key);
        }
    }
    // A directory's name can hold a line that claims to be another's.
    found.retain(|key, _| !twice.contains(key));
    found
}

/// What was read of a process.
#[derive(Default)]
struct Files {
    stat: Option<Vec<u8>>,
    cmdline: Option<Vec<u8>>,
    cgroup: Option<Vec<u8>>,
}

/// Files as `head` prints several: a header, then the file. A header that comes
/// twice was made up by a process's arguments, so neither file is believed.
fn files(text: &[u8]) -> HashMap<u32, Files> {
    let mut seen: HashMap<(u32, &[u8]), (usize, usize, bool)> = HashMap::new();
    let mut open: Option<((u32, &[u8]), usize)> = None;
    let mut at = 0;
    for line in text.split_inclusive(|&byte| byte == b'\n') {
        if let Some(key) = header(line) {
            if let Some((key, from)) = open.take() {
                close(&mut seen, key, from, at, text);
            }
            open = Some((key, at + line.len()));
        }
        at += line.len();
    }
    if let Some((key, from)) = open {
        close(&mut seen, key, from, at, text);
    }
    let mut files: HashMap<u32, Files> = HashMap::new();
    for ((pid, name), (from, to, once)) in seen {
        let file = files.entry(pid).or_default();
        let body = once.then(|| text[from..to].to_vec());
        match name {
            b"stat" => file.stat = body,
            b"cmdline" => file.cmdline = body,
            _ => file.cgroup = body,
        }
    }
    files
}

fn close<'a>(
    seen: &mut HashMap<(u32, &'a [u8]), (usize, usize, bool)>,
    key: (u32, &'a [u8]),
    from: usize,
    to: usize,
    text: &[u8],
) {
    // A blank line separates it from the next header.
    let to = if text[from..to].ends_with(b"\n") {
        to - 1
    } else {
        to
    };
    let once = !seen.contains_key(&key);
    seen.insert(key, (from, to, once));
}

fn header(line: &[u8]) -> Option<(u32, &[u8])> {
    let path = line.strip_prefix(b"==> /proc/")?.strip_suffix(b" <==\n")?;
    let slash = path.iter().position(|&byte| byte == b'/')?;
    let pid = std::str::from_utf8(&path[..slash]).ok()?.parse().ok()?;
    let name = &path[slash + 1..];
    matches!(name, b"stat" | b"cmdline" | b"cgroup").then_some((pid, name))
}

/// Arguments are separated by NUL, which also ends the last.
fn arguments(mut bytes: Vec<u8>) -> Vec<OsString> {
    while bytes.last().is_some_and(|byte| matches!(byte, 0 | b'\n')) {
        bytes.pop();
    }
    if bytes.is_empty() {
        return Vec::new();
    }
    bytes
        .split(|&byte| byte == 0)
        .map(|arg| OsString::from_vec(arg.to_vec()))
        .collect()
}

struct Stat {
    name: String,
    state: char,
    parent: u32,
    flags: u64,
    time: u64,
    threads: u32,
    /// Ticks after boot.
    started: u64,
    virtual_bytes: u64,
    pages: u64,
}

impl Stat {
    /// `42 (name) S 1 …`. The name may hold anything, including parentheses.
    fn read(pid: u32, text: &[u8]) -> Option<Self> {
        let text = String::from_utf8_lossy(text);
        let (before, after) = text.rsplit_once(") ")?;
        let (number, name) = before.split_once(" (")?;
        if number.trim().parse() != Ok(pid) {
            return None;
        }
        let fields: Vec<&str> = after.split_whitespace().collect();
        let number = |at: usize| fields.get(at)?.parse::<u64>().ok();
        Some(Self {
            name: name.to_owned(),
            state: fields.first()?.chars().next()?,
            parent: number(1)? as u32,
            flags: number(6)?,
            time: number(11)? + number(12)?,
            threads: number(17)? as u32,
            started: number(19)?,
            virtual_bytes: number(20)?,
            pages: number(21)?,
        })
    }
}
