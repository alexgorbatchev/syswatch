//! CPU time and allocations of the thread that does the work.
//!
//! CPU time does not pass while other programs run instead. They still take caches and
//! share cores, so work is compared to other work done right before and after it, and of
//! several runs the one in the middle counts.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
use std::hint::black_box;
use std::time::Duration;

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

/// The system's allocator, which counts what each thread asks of it.
pub struct Counting;

fn count() {
    // A thread that is ending has no count left.
    let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
}

// SAFETY: every call goes on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(pointer, layout, size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

/// What some work took.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cost {
    pub time: Duration,
    pub allocations: u64,
}

/// CPU time this thread used so far.
fn thread_time() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` outlives the call.
    let read = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    assert_eq!(read, 0, "this system has no thread clock");
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// What `work` takes of this thread.
pub fn cost(work: impl FnOnce()) -> Cost {
    let allocations = ALLOCATIONS.get();
    let time = thread_time();
    work();
    Cost {
        time: thread_time() - time,
        allocations: ALLOCATIONS.get() - allocations,
    }
}

/// CPU time of this process's children and theirs, those that ended and those that run.
#[derive(Debug, Clone, Default, PartialEq)]
struct Children {
    /// Of those that ended and were waited for.
    ended: Duration,
    /// Of each that runs, by its PID and start.
    running: HashMap<(u32, u64), Duration>,
}

impl Children {
    fn now(system: &mut sysinfo::System) -> Self {
        Self {
            ended: ended_children_time(),
            running: running_children(system),
        }
    }

    /// What children took since `before`. One that ran then and ended since counts in
    /// `ended` with all its time, of which what it took before is taken away again.
    fn since(&self, before: &Self) -> Duration {
        let ran = self.running.iter().map(|(child, time)| {
            time.saturating_sub(before.running.get(child).copied().unwrap_or_default())
        });
        let gone = before
            .running
            .iter()
            .filter(|(child, _)| !self.running.contains_key(child))
            .map(|(_, time)| *time);
        (self.ended.saturating_sub(before.ended) + ran.sum::<Duration>()).saturating_sub(gone.sum())
    }
}

/// CPU time of children that ended and were waited for, and of theirs.
fn ended_children_time() -> Duration {
    // SAFETY: an all-zero `rusage` is valid, and `usage` outlives the call.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let read = unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, &mut usage) };
    assert_eq!(read, 0, "this system tells nothing of children");
    let time = |at: libc::timeval| Duration::new(at.tv_sec as u64, at.tv_usec as u32 * 1_000);
    time(usage.ru_utime) + time(usage.ru_stime)
}

/// CPU time of every process this one started, and they started, that still runs.
fn running_children(system: &mut sysinfo::System) -> HashMap<(u32, u64), Duration> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};

    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cpu().without_tasks(),
    );
    let processes = system.processes();
    let mut parents = vec![sysinfo::Pid::from_u32(std::process::id())];
    let mut running = HashMap::new();
    while let Some(parent) = parents.pop() {
        for (pid, process) in processes {
            if process.parent() == Some(parent) && process.thread_kind().is_none() {
                let time = Duration::from_millis(process.accumulated_cpu_time());
                running.insert((pid.as_u32(), process.start_time()), time);
                parents.push(*pid);
            }
        }
    }
    running
}

/// CPU time this process's children take while `work` runs, in other processes than
/// this one.
pub fn children_cost(work: impl FnOnce()) -> Cost {
    let mut system = sysinfo::System::new();
    let before = Children::now(&mut system);
    work();
    Cost {
        time: Children::now(&mut system).since(&before),
        allocations: 0,
    }
}

/// How often work to compare to is done before other work, and after it.
const BESIDE: u32 = 8;

/// A file to read, and the microseconds it took to read 400 times. Not one of this
/// process, which take the longer the more threads it has.
const SMALL_FILE: &str = if cfg!(target_os = "linux") {
    "/proc/1/stat"
} else {
    "/etc/hosts"
};
const READS: u64 = if cfg!(target_os = "linux") {
    2_600
} else {
    2_900
};

/// Work to compare others to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    /// Reading small files, as sampling does.
    System,
    /// Handling text and tables in memory, as drawing does.
    Memory,
}

impl Reference {
    /// What it took on the computer budgets were set on.
    fn known(self) -> Duration {
        match self {
            Self::System => Duration::from_micros(READS),
            Self::Memory => Duration::from_micros(1_120),
        }
    }

    fn run(self) {
        match self {
            Self::System => {
                for _ in 0..400 {
                    black_box(std::fs::read(SMALL_FILE).is_ok());
                }
            }
            Self::Memory => {
                let mut names: Vec<String> = (0..8_000_u64)
                    .map(|at| format!("name {}", at.wrapping_mul(2_654_435_761) % 100_000))
                    .collect();
                names.sort_unstable();
                let mut seen: HashMap<&str, usize> = HashMap::new();
                for name in &names {
                    *seen.entry(name).or_default() += 1;
                }
                black_box(seen.len());
            }
        }
    }

    /// How many times as long as on that computer it takes now.
    fn slowness(self) -> f64 {
        let took = cost(|| (0..BESIDE).for_each(|_| self.run())).time;
        took.as_secs_f64() / f64::from(BESIDE) / self.known().as_secs_f64()
    }

    /// What `runs` of some work like this would take there, and how many times as long
    /// they took.
    pub fn compare(self, runs: usize, mut run: impl FnMut() -> Cost) -> (Cost, f64) {
        let mut costs: Vec<(Duration, f64, u64)> = (0..runs.max(1))
            .map(|_| {
                let before = self.slowness();
                let cost = run();
                let slowness = (before + self.slowness()) / 2.;
                (cost.time.div_f64(slowness), slowness, cost.allocations)
            })
            .collect();
        let allocations = costs.iter().map(|one| one.2).min().unwrap_or_default();
        costs.sort_by_key(|one| one.0);
        let (time, slowness, _) = costs[costs.len() / 2];
        (Cost { time, allocations }, slowness)
    }
}

/// Held by tests that start programs or measure them: all of this process are counted, so
/// those of a test beside it would be too.
#[cfg(test)]
pub(crate) static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::sync::PoisonError;

    use super::*;

    #[test]
    fn work_is_counted_and_waiting_is_not() {
        let busy = cost(|| Reference::Memory.run());
        assert!(busy.time > Duration::from_micros(100));
        assert!(busy.allocations >= 8_000, "{}", busy.allocations);
        let waiting = cost(|| std::thread::sleep(Duration::from_millis(60)));
        assert!(waiting.time < Duration::from_millis(30));
        assert_eq!(waiting.allocations, 0);
    }

    #[test]
    fn other_ways_to_allocate_count_too() {
        let mut grown = vec![0_u8; 8];
        let counted = cost(|| {
            grown.reserve_exact(4096);
            black_box(vec![0_u64; 100]);
        });
        assert_eq!(counted.allocations, 2);
    }

    #[test]
    fn other_threads_do_not_count() {
        let counted = cost(|| {
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    for _ in 0..2_000 {
                        black_box(String::from("another's"));
                    }
                });
            });
        });
        assert!(counted.allocations < 1_000, "{}", counted.allocations);
    }

    /// Takes a shell more than 50 ms.
    const WORK: &str = "i=0; while [ $i -lt 300000 ]; do i=$((i+1)); done";

    /// A program this test started, ended when the test ends however it ends.
    struct Started(std::process::Child);

    impl Started {
        /// One that goes on after [`WORK`], which it is through with when this returns,
        /// however little of a busy computer it gets.
        fn busy() -> Self {
            let mut started = Self::shell(&format!("{WORK}; echo; while :; do :; done"));
            let told = started.0.stdout.as_mut().unwrap();
            told.read_exact(&mut [0]).unwrap();
            started
        }

        fn shell(script: &str) -> Self {
            let child = std::process::Command::new("sh")
                .args(["-c", script])
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            Self(child)
        }
    }

    impl Drop for Started {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn children_count_once_each_however_long_they_ran() {
        let child = |pid, millis| ((pid, 7), Duration::from_millis(millis));
        let before = Children {
            ended: Duration::from_millis(100),
            running: [child(1, 40), child(2, 30), child(3, 5)].into(),
        };
        // 1 ran on 10 ms; 2 ended after 20 more and was waited for; 4 started and took 8;
        // 3 is another process now, under the same PID.
        let after = Children {
            ended: Duration::from_millis(150),
            running: [child(1, 50), ((3, 9), Duration::from_millis(1))].into(),
        };
        assert_eq!(after.since(&before), Duration::from_millis(10 + 20 + 1 - 5));
        assert_eq!(before.since(&before), Duration::ZERO);
    }

    #[test]
    fn programs_this_one_starts_count_while_they_run_and_after_they_end() {
        let _alone = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut busy = None;
        let running = children_cost(|| busy = Some(Started::busy()));
        assert!(running.time > Duration::from_millis(50), "{running:?}");
        let ended = children_cost(|| drop(busy.take()));
        // It may run on for a while on a busy computer, but what it took before is not
        // told again.
        assert!(ended.time < running.time, "{ended:?} after {running:?}");
        let finished = children_cost(|| {
            let mut child = Started::shell(WORK);
            let _ = child.0.wait();
        });
        assert!(finished.time > Duration::from_millis(50), "{finished:?}");
        let mut waiting = None;
        let idle = children_cost(|| {
            waiting = Some(Started::shell("exec sleep 30"));
            std::thread::sleep(Duration::from_millis(500));
        });
        drop(waiting);
        assert!(idle.time < Duration::from_millis(100), "{idle:?}");
        assert_eq!(idle.allocations, 0);
    }

    #[test]
    fn the_run_in_the_middle_counts_and_the_fewest_allocations() {
        let mut run = 0;
        let (cost, slowness) = Reference::Memory.compare(3, || {
            run += 1;
            Cost {
                time: Duration::from_secs([1, 900, 30][run - 1]),
                allocations: [9, 7, 8][run - 1],
            }
        });
        assert_eq!((run, cost.allocations), (3, 7));
        let took = cost.time.as_secs_f64() * slowness;
        assert!((took - 30.).abs() < 0.01, "{took}");
    }

    #[test]
    fn a_slow_moment_is_no_excuse_and_no_offence() {
        // Work that is the reference itself takes what it is known to.
        for reference in [Reference::System, Reference::Memory] {
            let (cost, _) = reference.compare(5, || cost(|| reference.run()));
            let share = cost.time.as_secs_f64() / reference.known().as_secs_f64();
            assert!((0.4..2.5).contains(&share), "{share}");
        }
    }

    #[test]
    fn a_computer_has_a_speed() {
        for reference in [Reference::System, Reference::Memory] {
            let slowness = reference.slowness();
            assert!(slowness > 0.05 && slowness < 1_000., "{slowness}");
        }
    }
}
