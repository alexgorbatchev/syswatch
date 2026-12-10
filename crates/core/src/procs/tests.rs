use super::*;
use crate::collect::{ProcTick, ProcessScope, ProjectIdentity};
use crate::process_tree::Step;
use crate::row_history::RowTotals;
use std::sync::Arc;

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

#[test]
fn top_level_rows_tell_where_they_rank_apart() {
    let mut snap = machine();
    snap.procs.push(process(40, 1, "qemu", 12.0));
    let sections = |rows: &[ProcessRow]| -> Vec<(String, String, bool)> {
        let starts = rows.iter().filter_map(|row| {
            let section = row.section.clone()?;
            Some((row.text(), section.title, section.within))
        });
        starts.collect()
    };
    let section = |row: &str, title: &str, within| (row.to_owned(), title.to_owned(), within);
    let expected = [
        section("owner/repo", "Heavy", false),
        section("Docker", "Busy", false),
        section("qemu", "Light", false),
        section("sshd [system]", "System", false),
    ];
    let table = ProcessTable::expanded(&snap);
    assert!(table.rows.iter().any(|row| row.depth > 0));
    assert_eq!(sections(&table.rows), expected);
    let forest = Forest::new(&snap);
    let shut = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut TreeState::default());
    assert_eq!(sections(&shut.rows), expected, "open or not");
    // A repository that is as busy comes first, in a section it shares.
    snap.procs[0].cpu_pct = 0.0;
    snap.procs[1].cpu_pct = 0.0;
    let rows = ProcessTable::expanded(&snap).rows;
    assert_eq!(
        sections(&rows)[1..3],
        [
            section("owner/repo", "Light", false),
            section("qemu", "Folders and apps", true),
        ]
    );
    // Nothing ranks before the machine has told its cores.
    snap.cpu.per_core.clear();
    assert!(sections(&ProcessTable::expanded(&snap).rows).is_empty());
}

#[test]
fn rows_rank_by_what_they_took_before() {
    let mut snap = machine();
    let forest = Forest::new(&snap);
    let mut history = crate::history::History::default();
    let mut state = TreeState::default();
    for look in 0..40 {
        // Docker is busy for a minute, and then nothing is.
        let busy = look < 25;
        for process in &mut snap.procs {
            process.cpu_pct = if busy && process.pid == 20 { 300. } else { 0. };
            process.mem_rss = look;
        }
        history.push_with(&snap, &forest);
        let table = ProcessTable::navigable(&snap, &forest, history.tiers(), &mut state);
        let first = table.rows[0].text();
        if look < 34 {
            assert_eq!(first, "Docker", "{look}");
        }
        if look == 30 {
            assert_eq!(table.rows[0].cpu.text, "0%", "colour and text are of now");
            assert!(table.rows[0].section.is_some());
        }
    }
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert_eq!(table.rows[0].text(), "owner/repo");
    // At every depth.
    for row in ProcessTable::expanded(&machine()).rows {
        state.expanded.insert(row.key);
    }
    let mut later = machine();
    let mut history = crate::history::History::default();
    for look in 0..30 {
        for process in &mut later.procs {
            process.cpu_pct = if process.pid == 12 { 80. } else { 0. };
            process.mem_rss = look;
        }
        history.push_with(&later, &forest);
    }
    let table = ProcessTable::navigable(&snap, &forest, history.tiers(), &mut state);
    let pids: Vec<_> = table.rows.iter().filter_map(|row| row.pid).collect();
    assert_eq!(pids[..3], [12, 11, 10]);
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
            "      rust-analyzer",
            "        rust-analyzer",
            "        rust-analyzer",
            "      zed",
            "Docker",
            "  postgres · abcdef123456",
            "    postgres",
            "sshd [system]",
        ]
    );
    assert_eq!((table.groups, table.pids), (3, 5));
    let pids: Vec<_> = table.rows.iter().filter_map(|row| row.pid).collect();
    assert_eq!(pids, [11, 12, 10, 20, 30]);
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
            Span::new("postgres", Tone::Primary),
            Span::new(" · abcdef123456", Tone::Muted)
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
    assert_eq!(table.rows[0].tone(), Tone::Idle);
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
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert_eq!(table.rows.len(), 3);
    assert_eq!(table.selected, Some(0));
    assert!(table.rows[0].expandable && !table.rows[0].expanded);

    let keys: Vec<_> = table.rows.iter().map(|r| r.key.clone()).collect();
    state.step(&keys, Step::Toggle);
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert_eq!(table.rows[1].icon, FOLDER);
    let keys: Vec<_> = table.rows.iter().map(|r| r.key.clone()).collect();
    state.step(&keys, Step::Next(1));
    state.step(&keys, Step::Toggle);
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert_eq!(table.rows[1].icon, FOLDER_OPEN);
    assert_eq!(table.selected, Some(1));

    let mut busier = machine();
    busier.procs[0].cpu_pct = 0.0;
    busier.procs[3].cpu_pct = 390.0;
    let table = ProcessTable::navigable(&busier, &Forest::new(&busier), &Tiers::NOW, &mut state);
    assert_eq!(table.rows[0].text(), "Docker");
    assert_eq!(table.rows[table.selected.unwrap()].text(), "/work/repo");
}

