//! A made-up computer, the same each time. Nothing of it is anybody's.

use std::time::{Duration, SystemTime};

use syswatch_core::collect::{
    DiskUsageTick, FanTick, InterfaceTick, PressureTick, ProcTick, ProcessScope, ProjectIdentity,
    Snapshot, ThermalZone, Workload,
};

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;
const CORES: usize = 16;
const HOME: &str = "/home/robin";
/// Seconds from one look at the processes to the next.
const LOOK: u64 = 3;
const POSTGRES_ID: &str = "4f1a2b7c9d3e5f60718293a4b5c6d7e8f901234567890abcdef1234567890abc";

pub fn workloads(mut snapshot: Snapshot, annotated: bool) -> Snapshot {
    snapshot.procs = [
        (2500, "0bd91a8de44137a8", "integration", 1_500 * MIB),
        (2501, "3f7f0b311ef630db", "unit tests", 1_200 * MIB),
    ]
    .into_iter()
    .map(|(pid, id, title, mem_rss)| {
        if annotated {
            snapshot.workloads.push(Workload {
                id: id.into(),
                title: title.into(),
                project: Some("copper".into()),
                pids: vec![pid],
            });
        }
        ProcTick {
            pid,
            name: "bun".into(),
            exe: Some("/usr/bin/bun".into()),
            user: "robin".into(),
            cwd: Some(format!("{HOME}/.cache/runner/workspaces/{id}")),
            mem_rss,
            start_time: Some(start()),
            ..ProcTick::default()
        }
    })
    .collect();
    snapshot.containers.clear();
    snapshot
}

/// How busy something is: a share of one core, around which it moves.
#[derive(Clone, Copy)]
struct Load {
    cpu: f32,
    memory: u64,
}

fn load(cpu: f32, memory: u64) -> Load {
    Load { cpu, memory }
}

/// Moves between -1 and 1 with the seconds, differently for each `seed`.
fn wave(second: u64, seed: u32) -> f32 {
    let (second, seed) = (second as f32, seed as f32);
    (second / (7. + seed % 5.) + seed).sin() * 0.6 + (second / (2.3 + seed % 3.) + seed).sin() * 0.4
}

