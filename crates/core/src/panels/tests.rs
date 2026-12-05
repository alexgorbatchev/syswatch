use super::*;
use crate::collect::{DiskUsageTick, FanTick, InterfaceTick, ProcTick, ThermalZone};
use std::time::SystemTime;

const GIB: u64 = 1024 * 1024 * 1024;

fn snap(secs: u64) -> Snapshot {
    let mut snap = Snapshot {
        t: SystemTime::UNIX_EPOCH + Duration::from_secs(secs),
        ..Default::default()
    };
    snap.host.hostname = "box".into();
    snap.host.cpu_model = "AMD Ryzen 9".into();
    snap.host.uptime_secs = 3660;
    snap.cpu.usage_pct = 43.7;
    snap.cpu.per_core = vec![25.0, 100.0];
    snap.cpu.load_1 = 1.5;
    snap.mem.total_bytes = 100 * GIB;
    snap.mem.used_bytes = 28 * GIB;
    snap.disk_io.read_rate = 90.0;
    snap.disk_io.write_rate = 1900.0;
    snap.net = vec![
        InterfaceTick {
            name: "lan0".into(),
            is_up: true,
            rx_rate: 10.0,
            tx_rate: 400.0,
            ..Default::default()
        },
        InterfaceTick {
            name: "wifi0".into(),
            is_up: true,
            ..Default::default()
        },
        InterfaceTick {
            name: "down0".into(),
            rx_rate: 1e9,
            ..Default::default()
        },
    ];
    snap
}

fn history(samples: u64) -> History {
    let mut history = History::default();
    for secs in 0..samples {
        history.push(&snap(secs));
    }
    history
}

#[test]
fn cpu_reports_the_machine_and_its_graph_on_a_fixed_axis() {
    let panel = CpuPanel::new(&snap(9), &history(5), 300);
    assert_eq!(panel.subtitle, "AMD Ryzen 9 · 2 threads");
    assert_eq!(panel.hostname, "box");
    assert_eq!(panel.uptime, "01:01");
    assert_eq!(panel.graph.values.len(), 5);
    assert_eq!(panel.graph.ceiling, 100.0);
    assert_eq!(panel.load, [1.5, 0.0, 0.0]);
    assert_eq!(panel.span, Some(Duration::from_secs(60)));
    let mut unknown = snap(0);
    unknown.cpu.per_core.clear();
    let panel = CpuPanel::new(&unknown, &History::default(), 10);
    assert_eq!(panel.subtitle, "AMD Ryzen 9");
    assert_eq!(panel.span, None);
}

#[test]
fn bars_bridge_sampling_jitter_but_keep_real_gaps() {
    let mut history = History::default();
    for (ms, usage_pct) in [(100_950, 40.), (102_050, 62.), (106_050, 72.)] {
        let mut sample = snap(0);
        sample.t += Duration::from_millis(ms);
        sample.cpu.usage_pct = usage_pct;
        history.push(&sample);
    }
    let graph = CpuPanel::new(&snap(0), &history, 600).graph;
    let bars = graph.bars(1. / 60.).unwrap();
    let ages: Vec<_> = bars.bars.iter().map(|bar| bar.age).collect();
    assert_eq!(ages, [6, 5, 4, 0]);
    assert_eq!(bars.bars[0].peak, 40.);
    assert!((bars.bars[1].peak - 51.).abs() < 0.001);
    assert_eq!(bars.bars[2].peak, 62.);
    assert_eq!(bars.latest, 72.);
}

#[test]
fn machine_bars_bridge_two_empty_intervals_but_keep_an_interruption() {
    let mut history = History::default();
    for second in (0..1140).filter(|t| !(600..630).contains(t) && !(810..900).contains(t)) {
        let mut sample = snap(second);
        sample.cpu.usage_pct = if second < 600 { 40. } else { 60. };
        history.push(&sample);
    }
    let graph = CpuPanel::new(&snap(1139), &history, 600).graph;
    let bars = graph.bars(15. / 1139.).unwrap();
    let age = |second: u32| 1139 / 15 - second / 15;
    for second in [600, 615] {
        let bar = bars.bars.iter().find(|bar| bar.age == age(second)).unwrap();
        assert!((40. ..60.).contains(&bar.peak));
    }
    assert!(bars.bars.iter().all(|bar| bar.age != age(855)));
    assert_eq!(bars.latest, 60.);
}

