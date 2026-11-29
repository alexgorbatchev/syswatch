use super::*;
use crate::collect::{ProcTick, ProcessScope, ProjectIdentity};
use crate::process_tree::Step;

fn process(pid: u32, ppid: u32, name: &str, cpu: f32) -> ProcTick {
    ProcTick {
        pid,
        ppid,
        name: name.into(),
        exe: Some(format!("/usr/bin/{name}")),
        cmd: format!("/usr/bin/{name} --flag"),
        user: "alex".into(),
        cpu_pct: cpu,
        mem_rss: 512 * 1024 * 1024,
        state: 'S',
        ..Default::default()
    }
}

fn in_project(mut process: ProcTick) -> ProcTick {
    process.cwd = Some("/work/repo/sub".into());
    process.project = Some(ProjectIdentity {
        host: "github.com".into(),
        repo: "owner/repo".into(),
        checkout: "/work/repo".into(),
    });
    process
}

fn snapshot(procs: Vec<ProcTick>) -> Snapshot {
    let mut snap = Snapshot {
        procs,
        ..Default::default()
    };
    snap.cpu.per_core = vec![0.0; 4];
    snap
}

/// A project running one tool with two helpers, a container and a system helper.
fn machine() -> Snapshot {
    let mut container = process(20, 1, "postgres", 48.0);
    container.docker_container = Some("abcdef123456789".into());
    let mut system = process(30, 1, "sshd", 0.0);
    system.scope = ProcessScope::System;
    snapshot(vec![
        in_project(process(10, 1, "zed", 80.0)),
        in_project(process(11, 10, "rust-analyzer", 60.0)),
        in_project(process(12, 10, "rust-analyzer", 8.0)),
        container,
        system,
    ])
}

fn outline(rows: &[ProcessRow]) -> Vec<String> {
    rows.iter()
        .map(|row| format!("{}{}", "  ".repeat(row.depth), row.text()))
        .collect()
}

#[test]
fn the_expanded_table_shows_every_branch_of_the_dense_tree() {
    let table = ProcessTable::expanded(&machine());
    assert_eq!(
        outline(&table.rows),
        [
            "owner/repo",
            "  /work/repo",
            "    zed",
            "      zed",
            "      rust-analyzer",
            "        rust-analyzer",
            "        rust-analyzer",
            "Docker",
            "  container abcdef123456",
            "    postgres",
            "sshd [system]",
        ]
    );
    assert_eq!((table.groups, table.pids), (3, 5));
    let pids: Vec<_> = table.rows.iter().filter_map(|row| row.pid).collect();
    assert_eq!(pids, [10, 11, 12, 20, 30]);
    assert!(table.rows.iter().all(|r| r.pid.is_none() == r.expandable));
    assert_eq!(table.selected, None);
}

#[test]
fn rows_carry_whole_machine_cpu_memory_and_tones() {
    let table = ProcessTable::expanded(&machine());
    let repo = &table.rows[0];
    assert_eq!(repo.cpu, Span::new("37%", Tone::Warn));
    assert_eq!(repo.memory, Span::new("1.5 GB", Tone::Memory));
    assert_eq!((repo.count, repo.tone()), (3, Tone::Critical));
    assert_eq!(repo.icon, '\u{e725}');
    let container = &table.rows[8];
    assert_eq!(
        container.label,
        [
            Span::new("container ", Tone::Primary),
            Span::new("abcdef123456", Tone::Muted)
        ]
    );
    let system = table.rows.last().unwrap();
    assert_eq!(system.label[1], Span::new(" [system]", Tone::Muted));
    assert_eq!(system.memory, Span::new("512.0 MB", Tone::Muted));
    assert_eq!(system.cpu.tone, Tone::Good);
}

#[test]
fn an_unknown_core_count_reports_no_percentage() {
    let mut snap = machine();
    snap.cpu.per_core.clear();
    let table = ProcessTable::expanded(&snap);
    assert_eq!(table.rows[0].cpu, Span::new("n/a", Tone::Muted));
    assert_eq!(table.rows[0].tone(), Tone::Muted);
}

