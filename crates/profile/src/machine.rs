//! A made-up machine, which is the same each time.

use std::time::{Duration, SystemTime};

use syswatch_core::collect::{DiskUsageTick, InterfaceTick, ProcTick, ProjectIdentity, Snapshot};

const GIB: u64 = 1 << 30;

/// Processes of one repository: an editor, its helpers and a shell.
const IN_A_REPOSITORY: u32 = 10;

/// Samples from one look at the processes to the next.
pub const SCAN: u64 = 3;

/// The machine `second`s after it was first looked at, with this many processes.
pub fn at(second: u64, processes: u32, name: &str) -> Snapshot {
    let mut snap = Snapshot {
        t: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + second),
        ..Snapshot::default()
    };
    // Different each second, and the same again in another run.
    let wave = |at: u64| ((second * 37 + at * 101) % 97) as f32;
    // Processes are looked at more rarely.
    let look = |at: u64| ((second / SCAN * 37 + at * 101) % 97) as f32;
    snap.host.hostname = name.into();
    snap.host.home = Some("/home/me".into());
    snap.host.cpu_cores = 16;
    snap.cpu.usage_pct = wave(1);
    snap.cpu.per_core = (0..16).map(wave).collect();
    snap.mem.total_bytes = 64 * GIB;
    snap.mem.used_bytes = 20 * GIB + (wave(2) as u64) * (GIB >> 4);
    snap.net = (0..4)
        .map(|at| InterfaceTick {
            name: format!("lan{at}"),
            is_up: true,
            rx_rate: f64::from(wave(at)) * 1e5,
            tx_rate: f64::from(wave(at + 9)) * 1e4,
            ..InterfaceTick::default()
        })
        .collect();
    snap.disk_io.read_rate = f64::from(wave(3)) * 1e6;
    snap.disk_io.write_rate = f64::from(wave(4)) * 1e6;
    snap.disks = (0..8)
        .map(|at| DiskUsageTick {
            mount_point: format!("/mnt/storage/volume{at}"),
            device: format!("nvme{at}"),
            total_bytes: 100 * GIB,
            used_bytes: 70 * GIB,
            usage_pct: 70.,
            ..DiskUsageTick::default()
        })
        .collect();
    snap.procs = (0..processes)
        .map(|at| process(at, look(u64::from(at))))
        .collect();
    // Between two looks at them one ends and another starts, as on any machine.
    if let Some(short) = snap.procs.last_mut() {
        short.pid = 1_000_000 + (second / SCAN) as u32;
    }
    snap
}

fn process(at: u32, busy: f32) -> ProcTick {
    let repository = at / IN_A_REPOSITORY;
    let first = 100 + repository * IN_A_REPOSITORY;
    let pid = 100 + at;
    let (name, ppid) = match at % IN_A_REPOSITORY {
        0 => ("editor", 1),
        1 => ("shell", 1),
        2..=5 => ("helper", first),
        _ => ("language-server", first + 2),
    };
    let checkout = format!("/home/me/work/repository{repository}");
    ProcTick {
        pid,
        ppid,
        user: "me".into(),
        name: name.into(),
        cmd: format!("/usr/bin/{name} --workspace {checkout}"),
        exe: Some(format!("/usr/bin/{name}")),
        cwd: Some(checkout.clone()),
        // Some work in plain folders.
        project: (repository % 3 != 2).then(|| ProjectIdentity {
            host: "github.com".into(),
            repo: format!("owner/repository{repository}"),
            checkout,
        }),
        // Most are idle.
        cpu_pct: if at.is_multiple_of(11) { busy } else { 0. },
        mem_rss: u64::from(at % 50 + 1) << 22,
        threads: Some(4),
        state: 'S',
        start_time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000)),
        ..ProcTick::default()
    }
}

#[cfg(test)]
mod tests {
    use syswatch_core::procs::ProcessTable;

    use super::*;

    #[test]
    fn it_is_the_same_each_time_and_changes_each_second() {
        let pictured = |second| format!("{:?}", at(second, 40, "box"));
        assert_eq!(pictured(3), pictured(3));
        assert_ne!(
            at(3, 40, "box").cpu.usage_pct,
            at(4, 40, "box").cpu.usage_pct
        );
        assert_ne!(at(3, 40, "box").t, at(4, 40, "box").t);
    }

    #[test]
    fn a_process_is_replaced_between_two_looks_at_them() {
        let pids = |second| {
            let procs = at(second, 40, "box").procs;
            procs.iter().map(|process| process.pid).collect::<Vec<_>>()
        };
        assert_eq!(pids(3), pids(5));
        assert_ne!(pids(5), pids(6));
        assert_eq!(pids(5)[..39], pids(6)[..39]);
    }

    #[test]
    fn its_processes_make_a_tree() {
        let snap = at(0, 60, "box");
        assert_eq!(snap.procs.len(), 60);
        let table = ProcessTable::expanded(&snap);
        assert!(table.rows.len() > 60, "{}", table.rows.len());
        let depths = table.rows.iter().map(|row| row.depth);
        assert!(depths.max() >= Some(3));
    }
}