#[test]
fn an_empty_machine_has_no_selection() {
    let snap = snapshot(Vec::new());
    let table = ProcessTable::navigable(
        &snap,
        &Forest::new(&snap),
        &Tiers::NOW,
        &mut TreeState::default(),
    );
    assert_eq!(table, ProcessTable::default());
}

fn details_for(snap: &Snapshot, find: impl Fn(&TreeRow<'_>) -> bool) -> Details {
    let forest = Forest::new(snap);
    let tree = Tree::new(snap, &forest, GroupMode::Project);
    let rows = tree.expanded_rows(&tree.groups(None));
    details(rows.iter().find(|row| find(row)).expect("row"), snap)
}

fn facts(details: &Details) -> Vec<String> {
    let line = |fact: &Fact| format!("{}: {}", fact.label, fact.value);
    details.facts.iter().map(line).collect()
}

#[test]
fn group_details_tell_what_it_is_made_of() {
    let mut snap = machine();
    snap.procs[2].user = "root".into();
    snap.procs[0].io_write_rate = 4096.;
    let found = details_for(&snap, |row| row.depth == 0 && row.count == 3);
    assert_eq!(
        (&*found.title, found.kind),
        ("owner/repo", Kind::Repository)
    );
    assert!(found.kind.meaning().contains("every checkout"));
    assert_eq!(
        facts(&found),
        [
            "Processes: 3",
            "Download: 0 B/s",
            "Upload: 0 B/s",
            "Reading: 0 B/s",
            "Writing: 4.0 KB/s",
            "Users: alex, root",
        ]
    );
    assert_eq!(found.list("Checkouts"), ["/work/repo"]);
    assert_eq!(
        found.list("Programs"),
        ["/usr/bin/rust-analyzer", "/usr/bin/zed"]
    );
    assert_eq!(found.icon, Some('\u{e725}'));
    assert_eq!(
        (found.used("CPU"), found.used("Memory")),
        (Some("37%"), Some("1.5 GB"))
    );
    let cpu = &found.used[0];
    assert_eq!((&*cpu.of, cpu.tone), ("of 4 threads", Tone::Warn));
    assert_eq!(found.used[1].of, "", "the machine's is not known");
    snap.mem.total_bytes = 6 * 1024 * 1024 * 1024;
    let found = details_for(&snap, |row| row.depth == 0 && row.count == 3);
    let memory = &found.used[1];
    assert_eq!(memory.of, "of 6.0 GB");
    let checkout = details_for(&snap, |row| row.label == "/work/repo");
    assert_eq!(checkout.kind, Kind::Checkout);
    assert_eq!(checkout.list("Folder"), ["/work/repo"]);
    let tool = details_for(&snap, |row| row.label == "zed" && row.count == 3);
    assert_eq!(tool.kind, Kind::Application);
    let container = details_for(&snap, |row| matches!(row.key, RowKey::Container(_)));
    assert_eq!(container.kind, Kind::Container);
    assert_eq!(container.fact("Container"), Some("abcdef123456789"));
    assert_eq!(container.fact("User"), Some("alex"));
    let docker = details_for(&snap, |row| row.label == "Docker");
    assert_eq!(docker.kind, Kind::Containers);
    snap.procs[4].cwd = Some("/srv/data".into());
    let folder = details_for(&snap, |row| row.label == "/srv/data");
    assert_eq!(folder.kind, Kind::Folder);
}

#[test]
fn docker_metadata_follows_the_selected_container_across_renames() {
    let id = "abcdef123456789";
    let key = RowKey::Container(id.into());
    let mut snap = machine();
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    state.expanded.insert(RowKey::Group(GroupKey::Docker));
    state.expanded.insert(key.clone());
    state.choose(key.clone());
    let show = |snap: &Snapshot, state: &mut TreeState| {
        ProcessTable::navigable(snap, &forest, &Tiers::NOW, state)
    };
    let fallback = show(&snap, &mut state);
    assert_eq!(fallback.details.title, "postgres");
    assert_eq!(fallback.details.fact("Image"), None);
    snap.containers.insert(
        id.into(),
        crate::collect::DockerMetadata {
            name: "billing-db".into(),
            image: "postgres:17".into(),
            compose_project: "billing".into(),
            compose_service: "db".into(),
        },
    );
    let named = show(&snap, &mut state);
    assert_eq!(named.details.key.as_ref(), Some(&key));
    assert_eq!(named.details.title, "billing-db");
    assert_eq!(named.details.fact("Container"), Some(id));
    assert_eq!(named.details.fact("Image"), Some("postgres:17"));
    assert_eq!(named.details.fact("Compose project"), Some("billing"));
    assert_eq!(named.details.fact("Compose service"), Some("db"));
    snap.containers.get_mut(id).unwrap().name = "orders-db".into();
    let renamed = show(&snap, &mut state);
    let selected = &renamed.rows[renamed.selected.unwrap()];
    assert_eq!(selected.key, key);
    assert!(selected.expanded);
    assert_eq!(selected.text(), "orders-db · abcdef123456");
    let member = details_for(&snap, |row| row.process.is_some_and(|p| p.pid == 20));
    assert_eq!(member.fact("Container name"), Some("orders-db"));
    assert_eq!(member.fact("Image"), Some("postgres:17"));
}

#[test]
fn process_details_tell_everything_known() {
    let mut snap = machine();
    snap.t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000);
    let process = &mut snap.procs[1];
    process.start_time = Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(653));
    process.threads = Some(7);
    process.mem_virt = 1024 * 1024;
    process.mem_peak = Some(2048);
    process.gpu_pct = Some(12.);
    let found = details_for(&snap, |row| row.process.is_some_and(|p| p.pid == 11));
    assert_eq!(
        (&*found.title, found.kind),
        ("rust-analyzer", Kind::Process)
    );
    assert_eq!(
        facts(&found),
        [
            "PID: 11",
            "Parent: zed (10)",
            "Parent User: alex",
            "Tool: zed (10)",
            "User: alex",
            "State: Sleeping",
            "GPU: 12%",
            "Download: 0 B/s",
            "Upload: 0 B/s",
            "Reading: 0 B/s",
            "Writing: 0 B/s",
            "Threads: 7",
            "Peak memory: 2.0 KB",
            "Address space: 1.0 MB",
            "Running for: 5m 47s",
            "Repository: owner/repo",
        ]
    );
    assert_eq!(found.used("CPU"), Some("15%"));
    assert_eq!(found.used[0].tone, Tone::Primary);
    assert_eq!(found.list("Folder"), ["/work/repo/sub"]);
    assert_eq!(found.list("Program"), ["/usr/bin/rust-analyzer"]);
    assert_eq!(found.list("Command"), ["/usr/bin/rust-analyzer --flag"]);
    snap.procs[0].start_time = Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(999));
    let found = details_for(&snap, |row| row.process.is_some_and(|p| p.pid == 11));
    assert_eq!(found.fact("Parent"), Some("10"));
    assert_eq!(found.fact("Parent User"), None);
    // What is not known is left out.
    let mut bare = machine();
    bare.procs[3] = ProcTick {
        pid: 20,
        name: "postgres".into(),
        docker_container: Some("abcdef123456789".into()),
        ..Default::default()
    };
    bare.cpu.per_core.clear();
    let found = details_for(&bare, |row| row.process.is_some_and(|p| p.pid == 20));
    assert_eq!(
        facts(&found),
        [
            "PID: 20",
            "Download: 0 B/s",
            "Upload: 0 B/s",
            "Reading: 0 B/s",
            "Writing: 0 B/s",
            "Container: abcdef123456789"
        ]
    );
    assert_eq!(
        (found.used("CPU"), found.used("Memory")),
        (Some("n/a"), Some("0 B"))
    );
    assert_eq!(found.lists, []);
}

