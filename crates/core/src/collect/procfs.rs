//! What Linux writes in `/proc`, read as text wherever it came from: this
//! machine's files, or what a host printed.

/// Kernel threads are no one's processes.
const KERNEL_THREAD: u64 = 0x0020_0000;

/// An interface's name and the bytes it received and sent, from a line of
/// `/proc/net/dev`.
pub(crate) fn interface(line: &str) -> Option<(&str, (u64, u64))> {
    let (name, counters) = line.split_once(':')?;
    let mut counters = counters.split_whitespace();
    let received = counters.next()?.parse().ok()?;
    let sent = counters.nth(7)?.parse().ok()?;
    Some((name.trim(), (received, sent)))
}

/// A process's `stat`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stat {
    pub name: String,
    pub state: char,
    pub parent: u32,
    pub flags: u64,
    /// Ticks it ran, for itself and for the system.
    pub time: u64,
    pub threads: u32,
    /// Ticks after boot.
    pub started: u64,
    pub virtual_bytes: u64,
    pub pages: u64,
}

impl Stat {
    /// `42 (name) S 1 …`. The name may hold anything, including parentheses.
    pub fn read(pid: u32, text: &[u8]) -> Option<Self> {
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

    /// Whether it is a thread of the kernel's own, and no program.
    pub fn of_the_kernel(&self) -> bool {
        self.flags & KERNEL_THREAD != 0
    }
}

/// What a process's `status` tells that its `stat` does not.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Status {
    /// Who it runs as.
    pub user: Option<u32>,
    pub effective_user: Option<u32>,
    pub threads: Option<u32>,
    /// The most memory it ever held, in bytes.
    pub peak: Option<u64>,
}

#[cfg(any(target_os = "linux", test))]
impl Status {
    pub fn read(text: &str) -> Self {
        let mut status = Self::default();
        let first = |rest: &str| rest.split_whitespace().next()?.parse::<u64>().ok();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                let mut ids = rest.split_whitespace();
                status.user = ids.next().and_then(|id| id.parse().ok());
                status.effective_user = ids.next().and_then(|id| id.parse().ok());
            } else if let Some(rest) = line.strip_prefix("Threads:") {
                status.threads = first(rest).map(|threads| threads as u32);
            } else if let Some(rest) = line.strip_prefix("VmHWM:") {
                // `VmHWM:    2412 kB`
                status.peak = first(rest).map(|kib| kib.saturating_mul(1024));
            }
            if status.user.is_some() && status.threads.is_some() && status.peak.is_some() {
                break;
            }
        }
        status
    }
}

/// Bytes a process had read from and written to storage, from its `io`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn io_bytes(text: &str) -> Option<(u64, u64)> {
    let bytes = |key: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(key))?;
        line.trim().parse::<u64>().ok()
    };
    Some((bytes("read_bytes:")?, bytes("write_bytes:")?))
}

/// The machine's `/proc/stat`: ticks all its cores went through together, how
/// many cores there are, and when it booted in seconds after the epoch.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn machine(text: &str) -> Option<(u64, usize, u64)> {
    let mut lines = text.lines();
    let all = lines.next()?.strip_prefix("cpu ")?;
    // The first eight; guests are within user time already.
    let times = all.split_whitespace().take(8);
    let ticks = times.filter_map(|time| time.parse::<u64>().ok()).sum();
    let mut cores = 0;
    let mut booted = 0;
    for line in lines {
        if let Some(seconds) = line.strip_prefix("btime ") {
            booted = seconds.trim().parse().unwrap_or(0);
        } else if line.strip_prefix("cpu").is_some() {
            cores += 1;
        }
    }
    Some((ticks, cores, booted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interfaces_tell_bytes_received_and_sent() {
        let text = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000 10 0 0 0 0 0 0 1000 10 0 0 0 0 0 0
  lan0:12345 67 0 0 0 0 0 8 54321 76 0 0 0 0 0 0
";
        let found: Vec<_> = text.lines().filter_map(interface).collect();
        assert_eq!(found, [("lo", (1000, 1000)), ("lan0", (12345, 54321))]);
    }

    const STAT: &[u8] = b"42 (a (b) c) S 7 42 42 0 -1 4194560 100 0 0 0 30 12 0 0 20 0 3 0 5000 \
        8192000 250 18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 0 17 3 0 0 0 0 0\n";

    #[test]
    fn stat_tells_a_process_whatever_its_name_holds() {
        let stat = Stat::read(42, STAT).unwrap();
        assert_eq!(stat.name, "a (b) c");
        assert_eq!((stat.state, stat.parent, stat.threads), ('S', 7, 3));
        assert_eq!((stat.time, stat.started), (42, 5000));
        assert_eq!((stat.virtual_bytes, stat.pages), (8_192_000, 250));
        assert!(!stat.of_the_kernel());
        // Another process's, or half of one.
        assert_eq!(Stat::read(43, STAT), None);
        assert_eq!(Stat::read(42, &STAT[..40]), None);
    }

    #[test]
    fn stat_tells_the_kernel_s_threads() {
        let text = String::from_utf8_lossy(STAT).replace(" 4194560 ", " 2129984 ");
        assert!(Stat::read(42, text.as_bytes()).unwrap().of_the_kernel());
    }

    #[test]
    fn status_tells_user_threads_and_peak() {
        let text = "\
Name:\tsyswatch
Umask:\t0002
State:\tS (sleeping)
Uid:\t1000\t1001\t1001\t1001
VmPeak:\t  920000 kB
VmHWM:\t    2412 kB
VmRSS:\t    2400 kB
Threads:\t17
";
        let status = Status::read(text);
        assert_eq!(status.user, Some(1000));
        assert_eq!(status.effective_user, Some(1001));
        assert_eq!(status.threads, Some(17));
        assert_eq!(status.peak, Some(2412 * 1024));
    }

    #[test]
    fn status_without_them_tells_nothing() {
        assert_eq!(Status::read("Name:\tx\n"), Status::default());
        // The kernel's threads and what has ended hold no memory.
        let ended = Status::read("Name:\tx\nUid:\t0\t0\t0\t0\nThreads:\t1\n");
        assert_eq!(
            (ended.user, ended.threads, ended.peak),
            (Some(0), Some(1), None)
        );
    }

    #[test]
    fn io_tells_bytes_read_and_written() {
        let text = "rchar: 5\nwchar: 6\nsyscr: 1\nsyscw: 2\nread_bytes: 4096\nwrite_bytes: 8192\n\
            cancelled_write_bytes: 0\n";
        assert_eq!(io_bytes(text), Some((4096, 8192)));
        assert_eq!(io_bytes("rchar: 5\n"), None);
    }

    #[test]
    fn the_machine_tells_ticks_cores_and_boot() {
        let text = "\
cpu  100 10 50 800 20 5 5 10 7 7
cpu0 50 5 25 400 10 3 2 5 4 4
cpu1 50 5 25 400 10 2 3 5 3 3
intr 12345 0 0
ctxt 99
btime 1700000000
processes 5
";
        assert_eq!(machine(text), Some((1000, 2, 1_700_000_000)));
        assert_eq!(machine("intr 1\n"), None);
    }
}
