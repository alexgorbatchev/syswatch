use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::path::Path;
use std::time::{Instant, SystemTime};

use sysinfo::{DiskRefreshKind, Disks, Networks, System, Users};
#[cfg(not(target_os = "linux"))]
use sysinfo::{Pid, ProcessRefreshKind, UpdateKind};

use super::gpu::GpuDiscovery;
#[cfg(target_os = "macos")]
use super::macos_sampler::MacosSampler;
use super::model::*;
use super::power::PowerCollector;
use super::proc_bandwidth::ProcessBandwidthCollector;
use super::proc_gpu::ProcGpuCollector;
use super::proc_memory::ProcMemCollector;
#[cfg(target_os = "linux")]
use super::proc_reader::ProcessReader;
use super::sanitize::scrub_snapshot;
use super::services::ServicesCollector;

/// Optional measurements beyond aggregate CPU, memory, disks, network and the
/// process table. Several spawn helper commands, so each consumer asks only
/// for what it shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Probes {
    /// Names and images for verified Docker container rows.
    pub docker_metadata: bool,
    pub process_network: bool,
    pub process_gpu: bool,
    pub process_memory: bool,
    pub gpu: bool,
    pub power: bool,
    pub services: bool,
}

impl Probes {
    /// The process table alone.
    pub const PROCESSES: Self = Self {
        docker_metadata: true,
        process_network: false,
        process_gpu: false,
        process_memory: false,
        gpu: false,
        power: false,
        services: false,
    };
    /// Everything the app shows.
    pub const APP: Self = Self {
        process_network: true,
        power: true,
        ..Self::PROCESSES
    };
    pub const ALL: Self = Self {
        docker_metadata: true,
        process_network: true,
        process_gpu: true,
        process_memory: true,
        gpu: true,
        power: true,
        services: true,
    };
}

/// Device-level cumulative (read, written) bytes where the platform has them.
#[cfg(target_os = "macos")]
fn device_io() -> Option<(u64, u64)> {
    super::disk_macos::collect_block_io()
}

#[cfg(not(target_os = "macos"))]
fn device_io() -> Option<(u64, u64)> {
    None
}

/// What this computer is called.
pub fn host_name() -> String {
    System::host_name().unwrap_or_else(|| "localhost".into())
}

/// Read how busy the processors are and how much memory is taken. Use alone:
/// nothing shows a core's frequency, which is a file a core.
fn refresh_use(sys: &mut System) {
    sys.refresh_cpu_usage();
    sys.refresh_memory();
}

/// Refresh only fields `collect_procs` reads. Users and commands never change
/// once set; executables and working directories are re-read every scan so
/// exec/chdir update application and project attribution.
#[cfg(not(target_os = "linux"))]
fn refresh_processes(procs: &mut System) {
    procs.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cpu()
            .with_memory()
            .with_disk_usage()
            .with_user(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .with_exe(UpdateKind::Always)
            .with_cwd(UpdateKind::Always)
            // Threads share what is shown of their process.
            .without_tasks(),
    );
}

/// The time other users' processes had used when the baseline was read, which
/// their first CPU readings are measured from.
#[cfg(target_os = "macos")]
fn other_users_baseline(procs: &System) -> super::other_users::OtherUsers {
    let mut ticks: Vec<ProcTick> = procs
        .processes()
        .iter()
        .filter(|(_, p)| p.thread_kind().is_none())
        .map(|(pid, p)| ProcTick {
            pid: pid.as_u32(),
            mem_rss: p.memory(),
            state: status_to_char(p.status()),
            ..ProcTick::default()
        })
        .collect();
    let mut others = super::other_users::OtherUsers::default();
    others.refresh(&mut ticks, Instant::now(), |_| None);
    others
}

/// Collector keeps long-lived sysinfo handles + previous-tick counters so we can
/// compute rates. One instance per process; not Send across threads in the
/// current design (sysinfo handles aren't Sync).
pub struct Collector {
    sys: System,
    /// Process table, kept apart from `sys`: sysinfo divides each process's
    /// CPU time by the machine time since *this instance's* previous CPU
    /// refresh. Sharing `sys` would divide several seconds of process time by
    /// the one tick since aggregate CPU was last read.
    #[cfg(not(target_os = "linux"))]
    procs: System,
    /// Linux's processes, which it tells in files.
    #[cfg(target_os = "linux")]
    reader: ProcessReader,
    #[cfg(target_os = "linux")]
    containers: super::containers::MetadataCache,
    probes: Probes,
    disks: Disks,
    nets: Networks,
    users: Users,
    last_tick: Option<Instant>,
    /// Last time processes were read. That is the most expensive part of a
    /// sample, so it has its own rate, independent of the outer tick. What was
    /// read stays valid between refreshes.
    last_procs_refresh: Option<Instant>,
    last_disk_read: u64,
    last_disk_write: u64,
    last_iface: HashMap<String, (u64, u64)>, // name -> (rx, tx)
    last_proc_io: HashMap<u32, (u64, u64)>,  // pid -> cumulative (read, written) bytes
    /// Base per-process rows from the last actual refresh. Cloned and
    /// re-merged with the per-tick bw/gpu/mem detail on every sample; only
    /// rebuilt when `procs_stale`.
    cached_procs: Vec<ProcTick>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    annotations: super::workloads::local::Annotations,
    cached_workloads: Vec<Workload>,
    projects: super::projects::ProjectResolver,
    gpu: Option<GpuDiscovery>,
    power: Option<PowerCollector>,
    proc_bw: ProcessBandwidthCollector,
    proc_gpu: ProcGpuCollector,
    proc_mem: ProcMemCollector,
    services: ServicesCollector,
    host: HostInfo,
    /// Shared IOReport + SMC sampler. Both `gpu` and `power` consume
    /// the per-tick output (`MacosTick`) so we only do one IOReport
    /// subscription + one SMC connection across the process.
    #[cfg(target_os = "macos")]
    macos: Option<MacosSampler>,
    /// Readings macOS refuses for other users' processes, from the reader or `ps`.
    #[cfg(target_os = "macos")]
    other_users: super::other_users::OtherUsers,
}