#[test]
fn network_and_disk_sort_on_request_without_changing_default_tiers() {
    let mut snap = machine();
    // pid 10+11+12 are in owner/repo, pid 20 is Docker, pid 30 is sshd.
    snap.procs[0].net_rx_rate = Some(2_000.0);
    snap.procs[0].net_tx_rate = Some(500.0);
    snap.procs[3].net_rx_rate = Some(50_000.0);
    snap.procs[3].net_tx_rate = Some(10_000.0);
    snap.procs[3].io_read_rate = 1_000.0;
    snap.procs[4].io_read_rate = 90_000.0;
    snap.procs[4].io_write_rate = 10_000.0;

    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    let default_first =
        ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state).rows[0].text();

    state.sorting.sort = Sort::Network;
    let by_net = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert_eq!(by_net.rows[0].text(), "Docker");
    assert_eq!(by_net.rows[0].network.text, "58.6 KB/s");
    assert_eq!(by_net.rows[0].network.tone, Tone::Primary);

    state.sorting.sort = Sort::Disk;
    let by_disk = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert!(by_disk.rows[0].text().starts_with("sshd"));
    assert_eq!(by_disk.rows[0].disk.text, "97.7 KB/s");
    assert_eq!(by_disk.rows[0].disk.tone, Tone::Primary);

    // Returning to Tiers restores default CPU/memory tier ranking.
    state.sorting.sort = Sort::Tiers;
    let restored = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert_eq!(restored.rows[0].text(), default_first);
}

