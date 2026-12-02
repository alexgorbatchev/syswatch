//! Processes of other users, which macOS refuses to measure for a program
//! without privileges: `proc_pidinfo` and `proc_pid_rusage` fail, and sysinfo
//! reads them as idle, empty, ownerless and never started. `ps` is installed
//! set-user-ID root and tells their CPU time, memory, owner, state and start,
//! so the processes whose readings were refused take them from one `ps` call
//! per process refresh. Elsewhere only the clock and date readers are used.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use super::model::ProcTick;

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

/// What `ps` tells of one process.
#[derive(Debug, PartialEq)]
struct Reading {
    seconds: f64,
    /// Resident and virtual KiB.
    resident: u64,
    size: u64,
    user: String,
    state: char,
    start: SystemTime,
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
            resident: rss.parse().ok()?,
            size: vsz.parse().ok()?,
            user: user.to_owned(),
            state: state.chars().next()?,
            start: date([a, b, c, d, e])?,
        },
    ))
}

/// A process whose readings were refused. Every live process holds some
/// memory; a zombie holds none and is left alone.
fn refused(p: &ProcTick) -> bool {
    p.mem_rss == 0 && p.state != 'Z'
}

#[derive(Default)]
pub(crate) struct OtherUsers {
    /// CPU seconds each refused process had used at the last refresh, by PID
    /// and start, so that a reused PID starts over.
    used: HashMap<(u32, SystemTime), f64>,
    /// When `ps` last answered.
    at: Option<Instant>,
}

impl OtherUsers {
    /// The PIDs whose readings were refused.
    pub fn refused(procs: &[ProcTick]) -> Vec<u32> {
        procs.iter().filter(|p| refused(p)).map(|p| p.pid).collect()
    }

    /// Fill the refused processes among `procs` from `ps`, as of `now`.
    #[cfg(target_os = "macos")]
    pub fn refresh(&mut self, procs: &mut [ProcTick], now: Instant) {
        if let Some(answer) = Self::ask(&Self::refused(procs)) {
            self.fill(procs, &answer, now);
        }
    }

    /// Give the refused processes what `ps` answered at `now`, with CPU over
    /// the time since it last answered. A process first read has none yet, as
    /// sysinfo gives none on its first reading.
    pub fn fill(&mut self, procs: &mut [ProcTick], answer: &str, now: Instant) {
        let dt = self
            .at
            .map_or(0., |at| now.saturating_duration_since(at).as_secs_f64());
        self.at = Some(now);
        let readings: HashMap<_, _> = answer.lines().filter_map(reading).collect();
        let mut used = HashMap::with_capacity(readings.len());
        for p in procs.iter_mut().filter(|p| refused(p)) {
            let Some(read) = readings.get(&p.pid) else {
                continue;
            };
            let key = (p.pid, read.start);
            if let Some(before) = self.used.get(&key).filter(|_| dt > 0.) {
                p.cpu_pct = ((read.seconds - before).max(0.) / dt * 100.) as f32;
            }
            p.mem_rss = read.resident * 1024;
            p.mem_virt = p.mem_virt.max(read.size * 1024);
            p.start_time = Some(read.start);
            p.state = read.state;
            p.user.clone_from(&read.user);
            used.insert(key, read.seconds);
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
                    resident: 13_379_200,
                    size: 435_000_000,
                    user: "root".into(),
                    state: 'R',
                    start: started(STARTED),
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
        others.fill(&mut procs, &answer, start);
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
        others.fill(&mut procs, &answer, later);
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
            &line(343, "1:00.00", 1000, 2000, STARTED),
            start,
        );

        // Another process with the same PID, started later.
        let mut procs = vec![process(343, 0)];
        let later = start + Duration::from_secs(3);
        let reused = "Sat Nov 14 15:39:14 2026";
        others.fill(&mut procs, &line(343, "2:00.00", 1000, 2000, reused), later);
        assert_eq!(procs[0].cpu_pct, 0.);
        assert_eq!(procs[0].start_time, Some(started(reused)));

        // Gone from the answer: nothing is filled and nothing remembered.
        let mut procs = vec![process(343, 0)];
        others.fill(&mut procs, "", later + Duration::from_secs(3));
        assert_eq!((procs[0].cpu_pct, procs[0].mem_rss), (0., 0));
        assert!(others.used.is_empty());
    }

    #[test]
    fn time_going_backwards_or_standing_still_reads_no_cpu() {
        let start = Instant::now();
        let mut others = OtherUsers::default();
        let mut procs = vec![process(343, 0)];
        others.fill(&mut procs, &line(343, "1:00.00", 1, 1, STARTED), start);
        let mut procs = vec![process(343, 0)];
        let later = start + Duration::from_secs(3);
        others.fill(&mut procs, &line(343, "0:59.00", 1, 1, STARTED), later);
        assert_eq!(procs[0].cpu_pct, 0.);
        let mut procs = vec![process(343, 0)];
        others.fill(&mut procs, &line(343, "2:00.00", 1, 1, STARTED), later);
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
        others.refresh(&mut procs, Instant::now());
        assert!(procs[0].mem_rss > 0);
        assert_eq!(procs[0].start_time, Some(read.start));
        assert!(others.at.is_some());
    }
}
