//! What one sample costs, by kind of tick.
use std::time::{Duration, Instant};

use syswatch_core::collect::{Collector, Probes};

fn used() -> (f64, f64) {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_THREAD, &mut usage) };
    let secs = |t: libc::timeval| t.tv_sec as f64 * 1e3 + t.tv_usec as f64 / 1e3;
    (secs(usage.ru_utime), secs(usage.ru_stime))
}

fn main() {
    let mut collector = Collector::new(1000, Probes::APP);
    let mut now = Instant::now();
    let mut stale = (0., 0., 0);
    let mut fresh = (0., 0., 0);
    for tick in 0..30 {
        now += Duration::from_secs(1);
        let before = used();
        let snap = collector.sample_at(now);
        let after = used();
        let (user, system) = (after.0 - before.0, after.1 - before.1);
        let into = if tick % 3 == 0 {
            &mut stale
        } else {
            &mut fresh
        };
        into.0 += user;
        into.1 += system;
        into.2 += 1;
        if tick == 0 {
            println!("{} processes", snap.procs.len());
        }
    }
    let per = |of: (f64, f64, i32)| (of.0 / of.2 as f64, of.1 / of.2 as f64);
    let (stale, fresh) = (per(stale), per(fresh));
    println!(
        "process tick: user {:.2} ms system {:.2} ms; other tick: user {:.2} ms system {:.2} ms",
        stale.0, stale.1, fresh.0, fresh.1
    );
    let cycle = stale.0 + stale.1 + 2. * (fresh.0 + fresh.1);
    println!(
        "a 3 s cycle: {:.2} ms = {:.2}% of one core",
        cycle,
        cycle / 30.
    );
}