#[test]
fn vitals_take_the_hottest_zone_and_fastest_fan() {
    let zone = |temp_c| ThermalZone {
        name: "cpu".into(),
        temp_c,
    };
    let fan = |rpm| FanTick {
        rpm,
        ..Default::default()
    };
    let power = PowerTick {
        thermal_zones: vec![zone(40.0), zone(f32::NAN), zone(93.0)],
        fans: vec![fan(900), fan(1200)],
        system_power_w: Some(12.5),
        thermal_throttle_pct: Some(80),
        ..Default::default()
    };
    let pressure = PressureTick {
        cpu_some: 1.4,
        ..Default::default()
    };
    let vitals = Vitals::new(&power, Some(&pressure));
    assert_eq!(
        vitals.temperature,
        Some(Temperature {
            celsius: 93.0,
            hot: true
        })
    );
    assert_eq!((vitals.fan_rpm, vitals.power_w), (Some(1200), Some(12.5)));
    assert_eq!(vitals.cpu_pressure, Some(1.4));
    assert_eq!(vitals.throttle, Some(Throttle::Capped(80)));
    assert_eq!(Vitals::new(&PowerTick::default(), None), Vitals::default());
}

#[test]
fn a_full_speed_limit_is_not_throttling() {
    let power = PowerTick {
        thermal_throttle_pct: Some(100),
        ..Default::default()
    };
    assert_eq!(Vitals::new(&power, None).throttle, Some(Throttle::None));
}

#[test]
fn memory_meters_use_their_own_denominators() {
    let mut snap = snap(9);
    let panel = MemPanel::new(&snap, &history(3), 300);
    let shares: Vec<_> = panel.meters.iter().map(|m| m.share).collect();
    assert_eq!(shares, [0.28, 0.72, 0.0]);
    assert_eq!(panel.meters[1].kind, MeterKind::Headroom);
    assert_eq!(panel.span, Some(Duration::from_secs(60)));
    assert_eq!(panel.resident.ceiling, (100 * GIB) as f64);
    assert_eq!(panel.resident.average, (28 * GIB) as f64);

    snap.mem.swap_total_bytes = 4 * GIB;
    snap.mem.swap_used_bytes = GIB;
    let panel = MemPanel::new(&snap, &history(3), 300);
    assert_eq!(panel.meters[2].share, 0.25);
}

#[test]
fn graphs_know_when_their_points_are_and_what_was_read_last() {
    let mut history = history(5);
    for (secs, usage) in [(5, 90.), (6, 10.)] {
        let mut snap = snap(secs);
        snap.cpu.usage_pct = usage;
        history.push(&snap);
    }
    let panel = CpuPanel::new(&snap(9), &history, 300);
    let timing = panel.graph.timing.as_ref().unwrap();
    assert_eq!(timing.slots, (0..7).collect::<Vec<i64>>());
    assert_eq!((timing.step, timing.covers, timing.latest), (1, 60., 10.));
    // Six seconds a bar: the first six hold the 90, which the newest does not.
    let bars = panel.graph.bars(0.1).unwrap();
    assert_eq!(
        bars.bars.iter().map(|bar| bar.peak).collect::<Vec<_>>(),
        [90., 10.]
    );
    assert_eq!(bars.latest, 10.);
    let net = NetPanel::new(&snap(9), &history, 300);
    assert_eq!(
        net.up.timing.as_ref().map(|timing| timing.latest),
        Some(400.)
    );
    assert!(net.down.bars(0.09).is_some());
    assert_eq!(
        CpuPanel::new(&snap(9), &History::default(), 3).graph.timing,
        None
    );
}

#[test]
fn the_network_mirror_shares_one_ceiling_and_names_the_busiest_link() {
    let panel = NetPanel::new(&snap(9), &history(3), 300);
    assert_eq!(panel.interface, "lan0");
    assert_eq!(panel.interfaces_up, 2);
    assert_eq!(panel.up.current, 400.0);
    assert_eq!(panel.down.ceiling, panel.up.ceiling);
    let mut idle = snap(9);
    for (interface, carried) in idle.net.iter_mut().zip([5, 3, 9]) {
        (interface.rx_rate, interface.tx_rate) = (0.0, 0.0);
        interface.rx_bytes = carried;
    }
    let panel = NetPanel::new(&idle, &history(3), 300);
    assert_eq!(panel.interface, "lan0");
    let offline = NetPanel::new(&Snapshot::default(), &History::default(), 10);
    assert_eq!(offline.interface, "no link");
}

