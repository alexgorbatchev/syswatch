//! Ways to read every process once, and what each costs.
use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::FileExt;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

fn used() -> f64 {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_THREAD, &mut usage) };
    let ms = |t: libc::timeval| t.tv_sec as f64 * 1e3 + t.tv_usec as f64 / 1e3;
    ms(usage.ru_utime) + ms(usage.ru_stime)
}

fn timed(name: &str, mut one: impl FnMut()) {
    let rounds = 20;
    one();
    let before = used();
    for _ in 0..rounds {
        one();
    }
    println!(
        "{name:<58} {:>7.2} ms a pass",
        (used() - before) / rounds as f64
    );
}

fn kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_disk_usage()
        .with_user(UpdateKind::OnlyIfNotSet)
        .with_cmd(UpdateKind::OnlyIfNotSet)
        .with_exe(UpdateKind::Always)
        .with_cwd(UpdateKind::Always)
        .without_tasks()
}

fn pids() -> Vec<u32> {
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect()
}

/// What the app reads itself beside sysinfo.
fn extras(pid: u32) {
    let _ = std::fs::read_to_string(format!("/proc/{pid}/status"));
    let _ = std::fs::read_to_string(format!("/proc/{pid}/cgroup"));
}

fn main() {
    let mut all = System::new();
    all.refresh_processes_specifics(ProcessesToUpdate::All, true, kind());
    let user: Vec<Pid> = all
        .processes()
        .iter()
        .filter(|(_, process)| process.thread_kind().is_none())
        .map(|(pid, _)| *pid)
        .collect();
    println!(
        "{} listed, {} of them programs",
        all.processes().len(),
        user.len()
    );

    timed("sysinfo, all, with status and cgroup (as before)", || {
        all.refresh_processes_specifics(ProcessesToUpdate::All, true, kind());
        for (pid, process) in all.processes() {
            if process.thread_kind().is_none() {
                extras(pid.as_u32());
            }
        }
    });

    let mut some = System::new();
    some.refresh_processes_specifics(ProcessesToUpdate::All, true, kind());
    timed("sysinfo, programs only, with status and cgroup", || {
        // Who is new has to be found first.
        let _ = pids();
        some.refresh_processes_specifics(ProcessesToUpdate::Some(&user), true, kind());
        for pid in &user {
            extras(pid.as_u32());
        }
    });

    let kept: Vec<procfs::process::Process> = procfs::process::all_processes()
        .unwrap()
        .flatten()
        .collect();
    timed("procfs crate, kept processes", || {
        let _ = pids();
        for process in &kept {
            let Ok(stat) = process.stat() else { continue };
            if stat.flags & 0x0020_0000 != 0 {
                continue;
            }
            let _ = process.status();
            let _ = process.io();
            let _ = process.cgroups();
            let _ = process.exe();
            let _ = process.cwd();
        }
    });

    timed("procfs crate, processes listed each time", || {
        for process in procfs::process::all_processes().unwrap().flatten() {
            let Ok(stat) = process.stat() else { continue };
            if stat.flags & 0x0020_0000 != 0 {
                continue;
            }
            let _ = process.status();
            let _ = process.io();
            let _ = process.cgroups();
            let _ = process.exe();
            let _ = process.cwd();
        }
    });

    let mut files: HashMap<u32, Vec<Option<File>>> = HashMap::new();
    let mut kernel: HashMap<u32, bool> = HashMap::new();
    let mut buffer = vec![0u8; 16 << 10];
    for pid in pids() {
        let open = |name: &str| File::open(format!("/proc/{pid}/{name}")).ok();
        let Some(stat) = open("stat") else { continue };
        let read = stat.read_at(&mut buffer, 0).unwrap_or(0);
        let text = String::from_utf8_lossy(&buffer[..read]);
        let flags: u64 = text[text.rfind(')').map_or(0, |at| at + 2)..]
            .split(' ')
            .nth(6)
            .and_then(|flags| flags.parse().ok())
            .unwrap_or(0);
        let is_kernel = flags & 0x0020_0000 != 0;
        kernel.insert(pid, is_kernel);
        let rest = match is_kernel {
            true => vec![Some(stat)],
            false => vec![Some(stat), open("status"), open("io"), open("cgroup")],
        };
        files.insert(pid, rest);
    }
    timed("kept descriptors, one read each", || {
        for pid in pids() {
            let Some(files) = files.get(&pid) else {
                continue;
            };
            for file in files.iter().flatten() {
                let _ = file.read_at(&mut buffer, 0);
            }
            if !kernel[&pid] {
                let _ = std::fs::read_link(format!("/proc/{pid}/exe"));
                let _ = std::fs::read_link(format!("/proc/{pid}/cwd"));
            }
        }
    });

    timed("opened each time, one read each", || {
        for pid in pids() {
            let read = |name: &str, buffer: &mut [u8]| {
                File::open(format!("/proc/{pid}/{name}"))
                    .and_then(|file| file.read_at(buffer, 0))
                    .ok()
            };
            read("stat", &mut buffer);
            if !kernel.get(&pid).copied().unwrap_or(true) {
                read("status", &mut buffer);
                read("io", &mut buffer);
                read("cgroup", &mut buffer);
                let _ = std::fs::read_link(format!("/proc/{pid}/exe"));
                let _ = std::fs::read_link(format!("/proc/{pid}/cwd"));
            }
        }
    });
}
