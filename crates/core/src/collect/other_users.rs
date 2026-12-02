//! Processes of other users, which macOS refuses to measure for a program
//! without privileges: `proc_pidinfo` and `proc_pid_rusage` fail, and sysinfo
//! reads them as idle, empty, ownerless and never started, and `kernel_task`
//! is not listed at all. When the person has started `syswatch-reader` as root,
//! installed or for this session, it tells all of that, with working folders,
//! commands and disk traffic. Otherwise `ps`, installed set-user-ID root, tells
//! their CPU time, memory, owner, state and start. Either is asked once per
//! process refresh. Elsewhere only the clock and date readers are used.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use super::model::{ProcTick, ProjectIdentity};

/// `1:02.25` or `3:01:02`, in seconds, as `ps` prints times.
pub(crate) fn clock(text: &str) -> Option<f64> {
    text.split(':').try_fold(0., |sum, part| {
        part.parse::<f64>().ok().map(|part| sum * 60. + part)
    })
}

/// `Sat Nov 29 08:37:01 2026`, as `ps` prints a start in UTC.
pub(crate) fn date([_, month, day, time, year]: [&str; 5]) -> Option<SystemTime> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS.iter().position(|name| *name == month)? as i64 + 1;
    let (day, year): (i64, i64) = (day.parse().ok()?, year.parse().ok()?);
    let seconds = clock(time)? as i64;
    // Days since 1970 of a date, counted from March so that leap days come last.
    let shifted = year - i64::from(month <= 2);
    let era = shifted.div_euclid(400);
    let of_era = shifted.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let seconds = u64::try_from(days * 86_400 + seconds).ok()?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
}

/// What is told of one process whose readings were refused.
#[derive(Debug, PartialEq)]
struct Reading {
    seconds: f64,
    /// Resident and virtual bytes.
    resident: u64,
    size: u64,
    user: String,
    state: char,
    start: SystemTime,
    /// What only the reader tells.
    more: Option<More>,
}

#[derive(Debug, Default, PartialEq)]
struct More {
    name: String,
    ppid: u32,
    threads: u32,
    /// Bytes read from and written to disks since it started.
    disk: (u64, u64),
    exe: Option<String>,
    cwd: Option<String>,
    cmd: String,
}

/// One line of `ps -o pid=,time=,rss=,vsz=,user=,state=,lstart=`.
fn reading(line: &str) -> Option<(u32, Reading)> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [pid, time, rss, vsz, user, state, a, b, c, d, e] = fields[..] else {
        return None;
    };
    Some((
        pid.parse().ok()?,
        Reading {
            seconds: clock(time)?,
            resident: rss.parse::<u64>().ok()? * 1024,
            size: vsz.parse::<u64>().ok()? * 1024,
            user: user.to_owned(),
            state: state.chars().next()?,
            start: date([a, b, c, d, e])?,
            more: None,
        },
    ))
}

/// Everything `ps` answered.
fn readings(answer: &str) -> HashMap<u32, Reading> {
    answer.lines().filter_map(reading).collect()
}

/// What the reader tells of one process.
fn told(read: syswatch_reader::Reading) -> (u32, Reading) {
    (
        read.pid,
        Reading {
            seconds: read.cpu_ns as f64 / 1e9,
            resident: read.resident,
            size: read.size,
            user: read.user,
            state: read.state,
            start: SystemTime::UNIX_EPOCH + Duration::from_micros(read.start_micros),
            more: Some(More {
                name: read.name,
                ppid: read.ppid,
                threads: read.threads,
                disk: (read.disk_read, read.disk_written),
                exe: read.exe,
                cwd: read.cwd,
                cmd: read.cmd.join(" "),
            }),
        },
    )
}

/// A process whose readings were refused. Every live process holds some
/// memory; a zombie holds none and is left alone.
fn refused(p: &ProcTick) -> bool {
    p.mem_rss == 0 && p.state != 'Z'
}

/// The kernel's own row, which only the reader can fill.
const KERNEL: u32 = 0;

#[derive(Default)]
pub(crate) struct OtherUsers {
    /// CPU seconds and disk bytes each refused process had used at the last
    /// refresh, by PID and start, so that a reused PID starts over.
    used: HashMap<(u32, SystemTime), (f64, (u64, u64))>,
    /// When the last answer came.
    at: Option<Instant>,
}