#[test]
fn cores_keep_topology_order_and_their_own_history() {
    let panel = CoresPanel::new(&snap(9), &history(4), 300);
    assert_eq!(panel.cores.len(), 2);
    assert_eq!(panel.cores[0].graph.values, [0.5; 4]);
    assert_eq!(panel.cores[1].graph.current, 1.0);
    assert_eq!(panel.span, Some(Duration::from_secs(60)));
    let fresh = CoresPanel::new(&snap(9), &History::default(), 3);
    assert!(fresh.cores[0].graph.values.is_empty());
}

#[test]
fn disk_hides_empty_filesystems_and_names_the_largest_device() {
    let disk = |mount: &str, device: &str, total| DiskUsageTick {
        mount_point: mount.into(),
        device: device.into(),
        total_bytes: total,
        ..Default::default()
    };
    let mut snap = snap(9);
    snap.disks = vec![
        disk("/", "nvme0", 100),
        disk("/proc", "proc", 0),
        disk("/big", "sda", 900),
    ];
    let panel = DiskPanel::new(&snap, &history(3), 300);
    assert_eq!(panel.device, "sda");
    let mounts: Vec<_> = panel.volumes.iter().map(|v| v.mount.as_str()).collect();
    assert_eq!(mounts, ["/", "/big"]);
    assert_eq!(panel.read.ceiling, panel.write.ceiling);
    assert_eq!(panel.write.ceiling, 2048.0);
    assert_eq!(panel.span, Some(Duration::from_secs(60)));
    assert_eq!(
        DiskPanel::new(&Snapshot::default(), &History::default(), 10).device,
        "disk"
    );
}

#[test]
fn an_apfs_container_is_one_volume_and_the_startup_disk_names_the_panel() {
    let disk = |mount: &str, device: &str, store: &str, total| DiskUsageTick {
        mount_point: mount.into(),
        device: device.into(),
        store: store.into(),
        total_bytes: total,
        used_bytes: total / 2,
        ..Default::default()
    };
    // A Mac: the system and data volumes share their container's space, and
    // an external drive is larger than both.
    let mut snap = snap(9);
    snap.disks = vec![
        disk("/System/Volumes/Data", "Macintosh HD - Data", "disk3", 500),
        disk("/", "Macintosh HD", "disk3", 500),
        disk("/Volumes/4TB", "4TB", "", 4000),
        disk("/Volumes/Backup", "Backup", "disk7", 900),
        disk("/Volumes/Backup/Snapshots", "Snapshots", "disk7", 900),
    ];
    let panel = DiskPanel::new(&snap, &history(3), 300);
    assert_eq!(panel.device, "Macintosh HD");
    let mounts: Vec<_> = panel.volumes.iter().map(|v| v.mount.as_str()).collect();
    assert_eq!(mounts, ["/", "/Volumes/4TB", "/Volumes/Backup"]);
    assert_eq!((panel.volumes[0].used, panel.volumes[0].total), (250, 500));
    // Without a container at the root, the largest disk still names it.
    snap.disks.retain(|d| d.mount_point != "/");
    assert_eq!(DiskPanel::new(&snap, &history(3), 300).device, "4TB");
}

#[test]
fn volumes_tell_their_apfs_container() {
    let container = DiskUsageTick::apfs_container;
    assert_eq!(container("/dev/disk3s1s1", "apfs"), "disk3");
    assert_eq!(container("disk12s5", "apfs"), "disk12");
    assert_eq!(container("/dev/disk5s2", "exfat"), "");
    assert_eq!(container("Macintosh HD", "apfs"), "");
    assert_eq!(container("/dev/diskless", "apfs"), "");
}

