//! What macOS tells through its own tools.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use super::{df_rows, disk, Answer, Processes, Rates};
use crate::collect::process_scope::classify_on;
use crate::collect::{DiskUsageTick, HostInfo, MemPressureLevel, MemTick, ProcTick, Snapshot};

#[derive(Default)]
pub(super) struct Counters {
    started: Option<Instant>,
    page: u64,
    total: u64,
    cores: u32,
    booted: Option<u64>,
    /// Seconds each process had used, and when it was read.
    used: (Option<Instant>, HashMap<(u32, String), f64>),
}

impl Counters {
    pub fn system(
        &mut self,
        answer: &Answer,
        now: Instant,
        rates: &mut Rates,
        snap: &mut Snapshot,
    ) {
        let started = *self.started.get_or_insert(now);
        let dt = rates.elapsed(now.duration_since(started).as_secs_f64());
        if let Some([user, system, _, one, five, fifteen]) = iostat(&answer.get("iostat")) {
            snap.cpu.usage_pct = (user + system).clamp(0., 100.);
            (snap.cpu.load_1, snap.cpu.load_5, snap.cpu.load_15) = (one, five, fifteen);
        }
        let sysctl = answer.get("sysctl");
        let (page, total) = (self.page.max(1), self.total);
        snap.mem = memory(&answer.get("vm"), &sysctl, page, total);
        snap.host.uptime_secs = self.booted.map_or(0, |booted| {
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            now.map_or(0, |now| now.as_secs().saturating_sub(booted))
        });
        snap.host.cpu_cores = self.cores;
        let up = answer.get("up");
        let up: HashSet<&str> = up.split_whitespace().collect();
        let mut seen = HashSet::new();
        snap.net = answer
            .get("net")
            .lines()
            .filter_map(interface)
            .filter(|(name, _)| seen.insert(name.to_owned()))
            .map(|(name, bytes)| rates.interface(name, up.contains(name), bytes, dt))
            .collect();
        snap.net.sort_by(|a, b| a.name.cmp(&b.name));
        snap.disk_io = rates.disk(disk_bytes(&answer.get("io")), dt);
    }

    /// What does not change, from the first answer.
    pub fn learn(&mut self, about: &Answer) {
        let sysctl = about.get("sysctl");
        let number = |key| value(&sysctl, key).and_then(|text| text.parse().ok());
        self.page = number("hw.pagesize").unwrap_or(16384);
        self.total = number("hw.memsize").unwrap_or_default();
        self.cores = number("hw.ncpu").unwrap_or_default() as u32;
        // `{ sec = 1764000000, usec = 0 } Mon Nov 24 …`
        self.booted = value(&sysctl, "kern.boottime")
            .and_then(|text| text.split_once("sec = ")?.1.split(',').next()?.parse().ok());
    }

    pub fn processes(&mut self, answer: &Answer, now: Instant) -> Processes {
        let dt = self.used.0.map(|at| now.duration_since(at).as_secs_f64());
        let args = answer.get("args");
        let args: HashMap<u32, &str> = args
            .lines()
            .filter_map(|line| {
                let (pid, args) = line.trim_start().split_once(' ')?;
                Some((pid.parse().ok()?, args.trim()))
            })
            .collect();
        let directories = directories(&answer.get("cwd"));
        let mut used = HashMap::new();
        let mut began = HashMap::new();
        let mut list = Vec::new();
        for line in answer.get("ps").lines() {
            let Some(row) = Row::read(line) else {
                continue;
            };
            let key = (row.pid, row.began.clone());
            let cpu = match (self.used.1.get(&key), dt) {
                (Some(before), Some(dt)) if dt > 0. => (row.seconds - before).max(0.) / dt * 100.,
                _ => 0.,
            };
            used.insert(key, row.seconds);
            began.insert(row.pid, row.began);
            let exe = row.command.starts_with('/').then_some(row.command);
            let name = row.command.rsplit('/').next().unwrap_or(row.command);
            list.push(ProcTick {
                pid: row.pid,
                ppid: row.parent,
                user: row.user.to_owned(),
                scope: classify_on(false, exe.map(Path::new), OsStr::new(name)),
                name: name.to_owned(),
                cmd: args.get(&row.pid).map_or_else(String::new, |a| (*a).into()),
                exe: exe.map(str::to_owned),
                cwd: directories.get(&row.pid).cloned(),
                cpu_pct: cpu as f32,
                mem_rss: row.resident * 1024,
                mem_virt: row.size * 1024,
                state: row.state,
                start_time: row.start,
                ..ProcTick::default()
            });
        }
        self.used = (Some(now), used);
        list.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct));
        Processes { list, began }
    }
}

