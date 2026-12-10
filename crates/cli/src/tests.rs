use super::*;
use std::io;
use syswatch_core::collect::{ProcTick, ProjectIdentity};

const GIB: u64 = 1024 * 1024 * 1024;

fn process(pid: u32, ppid: u32, name: &str, cpu: f32, memory: u64) -> ProcTick {
    ProcTick {
        pid,
        ppid,
        name: name.into(),
        exe: Some(format!("/usr/bin/{name}")),
        cpu_pct: cpu,
        mem_rss: memory,
        project: Some(ProjectIdentity {
            host: "github.com".into(),
            repo: "owner/repo".into(),
            checkout: "/work/repo".into(),
        }),
        cwd: Some("/work/repo".into()),
        ..Default::default()
    }
}

fn machine() -> Snapshot {
    let mut snap = Snapshot::default();
    snap.host.hostname = "box".into();
    snap.cpu.usage_pct = 43.7;
    snap.cpu.per_core = vec![0.0; 4];
    snap.mem.used_bytes = 34 * GIB;
    snap.mem.total_bytes = 124 * GIB;
    snap.procs = vec![
        process(10, 1, "zed", 160.0, 2 * GIB),
        process(11, 10, "helper", 2.0, 512 * 1024 * 1024),
    ];
    snap
}

fn environment(mode: Mode, color: bool) -> Environment {
    Environment { mode, color }
}

fn no_phone() -> Result<phone::Here, Failure> {
    panic!("no phone is paired here")
}

fn output(args: &[&str], environment: Environment) -> Result<String, Failure> {
    let mut out = Vec::new();
    let args = std::iter::once("syswatch").chain(args.iter().copied());
    run(
        args,
        environment,
        |_| machine(),
        no_phone,
        io::empty(),
        &mut out,
    )?;
    Ok(String::from_utf8(out).unwrap())
}

#[test]
fn bash_completion_includes_skill_install_in_both_modes() {
    let human = output(&["completion", "bash"], environment(Mode::Human, false)).unwrap();
    assert!(human.contains("complete "));
    assert!(human.contains("install"));
    let agent = output(&["completion", "bash"], environment(Mode::Agent, false)).unwrap();
    assert_eq!(human, agent);
}

#[test]
fn agents_get_one_bullet_per_row_of_the_expanded_tree() {
    let text = output(&["procs", "tree"], environment(Mode::Agent, true)).unwrap();
    assert_eq!(
        text,
        "host:box groups:1 pids:2 cpu:43.7% mem:34.0GB/124.0GB\n\
         - owner/repo procs:2 cpu:40% mem:2.5GB\n \
         - /work/repo procs:2 cpu:40% mem:2.5GB\n  \
         - zed procs:2 cpu:40% mem:2.5GB\n   \
         - zed pid:10 cpu:40% mem:2.0GB\n   \
         - helper pid:11 cpu:0% mem:512.0MB\n"
    );
}

#[test]
fn people_get_the_dense_columns_with_branch_lines() {
    let text = output(&["procs", "tree"], environment(Mode::Human, false)).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[0],
        "box  1 group · 2 PIDs · cpu 43.7% · mem 34.0 GB / 124.0 GB"
    );
    assert_eq!(
        lines[2].split_whitespace().collect::<Vec<_>>(),
        ["APPLICATION", "/", "PROJECT", "PROCS", "PID", "CPU", "MEM"]
    );
    assert!(lines[3].contains("owner/repo"), "{text}");
    assert!(lines[4].starts_with("└─ \u{f07c}  /work/repo"), "{text}");
    assert!(
        lines[6].starts_with("      ├─ ")
            && lines[6]
                .split_whitespace()
                .collect::<Vec<_>>()
                .ends_with(&["1", "10", "40%", "2.0", "GB"]),
        "{text}"
    );
    assert!(lines[7].ends_with("512.0 MB"), "{text}");
    assert!(!text.contains('\x1b'), "{text}");
    assert!(lines.iter().all(|line| line.trim_end() == *line));
    // Columns line up under their headers.
    let ends: Vec<_> = lines[2..].iter().map(|l| l.chars().count()).collect();
    assert!(ends.windows(2).all(|pair| pair[0] == pair[1]), "{text}");
}

#[test]
fn human_summary_matches_each_count() {
    let mut snap = machine();
    for (pids, counts) in [(1, "1 group · 1 PID"), (0, "0 groups · 0 PIDs")] {
        snap.procs.truncate(pids);
        let mut out = Vec::new();
        tree::write(&snap, environment(Mode::Human, false), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text
            .lines()
            .next()
            .unwrap()
            .starts_with(&format!("box  {counts} ·")));
    }
}