/// Between -1 and 1, and different each time, for each `seed`.
fn noise(at: u64, seed: u32) -> f32 {
    let mixed = (at + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(seed + 1) << 32;
    let mixed = (mixed ^ mixed >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (mixed >> 40) as f32 / (1 << 23) as f32 - 1.
}

struct Machine {
    second: u64,
    procs: Vec<ProcTick>,
}

impl Machine {
    /// Add a process, and tell its PID.
    fn add(&mut self, parent: u32, name: &str, exe: &str, place: &Place<'_>, used: Load) -> u32 {
        let pid = 2_000 + self.procs.len() as u32 * 7;
        let look = self.second / LOOK * LOOK;
        let cpu = match used.cpu {
            idle if idle <= 0. => 0.,
            cpu => (cpu * (1. + wave(look, pid) * 0.3 + noise(look, pid) * 0.35)).max(0.),
        };
        let cwd = match place.within {
            "" => place.checkout.map(str::to_owned),
            within => place
                .checkout
                .map(|checkout| format!("{checkout}/{within}")),
        };
        let (net_rx, net_tx, disk_read, disk_write) = match name {
            "firefox" => (
                Some(f64::from(
                    420_000. * (1. + wave(look, pid) * 0.5 + noise(look, pid).abs() * 0.6),
                )),
                Some(f64::from(95_000. * (1. + wave(look + 3, pid) * 0.4))),
                f64::from(180_000. * (1. + noise(look, pid).abs())),
                f64::from(90_000. * (1. + wave(look, pid) * 0.4).max(0.)),
            ),
            "Isolated Web Co" => (
                Some(f64::from(65_000. * (1. + wave(look, pid) * 0.6).max(0.))),
                Some(f64::from(18_000. * (1. + noise(look, pid).abs() * 0.5))),
                0.,
                f64::from(cpu) * 4_000.,
            ),
            "claude" | "codex" => (
                Some(f64::from(140_000. * (1. + wave(look, pid) * 0.5).max(0.))),
                Some(f64::from(48_000. * (1. + noise(look, pid).abs() * 0.8))),
                f64::from(35_000. * (1. + wave(look, pid) * 0.5).max(0.)),
                f64::from(12_000. * (1. + noise(look, pid).abs())),
            ),
            "python3" => (
                Some(f64::from(24_000. * (1. + wave(look, pid) * 0.4).max(0.))),
                Some(f64::from(8_000. * (1. + noise(look, pid).abs()))),
                f64::from(cpu) * 140_000.,
                f64::from(cpu) * 55_000.,
            ),
            "chrome-headless" | "bun" | "rustc" | "esbuild" | "vite" => (
                Some(f64::from(cpu) * 2_200.),
                Some(f64::from(cpu) * 900.),
                f64::from(cpu) * 42_000.,
                f64::from(cpu) * 95_000.,
            ),
            "postgres" | "redis-server" | "dockerd" => (
                Some(f64::from(85_000. * (1. + wave(look, pid) * 0.45).max(0.))),
                Some(f64::from(60_000. * (1. + noise(look, pid).abs() * 0.6))),
                f64::from(cpu) * 65_000.,
                f64::from(cpu) * 110_000.,
            ),
            "spotify" | "slack" | "caddy" => (
                Some(f64::from(110_000. * (1. + wave(look, pid) * 0.35).max(0.))),
                Some(f64::from(22_000. * (1. + noise(look, pid).abs() * 0.4))),
                0.,
                0.,
            ),
            "rg" => (None, None, f64::from(cpu) * 320_000., 0.),
            _ => (None, None, 0., 0.),
        };
        self.procs.push(ProcTick {
            pid,
            ppid: parent,
            user: place.user.into(),
            name: name.into(),
            cmd: format!("{exe} {}", place.arguments).trim().to_owned(),
            exe: Some(exe.into()),
            cwd,
            project: place.repo.map(|repo| ProjectIdentity {
                host: "github.com".into(),
                repo: repo.into(),
                checkout: place.checkout.unwrap_or_default().into(),
            }),
            docker_container: place.container.map(str::to_owned),
            scope: place.scope,
            cpu_pct: cpu,
            mem_rss: (used.memory as f32 * (1. + wave(look / 10, pid) * 0.03)) as u64,
            mem_virt: used.memory * 6,
            threads: Some(4 + pid % 23),
            state: if cpu > 60. { 'R' } else { 'S' },
            // After what started it.
            start_time: Some(start() - since_began(self.procs.len())),
            io_read_rate: disk_read,
            io_write_rate: disk_write,
            net_rx_rate: net_rx,
            net_tx_rate: net_tx,
            ..ProcTick::default()
        });
        pid
    }
}

/// How long before the first look the process after so many others began.
fn since_began(others: usize) -> Duration {
    const UP: f32 = 9. * 86_400.;
    Duration::from_secs_f32(UP * 0.88f32.powi(others as i32) + 40.)
}

/// Where processes work.
#[derive(Clone, Copy)]
struct Place<'a> {
    repo: Option<&'a str>,
    checkout: Option<&'a str>,
    within: &'a str,
    container: Option<&'a str>,
    scope: ProcessScope,
    user: &'a str,
    arguments: &'a str,
}

impl<'a> Place<'a> {
    fn nowhere() -> Self {
        Self {
            repo: None,
            checkout: None,
            within: "",
            container: None,
            scope: ProcessScope::Tool,
            user: "robin",
            arguments: "",
        }
    }

    fn repo(repo: &'a str, checkout: &'a str) -> Self {
        Self {
            repo: Some(repo),
            checkout: Some(checkout),
            ..Self::nowhere()
        }
    }
}

/// When it was first looked at.
pub fn start() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_780_000_000)
}

/// A build that runs for part of the time.
fn building(second: u64) -> f32 {
    let at = second as f32 % 300.;
    (1. - ((at - 150.) / 40.).powi(4)).max(0.)
}