pub(super) fn host(about: &Answer) -> HostInfo {
    let os = about.get("os");
    let release = |key: &str| {
        let line = os.lines().find_map(|line| line.strip_prefix(key));
        line.unwrap_or_default().trim().to_owned()
    };
    HostInfo {
        hostname: about.line("hostname").unwrap_or_default(),
        os: format!("{} {}", release("ProductName:"), release("ProductVersion:")),
        cpu_model: value(&about.get("sysctl"), "machdep.cpu.brand_string")
            .unwrap_or_default()
            .to_owned(),
        ..HostInfo::default()
    }
}

/// `key: value`, as `sysctl` prints it.
fn value<'a>(sysctl: &'a str, key: &str) -> Option<&'a str> {
    sysctl
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .map(str::trim)
}

/// User, system and idle shares and the load averages of the last report. The
/// columns before them depend on the disks.
fn iostat(text: &str) -> Option<[f32; 6]> {
    let fields: Vec<f32> = text
        .lines()
        .rfind(|line| !line.trim().is_empty())?
        .split_whitespace()
        .map_while(|field| field.parse().ok())
        .collect();
    let first = fields.len().checked_sub(6)?;
    fields[first..].try_into().ok()
}

fn memory(vm: &str, sysctl: &str, page: u64, total: u64) -> MemTick {
    let pages = |key: &str| {
        vm.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
            .and_then(|rest| rest.trim().trim_end_matches('.').parse::<u64>().ok())
            .unwrap_or_default()
    };
    // Counted as the local collector counts them, which is what has no file behind
    // it. `vm_stat` leaves what is speculative out of what is free.
    let used = pages("Anonymous pages").saturating_sub(pages("Pages purgeable"))
        + pages("Pages wired down")
        + pages("Pages occupied by compressor");
    let used = (used * page).min(total);
    let available = pages("Pages active")
        + pages("Pages inactive")
        + pages("Pages free")
        + pages("Pages speculative");
    let available = (available * page).min(total);
    // `total = 2048.00M  used = 1024.50M  free = …`
    let swap = |key: &str| {
        let usage = value(sysctl, "vm.swapusage")?;
        let text = usage.split_once(&format!("{key} = "))?.1;
        let number = text.split_whitespace().next()?;
        let unit = match number.chars().last()? {
            'K' => 1024.,
            'M' => 1024. * 1024.,
            'G' => 1024. * 1024. * 1024.,
            _ => 1.,
        };
        let number: f64 = number.trim_end_matches(['K', 'M', 'G']).parse().ok()?;
        Some((number * unit) as u64)
    };
    let level = value(sysctl, "kern.memorystatus_vm_pressure_level")
        .and_then(|level| level.parse::<u32>().ok());
    MemTick {
        total_bytes: total,
        used_bytes: used,
        available_bytes: available,
        swap_total_bytes: swap("total").unwrap_or_default(),
        swap_used_bytes: swap("used").unwrap_or_default(),
        pressure_level: match level {
            Some(4) => Some(MemPressureLevel::Critical),
            Some(2) => Some(MemPressureLevel::Warning),
            Some(1) => Some(MemPressureLevel::Normal),
            _ => None,
        },
    }
}

/// An interface's name and the bytes it received and sent. The address column
/// may be missing, so the counters are found from the end.
fn interface(line: &str) -> Option<(&str, (u64, u64))> {
    let fields: Vec<_> = line.split_whitespace().collect();
    if !fields.get(2)?.starts_with("<Link#") {
        return None;
    }
    let back = |from_end: usize| {
        let at = fields.len().checked_sub(from_end)?;
        fields[at].parse().ok()
    };
    Some((fields[0].trim_end_matches('*'), (back(5)?, back(2)?)))
}

