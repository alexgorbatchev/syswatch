//! This machine's processes, read from `/proc`.
//!
//! Each file of a process is read once a scan and stays open while descriptors
//! last, so that a read is one call. The kernel's own threads, about half of
//! what a machine lists, take one read apiece and are not looked at further.
//! sysinfo reads them like programs, opens most files anew for each scan and
//! reads `status` beside the scan the collector made for it.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::File;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use super::procfs::{io_bytes, machine, Stat, Status};

/// A program, as one scan found it.
pub(super) struct Process<'a> {
    pub pid: u32,
    pub stat: &'a Stat,
    pub status: Status,
    /// Share of one core it used since the scan before; none at its first.
    pub cpu: f32,
    pub resident: u64,
    /// Seconds after the epoch.
    pub started: u64,
    /// Bytes it had read from and written to storage; none where that is not
    /// told of another user's process.
    pub io: (u64, u64),
    pub exe: Option<&'a Path>,
    pub cwd: Option<&'a Path>,
    pub args: &'a [OsString],
    /// The arguments as one line.
    pub command: &'a str,
    pub cgroup: Option<&'a str>,
}

pub(super) struct ProcessReader {
    known: HashMap<u32, Known>,
    descriptors: Descriptors,
    /// Counts scans, to tell which processes the last one met.
    scan: u64,
    /// The machine's ticks at the last scan.
    ticks: Option<u64>,
    /// Bytes every program had read and written at the last scan.
    io: (u64, u64),
    ticks_a_second: u64,
    page: u64,
    booted: u64,
    /// Where files are read into.
    buffer: Vec<u8>,
    /// `/proc/PID/`, before a file's name.
    path: String,
}

struct Known {
    /// Ticks after boot it started at, which tell it from a later process that
    /// was given its PID.
    started: u64,
    stat: Option<File>,
    /// `None` for a thread of the kernel.
    program: Option<Box<Program>>,
    scan: u64,
}

#[derive(Default)]
struct Program {
    status: Option<File>,
    io: Option<File>,
    cgroup: Option<File>,
    /// Ticks it had run at the scan before.
    time: Option<u64>,
    name: String,
    exe: Option<PathBuf>,
    cwd: Option<PathBuf>,
    args: Vec<OsString>,
    command: String,
}

impl Known {
    fn descriptors(&self) -> usize {
        let program = self.program.as_deref();
        let of_program = program.map_or(0, |program| {
            [&program.status, &program.io, &program.cgroup]
                .iter()
                .filter(|file| file.is_some())
                .count()
        });
        usize::from(self.stat.is_some()) + of_program
    }
}

/// Descriptors that may stay open: half of what the process may have, as
/// sysinfo keeps. The rest is the app's.
struct Descriptors {
    left: usize,
}

impl Descriptors {
    fn of_this_process() -> Self {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: both calls take a limit this function owns.
        let allowed = unsafe {
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
                return Self { left: 0 };
            }
            let before = limit.rlim_cur;
            // As many as an administrator allows, which sysinfo asks for too.
            limit.rlim_cur = limit.rlim_max;
            match libc::setrlimit(libc::RLIMIT_NOFILE, &limit) {
                0 => limit.rlim_cur,
                _ => before,
            }
        };
        Self {
            left: usize::try_from(allowed / 2).unwrap_or(usize::MAX),
        }
    }

    fn take(&mut self) -> bool {
        let any = self.left > 0;
        self.left -= usize::from(any);
        any
    }
}

/// Reads `path` whole into `buffer`, through `kept` when it is open already,
/// and keeps it open while descriptors last. `None` when it cannot be read: a
/// process that ended, or another user's.
fn read<'b>(
    kept: &mut Option<File>,
    path: &str,
    descriptors: &mut Descriptors,
    buffer: &'b mut Vec<u8>,
) -> Option<&'b [u8]> {
    let opened;
    let file = match kept {
        Some(file) => &*file,
        None => {
            opened = File::open(path).ok()?;
            match descriptors.take() {
                true => &*kept.insert(opened),
                false => &opened,
            }
        }
    };
    loop {
        // Each read from the start tells the file anew.
        let read = file.read_at(buffer, 0).ok()?;
        if read < buffer.len() {
            return Some(&buffer[..read]);
        }
        buffer.resize(buffer.len() * 2, 0);
    }
}