/// The computer `second`s after it was first looked at.
pub fn at(second: u64) -> Snapshot {
    let build = building(second);
    let mut machine = Machine {
        second,
        procs: Vec::new(),
    };
    processes(&mut machine, build);
    let look = second / LOOK;
    let mut snap = Snapshot {
        t: start() + Duration::from_secs(second),
        procs: machine.procs,
        containers: [(
            POSTGRES_ID.into(),
            syswatch_core::collect::DockerMetadata {
                name: "storefront-db-1".into(),
                image: "postgres:17".into(),
                compose_project: "storefront".into(),
                compose_service: "db".into(),
            },
        )]
        .into(),
        net_rates_estimated: false,
        ..Snapshot::default()
    };
    snap.host.hostname = "studio".into();
    snap.host.os = "Linux".into();
    snap.host.home = Some(HOME.into());
    snap.host.cpu_model = "Ryzen 9 9950X 16-Core Processor".into();
    snap.host.cpu_cores = CORES as u32;
    snap.host.uptime_secs = 9 * 86_400 + 4 * 3_600 + second;
    let total: f32 = snap.procs.iter().map(|process| process.cpu_pct).sum();
    let usage =
        (total / CORES as f32 + 4. + wave(second, 4) * 2. + noise(second, 1) * 3.).clamp(1., 99.);
    snap.cpu.usage_pct = usage;
    snap.cpu.load_1 = usage * CORES as f32 / 100. + 0.4;
    snap.cpu.per_core = (0..CORES as u32)
        .map(|core| (usage * (1. + noise(second, core * 3) * 0.6)).clamp(1., 100.))
        .collect();
    snap.mem.total_bytes = 64 * GIB;
    let resident: u64 = snap.procs.iter().map(|process| process.mem_rss).sum();
    snap.mem.used_bytes = resident + 5 * GIB + (build * 3. * GIB as f32) as u64;
    snap.mem.available_bytes = snap.mem.total_bytes - snap.mem.used_bytes;
    snap.mem.swap_total_bytes = 8 * GIB;
    snap.mem.swap_used_bytes = 96 * MIB;
    let burst = wave(look / 4, 9).max(0.).powi(6);
    snap.net = vec![InterfaceTick {
        name: "enp5s0".into(),
        is_up: true,
        rx_rate: f64::from(0.4 + noise(second, 2).abs() + burst * 22.) * 1e6,
        tx_rate: f64::from(0.1 + noise(second / 2, 8).abs() * 0.5) * 1e6,
        ..InterfaceTick::default()
    }];
    snap.disk_io.read_rate = f64::from(1. + noise(second / 3, 3).abs() * 18.) * 1e6;
    snap.disk_io.write_rate = f64::from(
        2. + build * 120. * (1. + noise(second / 2, 6) * 0.5) + noise(second, 6).abs() * 14.,
    ) * 1e6;
    snap.disks = [
        ("/", "nvme0n1p2", 1_900, 61.),
        ("/data", "nvme1n1", 3_800, 83.),
    ]
    .map(|(mount, device, gib, pct)| DiskUsageTick {
        mount_point: mount.into(),
        device: device.into(),
        fs_type: "ext4".into(),
        total_bytes: gib * GIB,
        used_bytes: (gib as f32 * pct / 100.) as u64 * GIB,
        usage_pct: pct,
        ..DiskUsageTick::default()
    })
    .to_vec();
    snap.power.thermal_zones = vec![ThermalZone {
        name: "cpu".into(),
        temp_c: 46. + usage * 0.38,
    }];
    snap.power.fans = vec![FanTick {
        name: "cpu".into(),
        rpm: 900 + (usage * 9.) as u32,
        ..FanTick::default()
    }];
    snap.pressure = Some(PressureTick {
        cpu_some: build * 14.,
        ..PressureTick::default()
    });
    snap
}