#[test]
fn states_are_told_in_words() {
    for (letter, words) in [
        ('R', "Running"),
        ('I', "Sleeping"),
        ('D', "Waiting for the system"),
        ('T', "Stopped"),
        ('Z', "Ended, not collected"),
        ('?', "?"),
        ('\0', ""),
        (' ', ""),
    ] {
        assert_eq!(state(letter), words, "{letter:?}");
    }
}

#[test]
fn long_lists_say_how_much_more_there_is() {
    let mut details = Details::default();
    let rows = |count: usize| (0..count).map(|at| at.to_string());
    details.add_list("Rows", Items::Names, rows(20));
    assert_eq!((details.list("Rows").len(), details.lists[0].more), (12, 8));
    details.add_list("None", Items::Names, []);
    assert!(details.list("None").is_empty());
    assert_eq!((details.fact("None"), details.used("None")), (None, None));
    let mut thirteen = Details::default();
    thirteen.add_list("Rows", Items::Names, rows(13));
    let found = &thirteen.lists[0];
    assert_eq!(
        (found.items.len(), found.more),
        (13, 0),
        "one more is no shorter"
    );
}

/// The tree of the details with the row `find` finds selected.
fn inside_of(snap: &Snapshot, find: impl Fn(&ProcessRow) -> bool) -> Vec<String> {
    let forest = Forest::new(snap);
    let mut state = TreeState::default();
    let all = ProcessTable::expanded(snap).rows;
    for row in all.iter().filter(|row| row.expandable) {
        state.expanded.insert(row.key.clone());
    }
    state.selected = all.iter().find(|row| find(row)).map(|row| row.key.clone());
    let table = ProcessTable::navigable(snap, &forest, &Tiers::NOW, &mut state);
    assert!(table.details.tree.iter().all(|row| row.section.is_none()));
    outline(&table.details.tree)
}

#[test]
fn details_have_the_tree_in_the_row_alone() {
    let snap = machine();
    assert_eq!(
        inside_of(&snap, |row| row.text() == "owner/repo"),
        [
            "/work/repo",
            "  zed",
            "    rust-analyzer",
            "      rust-analyzer",
            "      rust-analyzer",
            "    zed",
        ]
    );
    let helpers = inside_of(&snap, |row| row.text() == "rust-analyzer" && row.count == 2);
    assert_eq!(helpers, ["rust-analyzer", "rust-analyzer"]);
    assert!(inside_of(&snap, |row| row.pid == Some(11)).is_empty());
    // It is the same when branches are closed, also in what is closed.
    let forest = Forest::new(&snap);
    let closed = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut TreeState::default());
    assert_eq!(closed.details.title, "owner/repo");
    assert_eq!(closed.details.tree.len(), 6);
}

fn find(query: &str, state: &mut TreeState) -> ProcessTable {
    let snap = machine();
    let query = Query::new(query).expect("words");
    ProcessTable::found(&snap, &Forest::new(&snap), &Tiers::NOW, &query, state)
}

#[test]
fn rows_are_found_whether_their_branches_are_open_or_not() {
    let mut state = TreeState::default();
    let table = find("repo rust", &mut state);
    assert_eq!(
        outline(&table.rows),
        [
            "owner/repo › /work/repo › zed › rust-analyzer › rust-analyzer",
            "owner/repo › /work/repo › zed › rust-analyzer › rust-analyzer",
        ]
    );
    assert_eq!(table.of, Some(machine().procs.len()));
    assert_eq!(
        table.rows.iter().map(|row| row.pid).collect::<Vec<_>>(),
        [Some(11), Some(12)]
    );
    assert!(state.expanded.is_empty(), "and stay so");
    for row in &table.rows {
        assert!(!row.expandable && row.section.is_none() && !row.marks.is_empty());
        assert_ne!(row.tone(), Tone::Muted, "its name's");
    }
    assert_eq!(table.selected, Some(0));
    assert_eq!(table.details.title, "rust-analyzer");
    assert!(table.details.tree.is_empty());
    let subject = table.subject.expect("a row");
    assert_eq!(subject.label, "rust-analyzer");
    assert_eq!((subject.open, subject.targets.len()), (None, 1));
    // The second one is in the group it is in, wherever it is found.
    let container = find("abcdef123456", &mut state).rows[0].key.clone();
    state.choose(container);
    let table = find("abcdef123456", &mut state);
    assert_eq!(table.details.fact("Container"), Some("abcdef123456789"));
    assert_eq!(table.rows[0].pid, Some(20));
    // Several, each once.
    let keys: Vec<_> = find("rust", &mut state)
        .rows
        .iter()
        .map(|row| row.key.clone())
        .collect();
    state.choose(keys[0].clone());
    state.extend(&keys, 1);
    let table = find("rust", &mut state);
    assert_eq!(table.chosen, [0, 1]);
    assert_eq!(table.details.fact("Processes"), Some("2"));
    let none = find("qqqq", &mut state);
    assert!(none.rows.is_empty() && none.selected.is_none());
    assert_eq!(none.details, Details::default());

    assert_eq!(find("sshd", &mut state).rows[0].pid, Some(30));
    state.hide_system = true;
    let hidden = find("sshd", &mut state);
    assert!(hidden.rows.is_empty());
    assert_eq!(hidden.of, Some(4));
}

