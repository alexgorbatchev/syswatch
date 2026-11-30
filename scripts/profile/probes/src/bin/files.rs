//! What reading each file of every process costs.
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::FileExt;

fn used() -> f64 {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_THREAD, &mut usage) };
    let ms = |t: libc::timeval| t.tv_sec as f64 * 1e3 + t.tv_usec as f64 / 1e3;
    ms(usage.ru_utime) + ms(usage.ru_stime)
}

fn timed(name: &str, pids: &[u32], rounds: usize, mut one: impl FnMut(u32)) {
    let before = used();
    for _ in 0..rounds {
        for pid in pids {
            one(*pid);
        }
    }
    let took = (used() - before) / rounds as f64;
    println!(
        "{name:<28} {:>7.2} ms a pass, {:>6.2} us each",
        took,
        took * 1e3 / pids.len() as f64
    );
}

fn main() {
    let mut kernel = Vec::new();
    let mut user = Vec::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        let rest = &stat[stat.rfind(')').unwrap() + 2..];
        let flags: u64 = rest.split(' ').nth(6).unwrap().parse().unwrap();
        if flags & 0x0020_0000 != 0 {
            kernel.push(pid);
        } else {
            user.push(pid);
        }
    }
    println!("{} kernel threads, {} processes", kernel.len(), user.len());
    let rounds = 20;
    for (kind, pids) in [("kernel", &kernel), ("user", &user)] {
        println!("-- {kind}");
        for file in ["stat", "status", "statm", "io", "cmdline", "cgroup"] {
            timed(&format!("read_to_string {file}"), pids, rounds, |pid| {
                let _ = std::fs::read_to_string(format!("/proc/{pid}/{file}"));
            });
            let mut buffer = vec![0u8; 8192];
            timed(&format!("open+read {file}"), pids, rounds, |pid| {
                if let Ok(mut f) = File::open(format!("/proc/{pid}/{file}")) {
                    let _ = f.read(&mut buffer);
                }
            });
            let kept: Vec<Option<File>> = pids
                .iter()
                .map(|pid| File::open(format!("/proc/{pid}/{file}")).ok())
                .collect();
            let mut at = 0;
            timed(&format!("pread kept {file}"), pids, rounds, |_| {
                if let Some(f) = &kept[at % kept.len()] {
                    let _ = f.read_at(&mut buffer, 0);
                }
                at += 1;
            });
        }
        for link in ["exe", "cwd"] {
            timed(&format!("readlink {link}"), pids, rounds, |pid| {
                let _ = std::fs::read_link(format!("/proc/{pid}/{link}"));
            });
        }
    }
    let all: Vec<u32> = vec![0];
    timed("read_dir /proc", &all, rounds, |_| {
        let _ = std::fs::read_dir("/proc").unwrap().flatten().count();
    });
}