/// Browser tabs close while a build starts more workers.
pub fn churn(mut snap: Snapshot, started: u32, mut exited: u32) -> Snapshot {
    snap.t += Duration::from_secs(1);
    snap.procs.retain(|process| {
        if process.name == "Isolated Web Co" && exited > 0 {
            exited -= 1;
            return false;
        }
        true
    });
    let mut pid = snap
        .procs
        .iter()
        .map(|process| process.pid)
        .max()
        .unwrap_or(0);
    let worker = snap
        .procs
        .iter()
        .find(|process| process.name == "chrome-headless")
        .cloned();
    if let Some(worker) = worker {
        for _ in 0..started {
            pid += 1;
            snap.procs.push(ProcTick {
                pid,
                start_time: Some(snap.t),
                cpu_pct: 0.,
                mem_rss: MIB,
                ..worker.clone()
            });
        }
    }
    snap
}

fn processes(machine: &mut Machine, build: f32) {
    let system = Place {
        scope: ProcessScope::System,
        user: "root",
        ..Place::nowhere()
    };
    let init = machine.add(
        0,
        "systemd",
        "/usr/lib/systemd/systemd",
        &system,
        load(0.4, 14 * MIB),
    );
    machine.add(
        init,
        "dbus-daemon",
        "/usr/bin/dbus-daemon",
        &system,
        load(0.2, 7 * MIB),
    );
    machine.add(init, "sshd", "/usr/sbin/sshd", &system, load(0., 9 * MIB));
    storefront(machine, init, build);
    api(machine, init, build);
    for (repo, checkout, editor) in [
        (
            "acme/design-system",
            "/home/robin/code/design-system",
            false,
        ),
        (
            "acme/infrastructure",
            "/home/robin/code/infrastructure",
            true,
        ),
        ("robin/dotfiles", "/home/robin/.dotfiles", false),
        ("robin/recipes", "/home/robin/code/recipes", true),
        ("robin/photo-tools", "/home/robin/code/photo-tools", false),
    ] {
        let place = Place::repo(repo, checkout);
        let shell = machine.add(init, "zsh", "/usr/bin/zsh", &place, load(0., 8 * MIB));
        if editor {
            let editor = machine.add(shell, "zed", "/usr/bin/zed", &place, load(6., 410 * MIB));
            machine.add(
                editor,
                "terraform-ls",
                "/usr/bin/terraform-ls",
                &place,
                load(1., 90 * MIB),
            );
        } else {
            machine.add(
                shell,
                "lazygit",
                "/usr/bin/lazygit",
                &place,
                load(0.4, 36 * MIB),
            );
        }
    }
    let folder = |path: &'static str| Place {
        checkout: Some(path),
        ..Place::nowhere()
    };
    let notes = folder("/home/robin/notes");
    let shell = machine.add(init, "zsh", "/usr/bin/zsh", &notes, load(0., 8 * MIB));
    machine.add(
        shell,
        "helix",
        "/usr/bin/helix",
        &notes,
        load(0.6, 58 * MIB),
    );
    let data = folder("/data/datasets/birds");
    let python = machine.add(
        init,
        "python3",
        "/usr/bin/python3",
        &data,
        load(95., 5 * GIB),
    );
    for _ in 0..3 {
        machine.add(
            python,
            "python3",
            "/usr/bin/python3",
            &data,
            load(18., 700 * MIB),
        );
    }
    containers(machine, init);
    let browser = machine.add(
        init,
        "firefox",
        "/usr/lib/firefox/firefox",
        &Place::nowhere(),
        load(22., 900 * MIB),
    );
    for tab in 0..7 {
        let used = load(2. + tab as f32, (180 + tab * 40) * MIB);
        machine.add(
            browser,
            "Isolated Web Co",
            "/usr/lib/firefox/firefox",
            &Place::nowhere(),
            used,
        );
    }
    for (name, exe, used) in [
        ("slack", "/usr/lib/slack/slack", load(3., 620 * MIB)),
        ("spotify", "/usr/bin/spotify", load(2.5, 380 * MIB)),
        ("pipewire", "/usr/bin/pipewire", load(1.5, 40 * MIB)),
        ("caddy", "/usr/bin/caddy", load(0.3, 48 * MIB)),
    ] {
        machine.add(init, name, exe, &Place::nowhere(), used);
    }
    let place = Place::nowhere();
    let syswatch = machine.add(
        init,
        "syswatch-gui",
        "/usr/bin/syswatch-gui",
        &place,
        load(14., 274 * MIB),
    );
    machine.add(
        syswatch,
        "nettop",
        "/usr/bin/nettop",
        &place,
        load(150., 8 * MIB),
    );
}