/// Bytes every drive read and wrote.
fn disk_bytes(ioreg: &str) -> (u64, u64) {
    let total = |key: &str| {
        ioreg
            .split(key)
            .skip(1)
            .filter_map(|rest| {
                let digits = rest.trim_start_matches(['"', '=', ' ']);
                let end = digits
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(digits.len());
                digits[..end].parse::<u64>().ok()
            })
            .sum()
    };
    (total("\"Bytes (Read)\""), total("\"Bytes (Write)\""))
}

pub(super) fn disks(mounts: &str, df: &str) -> Vec<DiskUsageTick> {
    // `/dev/disk3s1 on / (apfs, sealed, local, read-only, journaled)`
    let options: HashMap<&str, &str> = mounts
        .lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once(" on ")?;
            let (point, options) = rest.rsplit_once(" (")?;
            Some((point, options.trim_end_matches(')')))
        })
        .collect();
    df_rows(df)
        .map(|(device, point, total, available)| {
            let options = options.get(point).copied().unwrap_or_default();
            let kind = options.split(',').next().unwrap_or_default();
            let read_only = options.split(", ").any(|option| option == "read-only");
            disk(point, device, kind, (total, available), read_only)
        })
        .collect()
}

/// Working directories, as `lsof -F pn` lists them: `p42`, then `n/path`.
fn directories(text: &str) -> HashMap<u32, String> {
    let mut found = HashMap::new();
    let mut pid = None;
    for line in text.lines() {
        if let Some(number) = line.strip_prefix('p') {
            pid = number.parse().ok();
        } else if let (Some(path), Some(pid)) = (line.strip_prefix('n'), pid) {
            found.insert(pid, path.to_owned());
        }
    }
    found
}

struct Row<'a> {
    pid: u32,
    parent: u32,
    user: &'a str,
    resident: u64,
    size: u64,
    state: char,
    seconds: f64,
    start: Option<SystemTime>,
    /// The start as the machine tells it, in one word.
    began: String,
    command: &'a str,
}

impl<'a> Row<'a> {
    /// `42 1 alex 1024 4096 Ss 0:01.25 Sat Nov 29 08:37:01 2026 /bin/sh`
    fn read(line: &'a str) -> Option<Self> {
        let mut rest = line;
        let mut field = || {
            rest = rest.trim_start();
            let end = rest.find(char::is_whitespace)?;
            let (word, after) = rest.split_at(end);
            rest = after;
            Some(word)
        };
        let pid = field()?.parse().ok()?;
        let parent = field()?.parse().ok()?;
        let user = field()?;
        let resident = field()?.parse().ok()?;
        let size = field()?.parse().ok()?;
        let state = field()?.chars().next()?;
        let seconds = elapsed(field()?)?;
        let start = [field()?, field()?, field()?, field()?, field()?];
        let began: String = start.iter().map(|word| format!("{word}_")).collect();
        // It is sent back on a command line.
        if !began
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_'))
        {
            return None;
        }
        let command = rest.trim();
        (!command.is_empty()).then_some(Self {
            pid,
            parent,
            user,
            resident,
            size,
            state,
            seconds,
            start: when(start),
            began,
            command,
        })
    }
}

/// `1:02.25` or `3:01:02`, in seconds.
fn elapsed(text: &str) -> Option<f64> {
    text.split(':').try_fold(0., |sum, part| {
        part.parse::<f64>().ok().map(|part| sum * 60. + part)
    })
}