/// Arguments as the system keeps them: ended by NUL. Empty ones and the space
/// around them are left out, as before.
fn arguments(bytes: &[u8]) -> Vec<OsString> {
    bytes
        .split(|&byte| byte == 0)
        .map(<[u8]>::trim_ascii)
        .filter(|arg| !arg.is_empty())
        .map(|arg| OsString::from_vec(arg.to_vec()))
        .collect()
}

impl ProcessReader {
    pub fn new() -> Self {
        Self::with_descriptors(Descriptors::of_this_process().left)
    }

    /// One that keeps at most this many files open.
    fn with_descriptors(left: usize) -> Self {
        // SAFETY: sysconf takes no pointers.
        let (ticks, page) = unsafe {
            (
                libc::sysconf(libc::_SC_CLK_TCK),
                libc::sysconf(libc::_SC_PAGESIZE),
            )
        };
        let stat = std::fs::read_to_string("/proc/stat").unwrap_or_default();
        let (_, _, booted) = machine(&stat).unwrap_or_default();
        Self {
            known: HashMap::new(),
            descriptors: Descriptors { left },
            scan: 0,
            ticks: None,
            io: (0, 0),
            ticks_a_second: u64::try_from(ticks)
                .ok()
                .filter(|&ticks| ticks > 0)
                .unwrap_or(100),
            page: u64::try_from(page)
                .ok()
                .filter(|&page| page > 0)
                .unwrap_or(4096),
            // When a process started is told from it, so it stays as first read.
            booted,
            buffer: vec![0; 16 << 10],
            path: String::new(),
        }
    }

    /// Bytes every program had read and written when last scanned.
    pub fn io(&self) -> (u64, u64) {
        self.io
    }