#[test]
fn deleted_executables_stay_marked_but_quiet() {
    let mut process = process(1, 0, "worker", 50.0);
    process.exe = Some("/opt/worker (deleted)".into());
    let table = ProcessTable::expanded(&snapshot(vec![process]));
    assert_eq!(
        table.rows[0].label,
        [
            Span::new("worker ", Tone::Primary),
            Span::new("(deleted)", Tone::Muted)
        ]
    );
}

#[test]
fn expansion_opens_folders_and_selection_survives_reordering() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    let table = ProcessTable::navigable(&snap, &forest, &mut state);
    assert_eq!(table.rows.len(), 3);
    assert_eq!(table.selected, Some(0));
    assert!(table.rows[0].expandable && !table.rows[0].expanded);

    let keys: Vec<_> = table.rows.iter().map(|r| r.key.clone()).collect();
    state.step(&keys, Step::Toggle);
    let table = ProcessTable::navigable(&snap, &forest, &mut state);
    assert_eq!(table.rows[1].icon, FOLDER);
    let keys: Vec<_> = table.rows.iter().map(|r| r.key.clone()).collect();
    state.step(&keys, Step::Next(1));
    state.step(&keys, Step::Toggle);
    let table = ProcessTable::navigable(&snap, &forest, &mut state);
    assert_eq!(table.rows[1].icon, FOLDER_OPEN);
    assert_eq!(table.selected, Some(1));

    let mut busier = machine();
    busier.procs[3].cpu_pct = 390.0;
    let table = ProcessTable::navigable(&busier, &Forest::new(&busier), &mut state);
    assert_eq!(table.rows[0].text(), "Docker");
    assert_eq!(table.rows[table.selected.unwrap()].text(), "/work/repo");
}

#[test]
fn an_empty_machine_has_no_selection() {
    let snap = snapshot(Vec::new());
    let table = ProcessTable::navigable(&snap, &Forest::new(&snap), &mut TreeState::default());
    assert_eq!(table, ProcessTable::default());
}