#[test]
fn rows_are_sorted_by_what_they_use() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    for row in ProcessTable::expanded(&snap).rows {
        state.expanded.insert(row.key);
    }
    let outlines = |state: &mut TreeState| {
        let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, state);
        outline(&table.rows)
    };
    let usual = outlines(&mut state);
    type Amount = fn(&ProcessRow) -> f64;
    let cpu: Amount = |row| row.cpu.text.trim_end_matches('%').parse().unwrap();
    let memory: Amount = |row| {
        let (amount, unit) = row.memory.text.split_once(' ').unwrap();
        let unit = ["B", "KB", "MB", "GB"].iter().position(|one| *one == unit);
        amount.parse::<f64>().unwrap() * 1024f64.powi(unit.unwrap() as i32)
    };
    for (sort, amount) in [(Sort::Cpu, cpu), (Sort::Memory, memory)] {
        state.sorting.sort = sort;
        let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
        assert!(table.rows.iter().all(|row| row.section.is_none()), "in one");
        assert_eq!(table.rows.len(), usual.len());
        // At every depth, under each row.
        let mut last: Vec<f64> = Vec::new();
        for row in &table.rows {
            last.truncate(row.depth + 1);
            let now = amount(row);
            match last.get_mut(row.depth) {
                Some(before) => {
                    assert!(
                        *before >= now,
                        "{sort:?} {} {:?}",
                        row.text(),
                        outline(&table.rows)
                    );
                    *before = now;
                }
                None => last.push(now),
            }
        }
        // What is found is sorted as well.
        let query = Query::new("r").expect("words");
        let found = ProcessTable::found(&snap, &forest, &Tiers::NOW, &query, &mut state);
        let found: Vec<_> = found.rows.iter().map(amount).collect();
        assert!(
            found.len() >= 3 && found.is_sorted_by(|a, b| a >= b),
            "{found:?}"
        );
    }
    state.sorting.sort = Sort::Tiers;
    assert_eq!(outlines(&mut state), usual, "and back");
}

/// `snap` with a process that began so many seconds before for each of `ages`.
fn aged(mut snap: Snapshot, ages: &[Option<u64>]) -> Snapshot {
    snap.t = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000);
    for (process, age) in snap.procs.iter_mut().zip(ages) {
        process.start_time = age.map(|age| snap.t - Duration::from_secs(age));
    }
    snap
}

#[test]
fn rows_tell_the_age_of_their_oldest_process() {
    let mut snap = aged(machine(), &[Some(60), Some(4_000), None, Some(7), Some(9)]);
    // What the system did not tell is not as old as time.
    snap.procs[2].start_time = Some(std::time::UNIX_EPOCH);
    let rows = ProcessTable::expanded(&snap).rows;
    let age = |text: &str| {
        let row = rows.iter().find(|row| row.text() == text).expect(text);
        row.age.map(|age| age.as_secs())
    };
    assert_eq!(age("owner/repo"), Some(4_000));
    let alone = |pid: u32| {
        let row = rows.iter().find(|row| row.pid == Some(pid)).expect("a row");
        row.age.map(|age| age.as_secs())
    };
    let pids: Vec<_> = snap.procs.iter().map(|process| process.pid).collect();
    let alone: Vec<_> = pids.into_iter().map(alone).collect();
    assert_eq!(alone, [Some(60), Some(4_000), None, Some(7), Some(9)]);
    // Clocks of computers differ a little.
    let mut ahead = snap.clone();
    ahead.procs[0].start_time = Some(ahead.t + Duration::from_secs(3));
    assert_eq!(ahead.procs[0].age(&ahead), Some(Duration::ZERO));
}

#[test]
fn details_tell_the_oldest_and_the_newest_process() {
    let snap = aged(machine(), &[Some(60), Some(4_000), Some(70)]);
    let of = |snap: &Snapshot| {
        let found = details_for(snap, |row| row.depth == 0 && row.count == 3);
        let fact = |label| found.fact(label).map(str::to_owned);
        ["Oldest process", "Newest process", "Running for"].map(fact)
    };
    let told = |text: &str| Some(text.to_owned());
    assert_eq!(of(&snap), [told("1h 06m"), told("1m 00s"), None]);
    let one = aged(machine(), &[None, Some(4_000), None]);
    assert_eq!(of(&one), [None, None, told("1h 06m")]);
    let none = aged(machine(), &[None, None, None]);
    assert_eq!(of(&none), [None, None, None]);
    // Of several rows too.
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    let keys: Vec<_> = table.rows.iter().map(|row| row.key.clone()).collect();
    state.choose(keys[0].clone());
    state.extend(&keys, 1);
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert_eq!(table.chosen.len(), 2);
    assert_eq!(table.details.fact("Oldest process"), Some("1h 06m"));
}