#[test]
fn colour_marks_tones_without_changing_the_text() {
    let busy = output(&["procs", "tree"], environment(Mode::Human, true)).unwrap();
    let guided = busy.lines().nth(4).unwrap();
    assert!(
        guided.starts_with("\x1b[90m└─ \x1b[0m\x1b[31m"),
        "{guided:?}"
    );
    let plain = output(&["procs", "tree"], environment(Mode::Human, false)).unwrap();
    let coloured = output(&["procs", "tree"], environment(Mode::Human, true)).unwrap();
    for code in ["90", "31", "32", "33", "36", "1"] {
        assert!(coloured.contains(&format!("\x1b[{code}m")), "{code}");
    }
    let mut stripped = coloured;
    for code in ["90", "31", "32", "33", "36", "1", "0"] {
        stripped = stripped.replace(&format!("\x1b[{code}m"), "");
    }
    let trimmed = |text: &str| {
        text.lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(trimmed(&stripped), trimmed(&plain));
}

#[test]
fn the_interval_reaches_the_sampler_and_is_bounded() {
    let mut asked = None;
    run(
        ["syswatch", "procs", "tree", "--interval", "250"],
        environment(Mode::Agent, false),
        |interval| {
            asked = Some(interval);
            machine()
        },
        no_phone,
        io::empty(),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(asked, Some(Duration::from_millis(250)));
    for bad in ["99", "5001", "soon"] {
        let failure = output(
            &["procs", "tree", "--interval", bad],
            environment(Mode::Agent, false),
        )
        .unwrap_err();
        assert_eq!(failure.status(), 2);
        assert!(failure.message(Mode::Agent).contains(bad));
    }
}

#[test]
fn help_is_a_tree_for_people_and_alerts_agents_first() {
    for args in [
        &["--help"][..],
        &["procs", "--help"],
        &["procs", "tree", "--help"],
    ] {
        let human = output(args, environment(Mode::Human, false)).unwrap();
        assert!(!human.starts_with("ALERT"), "{human}");
        let agent = output(args, environment(Mode::Agent, false)).unwrap();
        assert!(
            agent.starts_with("ALERT: Agents must read `AGENT=1 syswatch skill`"),
            "{agent}"
        );
    }
    let root = output(&["--help"], environment(Mode::Human, false)).unwrap();
    assert!(root.contains("╰─ tree"), "{root}");
    let version = output(&["--version"], environment(Mode::Agent, false)).unwrap();
    assert_eq!(version, format!("syswatch {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn unknown_commands_are_usage_errors() {
    for args in [
        &["nope"][..],
        &["procs", "nope"],
        &["skill", "nope"],
        &[],
        &["procs"],
    ] {
        let failure = output(args, environment(Mode::Human, false)).unwrap_err();
        assert_eq!(failure.status(), 2, "{args:?}");
    }
    assert_eq!(unhandled(&ArgMatches::default()).status(), 2);
}

const SKILL: &str = "Install the syswatch skill using the Skills CLI:

  npx skills add alexgorbatchev/syswatch --skill syswatch

Skill:

  https://github.com/alexgorbatchev/syswatch/tree/main/skills/syswatch
";

#[test]
fn the_skill_command_is_identical_in_both_modes() {
    for mode in [Mode::Human, Mode::Agent] {
        assert_eq!(output(&["skill"], environment(mode, false)).unwrap(), SKILL);
    }
}

#[test]
fn the_published_skill_covers_the_whole_interface() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../skills/syswatch/SKILL.md"
    );
    let skill = std::fs::read_to_string(path).unwrap();
    assert!(skill.contains("\nname: syswatch\n"));
    let missing =
        cli_command_kit::skill_omissions(&command(Mode::Agent).unwrap(), &help_options(), &skill);
    assert!(missing.is_empty(), "{missing:?}");
}

struct Broken(io::ErrorKind);

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(self.0.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Err(self.0.into())
    }
}

#[test]
fn output_failures_are_reported_but_a_closed_pipe_is_not() {
    let attempt = |args: &[&str], mode, kind| {
        run(
            args.iter().copied(),
            environment(mode, false),
            |_| machine(),
            no_phone,
            io::empty(),
            &mut Broken(kind),
        )
        .unwrap_err()
    };
    for mode in [Mode::Human, Mode::Agent] {
        for args in [
            &["syswatch", "procs", "tree"][..],
            &["syswatch", "--help"],
            &["syswatch", "skill"],
        ] {
            assert_eq!(attempt(args, mode, io::ErrorKind::StorageFull).status(), 1);
        }
    }
    let tree = ["syswatch", "procs", "tree"];
    let full = attempt(&tree, Mode::Agent, io::ErrorKind::StorageFull);
    assert!(full
        .message(Mode::Agent)
        .starts_with("ERR: cannot write output"));
    assert!(full
        .message(Mode::Human)
        .starts_with("[ERROR] cannot write"));
    let closed = attempt(&tree, Mode::Human, io::ErrorKind::BrokenPipe);
    assert_eq!(
        (closed.status(), closed.message(Mode::Human)),
        (0, String::new())
    );
}

#[test]
fn errors_fold_the_home_directory() {
    let home = std::env::var("HOME").unwrap();
    let failure = Failure::Other(anyhow::anyhow!("cannot read {home}/file"));
    assert_eq!(failure.message(Mode::Agent), "ERR: cannot read ~/file\n");
    assert_eq!(failure.status(), 1);
}

#[test]
fn a_real_sample_contains_this_process() {
    let snap = sample(Duration::from_millis(200));
    assert!(snap.procs.iter().any(|p| p.pid == std::process::id()));
}

#[test]
fn serving_greets_and_ends_with_its_input() {
    let text = output(
        &["serve", "--interval", "100"],
        environment(Mode::Agent, false),
    )
    .unwrap();
    let first = text.lines().next().unwrap();
    let reply: remote::Reply = serde_json::from_str(first).unwrap();
    assert!(matches!(reply, remote::Reply::Hello { .. }), "{first}");
}

#[test]
fn a_check_tells_whether_the_protocol_is_spoken() {
    let check = |protocol: &str| {
        output(
            &["serve", "--protocol", protocol, "--check"],
            environment(Mode::Agent, false),
        )
    };
    assert_eq!(check(&remote::PROTOCOL.to_string()).unwrap(), "");
    let newer = (remote::PROTOCOL + 1).to_string();
    assert_eq!(check(&newer).unwrap_err().status(), 2);
    assert_eq!(check("0").unwrap_err().status(), 2);
}