fn details_for(snap: &Snapshot, find: impl Fn(&TreeRow<'_>) -> bool) -> Details {
    let forest = Forest::new(snap);
    let tree = Tree::new(snap, &forest, GroupMode::Project, Metric::Cpu);
    let rows = tree.expanded_rows(&tree.groups(None));
    details(
        rows.iter().find(|row| find(row)).expect("row"),
        snap.host.home.as_deref(),
    )
}

#[test]
fn group_details_list_owners_and_executables() {
    let mut snap = machine();
    snap.procs[2].user.clear();
    let found = details_for(&snap, |row| row.depth == 0 && row.count == 3);
    assert_eq!(found.summary, "owner/repo · 3 processes · owners ?, alex");
    let single = details_for(&snap, |row| row.process.is_none() && row.count == 1);
    assert!(
        single.summary.contains(" · 1 process · "),
        "{}",
        single.summary
    );
    assert_eq!(
        found.context,
        "executables /usr/bin/rust-analyzer, /usr/bin/zed"
    );
    let container = details_for(&snap, |row| matches!(row.key, RowKey::Container(_)));
    assert!(container
        .context
        .starts_with("container abcdef123456789 · "));
}

#[test]
fn process_details_name_the_owning_tool_and_parent() {
    let found = details_for(&machine(), |row| row.process.is_some_and(|p| p.pid == 11));
    assert_eq!(
        found.summary,
        "rust-analyzer · pid 11 · ppid 10 · user alex · · threads · state S · virt 0 B"
    );
    assert_eq!(
        found.context,
        "cwd /work/repo/sub · tool zed (10) · rust-analyzer --flag"
    );
    let mut snap = machine();
    snap.procs[3].threads = Some(7);
    snap.procs[3].exe = None;
    let container = details_for(&snap, |row| row.process.is_some_and(|p| p.pid == 20));
    assert!(container.summary.contains("7 threads"));
    assert!(container
        .context
        .starts_with("container abcdef123456789 · cwd ·"));
    assert_eq!(join(Vec::<String>::new()), "·");
}

/// The machine's table with everything open and `find`'s row selected.
fn subject_of(snap: &Snapshot, find: impl Fn(&ProcessRow) -> bool) -> Subject {
    let forest = Forest::new(snap);
    let mut state = TreeState::default();
    let all = ProcessTable::expanded(snap);
    let row = all.rows.iter().find(|row| find(row)).expect("row");
    for row in all.rows.iter().filter(|row| row.expandable) {
        state.expanded.insert(row.key.clone());
    }
    state.selected = Some(row.key.clone());
    let table = ProcessTable::navigable(snap, &forest, &mut state);
    table.subject.expect("a selection")
}

#[test]
fn a_group_stands_for_its_processes() {
    let snap = machine();
    let found = subject_of(&snap, |row| row.text() == "owner/repo");
    let pids: BTreeSet<_> = found.targets.iter().map(|target| target.pid).collect();
    assert_eq!(pids, BTreeSet::from([10, 11, 12]));
    assert_eq!((found.pid, found.command), (None, None));
    assert_eq!(found.executable, None, "it runs two programs");
    assert_eq!(found.folder.as_deref(), Some("/work/repo"));
    assert_eq!(found.open, Some(true));

    let helpers = subject_of(&snap, |row| row.text() == "rust-analyzer" && row.count == 2);
    assert_eq!(
        helpers.executable.as_deref(),
        Some("/usr/bin/rust-analyzer")
    );
    assert_eq!(helpers.folder, None);
    let checkout = subject_of(&snap, |row| row.text() == "/work/repo");
    assert_eq!(checkout.folder.as_deref(), Some("/work/repo"));
    let container = subject_of(&snap, |row| row.text().starts_with("container"));
    assert_eq!((container.folder, container.targets.len()), (None, 1));

    let mut two = machine();
    two.procs[1].project.as_mut().unwrap().checkout = "/work/other".into();
    let found = subject_of(&two, |row| row.text() == "owner/repo");
    assert_eq!(found.folder, None, "it has two checkouts");
}

#[test]
fn a_process_stands_for_itself() {
    let mut snap = machine();
    let started = std::time::UNIX_EPOCH + std::time::Duration::from_secs(9);
    snap.procs[1].start_time = Some(started);
    let found = subject_of(&snap, |row| row.pid == Some(11));
    assert_eq!(
        found.targets,
        [Target {
            pid: 11,
            start: Some(started),
            name: "rust-analyzer".into()
        }]
    );
    assert_eq!(found.pid, Some(11));
    assert_eq!(
        found.command.as_deref(),
        Some("/usr/bin/rust-analyzer --flag")
    );
    assert_eq!(found.folder.as_deref(), Some("/work/repo/sub"));
    assert_eq!(found.open, None);

    snap.procs[1].exe = Some("/opt/worker (deleted)".into());
    snap.procs[1].cmd.clear();
    let found = subject_of(&snap, |row| row.pid == Some(11));
    assert_eq!((found.executable, found.command), (None, None));
}

#[test]
fn a_whole_branch_opens_and_closes_at_once() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    let table = ProcessTable::navigable(&snap, &forest, &mut state);
    let root = table.rows[0].key.clone();
    let below = branches_below(&snap, &forest, &root);
    assert_eq!(below.len(), 3, "the checkout, the tool and its helpers");
    state.set_expanded(&root, below.clone(), true);
    let table = ProcessTable::navigable(&snap, &forest, &mut state);
    assert_eq!(outline(&table.rows).len(), 9);
    state.set_expanded(&root, below, false);
    assert!(state.expanded.is_empty());
    let gone = RowKey::Container("gone".into());
    assert_eq!(branches_below(&snap, &forest, &gone), []);
}

#[test]
fn home_is_the_sampled_machines() {
    let mut snap = machine();
    snap.host.home = Some("/work".into());
    let table = ProcessTable::expanded(&snap);
    assert_eq!(table.rows[1].text(), "~/repo");
    let found = details_for(&snap, |row| row.process.is_some_and(|p| p.pid == 11));
    assert!(
        found.context.starts_with("cwd ~/repo/sub"),
        "{}",
        found.context
    );
    // Grouping is rebuilt when it changes.
    let cache = process_tree::ForestCache::default();
    for process in &mut snap.procs {
        process.project = None;
    }
    for (home, label) in [(Some("/work"), "~/repo/sub"), (None, "/work/repo/sub")] {
        snap.host.home = home.map(Into::into);
        let table = ProcessTable::navigable(&snap, &cache.get(&snap), &mut TreeState::default());
        assert_eq!(table.rows[0].text(), label);
    }
}