/// PID of the example SysWatch process itself.
pub fn self_pid(snap: &Snapshot) -> Option<u32> {
    snap.procs
        .iter()
        .find(|process| process.name == "syswatch-gui")
        .map(|process| process.pid)
}

/// A repository with worktrees, one of which is tested deep down.
fn storefront(machine: &mut Machine, init: u32, build: f32) {
    const REPO: &str = "acme/storefront";
    let main = Place::repo(REPO, "/home/robin/code/storefront");
    let editor = machine.add(init, "zed", "/usr/bin/zed", &main, load(14., 780 * MIB));
    let server = machine.add(editor, "node", "/usr/bin/node", &main, load(9., 640 * MIB));
    machine.add(
        server,
        "esbuild",
        "/home/robin/code/storefront/node_modules/esbuild/bin/esbuild",
        &main,
        load(3., 70 * MIB),
    );
    let checkout = Place::repo(REPO, "/home/robin/.worktrees/storefront/checkout-flow");
    let shell = machine.add(init, "zsh", "/usr/bin/zsh", &checkout, load(0., 8 * MIB));
    let agent = machine.add(
        shell,
        "claude",
        "/usr/bin/claude",
        &checkout,
        load(5., 340 * MIB),
    );
    let just = machine.add(agent, "just", "/usr/bin/just", &checkout, load(0., 6 * MIB));
    let script = Place {
        arguments: "-c bun test e2e",
        ..checkout
    };
    let sh = machine.add(just, "dash", "/usr/bin/dash", &script, load(0., 2 * MIB));
    let bun = machine.add(
        sh,
        "bun",
        "/usr/bin/bun",
        &checkout,
        load(20. + 40. * build, 410 * MIB),
    );
    for _ in 0..4 {
        let used = load(24. + 70. * build, 320 * MIB);
        machine.add(
            bun,
            "chrome-headless",
            "/opt/chrome/chrome-headless-shell",
            &checkout,
            used,
        );
    }
    let dark = Place::repo(REPO, "/home/robin/.worktrees/storefront/dark-mode");
    let shell = machine.add(init, "zsh", "/usr/bin/zsh", &dark, load(0., 8 * MIB));
    let agent = machine.add(shell, "codex", "/usr/bin/codex", &dark, load(4., 290 * MIB));
    machine.add(agent, "rg", "/usr/bin/rg", &dark, load(6., 12 * MIB));
    let search = Place::repo(
        REPO,
        "/home/robin/.worktrees/storefront/search-results-page",
    );
    let shell = machine.add(init, "zsh", "/usr/bin/zsh", &search, load(0., 8 * MIB));
    machine.add(shell, "vite", "/usr/bin/node", &search, load(5., 480 * MIB));
}

/// A repository that is built now and then.
fn api(machine: &mut Machine, init: u32, build: f32) {
    let api = Place::repo("acme/api", "/home/robin/code/api");
    let shell = machine.add(init, "zsh", "/usr/bin/zsh", &api, load(0., 8 * MIB));
    let editor = machine.add(init, "zed", "/usr/bin/zed", &api, load(8., 620 * MIB));
    machine.add(
        editor,
        "rust-analyzer",
        "/usr/bin/rust-analyzer",
        &api,
        load(16., 2 * GIB),
    );
    let cargo = machine.add(
        shell,
        "cargo",
        "/usr/bin/cargo",
        &api,
        load(4. * build, 60 * MIB),
    );
    for _ in 0..4 {
        machine.add(
            cargo,
            "rustc",
            "/usr/bin/rustc",
            &api,
            load(64. * build, 520 * MIB),
        );
    }
}