#[test]
fn rows_are_sorted_by_age_whatever_they_used() {
    let ages = [Some(60), Some(4_000), Some(70), Some(90_000), None];
    let snap = aged(machine(), &ages);
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    for row in ProcessTable::expanded(&snap).rows {
        state.expanded.insert(row.key);
    }
    state.sorting.sort = Sort::Age;
    // What they used when they were last allowed to move is of no account.
    state.sorting.held = Some(Arc::new(RowTotals::of(&snap, &forest)));
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert!(table.rows.iter().all(|row| row.section.is_none()));
    let mut last: Vec<Duration> = Vec::new();
    for row in &table.rows {
        last.truncate(row.depth + 1);
        let now = row.age.unwrap_or_default();
        match last.get_mut(row.depth) {
            Some(before) => {
                assert!(*before >= now, "{} {:?}", row.text(), outline(&table.rows));
                *before = now;
            }
            None => last.push(now),
        }
    }
    let first = Duration::from_secs(90_000);
    assert_eq!(table.rows[0].age, Some(first));
    let query = Query::new("r").expect("words");
    let found = ProcessTable::found(&snap, &forest, &Tiers::NOW, &query, &mut state);
    let found: Vec<_> = found.rows.iter().map(|row| row.age).collect();
    assert!(
        found.len() >= 3 && found.is_sorted_by(|a, b| a >= b),
        "{found:?}"
    );
}

#[test]
fn rows_that_tell_the_same_do_not_change_places() {
    let process = |pid: u32, cpu_pct| ProcTick {
        pid,
        name: format!("tool{pid}"),
        cwd: Some(format!("/srv{pid}")),
        cpu_pct,
        ..ProcTick::default()
    };
    let snap = |first, second| Snapshot {
        cpu: crate::collect::CpuTick {
            per_core: vec![0.; 1],
            ..Default::default()
        },
        procs: vec![process(1, first), process(2, second)],
        ..Snapshot::default()
    };
    let mut state = TreeState::default();
    state.sorting.sort = Sort::Cpu;
    let order = |snap: &Snapshot, state: &mut TreeState| {
        let forest = Forest::new(snap);
        let rows = ProcessTable::navigable(snap, &forest, &Tiers::NOW, state).rows;
        let firsts = rows.iter().filter(|row| row.depth == 0);
        firsts.map(|row| row.text()).collect::<Vec<_>>()
    };
    let same = order(&snap(1.2, 1.4), &mut state);
    assert_eq!(order(&snap(1.4, 1.2), &mut state), same);
    let other = order(&snap(1.2, 9.), &mut state);
    assert_ne!(other, order(&snap(9., 1.2), &mut state));
    // Nor do rows that are held.
    let before = snap(1.2, 9.);
    state.sorting.held = Some(Arc::new(RowTotals::of(&before, &Forest::new(&before))));
    assert_eq!(order(&snap(9., 1.2), &mut state), other);
}

#[test]
fn a_program_has_the_command_of_the_process_that_started_the_others() {
    let mut snap = machine();
    let tool = |row: &TreeRow<'_>| row.label == "zed" && row.count == 3;
    let found = details_for(&snap, tool);
    assert_eq!(found.command(), Some("/usr/bin/zed --flag"));
    assert_eq!(found.clone().without_command().command(), None);
    let repository = details_for(&snap, |row| row.label == "owner/repo");
    assert_eq!(repository.command(), None, "a place runs nothing");
    // Two that nothing of it started.
    let lost = snap
        .procs
        .iter_mut()
        .filter(|process| process.name != "zed");
    for process in lost {
        process.ppid = 1;
    }
    let found = details_for(&snap, |row| row.label == "rust-analyzer" && row.count == 2);
    assert_eq!(found.command(), None);
}

#[test]
fn rows_offer_what_can_be_copied_of_them() {
    let mut snap = machine();
    let pid = snap
        .procs
        .iter()
        .find(|process| process.name == "rust-analyzer")
        .unwrap()
        .pid;
    let forest = Forest::new(&snap);
    let all = ProcessTable::expanded(&snap).rows;
    let key = |wanted: &dyn Fn(&ProcessRow) -> bool| {
        all.iter()
            .find(|row| wanted(row))
            .expect("a row")
            .key
            .clone()
    };
    let offer = |keys: &[RowKey]| super::offer(&snap, &forest, keys);
    let text = |offer: &Offer, label: &str| {
        let found = offer.copies.iter().find(|(name, _)| *name == label);
        found.map(|(_, text)| text.clone())
    };
    let process = offer(&[key(&|row| row.pid == Some(pid))]);
    let labels: Vec<_> = process.copies.iter().map(|(label, _)| *label).collect();
    assert_eq!(
        labels[..4],
        ["Copy Name", "Copy PID", "Copy Command", "Copy Program Path"]
    );
    assert_eq!(text(&process, "Copy PID"), Some(pid.to_string()));
    let details = text(&process, "Copy Details").unwrap();
    assert!(
        details.starts_with("rust-analyzer (Process)\nCPU: "),
        "{details}"
    );
    assert!(matches!(process.parent, Some(RowKey::Process(..))));
    let container = offer(&[key(&|row| matches!(row.key, RowKey::Container(_)))]);
    assert_eq!(
        text(&container, "Copy Container ID").as_deref(),
        Some("abcdef123456789")
    );
    assert_eq!(container.parent, None);
    let tool = offer(&[key(&|row| row.text() == "zed" && row.count == 3)]);
    assert_eq!(
        text(&tool, "Copy Command").as_deref(),
        Some("/usr/bin/zed --flag")
    );
    assert_eq!(
        text(&tool, "Copy PIDs").map(|pids| pids.split(' ').count()),
        Some(3)
    );
    let several = offer(&[
        key(&|row| row.text() == "zed"),
        key(&|row| row.text() == "Docker"),
    ]);
    assert!(text(&several, "Copy Names").unwrap().contains("Docker"));
    assert_eq!(several.copies.len(), 2);
    assert_eq!(offer(&[]), Offer::default());
    snap.procs.clear();
}

