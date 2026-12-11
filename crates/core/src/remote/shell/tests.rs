use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use super::*;
use crate::collect::{Collector, Probes};

/// The script, running here as it would elsewhere.
struct Here {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    asked: Vec<String>,
}

impl Here {
    fn new(shell: &str) -> Self {
        Self::with_home(shell, None)
    }

    fn with_home(shell: &str, home: Option<&std::path::Path>) -> Self {
        let script = format!("token=t0k protocol=1 interval=1000\n{SCRIPT}");
        let mut command = Command::new(shell);
        if let Some(home) = home {
            command.env("HOME", home);
        }
        let mut child = command
            .args(["-c", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut here = Self {
            stdin: child.stdin.take().unwrap(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            child,
            asked: Vec::new(),
        };
        while !here.line().starts_with(b"@@t0k host ") {}
        here
    }

    fn line(&mut self) -> Vec<u8> {
        let mut line = Vec::new();
        self.stdout.read_until(b'\n', &mut line).unwrap();
        assert!(!line.is_empty(), "the script ended");
        line
    }
}

#[cfg(target_os = "linux")]
#[test]
fn shell_annotates_a_live_same_account_process_from_a_private_note() {
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join(".cache/syswatch/workloads");
    fs::create_dir_all(&directory).unwrap();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    let pid = std::process::id();
    let stat = fs::read(format!("/proc/{pid}/stat")).unwrap();
    let start = crate::collect::procfs::Stat::read(pid, &stat)
        .unwrap()
        .started;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
    let mut note = serde_json::json!({
        "version": 1, "id": "run", "title": "Integration", "project": "Copper",
        "pid": pid, "start": start, "boot_id": boot.trim(),
    });
    let path = directory.join("run.json");
    fs::write(&path, serde_json::to_vec_pretty(&note).unwrap()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let wrong_name = directory.join("wrong-name.json");
    fs::copy(&path, &wrong_name).unwrap();
    symlink(&path, directory.join("link.json")).unwrap();
    note["id"] = "public".into();
    let public = directory.join("public.json");
    fs::write(&public, serde_json::to_vec(&note).unwrap()).unwrap();
    fs::set_permissions(&public, fs::Permissions::from_mode(0o644)).unwrap();
    let mut here = Here::with_home("sh", Some(home.path()));
    let about = here.ask("about").unwrap();
    let processes = here.ask("processes").unwrap();
    let sections: Vec<_> = processes
        .sections("workload ")
        .map(|(name, _)| name)
        .collect();
    assert_eq!(sections, ["run", "wrong-name"]);
    let result = linux::Counters::default().processes(&processes, &about, &HashMap::new());
    assert_eq!(result.workloads.len(), 1);
    assert_eq!(result.workloads[0].title, "Integration");
    assert!(result.workloads[0].pids.contains(&pid));
}

impl Drop for Here {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Asks for Here {
    fn ask(&mut self, request: &str) -> std::io::Result<Answer> {
        self.asked.push(request.to_owned());
        writeln!(self.stdin, "{request}")?;
        let mut answer = Answer::default();
        loop {
            let line = self.line();
            match line.strip_prefix(b"@@t0k ") {
                Some(b"end\n") => return Ok(answer),
                Some(mark) => answer.section(String::from_utf8_lossy(mark).trim_end()),
                None => answer.text(&line),
            }
        }
    }
}

fn system() -> System {
    if cfg!(target_os = "macos") {
        System::Darwin
    } else {
        System::Linux
    }
}

/// A child that is ended and reaped with the test.
struct Running(Child);

impl Running {
    fn new(command: &mut Command) -> Self {
        Self(command.stdin(Stdio::piped()).spawn().unwrap())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Both ways of measuring must tell the same about the same machine.
#[test]
fn commands_tell_what_the_collector_does() {
    let checkout = tempfile::tempdir().unwrap();
    let repo = git2::Repository::init(checkout.path()).unwrap();
    // Like nothing else on this machine.
    let password = format!("hidden-{}", std::process::id());
    let origin = format!("https://user:{password}@github.com/acme/web.git");
    repo.remote("origin", &origin).unwrap();
    let inside = checkout.path().join("a dir");
    std::fs::create_dir(&inside).unwrap();
    // Something to measure, with arguments that try to pass for the answer.
    let busy = Running::new(
        Command::new("sh")
            .args([
                "-c",
                "while :; do :; done",
                "\n@@t0k end",
                "\n==> /proc/1/cmdline <==\nfake",
            ])
            .current_dir(&inside),
    );
    let mut here = Here::new("sh");
    let mut measured =
        Measured::start(system(), "arch", &mut here, Duration::from_millis(200)).unwrap();
    let mut collector = Collector::new(1000, Probes::APP);
    std::thread::sleep(Duration::from_secs(1));
    let started = std::time::Instant::now();
    let shell = measured.snapshot(&mut here).unwrap();
    let local = collector.sample();
    // A busy machine takes a while between the two.
    let apart = started.elapsed().as_secs() + 5;

    assert_eq!(shell.host.hostname, local.host.hostname);
    assert_eq!(shell.host.cpu_cores, local.host.cpu_cores);
    assert_eq!(shell.host.home, local.host.home);
    // A machine may not tell what it runs.
    assert!(shell.host.os.ends_with("arch"), "{}", shell.host.os);
    let uptimes = (shell.host.uptime_secs, local.host.uptime_secs);
    assert!(
        uptimes.0.abs_diff(uptimes.1) <= apart,
        "{uptimes:?} {apart}"
    );
    let (there, here_total) = (shell.mem.total_bytes, local.mem.total_bytes);
    if system() == System::Linux {
        // A virtual machine can gain or lose usable RAM between these live reads.
        assert!(
            there.abs_diff(here_total) <= here_total / 200,
            "{there} {here_total}"
        );
    } else {
        assert_eq!(there, here_total);
    }
    let gib = 1024 * 1024 * 1024;
    let (there, here_used) = (shell.mem.used_bytes, local.mem.used_bytes);
    assert!(there.abs_diff(here_used) < 2 * gib, "{there} {here_used}");
    assert!(shell.cpu.usage_pct > 0. && shell.cpu.usage_pct <= 100.);
    let names = |snap: &Snapshot| {
        snap.net
            .iter()
            // A control file the local collector takes for an interface.
            .filter(|i| i.name != "bonding_masters")
            .map(|i| (i.name.clone(), i.is_up))
            .collect::<Vec<_>>()
    };
    if system() == System::Linux {
        assert_eq!(names(&shell), names(&local));
        assert_eq!(shell.cpu.per_core.len(), local.cpu.per_core.len());
        assert_eq!(shell.pressure.is_some(), local.pressure.is_some());
        let disks = |snap: &Snapshot| {
            let disks = snap
                .disks
                .iter()
                .filter(|disk| disk.device.starts_with("/dev/"));
            disks
                .map(|disk| (disk.mount_point.clone(), disk.total_bytes, disk.read_only))
                .collect::<Vec<_>>()
        };
        for (point, total, read_only) in disks(&shell) {
            let same = disks(&local).into_iter().find(|disk| disk.0 == point);
            let (_, exact, also) = same.expect(&point);
            // Sizes are told in KiB.
            assert!(exact.abs_diff(total) < 1024, "{point}");
            assert_eq!(read_only, also, "{point}");
        }
    } else {
        assert!(!shell.net.is_empty() && !shell.disks.is_empty());
    }

    let pid = busy.0.id();
    let find = |snap: &Snapshot| {
        let found = snap.procs.iter().find(|p| p.pid == pid);
        found.expect("the busy process").clone()
    };
    let (there, here_too) = (find(&shell), find(&local));
    assert_eq!(there.ppid, here_too.ppid);
    assert_eq!(there.user, here_too.user);
    assert_eq!(there.cwd, here_too.cwd);
    assert_eq!(there.scope, here_too.scope);
    assert_eq!(there.start_time, here_too.start_time);
    assert_eq!(there.project, here_too.project);
    let project = there.project.expect("its checkout");
    assert_eq!(
        (project.host.as_str(), project.repo.as_str()),
        ("github.com", "acme/web")
    );
    assert!(!format!("{shell:?}").contains(&password));
    assert!(there.cpu_pct > 20., "{}", there.cpu_pct);
    assert!(there.mem_rss > 0);
    if system() == System::Darwin {
        // ps names a program as it was started; `sh` there becomes another.
        assert_eq!(there.name, "sh");
    } else {
        assert_eq!(there.name, here_too.name);
        assert_eq!(there.exe, here_too.exe);
        // It only cut itself short, where it made up a header.
        assert!(here_too.cmd.starts_with(&there.cmd) && there.cmd.len() > 10);
        let first = shell.procs.iter().find(|p| p.pid == 1);
        assert!(first.is_none_or(|first| first.cmd != "fake"));
        assert_eq!(there.threads, here_too.threads);
        // Processes come and go between the two.
        let pids = |snap: &Snapshot| {
            snap.procs
                .iter()
                .map(|p| p.pid)
                .collect::<std::collections::HashSet<_>>()
        };
        let (ours, theirs) = (pids(&shell), pids(&local));
        let shared = ours.intersection(&theirs).count();
        assert!(
            shared * 10 >= theirs.len() * 8,
            "{shared} of {}",
            theirs.len()
        );
    }
}

#[test]
fn what_changes_slowly_is_asked_rarely() {
    let mut here = Here::new("sh");
    let mut measured = Measured::start(system(), "", &mut here, Duration::ZERO).unwrap();
    measured.snapshot(&mut here).unwrap();
    here.asked.clear();
    measured.snapshot(&mut here).unwrap();
    assert_eq!(here.asked, ["system"]);
}

/// A host that takes as long to list its processes as they are kept.
struct Slow<'a>(&'a mut Here);

impl Asks for Slow<'_> {
    fn ask(&mut self, request: &str) -> std::io::Result<Answer> {
        let answer = self.0.ask(request);
        if request == "processes" {
            std::thread::sleep(super::PROCESSES);
        }
        answer
    }
}

#[test]
fn processes_are_kept_from_when_they_were_listed() {
    let mut here = Here::new("sh");
    let mut measured = Measured::start(system(), "", &mut here, Duration::ZERO).unwrap();
    here.asked.clear();
    measured.snapshot(&mut Slow(&mut here)).unwrap();
    assert!(here.asked.iter().any(|request| request == "processes"));
    here.asked.clear();
    // Disk usage can become due independently of the process list.
    measured.disks.0 = Some(Instant::now() - DISKS);
    measured.snapshot(&mut Slow(&mut here)).unwrap();
    assert_eq!(here.asked, ["system", "disks"]);
}

#[test]
fn only_the_process_that_was_shown_is_signalled() {
    use std::os::unix::process::ExitStatusExt;
    let mut sleepers = [(); 2].map(|()| Running::new(Command::new("sleep").arg("60")));
    let mut here = Here::new("sh");
    let mut measured = Measured::start(system(), "", &mut here, Duration::ZERO).unwrap();
    measured.snapshot(&mut here).unwrap();
    let target = |pid: u32| {
        let process = measured.processes.1.iter().find(|p| p.pid == pid);
        Target {
            pid,
            start: process.expect("the sleeper").start_time,
            name: "sleep".into(),
        }
    };
    let [first, second] = [target(sleepers[0].0.id()), target(sleepers[1].0.id())];
    let other = Target {
        start: second.start.map(|start| start - Duration::from_secs(60)),
        ..second.clone()
    };
    let init = Target {
        pid: 1,
        start: None,
        name: "init".into(),
    };
    let targets = [first, other, init.clone()];
    let refusals = measured
        .signal(Signal::Terminate, &targets, &mut here)
        .unwrap();
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].target, init);
    let ended = sleepers[0].0.wait().unwrap();
    assert_eq!(ended.signal(), Some(libc::SIGTERM));
    assert_eq!(sleepers[1].0.try_wait().unwrap(), None);

    // The far end checks too: its PID may be another's since.
    measured.began.insert(second.pid, "1".into());
    let targets = [second];
    assert!(measured
        .signal(Signal::Kill, &targets, &mut here)
        .unwrap()
        .is_empty());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(sleepers[1].0.try_wait().unwrap(), None);
}

/// Answers with what it was given.
struct Canned(Vec<(&'static str, Vec<(&'static str, &'static str)>)>);

impl Asks for Canned {
    fn ask(&mut self, request: &str) -> std::io::Result<Answer> {
        let mut answer = Answer::default();
        let found = self.0.iter().find(|(asked, _)| request.starts_with(asked));
        for (title, body) in found.map_or(&[][..], |(_, sections)| sections) {
            answer.section(title);
            answer.text(body.as_bytes());
        }
        Ok(answer)
    }
}

#[test]
fn refusals_are_told_by_their_reason() {
    let mut host = Canned(vec![(
        "signal",
        vec![
            (
                "refused 7 sh: line 9: kill: (7) - Operation not permitted",
                "",
            ),
            ("refused 8 kill: something else", ""),
            ("refused x", ""),
        ],
    )]);
    let mut measured = Measured::start(System::Linux, "", &mut host, Duration::ZERO).unwrap();
    let targets = [7, 8].map(|pid| Target {
        pid,
        start: None,
        name: "x".into(),
    });
    for target in &targets {
        measured.began.insert(target.pid, "5".into());
        measured.processes.1.push(ProcTick {
            pid: target.pid,
            ..ProcTick::default()
        });
    }
    let refusals = measured.signal(Signal::Kill, &targets, &mut host).unwrap();
    let reasons: Vec<_> = refusals.iter().map(|r| r.reason.as_str()).collect();
    assert_eq!(reasons, ["permission denied", "something else"]);
}

#[test]
fn a_machine_that_says_nothing_shows_nothing() {
    for system in [System::Linux, System::Darwin] {
        let mut host = Canned(Vec::new());
        let mut measured = Measured::start(system, "arch", &mut host, Duration::ZERO).unwrap();
        let snap = measured.snapshot(&mut host).unwrap();
        assert!(snap.procs.is_empty() && snap.disks.is_empty() && snap.net.is_empty());
        assert_eq!(snap.cpu.usage_pct, 0.);
        assert!(snap.pressure.is_none());
        assert!(snap.t > SystemTime::UNIX_EPOCH);
    }
}

#[test]
fn shell_container_names_follow_verified_membership_and_reuse_the_first_lookup() {
    const ID: &str = "abababababababababababababababababababababababababababababababab";
    let files = format!(
        "==> /proc/5/stat <==\n5 (cache) S 1 5 5 0 -1 0 0 0 0 0 10 5 0 0 20 0 3 0 700 4096 2\n\
         \n==> /proc/5/cgroup <==\n0::/docker/{ID}\n"
    );
    let metadata = format!("[\"{ID}\",\"cache-1\",\"redis:7\",\"store\",\"cache\"]\n");
    struct Host<'a> {
        files: &'a str,
        metadata: &'a str,
        listings: usize,
    }
    impl Asks for Host<'_> {
        fn ask(&mut self, request: &str) -> std::io::Result<Answer> {
            let mut answer = Answer::default();
            match request.split_once(' ').map_or(request, |(name, _)| name) {
                "processes" => {
                    answer.section("files");
                    answer.text(self.files.as_bytes());
                }
                "containers" => {
                    self.listings += 1;
                    answer.section("containers");
                    answer.text(self.metadata.as_bytes());
                }
                _ => {}
            }
            Ok(answer)
        }
    }
    let mut host = Host {
        files: &files,
        metadata: &metadata,
        listings: 0,
    };
    let mut measured = Measured::start(System::Linux, "", &mut host, Duration::ZERO).unwrap();
    let snap = measured.snapshot(&mut host).unwrap();
    let container = &snap.containers[ID];
    assert_eq!(container.name, "cache-1");
    assert_eq!(container.compose_service, "cache");
    assert_eq!(host.listings, 1);
    host.files = "";
    measured.processes.0 = None;
    assert!(measured.snapshot(&mut host).unwrap().containers.is_empty());
    assert_eq!(host.listings, 1);
}

#[test]
fn shell_docker_queries_local_sockets_with_a_read_deadline_and_fixed_columns() {
    use std::os::unix::net::UnixListener;

    let root = tempfile::tempdir().unwrap();
    let socket = root.path().join("docker.sock");
    let _listener = UnixListener::bind(&socket).unwrap();
    let endpoint = format!("unix://{}", socket.display());
    let script = format!(
        r#"uname() {{ echo Linux; }}
timeout() {{ test "$1 $2 $3" = '-k 1 2' && shift 3 && "$@"; }}
docker() {{ printf '%s\n' "$@"; }}
syswatch() {{ return 1; }}
token=t0k protocol=1 interval=1000
printf 'containers %s\n' "$format" | (
{SCRIPT}
)
"#
    );
    for configured in [endpoint.as_str(), "tcp://other.example:1234"] {
        let result = Command::new("sh")
            .args(["-c", &script])
            .env("HOME", root.path())
            .env("DOCKER_HOST", configured)
            .env("XDG_RUNTIME_DIR", root.path())
            .env("format", DOCKER_FORMAT)
            .output()
            .unwrap();
        assert!(result.status.success());
        let answer = String::from_utf8(result.stdout).unwrap();
        let expected = format!("--host\n{endpoint}\nps\n--no-trunc\n--format\n{DOCKER_FORMAT}\n");
        assert_eq!(answer.matches(&expected).count(), 1, "{answer}");
        assert!(!answer.contains("tcp://"), "{answer}");
    }
}

#[test]
fn pressure_is_told_only_where_the_machine_has_it() {
    let system = |pressure: &'static str| {
        let sections = ["pressure cpu", "pressure memory", "pressure io"]
            .into_iter()
            .map(|title| (title, pressure))
            .collect();
        let mut host = Canned(vec![("system", sections)]);
        let mut measured = Measured::start(System::Linux, "", &mut host, Duration::ZERO).unwrap();
        measured.snapshot(&mut host).unwrap().pressure
    };
    // A missing file leaves only the line its section began on.
    assert!(system("\n").is_none());
    let told = system("some avg10=1.50 avg60=0 avg300=0 total=1\n").unwrap();
    assert_eq!(told.cpu_some, 1.5);
}

#[test]
fn headers_a_process_made_up_are_not_believed() {
    let id = "a1".repeat(32);
    let cgroup: &'static str = format!("0::/docker/{id}\n").leak();
    let files: &'static str = format!(
        "==> /proc/5/stat <==\n5 (we (ird)) S 1 5 5 0 -1 0 0 0 0 0 10 5 0 0 20 0 3 0 700 4096 2\n\
         \n==> /proc/5/cmdline <==\nevil\0\n==> /proc/6/cmdline <==\nfake\0\
         \n==> /proc/5/cgroup <==\n{cgroup}\
         \n==> /proc/6/stat <==\n6 (good) R 1 6 6 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 800 4096 1\n\
         \n==> /proc/6/cmdline <==\n/bin/good\0--flag\0\
         \n==> /proc/7/stat <==\n9 (liar) R 1 6 6 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 800 4096 1\n\
         \n==> /proc/8/stat <==\n8 (kthread) S 2 0 0 0 -1 2129984 0 0 0 0 1 1 0 0 20 0 1 0 9 0 0\n"
    )
    .leak();
    let mut host = Canned(vec![
        (
            "about",
            vec![(
                "passwd",
                "root:x:0:0::/:/bin/sh\nalex:x:1000:1000::/home/alex:/bin/sh\n",
            )],
        ),
        (
            "system",
            vec![
                ("stat", "cpu 1 1 1 1\ncpu0 10 0 10 80 0 0 0 0\nbtime 1000\n"),
                ("uptime", "50.0 1\n"),
            ],
        ),
        (
            "processes",
            vec![
                ("uptime", "50.0 1\n"),
                ("users", "1000 /proc/5\n1234 /proc/6\n"),
                (
                    "links",
                    "lrwx 1 0 0 0 Jan 1 00:00 /proc/5/exe -> /usr/bin/we -> ird\n\
                     lrwx 1 0 0 0 Jan 1 00:00 /proc/5/cwd -> /work/a b\n\
                     lrwx 1 0 0 0 Jan 1 00:00 /proc/5/root -> /\nls: cannot read\n\
                     lrwx 1 0 0 0 Jan 1 00:00 /proc/6/exe -> /bin/good\n\
                     lrwx 1 0 0 0 Jan 1 00:00 /proc/6/exe -> /bin/made-up\n",
                ),
                ("files", files),
            ],
        ),
    ]);
    let mut measured = Measured::start(System::Linux, "", &mut host, Duration::ZERO).unwrap();
    let snap = measured.snapshot(&mut host).unwrap();
    let mut pids: Vec<_> = snap.procs.iter().map(|p| p.pid).collect();
    pids.sort_unstable();
    assert_eq!(pids, [5, 6], "neither a liar nor a kernel thread");
    let of = |pid| snap.procs.iter().find(|p| p.pid == pid).unwrap();
    assert_eq!(of(5).name, "we (ird)");
    assert_eq!(of(5).user, "alex");
    assert_eq!(of(5).exe.as_deref(), Some("/usr/bin/we -> ird"));
    assert_eq!(of(5).cwd.as_deref(), Some("/work/a b"));
    assert_eq!(of(5).cmd, "evil");
    assert_eq!(of(5).docker_container.as_deref(), Some(id.as_str()));
    assert_eq!((of(5).mem_rss, of(5).threads), (8192, Some(3)));
    let began = SystemTime::UNIX_EPOCH + Duration::from_secs(1007);
    assert_eq!(of(5).start_time, Some(began));
    assert_eq!(of(6).cmd, "", "two claim to be it");
    assert_eq!(of(6).user, "1234");
    assert_eq!(of(6).exe, None);
}

#[test]
fn directories_that_cannot_be_sent_are_not_looked_up() {
    for path in [
        "/",
        "relative",
        "/a\nb",
        "/a ",
        "/gone (deleted)",
        "/a\u{1b}",
    ] {
        assert!(!can_look_up(path), "{path:?}");
    }
    assert!(can_look_up("/work/a b\\c$(id)`id`"));
}

/// A directory is data to the far end, never a command.
#[test]
fn directories_are_never_run() {
    let root = tempfile::tempdir().unwrap();
    let odd = root.path().join("a $(touch x) `touch y`; touch z");
    std::fs::create_dir(&odd).unwrap();
    git2::Repository::init(&odd).unwrap();
    let mut here = Here::new("sh");
    let answer = here.ask(&format!("repository {}", odd.display())).unwrap();
    let found = repository(&answer).expect("a repository without an origin");
    assert_eq!(
        found.checkout,
        odd.canonicalize().unwrap().display().to_string()
    );
    assert_eq!(found.host, "");
    assert_eq!(std::fs::read_dir(&odd).unwrap().count(), 1, "something ran");
    let outside = here.ask("repository /").unwrap();
    assert!(repository(&outside).is_none());
}

#[test]
fn worktrees_share_their_origin() {
    let root = tempfile::tempdir().unwrap();
    let main = root.path().join("main");
    std::fs::create_dir(&main).unwrap();
    let repo = git2::Repository::init(&main).unwrap();
    repo.remote("origin", "git@example.com:team/app.git")
        .unwrap();
    let signature = git2::Signature::now("a", "a@example.com").unwrap();
    let tree = repo
        .find_tree(repo.index().unwrap().write_tree().unwrap())
        .unwrap();
    repo.commit(Some("HEAD"), &signature, &signature, "a", &tree, &[])
        .unwrap();
    let other = root.path().join("other");
    repo.worktree("other", &other, None).unwrap();
    let mut here = Here::new("sh");
    let answer = here
        .ask(&format!("repository {}", other.display()))
        .unwrap();
    let found = repository(&answer).expect("a worktree");
    assert_eq!(
        (found.host.as_str(), found.repo.as_str()),
        ("example.com", "team/app")
    );
    assert!(found.checkout.ends_with("/other"));
}