/// `Sat Nov 29 08:37:01 2026`, in UTC.
fn when([_, month, day, time, year]: [&str; 5]) -> Option<SystemTime> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS.iter().position(|name| *name == month)? as i64 + 1;
    let (day, year): (i64, i64) = (day.parse().ok()?, year.parse().ok()?);
    let seconds = elapsed(time)? as i64;
    // Days since 1970 of a date, counted from March so that leap days come last.
    let shifted = year - i64::from(month <= 2);
    let era = shifted.div_euclid(400);
    let of_era = shifted.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let seconds = u64::try_from(days * 86_400 + seconds).ok()?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read_in_utc() {
        let at = |text: &str| {
            let words: Vec<_> = text.split(' ').collect();
            when(words.try_into().unwrap()).map(|time| {
                time.duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
            })
        };
        assert_eq!(at("Thu Jan 1 00:00:00 1970"), Some(0));
        assert_eq!(at("Tue Feb 29 12:00:00 2000"), Some(951_825_600));
        assert_eq!(at("Sun Nov 29 08:37:01 2026"), Some(1_795_941_421));
        assert_eq!(at("Sun Nvm 29 08:37:01 2026"), None);
        assert_eq!(elapsed("1:02.25"), Some(62.25));
        assert_eq!(elapsed("3:01:02"), Some(10_862.));
        assert_eq!(elapsed("x"), None);
    }

    #[test]
    fn rows_keep_spaces_in_programs() {
        let row = Row::read(
            "  42     1 alex   1024    4096 Ss     0:01.25 Sun Nov 29 08:37:01 2026 \
             /Applications/My App.app/Contents/MacOS/My App",
        )
        .unwrap();
        assert_eq!((row.pid, row.parent, row.user), (42, 1, "alex"));
        assert_eq!(
            row.command,
            "/Applications/My App.app/Contents/MacOS/My App"
        );
        assert_eq!(row.began, "Sun_Nov_29_08:37:01_2026_");
        assert!(Row::read("42 1 alex 1 1 S 0:01 $(id) Nov 29 08:37:01 2026 x").is_none());
        assert!(Row::read("nonsense").is_none());
    }

    #[test]
    fn readings_come_from_the_tools_own_words() {
        assert_eq!(
            iostat("  disk0 cpu load\n KB/t tps MB/s us sy id 1m 5m 15m\n 20.1 5 0.1 3 2 95 1.5 1.2 1.1\n 8.0 9 0.2 30 12 58 2.5 2.0 1.5\n"),
            Some([30., 12., 58., 2.5, 2., 1.5])
        );
        assert_eq!(iostat("us sy id\n"), None);
        let mem = memory(
            "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n\
             Pages free:      100.\nPages active:   1000.\nPages wired down:  500.\n\
             Pages occupied by compressor:  250.\nPages speculative: 50.\n\
             Pages inactive: 700.\nPages purgeable: 30.\nAnonymous pages: 600.\n",
            "vm.swapusage: total = 2048.00M  used = 512.50M  free = 1535.50M  (encrypted)\n\
             kern.memorystatus_vm_pressure_level: 2\n",
            16384,
            64 * 1024 * 1024,
        );
        assert_eq!(mem.used_bytes, (600 - 30 + 500 + 250) * 16384);
        assert_eq!(mem.available_bytes, (1000 + 700 + 100 + 50) * 16384);
        assert_eq!(mem.swap_used_bytes, 537_395_200);
        assert_eq!(mem.pressure_level, Some(MemPressureLevel::Warning));
        assert_eq!(
            interface("en0   1500  <Link#11>  aa:bb:cc:dd:ee:ff 10 0 2000 20 0 3000 0"),
            Some(("en0", (2000, 3000)))
        );
        assert_eq!(
            interface("utun0* 1380 <Link#12>  10 0 2000 20 0 3000 0"),
            Some(("utun0", (2000, 3000)))
        );
        assert_eq!(
            interface("en0 1500 192.168.1 192.168.1.2 10 - 2000 20 - 3000 -"),
            None
        );
        assert_eq!(
            disk_bytes("\"Statistics\" = {\"Bytes (Read)\"=12,\"Bytes (Write)\"=30}\n\"Statistics\" = {\"Bytes (Write)\"=5}"),
            (12, 35)
        );
        assert_eq!(
            directories("p42\nfcwd\nn/Users/alex/my work\np43\nfcwd\nn/\n")[&42],
            "/Users/alex/my work"
        );
        let found = disks(
            "/dev/disk3s1 on / (apfs, sealed, local, read-only, journaled)\n\
             /dev/disk4 on /Volumes/My Disk (apfs, local)\n",
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
             /dev/disk3s1 1000 400 600 40% /\n/dev/disk4 2000 500 1500 25% /Volumes/My Disk\n",
        );
        assert!(found[0].read_only && !found[1].read_only);
        assert_eq!(found[1].mount_point, "/Volumes/My Disk");
        assert_eq!(
            (found[1].fs_type.as_str(), found[1].used_bytes),
            ("apfs", 512_000)
        );
    }
}
