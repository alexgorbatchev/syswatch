//! CPU time and allocations of the thread that does the work.
//!
//! CPU time does not pass while other programs run instead, and of several runs
//! the least disturbed one counts, so a busy computer measures much the same.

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

/// The least of what `runs` of `work` took.
pub fn least(runs: usize, mut work: impl FnMut()) -> Cost {
    let costs = (0..runs).map(|_| cost(&mut work));
    costs
        .reduce(|least, one| Cost {
            time: least.time.min(one.time),
            allocations: least.allocations.min(one.allocations),
        })
        .expect("at least one run")
}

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
            Self::System => Duration::from_micros(2_900),
            Self::Memory => Duration::from_micros(1_120),
        }
    }

    fn run(self) {
        match self {
            Self::System => {
                for _ in 0..400 {
                    let own = if cfg!(target_os = "linux") {
                        "/proc/self/stat"
                    } else {
                        "/etc/hosts"
                    };
                    black_box(std::fs::read(own).is_ok());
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

    /// How many times as long as on that computer this one takes.
    pub fn slowness(self) -> f64 {
        let took = least(100, || self.run()).time;
        took.as_secs_f64() / self.known().as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn the_least_disturbed_run_counts() {
        let mut run = 0;
        let cost = least(3, || {
            run += 1;
            if run != 2 {
                black_box(vec![String::from("more"); 10]);
            }
        });
        assert_eq!((run, cost.allocations), (3, 0));
    }

    #[test]
    fn a_computer_has_a_speed() {
        for reference in [Reference::System, Reference::Memory] {
            let slowness = reference.slowness();
            assert!(slowness > 0.05 && slowness < 1_000., "{slowness}");
        }
    }
}