impl OtherUsers {
    /// The PIDs whose readings were refused.
    pub fn refused(procs: &[ProcTick]) -> Vec<u32> {
        procs.iter().filter(|p| refused(p)).map(|p| p.pid).collect()
    }

    /// Fill the refused processes among `procs` as of `now`, from the reader
    /// or else from `ps`, resolving the projects of working folders the
    /// reader tells with `resolve`.
    #[cfg(target_os = "macos")]
    pub fn refresh(
        &mut self,
        procs: &mut Vec<ProcTick>,
        now: Instant,
        resolve: impl FnMut(&Path) -> Option<ProjectIdentity>,
    ) {
        let pids = Self::refused(procs);
        let uid = syswatch_reader::own_uid();
        let asked: Vec<u32> = std::iter::once(KERNEL)
            .chain(pids.iter().copied())
            .collect();
        let readings = match syswatch_reader::ask_any(uid, &asked) {
            Some((_, answer)) => answer.readings.into_iter().map(told).collect(),
            None => match Self::ask(&pids) {
                Some(answer) => readings(&answer),
                None => return,
            },
        };
        self.fill(procs, &readings, now, resolve);
    }

    /// Give the refused processes what was told of them at `now`, with CPU
    /// and disk traffic over the time since the last answer. A process first
    /// read has none yet, as sysinfo gives none on its first reading.
    fn fill(
        &mut self,
        procs: &mut Vec<ProcTick>,
        readings: &HashMap<u32, Reading>,
        now: Instant,
        mut resolve: impl FnMut(&Path) -> Option<ProjectIdentity>,
    ) {
        let dt = self
            .at
            .map_or(0., |at| now.saturating_duration_since(at).as_secs_f64());
        self.at = Some(now);
        if readings.contains_key(&KERNEL) && procs.iter().all(|p| p.pid != KERNEL) {
            procs.push(ProcTick {
                pid: KERNEL,
                name: "kernel_task".into(),
                ..ProcTick::default()
            });
        }
        let mut used = HashMap::with_capacity(readings.len());
        for p in procs.iter_mut().filter(|p| refused(p)) {
            let Some(read) = readings.get(&p.pid) else {
                continue;
            };
            let key = (p.pid, read.start);
            let disk = read.more.as_ref().map_or((0, 0), |more| more.disk);
            if let Some((seconds, before)) = self.used.get(&key).filter(|_| dt > 0.) {
                p.cpu_pct = ((read.seconds - seconds).max(0.) / dt * 100.) as f32;
                p.io_read_rate = disk.0.saturating_sub(before.0) as f64 / dt;
                p.io_write_rate = disk.1.saturating_sub(before.1) as f64 / dt;
            }
            p.mem_rss = read.resident;
            p.mem_virt = p.mem_virt.max(read.size);
            p.start_time = Some(read.start);
            p.state = read.state;
            p.user.clone_from(&read.user);
            if let Some(more) = &read.more {
                add(p, more, &mut resolve);
            }
            used.insert(key, (read.seconds, disk));
        }
        self.used = used;
    }

    /// Ask `ps` about `pids`, with starts in UTC; nothing when there is
    /// nothing to ask or it fails.
    #[cfg(target_os = "macos")]
    pub fn ask(pids: &[u32]) -> Option<String> {
        if pids.is_empty() {
            return None;
        }
        let list: Vec<String> = pids.iter().map(u32::to_string).collect();
        super::command::run_with_timeout(
            "/usr/bin/env",
            &[
                "TZ=UTC0",
                "LC_ALL=C",
                "/bin/ps",
                "-o",
                "pid=,time=,rss=,vsz=,user=,state=,lstart=",
                "-p",
                &list.join(","),
            ],
            super::command::PERIODIC_TIMEOUT,
        )
    }
}

