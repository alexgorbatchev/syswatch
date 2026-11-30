//! What each part of a sample without processes costs.
use sysinfo::{CpuRefreshKind, DiskRefreshKind, Disks, Networks, System};

fn used() -> f64 {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_THREAD, &mut usage) };
    let ms = |t: libc::timeval| t.tv_sec as f64 * 1e3 + t.tv_usec as f64 / 1e3;
    ms(usage.ru_utime) + ms(usage.ru_stime)
}

fn timed(name: &str, mut one: impl FnMut()) {
    let rounds = 200;
    let before = used();
    for _ in 0..rounds {
        one();
    }
    println!("{name:<44} {:>7.3} ms", (used() - before) / rounds as f64);
}

fn main() {
    let mut sys = System::new();
    sys.refresh_cpu_all();
    timed("cpu: refresh_cpu_all", || sys.refresh_cpu_all());
    timed("cpu: refresh_cpu_usage", || sys.refresh_cpu_usage());
    timed("cpu: specifics usage only", || {
        sys.refresh_cpu_specifics(CpuRefreshKind::nothing().with_cpu_usage())
    });
    timed("memory: refresh_memory", || sys.refresh_memory());
    let mut disks = Disks::new_with_refreshed_list();
    timed("disks: refresh(true)", || disks.refresh(true));
    timed("disks: refresh(false)", || disks.refresh(false));
    timed("disks: specifics(true, storage)", || {
        disks.refresh_specifics(true, DiskRefreshKind::nothing().with_storage())
    });
    timed("disks: specifics(false, storage)", || {
        disks.refresh_specifics(false, DiskRefreshKind::nothing().with_storage())
    });
    let mut nets = Networks::new_with_refreshed_list();
    timed("networks: sysinfo refresh(true)", || nets.refresh(true));
    timed("networks: netwatch interface stats", || {
        let _ = netwatch_sdk::platform::collect_interface_stats();
    });
    timed("networks: /proc/net/dev", || {
        let _ = std::fs::read_to_string("/proc/net/dev");
    });
    let names: Vec<String> = std::fs::read_dir("/sys/class/net")
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    timed("networks: operstate of each", || {
        for name in &names {
            let _ = std::fs::read_to_string(format!("/sys/class/net/{name}/operstate"));
        }
    });
    timed("networks: read_dir /sys/class/net", || {
        let _ = std::fs::read_dir("/sys/class/net").unwrap().count();
    });
    timed("disk io: netwatch /proc/diskstats", || {
        let _ = netwatch_sdk::collectors::disk::collect_disk_io();
    });
    timed("pressure: three files", || {
        for res in ["cpu", "memory", "io"] {
            let _ = std::fs::read_to_string(format!("/proc/pressure/{res}"));
        }
    });
    timed("load average", || {
        let _ = System::load_average();
    });
    timed("uptime", || {
        let _ = System::uptime();
    });
}