#[test]
fn a_mount_point_is_one_volume() {
    let disk = |mount: &str, device: &str| DiskUsageTick {
        mount_point: mount.into(),
        device: device.into(),
        total_bytes: 100,
        ..Default::default()
    };
    // An automount and the filesystem it mounted are both reported.
    let mut snap = snap(9);
    snap.disks = vec![
        disk("/", "nvme0"),
        disk("/ssd", "systemd-1"),
        disk("/ssd", "sda2"),
    ];
    let panel = DiskPanel::new(&snap, &history(3), 300);
    let mounts: Vec<_> = panel.volumes.iter().map(|v| v.mount.as_str()).collect();
    assert_eq!(mounts, ["/", "/ssd"]);
}

#[test]
fn rows_are_perceptually_scaled() {
    let mut history = History::default();
    for (second, cpu) in [(0, 0.0), (3, 100.0), (6, 400.0)] {
        let mut snap = snap(second);
        snap.cpu.per_core = vec![0.0; 4];
        snap.mem.total_bytes = 400;
        snap.procs = vec![ProcTick {
            pid: 7,
            name: "qemu".into(),
            cpu_pct: cpu,
            mem_rss: 100,
            ..ProcTick::default()
        }];
        history.push(&snap);
    }
    let row = RowUse::new(&history, &RowKey::Process(7, None), 400);
    // The looks of a quarter of a minute are put together, but the last.
    assert_eq!(row.cpu.values.last(), Some(&1.0));
    assert_eq!(row.memory.values.last(), Some(&0.5));
    assert_eq!(row.cpu.places.last(), Some(&1.0));
    assert_eq!(row.cpu.ceiling, 1.0);
    let none = RowUse::new(&history, &RowKey::Process(8, None), 400);
    assert!(none.cpu.values.iter().all(|value| *value == 0.0));
    // Before the memory is known, nothing is drawn over the edge.
    assert_eq!(
        RowUse::new(&history, &RowKey::Process(7, None), 0)
            .memory
            .peak,
        1.0
    );
}

#[test]
fn row_network_and_disk_share_ceilings_and_stay_empty_when_silent() {
    let empty = History::default();
    let key = RowKey::Process(7, None);
    assert!(RowUse::network(&empty, &key).0.values.is_empty());
    assert!(RowUse::disk(&empty, &key).0.values.is_empty());

    let mut history = History::default();
    for (second, rx, tx, write) in [(0, 4_000.0, 1_000.0, 20_000.0), (15, 8_000.0, 2_000.0, 0.0)] {
        let mut snap = snap(second);
        snap.procs = vec![
            ProcTick {
                pid: 7,
                name: "curl".into(),
                net_rx_rate: Some(rx),
                net_tx_rate: Some(tx),
                io_read_rate: 1_000.0,
                io_write_rate: write,
                ..ProcTick::default()
            },
            ProcTick {
                pid: 8,
                name: "idle".into(),
                ..ProcTick::default()
            },
        ];
        history.push(&snap);
    }
    let (down, up) = RowUse::network(&history, &key);
    assert_eq!(down.ceiling, up.ceiling);
    assert!(down.peak > up.peak && up.peak > 0.0);
    let (read, write) = RowUse::disk(&history, &key);
    assert_eq!(read.ceiling, write.ceiling);
    assert!(write.peak > read.peak && read.peak > 0.0);

    let silent = RowKey::Process(8, None);
    assert!(RowUse::network(&history, &silent).0.values.is_empty());
    assert!(RowUse::disk(&history, &silent).0.values.is_empty());
}

#[test]
fn memory_of_several_machines_is_that_of_each_by_how_long_ago_it_was() {
    let machine = |from: u64, seconds: &[u64], memory: u64| {
        let mut history = History::default();
        for second in seconds {
            let mut snap = snap(from + second);
            snap.procs = vec![ProcTick {
                pid: 7,
                name: "qemu".into(),
                mem_rss: memory + second,
                ..ProcTick::default()
            }];
            history.push(&snap);
        }
        history
    };
    // Each with its own clock.
    let long = machine(0, &[0, 30, 60, 90, 120], 1_000);
    let short = machine(90_000, &[0, 30], 5_000);
    let key = RowKey::Process(7, None);
    let one = [(&long, &key, 10_000)];
    let alone = RowUse::memory_together(&one);
    assert_eq!(alone, RowUse::new(&long, &key, 10_000).memory);
    let both = [(&long, &key, 10_000), (&short, &key, 10_000)];
    let sum = RowUse::memory_together(&both);
    assert_eq!(sum.places, alone.places);
    let share = |bytes: f64| (bytes / 20_000.0).sqrt();
    let expected = [1_000., 1_030., 1_060., 1_090. + 5_000., 1_120. + 5_030.];
    assert_eq!(sum.values.len(), expected.len());
    for (found, bytes) in sum.values.iter().zip(expected) {
        assert!((found - share(bytes)).abs() < 1e-6, "{:?}", sum.values);
    }
    assert!(RowUse::memory_together(&[]).values.is_empty());
}