/// Give `p` what only the reader tells, where it has nothing of its own.
fn add(p: &mut ProcTick, more: &More, resolve: &mut impl FnMut(&Path) -> Option<ProjectIdentity>) {
    if p.name.is_empty() {
        p.name.clone_from(&more.name);
    }
    if p.ppid == 0 {
        p.ppid = more.ppid;
    }
    if p.cmd.is_empty() {
        p.cmd.clone_from(&more.cmd);
    }
    if p.exe.is_none() {
        p.exe.clone_from(&more.exe);
    }
    if p.cwd.is_none() {
        if let Some(cwd) = &more.cwd {
            p.project = resolve(Path::new(cwd));
            p.cwd = Some(cwd.clone());
        }
    }
    p.threads = p.threads.or(Some(more.threads));
    p.scope = super::process_scope::classify(p.exe.as_deref().map(Path::new), OsStr::new(&p.name));
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTED: &str = "Sat Nov 14 15:39:13 2026";

    fn process(pid: u32, rss: u64) -> ProcTick {
        ProcTick {
            pid,
            name: format!("p{pid}"),
            mem_rss: rss,
            state: 'S',
            ..ProcTick::default()
        }
    }

    fn line(pid: u32, time: &str, rss: u64, vsz: u64, started: &str) -> String {
        format!("{pid:>5} {time} {rss} {vsz} root          Rs   {started}    \n")
    }

    fn started(text: &str) -> SystemTime {
        date(text.split(' ').collect::<Vec<_>>().try_into().unwrap()).unwrap()
    }

    fn none(_: &Path) -> Option<ProjectIdentity> {
        None
    }

    #[test]
    fn clocks_read_minutes_and_hours() {
        assert_eq!(clock("1:02.25"), Some(62.25));
        assert_eq!(clock("3:01:02"), Some(10_862.));
        assert_eq!(clock("5861:44.77"), Some(351_704.77));
        assert_eq!(clock("x"), None);
    }

    #[test]
    fn dates_are_read_in_utc() {
        let at = |text: &str| {
            let words: Vec<_> = text.split(' ').collect();
            date(words.try_into().unwrap()).map(|time| {
                time.duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
            })
        };
        assert_eq!(at("Thu Jan 1 00:00:00 1970"), Some(0));
        assert_eq!(at("Tue Feb 29 12:00:00 2000"), Some(951_825_600));
        assert_eq!(at("Sun Nov 29 08:37:01 2026"), Some(1_795_941_421));
        assert_eq!(at("Sun Nvm 29 08:37:01 2026"), None);
    }

    #[test]
    fn lines_need_every_field_and_nothing_more() {
        assert_eq!(
            reading(&line(343, "5861:44.77", 13_379_200, 435_000_000, STARTED)),
            Some((
                343,
                Reading {
                    seconds: 351_704.77,
                    resident: 13_379_200 * 1024,
                    size: 435_000_000 * 1024,
                    user: "root".into(),
                    state: 'R',
                    start: started(STARTED),
                    more: None,
                }
            ))
        );
        assert_eq!(reading(&format!("343 1:00.00 12 34 {STARTED}")), None);
        assert_eq!(
            reading(&format!("343 1:00.00 12 34 root S {STARTED} extra")),
            None
        );
        assert_eq!(
            reading("343 1:00.00 12 34 root S Sat Nvm 14 15:39:13 2026"),
            None
        );
        assert_eq!(reading(""), None);
    }

    #[test]
    fn only_refused_living_processes_are_asked_about() {
        let mut zombie = process(3, 0);
        zombie.state = 'Z';
        let procs = [process(1, 0), process(2, 4096), zombie];
        assert_eq!(OtherUsers::refused(&procs), vec![1]);
    }

    #[test]
    fn refused_processes_take_cpu_from_time_used_between_answers() {
        let start = Instant::now();
        let mut others = OtherUsers::default();
        let mut procs = vec![process(343, 0), process(500, 8192)];
        let answer =
            line(343, "1:00.00", 1000, 2000, STARTED) + &line(500, "9:00.00", 1, 1, STARTED);
        others.fill(&mut procs, &readings(&answer), start, none);
        // The first reading has nothing to measure from.
        assert_eq!(procs[0].cpu_pct, 0.);
        assert_eq!(
            (procs[0].mem_rss, procs[0].mem_virt),
            (1000 * 1024, 2000 * 1024)
        );
        assert_eq!(procs[0].start_time, Some(started(STARTED)));
        assert_eq!((procs[0].user.as_str(), procs[0].state), ("root", 'R'));
        // A process sysinfo could read keeps its own readings.
        assert_eq!(
            (procs[1].mem_rss, procs[1].cpu_pct, procs[1].start_time),
            (8192, 0., None)
        );
        assert_eq!((procs[1].user.as_str(), procs[1].state), ("", 'S'));

        let mut procs = vec![process(343, 0), process(500, 8192)];
        let later = start + Duration::from_secs(3);
        let answer =
            line(343, "1:05.25", 1100, 2000, STARTED) + &line(500, "9:30.00", 1, 1, STARTED);
        others.fill(&mut procs, &readings(&answer), later, none);
        assert!(
            (procs[0].cpu_pct - 175.).abs() < 0.01,
            "{}",
            procs[0].cpu_pct
        );
        assert_eq!(procs[0].mem_rss, 1100 * 1024);
        assert_eq!(procs[1].cpu_pct, 0.);
    }

    #[test]
    fn a_reused_pid_or_a_missing_answer_starts_over() {
        let start = Instant::now();
        let mut others = OtherUsers::default();
        let mut procs = vec![process(343, 0)];
        others.fill(
            &mut procs,
            &readings(&line(343, "1:00.00", 1000, 2000, STARTED)),
            start,
            none,
        );

        // Another process with the same PID, started later.
        let mut procs = vec![process(343, 0)];
        let later = start + Duration::from_secs(3);
        let reused = "Sat Nov 14 15:39:14 2026";
        others.fill(
            &mut procs,
            &readings(&line(343, "2:00.00", 1000, 2000, reused)),
            later,
            none,
        );
        assert_eq!(procs[0].cpu_pct, 0.);
        assert_eq!(procs[0].start_time, Some(started(reused)));

        // Gone from the answer: nothing is filled and nothing remembered.
        let mut procs = vec![process(343, 0)];
        others.fill(
            &mut procs,
            &readings(""),
            later + Duration::from_secs(3),
            none,
        );
        assert_eq!((procs[0].cpu_pct, procs[0].mem_rss), (0., 0));
        assert!(others.used.is_empty());
    }

    #[test]
    fn time_going_backwards_or_standing_still_reads_no_cpu() {
        let start = Instant::now();
        let mut others = OtherUsers::default();
        let mut procs = vec![process(343, 0)];
        others.fill(
            &mut procs,
            &readings(&line(343, "1:00.00", 1, 1, STARTED)),
            start,
            none,
        );
        let mut procs = vec![process(343, 0)];
        let later = start + Duration::from_secs(3);
        others.fill(
            &mut procs,
            &readings(&line(343, "0:59.00", 1, 1, STARTED)),
            later,
            none,
        );
        assert_eq!(procs[0].cpu_pct, 0.);
        let mut procs = vec![process(343, 0)];
        others.fill(
            &mut procs,
            &readings(&line(343, "2:00.00", 1, 1, STARTED)),
            later,
            none,
        );
        assert_eq!(procs[0].cpu_pct, 0.);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ps_answers_about_processes_of_other_users() {
        assert_eq!(OtherUsers::ask(&[]), None);
        // launchd belongs to root.
        let answer = OtherUsers::ask(&[1]).expect("ps answers");
        let (pid, read) = answer.lines().find_map(reading).expect("a reading");
        assert_eq!(pid, 1);
        assert!(read.resident > 0);
        assert!(read.start < SystemTime::now());
        assert_eq!(read.user, "root");

        let mut others = OtherUsers::default();
        let mut procs = vec![process(1, 0)];
        others.refresh(&mut procs, Instant::now(), none);
        assert!(procs[0].mem_rss > 0);
        // The reader, when there is one, tells the start to the microsecond.
        let start = procs[0].start_time.unwrap();
        assert!(start.duration_since(read.start).unwrap() < Duration::from_secs(1));
        assert!(others.at.is_some());
    }

    fn root_read(pid: u32, cpu_s: u64, disk: (u64, u64)) -> syswatch_reader::Reading {
        syswatch_reader::Reading {
            pid,
            ppid: 1,
            name: format!("root{pid}"),
            user: "root".into(),
            state: 'R',
            cpu_ns: cpu_s * 1_000_000_000,
            resident: 4096,
            size: 8192,
            threads: 7,
            start_micros: 1_700_000_000_123_456,
            disk_read: disk.0,
            disk_written: disk.1,
            // The kernel has no executable and no folder.
            exe: (pid != KERNEL).then(|| format!("/usr/sbin/root{pid}")),
            cwd: (pid != KERNEL).then(|| "/Users/dev/work/app".into()),
            cmd: vec![format!("root{pid}"), "--watch".into()],
        }
    }

    fn told_all(reads: Vec<syswatch_reader::Reading>) -> HashMap<u32, Reading> {
        reads.into_iter().map(told).collect()
    }

    #[test]
    fn the_reader_fills_folders_commands_and_disk_traffic() {
        let start = Instant::now();
        let mut others = OtherUsers::default();
        let mut resolved = Vec::new();
        let mut resolve = |cwd: &Path| {
            resolved.push(cwd.to_owned());
            None
        };
        let mut procs = vec![process(343, 0)];
        let reads = told_all(vec![
            root_read(343, 60, (1000, 2000)),
            root_read(KERNEL, 100, (0, 0)),
        ]);
        others.fill(&mut procs, &reads, start, &mut resolve);

        // kernel_task is not listed, so its row comes from the reader.
        assert_eq!(procs.len(), 2);
        let kernel = &procs[1];
        assert_eq!((kernel.pid, kernel.name.as_str()), (KERNEL, "kernel_task"));
        assert_eq!(kernel.scope, crate::collect::ProcessScope::System);
        assert_eq!((kernel.mem_rss, kernel.user.as_str()), (4096, "root"));

        let p = &procs[0];
        assert_eq!((p.cpu_pct, p.io_read_rate), (0., 0.));
        assert_eq!(p.cmd, "root343 --watch");
        assert_eq!(p.exe.as_deref(), Some("/usr/sbin/root343"));
        assert_eq!(p.cwd.as_deref(), Some("/Users/dev/work/app"));
        assert_eq!((p.ppid, p.threads), (1, Some(7)));
        assert_eq!(p.scope, crate::collect::ProcessScope::Tool);
        assert_eq!(
            p.start_time,
            Some(SystemTime::UNIX_EPOCH + Duration::from_micros(1_700_000_000_123_456))
        );

        let mut procs = vec![process(343, 0), process(KERNEL, 0)];
        let reads = told_all(vec![
            root_read(343, 63, (4000, 2600)),
            root_read(KERNEL, 106, (0, 0)),
        ]);
        others.fill(
            &mut procs,
            &reads,
            start + Duration::from_secs(3),
            &mut resolve,
        );
        assert_eq!(procs.len(), 2, "kernel_task is listed once");
        assert!((procs[0].cpu_pct - 100.).abs() < 0.01);
        assert!((procs[1].cpu_pct - 200.).abs() < 0.01);
        assert_eq!(
            (procs[0].io_read_rate, procs[0].io_write_rate),
            (1000., 200.)
        );
        drop(resolve);
        assert_eq!(resolved, vec![Path::new("/Users/dev/work/app"); 2]);
    }

    #[test]
    fn what_the_process_list_has_is_kept() {
        let mut others = OtherUsers::default();
        let mut p = process(343, 0);
        p.ppid = 9;
        p.cmd = "own --cmd".into();
        p.exe = Some("/own/exe".into());
        p.cwd = Some("/own".into());
        p.threads = Some(2);
        let mut procs = vec![p];
        let reads = told_all(vec![root_read(343, 1, (0, 0))]);
        others.fill(&mut procs, &reads, Instant::now(), |_| {
            panic!("no folder to resolve")
        });
        let p = &procs[0];
        assert_eq!(
            (p.ppid, p.cmd.as_str(), p.threads),
            (9, "own --cmd", Some(2))
        );
        assert_eq!(
            (p.exe.as_deref(), p.cwd.as_deref()),
            (Some("/own/exe"), Some("/own"))
        );
        assert_eq!(procs.len(), 1, "no kernel_task without its reading");

        let mut nameless = process(5, 0);
        nameless.name.clear();
        let mut procs = vec![nameless];
        let mut read = root_read(5, 1, (0, 0));
        read.cwd = None;
        others.fill(&mut procs, &told_all(vec![read]), Instant::now(), none);
        assert_eq!(
            (procs[0].name.as_str(), procs[0].cwd.as_deref()),
            ("root5", None)
        );
    }
}