#[test]
fn a_row_tells_the_branches_it_is_in() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let all = ProcessTable::expanded(&snap).rows;
    let of = |name: &str| {
        let at = all.iter().rposition(|row| row.text() == name).unwrap();
        let over = branches_over(&snap, &forest, &all[at].key);
        (all[at].depth, over)
    };
    let (depth, over) = of("rust-analyzer");
    assert_eq!(depth, over.len());
    let mut state = TreeState::default();
    state.expanded.extend(over);
    let shown = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert!(shown.rows.iter().any(|row| row.pid == Some(12)));
    assert_eq!(of("owner/repo"), (0, Vec::new()));
    let gone = RowKey::Process(99, None);
    assert!(branches_over(&snap, &forest, &gone).is_empty());
}

#[test]
fn a_group_tells_the_rows_in_it() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let table = ProcessTable::expanded(&snap);
    let key = RowKey::Group(table.rows[0].group.clone());
    let rows = super::inside_of(&snap, &forest, Order::NOW, &key);
    let tree = outline(&rows);
    assert_eq!(tree.len(), 6);
    assert_eq!(tree[0], "/work/repo");
    let process = RowKey::Process(10, None);
    assert!(super::inside_of(&snap, &forest, Order::NOW, &process).is_empty());
}

#[test]
fn programs_are_told_by_rows_that_have_rows() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert!(!table.details.list("Programs").is_empty());
    let known = table.details.without_programs();
    assert!(known.list("Programs").is_empty());
    assert_eq!(known.list("Checkouts"), table.details.list("Checkouts"));
    let alone = Details {
        tree: Vec::new(),
        ..table.details.clone()
    };
    assert_eq!(alone.without_programs(), alone);
}

#[test]
fn several_rows_have_their_trees_one_after_another() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    let first = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    let keys: Vec<_> = first.rows.iter().map(|row| row.key.clone()).collect();
    state.expanded.insert(keys[0].clone());
    let open = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    let keys: Vec<_> = open.rows.iter().map(|row| row.key.clone()).collect();
    // The repository, the checkout in it and Docker.
    state.choose(keys[0].clone());
    state.extend(&keys, 2);
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert!(table.details.tree.iter().all(|row| row.section.is_none()));
    let found = outline(&table.details.tree);
    assert_eq!(found[..2], ["owner/repo", "  /work/repo"]);
    assert_eq!(found[7], "Docker", "{found:?}");
    let named = |name: &str| found.iter().filter(|row| row.trim() == name).count();
    assert_eq!(named("/work/repo"), 1, "it is in the repository's");
}

#[test]
fn checkouts_are_in_the_folders_they_share() {
    let mut snap = machine();
    snap.host.home = Some("/home/me".into());
    let places = [
        "/home/me/.worktrees/repo/one",
        "/home/me/.worktrees/repo/two",
        "/home/me/src/repo",
    ];
    for (process, place) in snap.procs.iter_mut().zip(places) {
        process.project.as_mut().unwrap().checkout = place.into();
    }
    let rows = ProcessTable::expanded(&snap).rows;
    let labels: Vec<_> = rows
        .iter()
        .filter(|row| matches!(row.key, RowKey::Directory(..)))
        .map(|row| (row.depth, row.text(), row.cpu.text.clone().into_owned()))
        .collect();
    assert_eq!(
        labels,
        [
            (1, "~/.worktrees/repo".to_owned(), "35%".to_owned()),
            (2, "one".into(), "20%".into()),
            (2, "two".into(), "15%".into()),
            (1, "~/src/repo".into(), "2%".into()),
        ]
    );
    let kind = |label: &str| details_for(&snap, |row| row.label == label).kind;
    assert_eq!(kind("~/.worktrees/repo"), Kind::Folder);
    assert_eq!(
        (kind("one"), kind("~/src/repo")),
        (Kind::Checkout, Kind::Checkout)
    );
    // A press opens the folder, and each stands for its own path.
    let found = subject_of(&snap, |row| row.text() == "two");
    assert_eq!(
        found.folder.as_deref(),
        Some("/home/me/.worktrees/repo/two")
    );
    let found = subject_of(&snap, |row| row.text() == "~/.worktrees/repo");
    assert_eq!(found.folder.as_deref(), Some("/home/me/.worktrees/repo"));
    assert_eq!(found.targets.len(), 2);
}