impl Collector {
    /// `tick_ms` is the UI sample rate from `SyswatchConfig`. On macOS
    /// it threads through to the IOReport+SMC sampler worker so the
    /// platform sample cadence matches the user's configured rate
    /// (clamped to a 250 ms floor — IOReport sampling has overhead).
    /// Other platforms ignore the value today.
    pub fn new(tick_ms: u64, probes: Probes) -> Self {
        let _ = tick_ms; // suppress unused on non-macos

        let mut sys = System::new();
        sys.refresh_cpu_all();
        sys.refresh_memory();
        // The baseline every process's first CPU reading is measured from.
        #[cfg(not(target_os = "linux"))]
        let procs = {
            let mut procs = System::new();
            refresh_processes(&mut procs);
            procs
        };
        #[cfg(target_os = "macos")]
        let other_users = other_users_baseline(&procs);
        #[cfg(target_os = "linux")]
        let reader = {
            let mut reader = ProcessReader::new();
            reader.scan(|_| {});
            reader
        };
        let disks = Disks::new_with_refreshed_list();
        let nets = Networks::new_with_refreshed_list();
        let users = Users::new_with_refreshed_list();

        let cpu_count = sys.cpus().len() as u32;
        let cpu_model = sys
            .cpus()
            .first()
            .map(|c| c.brand().to_string())
            .unwrap_or_default();
        let host = HostInfo {
            hostname: host_name(),
            os: format!(
                "{} {} {}",
                System::name().unwrap_or_else(|| "unknown".into()),
                System::os_version().unwrap_or_else(|| "".into()),
                std::env::consts::ARCH,
            ),
            uptime_secs: System::uptime(),
            cpu_model,
            cpu_cores: cpu_count,
            home: dirs::home_dir().and_then(|home| home.into_os_string().into_string().ok()),
        };

        Self {
            sys,
            #[cfg(not(target_os = "linux"))]
            procs,
            #[cfg(target_os = "linux")]
            reader,
            #[cfg(target_os = "linux")]
            containers: super::containers::MetadataCache::default(),
            probes,
            disks,
            nets,
            users,
            last_tick: None,
            last_procs_refresh: None,
            last_disk_read: 0,
            last_disk_write: 0,
            last_iface: HashMap::new(),
            last_proc_io: HashMap::new(),
            cached_procs: Vec::new(),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            annotations: super::workloads::local::Annotations::default(),
            cached_workloads: Vec::new(),
            projects: super::projects::ProjectResolver::default(),
            gpu: probes.gpu.then(GpuDiscovery::new),
            power: probes.power.then(PowerCollector::new),
            proc_bw: ProcessBandwidthCollector::new(),
            proc_gpu: ProcGpuCollector::new(),
            proc_mem: ProcMemCollector::new(),
            services: ServicesCollector::new(),
            host,
            #[cfg(target_os = "macos")]
            macos: (probes.gpu || probes.power)
                .then(|| MacosSampler::try_init(tick_ms))
                .flatten(),
            #[cfg(target_os = "macos")]
            other_users,
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        self.sample_at(Instant::now())
    }

    /// Sample as of `now`, which every refresh budget and rate interval in
    /// this pass is measured from.
    pub fn sample_at(&mut self, now: Instant) -> Snapshot {
        let dt_secs = self
            .last_tick
            .map(|t| (now - t).as_secs_f64().max(0.001))
            .unwrap_or(1.0);
        self.last_tick = Some(now);

        // sysinfo refresh: cpu/mem/processes/disks/networks. CPU and
        // memory are cheap and tick every iteration; the process list
        // is heavy and refreshes on its own ~3 s budget so the outer
        // loop can run at sub-second tick rates without paying for a
        // full process scan every frame.
        refresh_use(&mut self.sys);
        // 1.5s -> 3s: halves the amortized cost of the heaviest single
        // stage in the collector (a full /proc scan for cpu/mem/disk_usage
        // over every process) for a staleness bound most `top`-family
        // tools already accept.
        const PROCS_REFRESH: std::time::Duration = std::time::Duration::from_secs(3);
        let prior_refresh = self.last_procs_refresh;
        let procs_stale = prior_refresh
            .map(|t| now.duration_since(t) >= PROCS_REFRESH)
            .unwrap_or(true);
        // What is read of processes is frozen until the next refresh, so rows
        // are rebuilt only then, with rates over the time since the one before:
        // a tick's own interval would overstate them.
        if procs_stale {
            #[cfg(not(target_os = "linux"))]
            refresh_processes(&mut self.procs);
            self.last_procs_refresh = Some(now);
            let refresh_dt = prior_refresh
                .map(|t| now.duration_since(t).as_secs_f64().max(0.001))
                .unwrap_or(dt_secs);
            self.cached_procs = self.collect_procs(refresh_dt);
            #[cfg(target_os = "linux")]
            if self.probes.docker_metadata {
                self.containers.refresh_local(&self.cached_procs);
            }
        }
        // Volumes and their space. What disks read and write is counted for the
        // whole machine below.
        self.disks
            .refresh_specifics(true, DiskRefreshKind::nothing().with_storage());
        // Linux tells every interface in one file, read below.
        #[cfg(not(target_os = "linux"))]
        self.nets.refresh(true);

        let cpu = self.collect_cpu();
        let mem = self.collect_mem();
        let (disks, disk_io) = self.collect_disks(dt_secs);
        let net = self.collect_net(dt_secs);
        let mut procs = self.cached_procs.clone();
        // Per-PID bandwidth — measured via NETLINK_SOCK_DIAG on Linux and
        // streaming nettop on macOS. Cached at REFRESH inside the collector.
        let (bw, net_rates_estimated) = if self.probes.process_network {
            self.proc_bw.sample(&net)
        } else {
            (HashMap::new(), true)
        };
        if !bw.is_empty() {
            for p in procs.iter_mut() {
                if let Some((rx, tx)) = bw.get(&p.pid) {
                    p.net_rx_rate = Some(*rx);
                    p.net_tx_rate = Some(*tx);
                }
            }
        }
        // Per-PID GPU attribution. Linux fdinfo (AMDGPU/Intel) plus
        // optional NVIDIA via nvml; macOS/Windows return empty.
        let pgpu = if self.probes.process_gpu {
            self.proc_gpu.sample()
        } else {
            HashMap::new()
        };
        if !pgpu.is_empty() {
            for p in procs.iter_mut() {
                if let Some(g) = pgpu.get(&p.pid) {
                    p.gpu_pct = g.gpu_pct;
                    p.gpu_mem_bytes = g.gpu_mem_bytes;
                }
            }
        }
        // Per-PID memory detail (smaps_rollup / phys_footprint) for the
        // top procs by RSS. Cached inside the collector on its own
        // refresh budget like proc_bw / proc_gpu.
        let pmem = if self.probes.process_memory {
            self.proc_mem.sample(&procs)
        } else {
            HashMap::new()
        };
        if !pmem.is_empty() {
            for p in procs.iter_mut() {
                if let Some(m) = pmem.get(&p.pid) {
                    p.mem_footprint = m.footprint;
                    p.mem_pss = m.pss;
                    p.mem_private = m.private;
                    p.mem_shared = m.shared;
                    p.mem_swap = m.swap;
                    // Linux fills mem_peak from /proc/PID/status for
                    // every proc; only macOS supplies it here.
                    if m.peak.is_some() {
                        p.mem_peak = m.peak;
                    }
                }
            }
        }
        // Sample IOReport + SMC once per cycle on macOS; both `gpu` and
        // `power` read from the cached MacosTick so we don't duplicate
        // subscriptions or controller queries.
        #[cfg(target_os = "macos")]
        let macos_tick = self.macos.as_mut().and_then(|s| s.tick());
        #[cfg(target_os = "macos")]
        let macos_tick_ref = macos_tick.as_ref();

        // Estimated per-process power: the measured CPU-rail wattage
        // (IOReport) apportioned by each process's share of CPU time.
        // An estimate — rendered with `~` — but anchored to a real
        // measured total. Direct per-process energy is not readable
        // without sudo on either platform (ri_billed_energy only moves
        // at billing boundaries; RAPL is root-only since Platypus).
        #[cfg(target_os = "macos")]
        if let Some(cpu_w) = macos_tick_ref.and_then(|t| t.cpu_power_w) {
            let total_pct: f32 = procs.iter().map(|p| p.cpu_pct.max(0.0)).sum();
            if total_pct > 0.0 {
                for p in procs.iter_mut() {
                    if p.cpu_pct > 0.0 {
                        p.power_w = Some(cpu_w * p.cpu_pct / total_pct);
                    }
                }
            }
        }

        let gpus = match &mut self.gpu {
            #[cfg(target_os = "macos")]
            Some(gpu) => gpu.refresh(macos_tick_ref),
            #[cfg(not(target_os = "macos"))]
            Some(gpu) => gpu.refresh(),
            None => Vec::new(),
        };
        let power = match &mut self.power {
            #[cfg(target_os = "macos")]
            Some(power) => power.sample(macos_tick_ref),
            #[cfg(not(target_os = "macos"))]
            Some(power) => power.sample(),
            None => PowerTick::default(),
        };
        let services = if self.probes.services {
            self.services.sample()
        } else {
            Vec::new()
        };

        let mut host = self.host.clone();
        host.uptime_secs = System::uptime();

        let mut snap = Snapshot {
            t: SystemTime::now(),
            host,
            cpu,
            mem,
            disks,
            disk_io,
            net,
            procs,
            workloads: self.cached_workloads.clone(),
            #[cfg(target_os = "linux")]
            containers: self.containers.entries().clone(),
            #[cfg(not(target_os = "linux"))]
            containers: Default::default(),
            gpus,
            power,
            services,
            net_rates_estimated,
            pressure: collect_pressure(),
        };
        // Single choke point for terminal-escape scrubbing — every string
        // above came from the kernel or another user's process (issue #21).
        scrub_snapshot(&mut snap);
        snap
    }

    fn collect_cpu(&self) -> CpuTick {
        let load = System::load_average();
        let per_core: Vec<f32> = self.sys.cpus().iter().map(|c| c.cpu_usage()).collect();
        let usage_pct = if per_core.is_empty() {
            0.0
        } else {
            per_core.iter().sum::<f32>() / per_core.len() as f32
        };
        CpuTick {
            load_1: load.one as f32,
            load_5: load.five as f32,
            load_15: load.fifteen as f32,
            usage_pct,
            per_core,
        }
    }

    fn collect_mem(&self) -> MemTick {
        let total = self.sys.total_memory();
        let used = self.sys.used_memory();
        let available = self.sys.available_memory();
        // Subtract ZFS ARC from used (it's reclaimable cache, not committed).
        #[cfg(target_os = "linux")]
        let (used, available) = {
            let arc = zfs::read_arc_size();
            zfs::arc_adjust(used, available, total, arc)
        };
        MemTick {
            total_bytes: total,
            used_bytes: used,
            available_bytes: available,
            swap_total_bytes: self.sys.total_swap(),
            swap_used_bytes: self.sys.used_swap(),
            pressure_level: mem_pressure_level(),
        }
    }

    fn collect_disks(&mut self, dt: f64) -> (Vec<DiskUsageTick>, DiskIoTick) {
        let mut out = Vec::new();
        for d in self.disks.iter() {
            let total = d.total_space();
            let avail = d.available_space();
            let used = total.saturating_sub(avail);
            let pct = if total > 0 {
                (used as f32) / (total as f32)
            } else {
                0.0
            };
            let fs_type = d.file_system().to_string_lossy().into_owned();
            // sysinfo names a macOS volume by its label, not by the device
            // that tells its container.
            #[cfg(target_os = "macos")]
            let store = super::disk_macos::mounted_from(d.mount_point())
                .map(|device| DiskUsageTick::apfs_container(&device, &fs_type))
                .unwrap_or_default();
            #[cfg(not(target_os = "macos"))]
            let store = String::new();
            out.push(DiskUsageTick {
                mount_point: d.mount_point().to_string_lossy().into_owned(),
                device: d.name().to_string_lossy().into_owned(),
                fs_type,
                store,
                total_bytes: total,
                used_bytes: used,
                available_bytes: avail,
                usage_pct: pct * 100.0,
                read_only: d.is_read_only(),
            });
        }

        // Aggregate IO sources in preference order: netwatch-sdk's
        // /proc/diskstats reader (Linux), IOKit block-storage stats
        // (macOS — device-level truth incl. kernel/page-cache IO),
        // then summing per-process counters as the last resort.
        let (read_total, write_total) = netwatch_sdk::collectors::disk::collect_disk_io()
            .map(|io| (io.read_bytes, io.write_bytes))
            .or_else(device_io)
            .unwrap_or_else(|| {
                #[cfg(target_os = "linux")]
                return self.reader.io();
                #[cfg(not(target_os = "linux"))]
                {
                    let mut r = 0u64;
                    let mut w = 0u64;
                    for p in self.procs.processes().values() {
                        let io = p.disk_usage();
                        r = r.saturating_add(io.total_read_bytes);
                        w = w.saturating_add(io.total_written_bytes);
                    }
                    (r, w)
                }
            });
        let read_rate = if self.last_disk_read == 0 {
            0.0
        } else {
            (read_total.saturating_sub(self.last_disk_read)) as f64 / dt
        };
        let write_rate = if self.last_disk_write == 0 {
            0.0
        } else {
            (write_total.saturating_sub(self.last_disk_write)) as f64 / dt
        };
        self.last_disk_read = read_total;
        self.last_disk_write = write_total;

        (
            out,
            DiskIoTick {
                read_bytes_total: read_total,
                write_bytes_total: write_total,
                read_rate,
                write_rate,
            },
        )
    }

    /// Net interfaces. Linux tells the bytes of all of them in `/proc/net/dev`,
    /// one read where their files under `/sys` are nine apiece, and whether
    /// each is up in a file of its own.
    ///
    /// macOS deliberately does NOT use netwatch-sdk here: its
    /// `collect_interface_stats()` shells out to `netstat -ibn` plus an
    /// `ifconfig <iface>` per interface on every call — a dozen-plus
    /// `posix_spawn`s per tick, which was the single largest contributor to
    /// syswatch's CPU usage (issue #4). sysinfo already refreshes the same
    /// kernel counters in-process via `getifaddrs` (`self.nets.refresh()`
    /// runs every tick), so on macOS we read those instead and pay nothing
    /// extra. Everywhere else also falls through to the sysinfo path.
    fn collect_net(&mut self, dt: f64) -> Vec<InterfaceTick> {
        #[cfg(target_os = "linux")]
        match std::fs::read_to_string("/proc/net/dev") {
            Ok(text) => {
                let up = |name: &str| {
                    let state = std::fs::read_to_string(format!("/sys/class/net/{name}/operstate"));
                    state.is_ok_and(|state| state.trim() == "up")
                };
                return self.interfaces(listed_interfaces(&text, up), dt);
            }
            // It was not refreshed above.
            Err(_) => self.nets.refresh(true),
        }

        // Cross-platform fallback via sysinfo (also the macOS path now).
        // sysinfo exposes byte counters but not interface up/down state, so
        // on macOS we layer in a single in-process `getifaddrs` flag read —
        // no `ifconfig` fork. Other platforms can't tell and report `true`.
        #[cfg(target_os = "macos")]
        let up_flags = interface_up_flags();
        let read: Vec<_> = self
            .nets
            .iter()
            .map(|(name, data)| {
                #[cfg(target_os = "macos")]
                let is_up = up_flags.get(name).copied().unwrap_or(true);
                #[cfg(not(target_os = "macos"))]
                let is_up = true;
                let bytes = (data.total_received(), data.total_transmitted());
                (name.clone(), is_up, bytes)
            })
            .collect();
        self.interfaces(read, dt)
    }

    /// Interfaces by name, with their rates since the sample before.
    fn interfaces(&mut self, read: Vec<(String, bool, (u64, u64))>, dt: f64) -> Vec<InterfaceTick> {
        let mut out: Vec<_> = read
            .into_iter()
            .map(|(name, is_up, (rx, tx))| {
                let prev = self.last_iface.get(&name).copied().unwrap_or((0, 0));
                let rate = |before: u64, now: u64| match before {
                    0 => 0.0,
                    before => now.saturating_sub(before) as f64 / dt,
                };
                let (rx_rate, tx_rate) = (rate(prev.0, rx), rate(prev.1, tx));
                self.last_iface.insert(name.clone(), (rx, tx));
                InterfaceTick {
                    name,
                    is_up,
                    rx_bytes: rx,
                    tx_bytes: tx,
                    rx_rate,
                    tx_rate,
                }
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Every program as a row, the busiest first.
    fn collect_procs(&mut self, dt: f64) -> Vec<ProcTick> {
        let now = Instant::now();
        self.projects.prune(now);
        let mut out = self.read_procs(dt, now);
        out.sort_by(|a, b| {
            b.cpu_pct
                .partial_cmp(&a.cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }

    #[cfg(target_os = "linux")]
    fn read_procs(&mut self, dt: f64, now: Instant) -> Vec<ProcTick> {
        let mut next_io = HashMap::with_capacity(self.cached_procs.len());
        let mut out = Vec::with_capacity(self.cached_procs.len());
        let (users, projects, last_io) = (&self.users, &mut self.projects, &self.last_proc_io);
        let mut annotations = self.annotations.scan(self.host.home.as_deref());
        self.reader.scan(|process| {
            let stat = process.stat;
            if let Some(scan) = &mut annotations {
                scan.observe(
                    process.pid,
                    process.status.effective_user,
                    stat.started,
                    Some(stat.started),
                    process.cgroup,
                );
            }
            let before = last_io.get(&process.pid).copied().unwrap_or(process.io);
            next_io.insert(process.pid, process.io);
            let user = process.status.user.and_then(|user| {
                let user = sysinfo::Uid::try_from(user as usize).ok()?;
                users.get_user_by_id(&user)
            });
            out.push(ProcTick {
                pid: process.pid,
                ppid: stat.parent,
                user: user.map_or_else(|| "?".into(), |user| user.name().to_owned()),
                scope: super::process_scope::classify(process.exe, stat.name.as_ref()),
                name: stat.name.clone(),
                cmd: process.command.to_owned(),
                cpu_pct: process.cpu,
                exe: process.exe.and_then(Path::to_str).map(str::to_owned),
                cwd: process.cwd.and_then(Path::to_str).map(str::to_owned),
                project: process.cwd.and_then(|cwd| projects.resolve(cwd, now)),
                docker_container: super::containers::docker_container(
                    process.cgroup,
                    process.exe,
                    process.args,
                ),
                mem_rss: process.resident,
                mem_virt: stat.virtual_bytes,
                threads: process.status.threads,
                // The system's own letter for it.
                state: stat.state,
                start_time: Some(
                    SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(process.started),
                ),
                io_read_rate: process.io.0.saturating_sub(before.0) as f64 / dt,
                io_write_rate: process.io.1.saturating_sub(before.1) as f64 / dt,
                mem_peak: process.status.peak,
                // The rest is filled in for each sample.
                ..ProcTick::default()
            });
        });
        self.last_proc_io = next_io;
        self.cached_workloads = annotations.map_or_else(Vec::new, |scan| scan.finish(&out));
        out
    }

    #[cfg(not(target_os = "linux"))]
    fn read_procs(&mut self, dt: f64, now: Instant) -> Vec<ProcTick> {
        let mut next_io: HashMap<u32, (u64, u64)> =
            HashMap::with_capacity(self.procs.processes().len());
        let mut out: Vec<ProcTick> = Vec::with_capacity(self.procs.processes().len());
        #[cfg(target_os = "macos")]
        let mut annotations = self.annotations.scan(self.host.home.as_deref());

        for (pid, p) in self.procs.processes() {
            // Threads are no programs of their own.
            if p.thread_kind().is_some() {
                continue;
            }
            let pid_u = pid.as_u32();
            #[cfg(target_os = "macos")]
            if let Some(scan) = &mut annotations {
                let uid = p.effective_user_id().map(|uid| **uid);
                let start = p.start_time();
                let identity = if scan.needs_identity(pid_u, uid) {
                    super::workloads::local::start_us(pid_u, uid, start)
                } else {
                    None
                };
                scan.observe(pid_u, uid, start * 1_000_000, identity, None);
            }
            let io = p.disk_usage();
            let cumulative = (io.total_read_bytes, io.total_written_bytes);
            let prev = self.last_proc_io.get(&pid_u).copied().unwrap_or(cumulative);
            let io_read_rate = (cumulative.0.saturating_sub(prev.0)) as f64 / dt;
            let io_write_rate = (cumulative.1.saturating_sub(prev.1)) as f64 / dt;
            next_io.insert(pid_u, cumulative);

            let user = p
                .user_id()
                .and_then(|uid| self.users.get_user_by_id(uid))
                .map(|u| u.name().to_string())
                .unwrap_or_else(|| "?".into());
            let (threads, mem_peak) = proc_threads_and_peak(pid_u);
            out.push(ProcTick {
                pid: pid_u,
                ppid: p.parent().map(Pid::as_u32).unwrap_or(0),
                user,
                scope: super::process_scope::classify(p.exe(), p.name()),
                name: p.name().to_string_lossy().into_owned(),
                cmd: p
                    .cmd()
                    .iter()
                    .map(|s| s.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(" "),
                cpu_pct: p.cpu_usage(),
                exe: p.exe().and_then(|path| path.to_str()).map(str::to_owned),
                cwd: p.cwd().and_then(|path| path.to_str()).map(str::to_owned),
                project: p.cwd().and_then(|cwd| self.projects.resolve(cwd, now)),
                mem_rss: p.memory(),
                mem_virt: p.virtual_memory(),
                threads,
                state: status_to_char(p.status()),
                start_time: Some(
                    SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(p.start_time()),
                ),
                io_read_rate,
                io_write_rate,
                mem_peak,
                // The rest is filled in for each sample.
                ..ProcTick::default()
            });
        }
        self.last_proc_io = next_io;
        #[cfg(target_os = "macos")]
        {
            self.cached_workloads = annotations.map_or_else(Vec::new, |scan| scan.finish(&out));
            let projects = &mut self.projects;
            self.other_users
                .refresh(&mut out, Instant::now(), |cwd| projects.resolve(cwd, now));
        }
        out
    }
}

/// The interfaces `/proc/net/dev` lists, with whether each is up and its bytes.
/// Traffic that stays on the machine is left out.
#[cfg(any(target_os = "linux", test))]
fn listed_interfaces(text: &str, up: impl Fn(&str) -> bool) -> Vec<(String, bool, (u64, u64))> {
    text.lines()
        .filter_map(super::procfs::interface)
        .filter(|(name, _)| *name != "lo")
        .map(|(name, bytes)| (name.to_owned(), up(name), bytes))
        .collect()
}

/// Real thread count, from proc_pidinfo. Peak memory comes from rusage in
/// proc_memory.
#[cfg(target_os = "macos")]
fn proc_threads_and_peak(pid: u32) -> (Option<u32>, Option<u64>) {
    // SAFETY: proc_pidinfo writes at most size_of::<proc_taskinfo>()
    // bytes; we check the returned size before reading. Fails with
    // EPERM for other users' procs without sudo → None.
    unsafe {
        let mut ti: libc::proc_taskinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
        let ret = libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTASKINFO,
            0,
            &mut ti as *mut libc::proc_taskinfo as *mut libc::c_void,
            size,
        );
        if ret < size {
            return (None, None);
        }
        (Some(ti.pti_threadnum.max(0) as u32), None)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn proc_threads_and_peak(_pid: u32) -> (Option<u32>, Option<u64>) {
    (None, None)
}

/// PSI from /proc/pressure (Linux ≥4.20 with CONFIG_PSI). None when
/// the files are absent or unreadable.
#[cfg(target_os = "linux")]
fn collect_pressure() -> Option<PressureTick> {
    let read = |res: &str| std::fs::read_to_string(format!("/proc/pressure/{}", res)).ok();
    let cpu = parse_psi_avg10(&read("cpu")?);
    let mem = parse_psi_avg10(&read("memory")?);
    let io = parse_psi_avg10(&read("io")?);
    Some(PressureTick {
        cpu_some: cpu.0,
        mem_some: mem.0,
        mem_full: mem.1,
        io_some: io.0,
        io_full: io.1,
    })
}

#[cfg(not(target_os = "linux"))]
fn collect_pressure() -> Option<PressureTick> {
    None
}

pub(crate) mod zfs {
    #[cfg(target_os = "linux")]
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    pub fn arc_adjust(used: u64, available: u64, total: u64, arc_bytes: u64) -> (u64, u64) {
        let moved = arc_bytes.min(used);
        (used - moved, (available + moved).min(total))
    }

    /// Parse `size` and `c_min` from /proc/spl/kstat/zfs/arcstats text.
    /// Returns (resident size, non-reclaimable floor).
    pub fn parse_arcstats(text: &str) -> Option<(u64, u64)> {
        let mut size: Option<u64> = None;
        let mut c_min: Option<u64> = None;
        for line in text.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            let (Some(&name), Some(val_str)) = (parts.first(), parts.get(2)) else {
                continue;
            };
            let Ok(val) = val_str.parse::<u64>() else {
                continue;
            };
            match name {
                "size" => size = Some(val),
                "c_min" => c_min = Some(val),
                _ => {}
            }
        }
        Some((size?, c_min.unwrap_or(0)))
    }

    /// Re-probes of the arcstats path, counted in *ticks* rather than
    /// seconds: `tick_ms` is user-settable over 100..=5000, so this is a
    /// re-probe every 3s at the fastest rate and every 150s at the slowest.
    /// Probing once at startup would be cheaper and wrong — ZFS loads on
    /// demand, so a module inserted after launch would never be noticed.
    #[cfg(target_os = "linux")]
    const REPROBE_INTERVAL: u32 = 30;
    #[cfg(target_os = "linux")]
    static REPROBE_TICKS: AtomicU32 = AtomicU32::new(1);
    #[cfg(target_os = "linux")]
    static FOUND: AtomicBool = AtomicBool::new(false);

    #[cfg(target_os = "linux")]
    pub fn read_arc_size() -> u64 {
        // Between probes a host without ZFS pays one relaxed load and a
        // branch — no syscall at all.
        let due = REPROBE_TICKS.fetch_sub(1, Ordering::Relaxed) == 1;
        if due {
            REPROBE_TICKS.store(REPROBE_INTERVAL, Ordering::Relaxed);
        } else if !FOUND.load(Ordering::Relaxed) {
            return 0;
        }
        // The read is the probe. A missing file and an unreadable one are
        // the same answer here, so a preceding `exists()` would buy a
        // second syscall and no extra information.
        let Ok(text) = std::fs::read_to_string("/proc/spl/kstat/zfs/arcstats") else {
            FOUND.store(false, Ordering::Relaxed);
            return 0;
        };
        FOUND.store(true, Ordering::Relaxed);
        parse_arcstats(&text)
            .map(|(size, c_min)| size.saturating_sub(c_min))
            .unwrap_or(0)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn arc_adjust_no_arc_preserves_values() {
            assert_eq!(arc_adjust(100, 50, 150, 0), (100, 50));
        }

        #[test]
        fn arc_adjust_subtracts_from_used_adds_to_available() {
            assert_eq!(arc_adjust(100, 50, 150, 30), (70, 80));
        }

        #[test]
        fn arc_adjust_clamps_when_arc_exceeds_used() {
            assert_eq!(arc_adjust(100, 50, 150, 150), (0, 150));
        }

        #[test]
        fn parse_arcstats_extracts_size_and_c_min_from_real_output() {
            let text = "\
24 1 0x01 148 40256 5856356141 1344751450507729
name                            type data
hits                            4    2049659748
iohits                          4    1195048
misses                          4    4407338
c                               4    66373946864
c_min                           4    4217798400
c_max                           4    133895806976
size                            4    65967562640";
            assert_eq!(parse_arcstats(text), Some((65967562640, 4217798400)));
        }

        #[test]
        fn parse_arcstats_returns_none_when_size_absent() {
            assert_eq!(parse_arcstats("name  type  data\nhits  4  100\n"), None);
        }

        #[test]
        fn parse_arcstats_skips_rows_whose_value_is_not_a_number() {
            // The header row's third column is the literal word `data`, and a
            // c_min we can't read means no floor rather than a floor of zero
            // bytes read as a number.
            let text = "name  type  data\nsize  4  4096\nc_min  4  not_a_number\n";
            assert_eq!(parse_arcstats(text), Some((4096, 0)));
        }

        #[test]
        fn parse_arcstats_returns_none_on_empty() {
            assert_eq!(parse_arcstats(""), None);
        }
    }
}

/// macOS's own memory-pressure verdict, from
/// `kern.memorystatus_vm_pressure_level`. Readable without elevation.
///
/// The values are the `DISPATCH_MEMORYPRESSURE_*` bits out of
/// `<dispatch/source.h>` — 0x01 normal, 0x02 warn, 0x04 critical — tested
/// most-severe-first because they are a bitmask, not an ordinal.
#[cfg(target_os = "macos")]
fn mem_pressure_level() -> Option<MemPressureLevel> {
    let mut level: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>();
    // SAFETY: the name is NUL-terminated, and `oldp`/`oldlenp` point at a
    // correctly-sized int for the duration of the call.
    let rc = unsafe {
        libc::sysctlbyname(
            c"kern.memorystatus_vm_pressure_level".as_ptr(),
            &mut level as *mut libc::c_int as *mut libc::c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    if level & 0x04 != 0 {
        Some(MemPressureLevel::Critical)
    } else if level & 0x02 != 0 {
        Some(MemPressureLevel::Warning)
    } else if level & 0x01 != 0 {
        Some(MemPressureLevel::Normal)
    } else {
        // A level we don't recognise is not a licence to guess.
        None
    }
}

#[cfg(not(target_os = "macos"))]
fn mem_pressure_level() -> Option<MemPressureLevel> {
    None
}

/// (some_avg10, full_avg10) out of a /proc/pressure file:
/// ```text
/// some avg10=0.12 avg60=0.05 avg300=0.01 total=12345
/// full avg10=0.03 avg60=0.01 avg300=0.00 total=6789
/// ```
/// The cpu file may omit the `full` line on older kernels → 0.0.
pub(crate) fn parse_psi_avg10(text: &str) -> (f32, f32) {
    let mut some = 0.0;
    let mut full = 0.0;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let kind = parts.next().unwrap_or("");
        let avg10 = parts
            .next()
            .and_then(|t| t.strip_prefix("avg10="))
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(0.0);
        match kind {
            "some" => some = avg10,
            "full" => full = avg10,
            _ => {}
        }
    }
    (some, full)
}

#[cfg(not(target_os = "linux"))]
fn status_to_char(s: sysinfo::ProcessStatus) -> char {
    // ProcessStatus's Display impl yields short codes ("R", "S", "Z", …) on
    // every platform — sidestep the per-OS variant set.
    s.to_string()
        .chars()
        .next()
        .unwrap_or('?')
        .to_ascii_uppercase()
}

/// macOS interface up/down map via a single in-process `getifaddrs` call.
///
/// sysinfo gives byte counters but not link state, and the old SDK path
/// recovered state by forking `ifconfig <iface>` once per interface every
/// tick (issue #4). `getifaddrs` returns the `IFF_UP | IFF_RUNNING` flags
/// for every interface in one syscall instead. An interface appears once
/// per address family, all sharing the same flags, so we OR the result and
/// last-write is harmless. On failure the map is empty and callers default
/// to `true`.
#[cfg(target_os = "macos")]
fn interface_up_flags() -> HashMap<String, bool> {
    use std::ffi::CStr;

    let mut map = HashMap::new();
    // SAFETY: standard getifaddrs/freeifaddrs ownership dance. We only read
    // fields while the list is alive and free it before returning.
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 {
            return map;
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_name.is_null() {
                let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
                let flags = ifa.ifa_flags;
                let up =
                    (flags & libc::IFF_UP as u32) != 0 && (flags & libc::IFF_RUNNING as u32) != 0;
                let entry = map.entry(name).or_insert(false);
                *entry |= up;
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A busy machine has several times as many threads as processes.
    #[test]
    fn threads_are_not_read() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let (tell, told) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            #[cfg(target_os = "linux")]
            // SAFETY: gettid takes nothing and cannot fail.
            tell.send(unsafe { libc::gettid() } as u32).unwrap();
            #[cfg(not(target_os = "linux"))]
            tell.send(0).unwrap();
            rx.recv()
        });
        let thread_id: u32 = told.recv().unwrap();
        let sample = Collector::new(1000, Probes::PROCESSES).sample();
        let own: Vec<_> = sample
            .procs
            .iter()
            .filter(|process| process.pid == std::process::id())
            .collect();
        assert_eq!(own.len(), 1);
        assert!(own[0].threads >= Some(2), "{:?}", own[0].threads);
        if cfg!(target_os = "linux") {
            assert!(sample.procs.iter().all(|process| process.pid != thread_id));
        }
        // Linux lists the kernel's own threads like processes.
        #[cfg(target_os = "linux")]
        for process in &sample.procs {
            let stat = std::fs::read(format!("/proc/{}/stat", process.pid)).unwrap_or_default();
            let stat = super::super::procfs::Stat::read(process.pid, &stat);
            assert!(
                !stat.is_some_and(|stat| stat.of_the_kernel()),
                "{}",
                process.name
            );
        }
        drop(tx);
        assert!(thread.join().unwrap().is_err());
    }

    /// Two `sample()` calls well inside `PROCS_REFRESH` must reuse the
    /// cached process list rather than reading every process again.
    /// Guards the fix where that re-walk ran on every tick regardless of
    /// staleness (wasted work), and separately caused `io_read_rate` /
    /// `io_write_rate` to spike on the refresh tick because the byte
    /// delta was divided by the per-tick interval instead of the actual
    /// time since the last refresh.
    #[test]
    fn procs_cache_is_reused_within_the_refresh_window() {
        // Explicit sample times: a loaded machine can spend seconds inside
        // one real sample, which must not decide whether the next is stale.
        let start = Instant::now();
        let mut c = Collector::new(1000, Probes::PROCESSES);
        let first = c.sample_at(start);
        let refreshed_at = c.last_procs_refresh;
        assert_eq!(refreshed_at, Some(start));
        let cached_len = c.cached_procs.len();

        let second = c.sample_at(start + std::time::Duration::from_millis(2999));

        assert_eq!(
            c.last_procs_refresh, refreshed_at,
            "a sample well inside the refresh window re-triggered a process refresh"
        );
        assert_eq!(
            c.cached_procs.len(),
            cached_len,
            "cached_procs changed size without a refresh"
        );
        // The snapshot handed to callers is a clone of the cache, not a
        // recomputation -- same PIDs, same reported values.
        let first_pids: std::collections::BTreeSet<u32> =
            first.procs.iter().map(|p| p.pid).collect();
        let second_pids: std::collections::BTreeSet<u32> =
            second.procs.iter().map(|p| p.pid).collect();
        assert_eq!(first_pids, second_pids);

        // The budget is measured from the previous refresh, not the last tick.
        let due = start + std::time::Duration::from_secs(3);
        c.sample_at(due);
        assert_eq!(c.last_procs_refresh, Some(due));
    }

    /// The process list refreshes every third tick while aggregate CPU
    /// refreshes every tick. One busy thread must still read as about one
    /// core, not as three seconds of work divided by one second of machine.
    #[cfg(unix)]
    #[test]
    fn process_cpu_covers_the_whole_process_refresh_window() {
        use std::time::Duration;
        struct Busy(std::process::Child);
        impl Drop for Busy {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let busy = Busy(
            std::process::Command::new("sh")
                .args(["-c", "while :; do :; done"])
                .spawn()
                .unwrap(),
        );
        std::thread::sleep(Duration::from_millis(100));
        let start = Instant::now();
        let mut c = Collector::new(1000, Probes::PROCESSES);
        c.sample_at(start);
        let mut snap = Snapshot::default();
        for tick in 1..=3 {
            std::thread::sleep(Duration::from_millis(500));
            snap = c.sample_at(start + Duration::from_secs(tick));
        }
        let cpu = snap
            .procs
            .iter()
            .find(|p| p.pid == busy.0.id())
            .map(|p| p.cpu_pct)
            .expect("busy child is sampled");
        assert!(cpu > 5.0 && cpu < 140.0, "one busy thread reads {cpu}%");
    }

    /// Reads this thread asked the system for, where it counts them.
    #[cfg(target_os = "linux")]
    fn reads() -> Option<u64> {
        let io = std::fs::read_to_string("/proc/thread-self/io").ok()?;
        let line = io.lines().find_map(|line| line.strip_prefix("syscr: "))?;
        line.trim().parse().ok()
    }

    /// One file lists every interface; another tells whether each is up.
    #[cfg(target_os = "linux")]
    #[test]
    fn interfaces_take_a_read_each_beside_their_list() {
        let mut collector = Collector::new(1000, Probes::PROCESSES);
        let Some(before) = reads() else {
            return;
        };
        let interfaces = collector.collect_net(1.0).len() as u64;
        let read = reads().unwrap() - before;
        // Each file ends with a read of nothing; the list comes in pieces.
        assert!(read <= 2 * interfaces + 16, "{read} reads of {interfaces}");
    }

    /// sysinfo reads six files of each interface, which Linux does not use.
    #[cfg(target_os = "linux")]
    #[test]
    fn interfaces_are_not_read_through_sysinfo_as_well() {
        let received = |collector: &Collector| {
            let local = collector.nets.iter().find(|(name, _)| *name == "lo");
            local.map(|(_, data)| data.total_received())
        };
        let mut collector = Collector::new(1000, Probes::PROCESSES);
        let Some(before) = received(&collector) else {
            return;
        };
        // Something for the machine to receive from itself.
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let to = socket.local_addr().unwrap();
        assert_eq!(socket.send_to(&[0; 1024], to).unwrap(), 1024);
        collector.sample();
        assert_eq!(received(&collector), Some(before));
    }

    /// A machine has a file for each core's frequency.
    #[cfg(target_os = "linux")]
    #[test]
    fn use_is_read_without_each_core_s_frequency() {
        let mut sys = System::new();
        sys.refresh_cpu_all();
        // Use is not read again before it can have changed.
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let cores = sys.cpus().len() as u64;
        let Some(before) = reads() else {
            return;
        };
        refresh_use(&mut sys);
        let read = reads().unwrap() - before;
        // Two files, the longer with a line a core, and this count.
        assert!(read <= 16 + cores / 4, "{read} reads with {cores} cores");
    }

    #[test]
    fn interfaces_are_listed_without_the_loopback() {
        let text = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000 10 0 0 0 0 0 0 1000 10 0 0 0 0 0 0
  lan0: 500 5 0 0 0 0 0 0 700 7 0 0 0 0 0 0
 wlan0: 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
";
        assert_eq!(
            listed_interfaces(text, |name| name == "lan0"),
            [
                ("lan0".to_owned(), true, (500, 700)),
                ("wlan0".to_owned(), false, (0, 0))
            ]
        );
    }

    #[test]
    fn interfaces_have_rates_from_their_second_sample() {
        let mut collector = Collector::new(1000, Probes::PROCESSES);
        collector.last_iface.clear();
        let read = |rx, tx| {
            vec![
                ("wan".to_owned(), true, (rx, tx)),
                ("lan".to_owned(), false, (0, 0)),
            ]
        };
        let first = collector.interfaces(read(1000, 500), 1.0);
        let names: Vec<_> = first.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["lan", "wan"]);
        assert_eq!((first[1].rx_rate, first[1].tx_rate), (0.0, 0.0));
        let second = collector.interfaces(read(3000, 600), 2.0);
        let wan = &second[1];
        assert_eq!((wan.rx_bytes, wan.tx_bytes), (3000, 600));
        assert_eq!((wan.rx_rate, wan.tx_rate), (1000.0, 50.0));
        assert!(wan.is_up && !second[0].is_up);
    }

    /// The interfaces the system lists are the ones sampled, up or not.
    #[cfg(target_os = "linux")]
    #[test]
    fn this_machine_s_interfaces_are_sampled() {
        let text = std::fs::read_to_string("/proc/net/dev").unwrap();
        let mut listed: Vec<_> = text
            .lines()
            .filter_map(|line| Some(line.split_once(':')?.0.trim().to_owned()))
            .filter(|name| name != "lo")
            .collect();
        listed.sort();
        let sample = Collector::new(1000, Probes::PROCESSES).sample();
        let mut sampled: Vec<_> = sample.net.iter().map(|i| i.name.clone()).collect();
        sampled.sort();
        // One may come or go meanwhile.
        let same = listed.iter().filter(|name| sampled.contains(name)).count();
        assert!(same + 1 >= listed.len(), "{listed:?} {sampled:?}");
        let differ = sample.net.iter().filter(|interface| {
            let state = format!("/sys/class/net/{}/operstate", interface.name);
            let state = std::fs::read_to_string(state);
            state.is_ok_and(|state| (state.trim() == "up") != interface.is_up)
        });
        assert!(differ.count() <= 1);
    }

    /// A child that is ended when the test is over.
    #[cfg(target_os = "linux")]
    struct Ended(std::process::Child);

    #[cfg(target_os = "linux")]
    impl Drop for Ended {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[cfg(target_os = "linux")]
    fn row(collector: &mut Collector, pid: u32) -> ProcTick {
        let sample = collector.sample();
        let found = sample.procs.into_iter().find(|process| process.pid == pid);
        found.expect("the child is sampled")
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_is_shown_as_the_system_tells_it() {
        let child = Ended(
            std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .unwrap(),
        );
        let mut collector = Collector::new(1000, Probes::PROCESSES);
        let row = row(&mut collector, child.0.id());
        assert_eq!((row.name.as_str(), row.ppid), ("sleep", std::process::id()));
        assert!(row.cmd.ends_with("sleep 30"), "{}", row.cmd);
        assert_eq!(
            row.cwd,
            std::env::current_dir().unwrap().to_str().map(Into::into)
        );
        assert_eq!(row.scope, ProcessScope::Tool);
        assert_eq!(row.threads, Some(1));
        assert!(row.mem_rss > 0 && row.mem_peak >= Some(row.mem_rss / 2));
        assert!(row.mem_virt >= row.mem_rss);
        let age = SystemTime::now().duration_since(row.start_time.unwrap());
        assert!(age.unwrap() < std::time::Duration::from_secs(30));
        // Whoever runs the tests, by name where they have one.
        // SAFETY: getuid takes nothing and cannot fail.
        let user = sysinfo::Uid::try_from(unsafe { libc::getuid() } as usize).unwrap();
        let name = collector
            .users
            .get_user_by_id(&user)
            .map(|user| user.name());
        assert_eq!(row.user, name.unwrap_or("?"));
    }

    /// The system's letter, which says "stopped" where it is shown.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_halted_process_is_shown_as_stopped() {
        use crate::collect::procfs::Stat;
        use std::time::Duration;

        let child = Ended(
            std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .unwrap(),
        );
        let pid = child.0.id();
        let stat_path = format!("/proc/{pid}/stat");
        let wait_for_state = |expected| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let bytes = std::fs::read(&stat_path).unwrap();
                let state = Stat::read(pid, &bytes).unwrap().state;
                if state == expected {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "child stayed in state {state} while waiting for {expected}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };

        let mut collector = Collector::new(1000, Probes::PROCESSES);
        // The child can still be loading after spawn returns.
        wait_for_state('S');
        assert_eq!(row(&mut collector, pid).state, 'S');
        // SAFETY: kill takes no pointers, and the child is this test's own.
        assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGSTOP) }, 0);
        wait_for_state('T');
        let later = Instant::now() + Duration::from_secs(3);
        let sample = collector.sample_at(later);
        let row = sample.procs.iter().find(|process| process.pid == pid);
        assert_eq!(row.unwrap().state, 'T');
    }

    /// A program replaced on disk while it runs, as an update does.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_replaced_program_stays_marked() {
        use std::process::{Command, Stdio};
        let path = std::env::var_os("PATH").unwrap();
        let shell = std::env::split_paths(&path)
            .map(|dir| dir.join("sh"))
            .find(|file| file.is_file())
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("shell");
        // Another process copies it: one that a test starts meanwhile would
        // inherit the open file, and what is open for writing cannot be run.
        let mut cp = Command::new("cp");
        assert!(cp.arg(shell).arg(&copy).status().unwrap().success());
        // It waits for a line that never comes.
        let mut waiting = Command::new(&copy);
        waiting.args(["-c", "read line"]).stdin(Stdio::piped());
        let child = Ended(waiting.spawn().unwrap());
        let pid = child.0.id();
        std::fs::remove_file(&copy).unwrap();
        let mut collector = Collector::new(1000, Probes::PROCESSES);
        let row = row(&mut collector, pid);
        let marked = format!("{} (deleted)", copy.display());
        let link = std::fs::read_link(format!("/proc/{pid}/exe"));
        assert_eq!(row.exe, Some(marked), "{} {link:?}", row.state);
    }

    #[test]
    fn unrequested_probes_report_nothing() {
        let snap = Collector::new(1000, Probes::default()).sample();
        assert!(snap.containers.is_empty());
        assert!(snap.services.is_empty() && snap.gpus.is_empty());
        assert!(snap.power.thermal_zones.is_empty());
        assert!(snap
            .procs
            .iter()
            .all(|p| p.net_rx_rate.is_none() && p.gpu_pct.is_none() && p.mem_pss.is_none()));
    }

    #[test]
    fn every_probe_still_samples() {
        let snap = Collector::new(1000, Probes::ALL).sample();
        assert!(snap.procs.iter().any(|p| p.pid == std::process::id()));
        assert!(snap.mem.total_bytes > 0);
    }

    #[test]
    fn psi_parses_some_and_full() {
        let text = "\
some avg10=1.25 avg60=0.50 avg300=0.10 total=12345
full avg10=0.40 avg60=0.20 avg300=0.05 total=6789
";
        assert_eq!(parse_psi_avg10(text), (1.25, 0.40));
    }

    #[test]
    fn psi_cpu_file_without_full_line() {
        // Older kernels omit `full` for cpu — must default to 0, not error.
        let text = "some avg10=3.00 avg60=1.00 avg300=0.20 total=999\n";
        assert_eq!(parse_psi_avg10(text), (3.00, 0.0));
    }

    #[test]
    fn psi_garbled_yields_zeros() {
        assert_eq!(parse_psi_avg10("nonsense\n"), (0.0, 0.0));
        assert_eq!(parse_psi_avg10(""), (0.0, 0.0));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn live_taskinfo_for_own_pid() {
        let (threads, peak) = proc_threads_and_peak(std::process::id());
        assert!(threads.unwrap_or(0) >= 1);
        // Peak comes from rusage in proc_memory on macOS, not here.
        assert_eq!(peak, None);
    }
}