    /// Read every process again and tell each program.
    pub fn scan(&mut self, mut each: impl FnMut(Process<'_>)) {
        self.scan += 1;
        self.io = (0, 0);
        let stat = std::fs::read_to_string("/proc/stat").unwrap_or_default();
        let (ticks, cores, _) = machine(&stat).unwrap_or_default();
        // What one core went through since the scan before.
        let since = self.ticks.replace(ticks).and_then(|before| {
            let passed = ticks.saturating_sub(before) as f32 / cores.max(1) as f32;
            (passed > 0.).then_some((passed, cores as f32 * 100.))
        });
        let listed = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        for entry in listed {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else {
                continue;
            };
            self.read(pid, since, &mut each);
        }
        let scan = self.scan;
        let descriptors = &mut self.descriptors;
        self.known.retain(|_, known| {
            let met = known.scan == scan;
            if !met {
                descriptors.left += known.descriptors();
            }
            met
        });
    }

    /// Read one process, which may be another than the one known by its PID.
    fn read(&mut self, pid: u32, since: Option<(f32, f32)>, each: &mut impl FnMut(Process<'_>)) {
        self.path.clear();
        let _ = write!(self.path, "/proc/{pid}/");
        let (descriptors, buffer) = (&mut self.descriptors, &mut self.buffer);
        let file = |path: &mut String, name: &str| {
            path.truncate(path.rfind('/').map_or(0, |at| at + 1));
            path.push_str(name);
        };
        file(&mut self.path, "stat");
        let mut known = self.known.remove(&pid);
        let mut stat = None;
        if let Some(before) = &mut known {
            let kept = before.stat.is_some();
            let text = read(&mut before.stat, &self.path, descriptors, buffer);
            // A file that stayed open is the same process's for as long as it
            // can be read, and a thread of the kernel stays one.
            let same = match (text, kept && before.program.is_none()) {
                (Some(_), true) => true,
                (Some(text), false) => {
                    stat = Stat::read(pid, text);
                    stat.as_ref()
                        .is_some_and(|stat| stat.started == before.started)
                }
                (None, _) => false,
            };
            if !same {
                descriptors.left += before.descriptors();
                known = None;
            }
        }
        let mut known = match known {
            Some(known) => known,
            None => {
                let mut file = None;
                let text = read(&mut file, &self.path, descriptors, buffer);
                stat = text.and_then(|text| Stat::read(pid, text));
                let Some(read) = &stat else {
                    descriptors.left += usize::from(file.is_some());
                    return;
                };
                Known {
                    started: read.started,
                    stat: file,
                    program: (!read.of_the_kernel()).then(Box::default),
                    scan: 0,
                }
            }
        };
        known.scan = self.scan;
        if let (Some(program), Some(stat)) = (known.program.as_deref_mut(), &stat) {
            file(&mut self.path, "status");
            let status = read(&mut program.status, &self.path, descriptors, buffer)
                .map(|text| Status::read(&String::from_utf8_lossy(text)))
                .unwrap_or_default();
            file(&mut self.path, "io");
            let io = read(&mut program.io, &self.path, descriptors, buffer)
                .and_then(|text| io_bytes(&String::from_utf8_lossy(text)))
                .unwrap_or_default();
            self.io.0 = self.io.0.saturating_add(io.0);
            self.io.1 = self.io.1.saturating_add(io.1);
            // One that could not be read stays as it was, as a process that is
            // ending cannot be.
            file(&mut self.path, "exe");
            let exe = std::fs::read_link(&self.path).ok();
            file(&mut self.path, "cwd");
            if let Ok(cwd) = std::fs::read_link(&self.path) {
                program.cwd = Some(cwd);
            }
            // Another program in the same process came with other arguments.
            let another = program.name != stat.name || (exe.is_some() && exe != program.exe);
            if exe.is_some() {
                program.exe = exe;
            }
            if another || program.args.is_empty() {
                file(&mut self.path, "cmdline");
                program.args = arguments(&std::fs::read(&self.path).unwrap_or_default());
                let args = program.args.iter().map(|arg| arg.to_string_lossy());
                program.command = args.collect::<Vec<_>>().join(" ");
                program.name.clone_from(&stat.name);
            }
            let used = program.time.replace(stat.time);
            let cpu = match (used, since) {
                (Some(used), Some((passed, most))) => {
                    (stat.time.saturating_sub(used) as f32 / passed * 100.).min(most)
                }
                _ => 0.,
            };
            file(&mut self.path, "cgroup");
            let cgroup = read(&mut program.cgroup, &self.path, descriptors, buffer)
                .map(String::from_utf8_lossy);
            each(Process {
                pid,
                stat,
                status,
                cpu,
                resident: stat.pages.saturating_mul(self.page),
                started: self.booted + stat.started / self.ticks_a_second,
                io,
                exe: program.exe.as_deref(),
                cwd: program.cwd.as_deref(),
                args: &program.args,
                command: &program.command,
                cgroup: cgroup.as_deref(),
            });
        }
        self.known.insert(pid, known);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    /// What a scan told of a program, kept after it.
    #[derive(Debug, Clone, PartialEq)]
    struct Row {
        stat: Stat,
        status: Status,
        cpu: f32,
        resident: u64,
        started: u64,
        exe: Option<PathBuf>,
        cwd: Option<PathBuf>,
        args: Vec<OsString>,
        command: String,
        cgroup: Option<String>,
    }

    fn scan(reader: &mut ProcessReader) -> HashMap<u32, Row> {
        let mut rows = HashMap::new();
        reader.scan(|process| {
            let row = Row {
                stat: process.stat.clone(),
                status: process.status,
                cpu: process.cpu,
                resident: process.resident,
                started: process.started,
                exe: process.exe.map(Path::to_owned),
                cwd: process.cwd.map(Path::to_owned),
                args: process.args.to_vec(),
                command: process.command.to_owned(),
                cgroup: process.cgroup.map(str::to_owned),
            };
            assert!(rows.insert(process.pid, row).is_none(), "{}", process.pid);
        });
        rows
    }

    /// A child that is ended when the test is over.
    struct Ended(Child);

    impl Drop for Ended {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn sleeping() -> Ended {
        Ended(Command::new("sleep").arg("30").spawn().unwrap())
    }

    /// Wait until the system says so of a process.
    fn until(pid: u32, what: &str, holds: impl Fn(&Stat) -> bool) {
        let from = Instant::now();
        loop {
            let stat = std::fs::read(format!("/proc/{pid}/stat")).unwrap_or_default();
            if Stat::read(pid, &stat).is_some_and(|stat| holds(&stat)) {
                return;
            }
            assert!(
                from.elapsed() < Duration::from_secs(10),
                "{pid} never {what}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Reads this thread asked the system for, where it counts them.
    fn reads() -> Option<u64> {
        let io = std::fs::read_to_string("/proc/thread-self/io").ok()?;
        let line = io.lines().find_map(|line| line.strip_prefix("syscr: "))?;
        line.trim().parse().ok()
    }

    /// Descriptors are either left or held by a process that is known.
    fn held(reader: &ProcessReader) -> usize {
        reader.known.values().map(Known::descriptors).sum()
    }

    #[test]
    fn this_process_is_read_as_the_system_tells_it() {
        let own = std::process::id();
        let mut reader = ProcessReader::new();
        let rows = scan(&mut reader);
        let row = &rows[&own];
        let name = std::fs::read_to_string("/proc/self/comm").unwrap();
        assert_eq!(row.stat.name, name.trim_end());
        assert_eq!(row.stat.parent, std::os::unix::process::parent_id());
        assert_eq!(row.exe, std::env::current_exe().ok());
        assert_eq!(row.cwd, std::env::current_dir().ok());
        assert_eq!(row.args, std::env::args_os().collect::<Vec<_>>());
        let args: Vec<_> = std::env::args().collect();
        assert_eq!(row.command, args.join(" "));
        // SAFETY: getuid takes nothing and cannot fail.
        assert_eq!(row.status.user, Some(unsafe { libc::getuid() }));
        assert!(row.status.threads >= Some(1));
        assert!(row.resident > 0 && row.status.peak >= Some(row.resident / 2));
        assert!(row.cgroup.is_some());
        // As sysinfo tells it, which signals are checked against.
        let mut system = sysinfo::System::new();
        let pid = sysinfo::Pid::from_u32(own);
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[pid]),
            true,
            sysinfo::ProcessRefreshKind::nothing()
                .with_memory()
                .without_tasks(),
        );
        let told = system.process(pid).unwrap();
        assert_eq!(row.started, told.start_time());
        // Other tests take and give memory back meanwhile.
        let later = scan(&mut reader);
        let after = &later[&own];
        let near = |before: u64, theirs: u64, after: u64| {
            let (least, most) = (before.min(after), before.max(after));
            (least / 2..most * 2).contains(&theirs)
        };
        let (before, after) = (
            (row.resident, row.stat.virtual_bytes),
            (after.resident, after.stat.virtual_bytes),
        );
        let theirs = (told.memory(), told.virtual_memory());
        assert!(
            near(before.0, theirs.0, after.0),
            "{before:?} {theirs:?} {after:?}"
        );
        assert!(
            near(before.1, theirs.1, after.1),
            "{before:?} {theirs:?} {after:?}"
        );
    }

    #[test]
    fn a_thread_of_the_kernel_is_no_program() {
        let mut reader = ProcessReader::new();
        let rows = scan(&mut reader);
        for (pid, row) in &rows {
            assert!(!row.stat.of_the_kernel(), "{pid} {}", row.stat.name);
        }
        let known = reader.known.values();
        let of_kernel = known.filter(|known| known.program.is_none()).count();
        assert_eq!(reader.known.len(), rows.len() + of_kernel);
        // The next scan finds the same ones, and none of them a program.
        let again = scan(&mut reader);
        let known = reader.known.values();
        let still = known.filter(|known| known.program.is_none()).count();
        assert!(still.abs_diff(of_kernel) <= 8, "{still} and {of_kernel}");
        assert!(again.values().all(|row| !row.stat.of_the_kernel()));
    }

    #[test]
    fn a_scan_reads_each_file_once() {
        let mut reader = ProcessReader::new();
        scan(&mut reader);
        scan(&mut reader);
        let Some(before) = reads() else {
            return;
        };
        let rows = scan(&mut reader);
        let read = reads().unwrap() - before;
        let (listed, programs) = (reader.known.len() as u64, rows.len() as u64);
        // `stat` of each, and of a program its `status`, `io` and `cgroup`.
        // Some are new, and the machine's own file and this count are read too.
        let most = listed + 3 * programs + programs / 4 + 32;
        assert!(read <= most, "{read} reads of {listed} and {programs}");
    }

    #[test]
    fn a_process_that_ended_is_forgotten_with_its_files() {
        let mut reader = ProcessReader::with_descriptors(100_000);
        let child = sleeping();
        let pid = child.0.id();
        let rows = scan(&mut reader);
        assert_eq!(rows[&pid].stat.name, "sleep");
        assert_eq!(reader.known[&pid].descriptors(), 4);
        assert_eq!(reader.descriptors.left + held(&reader), 100_000);
        drop(child);
        let rows = scan(&mut reader);
        assert!(!rows.contains_key(&pid) && !reader.known.contains_key(&pid));
        assert_eq!(reader.descriptors.left + held(&reader), 100_000);
    }

    #[test]
    fn another_program_in_a_process_is_followed() {
        let script = "read line; cd /; exec sleep 30";
        let mut child = Command::new("sh");
        child.args(["-c", script]).stdin(Stdio::piped());
        let mut child = Ended(child.spawn().unwrap());
        let pid = child.0.id();
        // While the shell is still being started its command line reads empty.
        until(pid, "ran sh", |stat| stat.name == "sh");
        let mut reader = ProcessReader::new();
        let before = scan(&mut reader).remove(&pid).unwrap();
        assert_eq!(before.args[1..], ["-c", script]);
        assert_eq!(before.cwd, std::env::current_dir().ok());
        child.0.stdin.take().unwrap().write_all(b"\n").unwrap();
        until(pid, "ran sleep", |stat| stat.name == "sleep");
        let after = scan(&mut reader).remove(&pid).unwrap();
        assert_eq!(after.stat.name, "sleep");
        assert_eq!(after.args[1..], ["30"]);
        assert!(after.command.ends_with("sleep 30"), "{}", after.command);
        assert_eq!(after.cwd.as_deref(), Some(Path::new("/")));
        assert_eq!(
            after.exe,
            std::fs::read_link(format!("/proc/{pid}/exe")).ok()
        );
        // The same process still: what it used before counts.
        assert_eq!(after.started, before.started);
        assert_eq!(reader.known[&pid].started, after.stat.started);
    }

    #[test]
    fn without_descriptors_files_are_opened_for_each_scan() {
        for allowed in [0, 5] {
            let mut reader = ProcessReader::with_descriptors(allowed);
            let child = sleeping();
            let first = scan(&mut reader);
            assert_eq!(held(&reader), allowed);
            assert_eq!(reader.descriptors.left, 0);
            // Something to have used the processor for.
            let from = Instant::now();
            while from.elapsed() < Duration::from_millis(300) {
                std::hint::black_box(first.len());
            }
            let second = scan(&mut reader);
            let own = std::process::id();
            assert!(second[&own].cpu > 0., "{}", second[&own].cpu);
            assert_eq!(second[&own].started, first[&own].started);
            assert_eq!(second[&child.0.id()].stat.name, "sleep");
            assert!(second.values().all(|row| !row.stat.of_the_kernel()));
            drop(child);
            scan(&mut reader);
            assert_eq!(reader.descriptors.left + held(&reader), allowed);
        }
    }

    #[test]
    fn a_file_longer_than_expected_is_read_whole() {
        let mut reader = ProcessReader::new();
        reader.buffer = vec![0; 8];
        let rows = scan(&mut reader);
        let own = &rows[&std::process::id()];
        assert_eq!(own.exe, std::env::current_exe().ok());
        assert!(own.status.threads.is_some() && own.cgroup.is_some());
        assert!(reader.buffer.len() > 8);
    }

    #[test]
    fn what_cannot_be_read_tells_nothing() {
        let mut descriptors = Descriptors { left: 1 };
        let mut buffer = vec![0; 64];
        let mut kept = None;
        let missing = "/proc/0/stat";
        assert_eq!(
            read(&mut kept, missing, &mut descriptors, &mut buffer),
            None
        );
        assert!(kept.is_none() && descriptors.left == 1);
        let mut reader = ProcessReader::new();
        // No process has this number.
        reader.read(0, None, &mut |_| panic!("nothing is there"));
        assert!(reader.known.is_empty());
    }

    #[test]
    fn arguments_are_told_apart_by_what_ends_them() {
        assert_eq!(arguments(b"sh\0-c\0echo  it\0"), ["sh", "-c", "echo  it"]);
        // A title a program wrote over them, padded.
        assert_eq!(arguments(b"worker: idle \0\0\0\0"), ["worker: idle"]);
        assert!(arguments(b"").is_empty());
    }

    #[test]
    fn descriptors_are_given_out_while_they_last() {
        let mut descriptors = Descriptors { left: 1 };
        assert!(descriptors.take());
        assert!(!descriptors.take());
        assert_eq!(descriptors.left, 0);
        assert!(Descriptors::of_this_process().left > 0);
    }
}