#[test]
fn a_host_is_its_readings_and_its_fullest_volume() {
    let mut snap = snap(3);
    let volume = |mount: &str, usage| DiskUsageTick {
        mount_point: mount.into(),
        total_bytes: 100,
        used_bytes: usage as u64,
        usage_pct: usage,
        ..Default::default()
    };
    snap.disks = vec![volume("/", 40.), volume("/data", 91.), volume("/old", 60.)];
    let history = history(3);
    let panel = HostPanel::new(&snap, &history, 10);
    assert_eq!(panel.fullest.unwrap().mount, "/data");
    assert_eq!(panel.usage, snap.cpu.usage_pct);
    assert_eq!(panel.used, snap.mem.used_bytes);
    assert_eq!(panel.cpu, CpuPanel::new(&snap, &history, 10).graph);
    assert_eq!(panel.up, NetPanel::new(&snap, &history, 10).up);
    snap.disks.clear();
    assert_eq!(HostPanel::new(&snap, &history, 10).fullest, None);
}

#[test]
fn self_use_matches_the_application_row_and_handles_missing_samples() {
    let mut snap = snap(3);
    snap.host.cpu_cores = 16;
    snap.cpu.per_core = vec![10.0; 16];
    snap.procs = vec![
        ProcTick {
            pid: 41,
            name: "launcher".into(),
            cpu_pct: 100.0,
            mem_rss: GIB,
            ..Default::default()
        },
        ProcTick {
            pid: 42,
            ppid: 41,
            name: "syswatch-gui".into(),
            cpu_pct: 16.0,
            mem_rss: 274 * (1 << 20),
            ..Default::default()
        },
        ProcTick {
            pid: 43,
            ppid: 42,
            name: "nettop".into(),
            cpu_pct: 160.0,
            mem_rss: 8 * (1 << 20),
            ..Default::default()
        },
    ];
    let forest = Forest::new(&snap);
    let shown = SelfUse::of(&snap, &forest, 42).expect("SysWatch application");
    let table = crate::procs::ProcessTable::expanded(&snap);
    let row = table
        .rows
        .iter()
        .find(|row| matches!(&row.key, RowKey::Helper(_, path) if path == &[crate::process_tree::application(&snap.procs[1]).0]))
        .expect("SysWatch helper row");
    assert_eq!(shown.cpu, row.cpu.as_str());
    assert_eq!(shown.memory, row.memory.as_str());
    assert_eq!(shown.cpu, "11%");
    assert_eq!(shown.memory, "282.0 MB");
    assert_eq!(shown.cpu_tone, Tone::Warn);
    assert_eq!(shown.memory_tone, Tone::Muted);
    assert!(shown.tip.contains("CPU 11%"));
    assert_eq!(SelfUse::of(&snap, &forest, 999), None);

    snap.procs[2].cpu_pct = 480.0;
    snap.procs[2].mem_rss = GIB;
    let hot = SelfUse::of(&snap, &forest, 42).unwrap();
    assert_eq!(hot.cpu_tone, Tone::Critical);
    assert_eq!(hot.memory_tone, Tone::Memory);

    snap.procs.pop();
    let forest = Forest::new(&snap);
    let solo = SelfUse::of(&snap, &forest, 42).unwrap();
    assert_eq!(solo.cpu, "1%");
    assert_eq!(solo.cpu_tone, Tone::Muted);
    assert_eq!(solo.memory, "274.0 MB");

    snap.host.cpu_cores = 0;
    snap.cpu.per_core.clear();
    let unknown = SelfUse::of(&snap, &forest, 42).unwrap();
    assert_eq!(unknown.cpu, "n/a");
}