#[test]
fn any_row_can_be_asked_about() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let key = RowKey::Process(11, None);
    let found = about(&snap, &forest, &key).expect("a process");
    assert_eq!(found.fact("PID"), Some("11"));
    assert_eq!(found.key, Some(key));
    assert_eq!(about(&snap, &forest, &RowKey::Process(99, None)), None);
}

#[test]
fn every_kind_says_what_it_is() {
    use std::collections::HashSet;
    let kinds = [
        Kind::Repository,
        Kind::Checkout,
        Kind::Folder,
        Kind::Application,
        Kind::Containers,
        Kind::Container,
        Kind::Process,
        Kind::Selected,
    ];
    let names: HashSet<_> = kinds.iter().map(|kind| kind.name()).collect();
    let meanings: HashSet<_> = kinds.iter().map(|kind| kind.meaning()).collect();
    assert_eq!((names.len(), meanings.len()), (kinds.len(), kinds.len()));
    assert!(meanings.iter().all(|meaning| meaning.ends_with('.')));
}

#[test]
fn several_rows_stand_for_each_process_once() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    let all = ProcessTable::expanded(&snap);
    for row in all.rows.iter().filter(|row| row.expandable) {
        state.expanded.insert(row.key.clone());
    }
    let first = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert_eq!(first.chosen, [0]);
    let keys: Vec<_> = first.rows.iter().map(|row| row.key.clone()).collect();
    let at = |label: &str| first.rows.iter().position(|r| r.text() == label).unwrap();
    // The repository, and all that is under it.
    state.choose(keys[at("owner/repo")].clone());
    state.extend(&keys, at("owner/repo") + 4);
    let container = first
        .rows
        .iter()
        .position(|row| row.pid == Some(20))
        .unwrap();
    state.flip(keys[container].clone());
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    assert_eq!(table.chosen.len(), 6);
    let subject = table.subject.unwrap();
    assert_eq!((subject.rows, &*subject.label), (6, "6 rows"));
    let mut pids: Vec<_> = subject.targets.iter().map(|target| target.pid).collect();
    pids.sort_unstable();
    assert_eq!(pids, [10, 11, 12, 20]);
    assert_eq!(table.details.title, "6 rows");
    assert_eq!(table.details.fact("Processes"), Some("4"));
    assert_eq!(table.details.used("CPU"), Some("49%"));
    assert_eq!(table.details.list("Rows").len(), 6);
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
    let table = ProcessTable::navigable(snap, &forest, &Tiers::NOW, &mut state);
    table.subject.expect("a selection")
}

#[test]
fn a_group_stands_for_its_processes() {
    let snap = machine();
    let found = subject_of(&snap, |row| row.text() == "owner/repo");
    let pids: BTreeSet<_> = found.targets.iter().map(|target| target.pid).collect();
    assert_eq!(pids, BTreeSet::from([10, 11, 12]));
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
    let container = subject_of(&snap, |row| matches!(row.key, RowKey::Container(_)));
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
    assert_eq!(found.folder.as_deref(), Some("/work/repo/sub"));
    assert_eq!(found.open, None);

    snap.procs[1].exe = Some("/opt/worker (deleted)".into());
    snap.procs[1].cmd.clear();
    let found = subject_of(&snap, |row| row.pid == Some(11));
    assert_eq!(found.executable, None);
}

#[test]
fn a_whole_branch_opens_and_closes_at_once() {
    let snap = machine();
    let forest = Forest::new(&snap);
    let mut state = TreeState::default();
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
    let root = table.rows[0].key.clone();
    let below = branches_below(&snap, &forest, &root);
    assert_eq!(below.len(), 3, "the checkout, the tool and its helpers");
    state.set_expanded(&root, below.clone(), true);
    let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut state);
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
    assert_eq!(found.list("Folder"), ["~/repo/sub"]);
    // Grouping is rebuilt when it changes.
    let cache = process_tree::ForestCache::default();
    for process in &mut snap.procs {
        process.project = None;
    }
    for (home, label) in [(Some("/work"), "~/repo/sub"), (None, "/work/repo/sub")] {
        snap.host.home = home.map(Into::into);
        let table = ProcessTable::navigable(
            &snap,
            &cache.get(&snap),
            &Tiers::NOW,
            &mut TreeState::default(),
        );
        assert_eq!(table.rows[0].text(), label);
    }
}