fn containers(machine: &mut Machine, init: u32) {
    let docker = |id: &'static str| Place {
        container: Some(id),
        user: "root",
        ..Place::nowhere()
    };
    let daemon = machine.add(
        init,
        "dockerd",
        "/usr/bin/dockerd",
        &Place {
            user: "root",
            ..Place::nowhere()
        },
        load(1., 130 * MIB),
    );
    let postgres = docker(POSTGRES_ID);
    let first = machine.add(
        daemon,
        "postgres",
        "/usr/lib/postgresql/bin/postgres",
        &postgres,
        load(7., 260 * MIB),
    );
    for _ in 0..4 {
        machine.add(
            first,
            "postgres",
            "/usr/lib/postgresql/bin/postgres",
            &postgres,
            load(5., 90 * MIB),
        );
    }
    let redis = docker("9c8b7a6f5e4d3c2b1a09f8e7d6c5b4a3928170605f4e3d2c1b0a9f8e7d6c5b4a");
    machine.add(
        daemon,
        "redis-server",
        "/usr/bin/redis-server",
        &redis,
        load(3., 48 * MIB),
    );
}
pub fn disk_usage(root: &std::path::Path) -> std::io::Result<()> {
    for (name, kib) in [
        ("Projects/workbench/build-cache", 960),
        ("Projects/scratch/datasets", 256),
        ("Downloads/sdk.tar", 480),
        ("Library/Caches/toolchain", 320),
        ("Movies/demo.mov", 256),
        ("Documents/notes.txt", 32),
        (".config/preferences.json", 8),
    ] {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, vec![1; kib * 1024])?;
    }
    Ok(())
}

pub fn disk_scan_ssh(home: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let program = home.join("ssh");
    std::fs::write(
        &program,
        r#"#!/bin/sh
for command; do :; done
token=$(printf '%s\n' "$command" | sed -n 's/^token=//p')
test -n "$token" || exit 255
printf '%s\000' "$token"
printf '0 1 1 1 d 8 1700000000 .\0000 1 2 1 d 8 1664000000 ./Projects\0000 1 4 1 d 8 1701000000 ./Downloads\0000 1 6 1 d 8 1708000000 ./Library\000children\000'
printf '0 1 3 1 f 41943040 1676000000 ./Projects/archive\000'
printf '0 1 5 1 f 12582912 1758000000 ./Downloads/sdk.tar\000'
sleep 2
printf '0 1 7 1 f 8388608 1756000000 ./Library/toolchain\000done\000'
"#,
    )?;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))?;
    Ok(program)
}

/// The sessions of the made-up agents: a Claude Code session with subagents that may
/// still run, and a Codex process that only logged its threads.
pub fn sessions(harness: &str, _pid: u32) -> Vec<syswatch_gui::window::Session> {
    use syswatch_gui::window::{Guess, Session};
    let session = |id: &str, name: &str, state: &str, guess, minutes: Option<u64>| Session {
        id: id.into(),
        name: name.into(),
        state: state.into(),
        guess,
        last_activity: minutes.map(|minutes| {
            let at = SystemTime::now() - Duration::from_secs(60 * minutes);
            at.duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as u64)
        }),
    };
    match harness {
        "claude-code" => vec![
            session(
                "5f0c9a2e-checkout-flow",
                "Speed up the checkout tests",
                "working",
                None,
                None,
            ),
            session(
                "agent-a41c7e",
                "Find the slow e2e fixtures",
                "",
                Some(Guess::Unfinished),
                Some(1),
            ),
            session(
                "agent-b93d02",
                "Review the payment form",
                "",
                Some(Guess::Unfinished),
                Some(14),
            ),
        ],
        "codex" => vec![
            session(
                "019a3c1e-dark-mode",
                "Dark mode for the cart",
                "",
                Some(Guess::Logged),
                Some(3),
            ),
            session("019a2f7b-icons", "", "", Some(Guess::Logged), Some(95)),
        ],
        _ => Vec::new(),
    }
}
