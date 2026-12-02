use super::*;
use crate::collect::{ProcTick, ProcessScope, ProjectIdentity};

fn process(pid: u32, name: &str, cpu: f32) -> ProcTick {
    ProcTick {
        pid,
        name: name.into(),
        exe: Some(format!("/usr/bin/{name}")),
        cpu_pct: cpu,
        mem_rss: 1024 * 1024,
        ..Default::default()
    }
}

fn in_repo(pid: u32, name: &str, cpu: f32, repo: &str, checkout: &str) -> ProcTick {
    ProcTick {
        cwd: Some(checkout.into()),
        project: Some(ProjectIdentity {
            host: "github.com".into(),
            repo: format!("owner/{repo}"),
            checkout: checkout.into(),
        }),
        ..process(pid, name, cpu)
    }
}

fn snap(home: &str, procs: Vec<ProcTick>) -> Snapshot {
    let mut snap = Snapshot {
        procs,
        ..Default::default()
    };
    snap.cpu.per_core = vec![0.; 1];
    snap.host.home = Some(home.into());
    snap
}

/// A box and a Mac, with one repository on both.
fn both() -> [Snapshot; 2] {
    [
        snap(
            "/home/me",
            vec![
                in_repo(10, "cargo", 12., "engine", "/home/me/engine"),
                in_repo(11, "node", 1., "engine", "/home/me/worktrees/engine"),
                in_repo(12, "zed", 22., "site", "/home/me/site"),
                process(13, "qemu", 0.),
            ],
        ),
        snap(
            "/Users/me",
            vec![
                in_repo(10, "cargo", 61., "engine", "/Users/me/src/engine"),
                ProcTick {
                    cwd: Some("/Users/me/notes".into()),
                    ..process(20, "vim", 0.)
                },
                ProcTick {
                    scope: ProcessScope::System,
                    ..process(21, "launchd", 99.)
                },
            ],
        ),
    ]
}

fn table(snaps: &[Snapshot], state: &mut State) -> Table {
    let forests: Vec<_> = snaps.iter().map(Forest::new).collect();
    let ids = ["", "mac", "third"];
    let names = ["box", "build-mac", "third"];
    let machines: Vec<_> = snaps
        .iter()
        .zip(&forests)
        .enumerate()
        .map(|(at, (snap, forest))| Machine {
            id: ids[at],
            name: names[at],
            snap,
            forest,
            tiers: &Tiers::NOW,
            held: None,
        })
        .collect();
    Table::new(&machines, None, state)
}

fn rows(table: &Table) -> Vec<String> {
    let cell = |share: &Option<Share>| share.as_ref().map_or("-".into(), |s| s.text.clone());
    table
        .rows
        .iter()
        .map(|row| {
            let cpu: Vec<_> = row.cpu.iter().map(cell).collect();
            // The row of the tree of each machine it is on.
            let on = |share: &Option<Share>| share.is_some();
            assert!(row
                .cpu
                .iter()
                .map(on)
                .eq(row.own.iter().map(Option::is_some)));
            let indent = "  ".repeat(row.depth);
            format!("{indent}{} | {}", row.text(), cpu.join(" "))
        })
        .collect()
}

fn engine() -> GroupKey {
    GroupKey::Project {
        host: "github.com".into(),
        repo: "owner/engine".into(),
    }
}

#[test]
fn the_same_work_on_several_machines_is_one_row() {
    let mut state = State::default();
    let table = table(&both(), &mut state);
    assert_eq!(
        rows(&table),
        [
            "owner/engine | 13% 61%",
            "owner/site | 22% -",
            "~/notes | - 0%",
            "qemu | 0% -",
            "launchd [system] | - 99%",
        ],
        "by the busiest machine, system last"
    );
    assert_eq!((table.work, table.pids), (5, 7));
    assert_eq!(table.rows[0].count, 3);
    assert_eq!(table.rows[0].memory.text, "3.0 MB");
    let (busiest, share) = table.rows[0].busiest().unwrap();
    assert_eq!((busiest, share.text.as_str()), (1, "61%"));
    assert_eq!(table.selected, Some(0));
    assert_eq!(table.details.title, "owner/engine");
    assert_eq!(table.details.fact("Processes"), Some("3"));
    assert_eq!(
        table.details.used("CPU"),
        Some("61%"),
        "of the busiest, as shares are not added up"
    );
    assert_eq!(table.details.used[0].of, "build-mac");
    assert_eq!(table.details.kind, Kind::Repository);
    let meaning = table.details.meaning();
    assert!(meaning.starts_with("Repository on 2 computers."));
    assert_eq!(
        (table.details.busiest(), table.details.largest()),
        (Some(1), Some(0))
    );
    assert!(table.details.tree.is_empty());
    let ids: Vec<_> = table
        .details
        .machines
        .iter()
        .map(|part| &*part.id)
        .collect();
    assert_eq!(ids, ["", "mac"], "in the order of the machines");
    let key = RowKey::Group(engine());
    assert!(table
        .details
        .machines
        .iter()
        .all(|part| part.row.key == key));
    assert_eq!(table.details.used("Memory"), Some("3.0 MB"));
    let parts: Vec<_> = table
        .details
        .machines
        .iter()
        .map(|part| {
            let row = &part.row;
            (&*part.name, &*row.cpu.text, &*row.memory.text, row.count)
        })
        .collect();
    assert_eq!(
        parts,
        [
            ("box", "13%", "2.0 MB", 2),
            ("build-mac", "61%", "1.0 MB", 1)
        ]
    );
}

#[test]
fn a_shared_directory_cools_when_its_last_process_on_one_machine_exits() {
    use crate::history::History;
    use crate::process_activity::Activity;
    use std::time::Instant;

    let old = snap(
        "/home/me",
        vec![ProcTick {
            cwd: Some("/home/me/notes".into()),
            ..process(20, "vim", 0.)
        }],
    );
    let here = snap("/home/me", Vec::new());
    let there = both()[1].clone();
    let mut history = History::default();
    history.push(&old);
    let changes = history.push_with_activity(&here, &Forest::new(&here), Some(&old));
    let now = Instant::now();
    let mut activity = Activity::default();
    activity.record(changes, now);

    let snaps = [here, there];
    let table = table(&snaps, &mut State::default());
    let notes = table
        .rows
        .iter()
        .find(|row| row.text() == "~/notes")
        .unwrap();
    assert!(notes.own[0].is_none());
    assert_eq!(
        notes.activity(
            |at| snaps[at].host.home.as_deref(),
            |at, key| if at == 0 {
                activity.pulse(key).map_or(0., |pulse| pulse.peak())
            } else {
                0.
            }
        ),
        -0.2
    );
}

#[test]
fn the_busiest_machine_counts_not_their_sum() {
    let here = snap(
        "/home/me",
        vec![
            in_repo(1, "cargo", 25., "a-spread", "/home/me/a"),
            in_repo(2, "cargo", 45., "b-one", "/home/me/b"),
            in_repo(3, "cargo", 0., "c-idle", "/home/me/c"),
        ],
    );
    let there = snap(
        "/Users/me",
        vec![in_repo(1, "cargo", 25., "a-spread", "/Users/me/a")],
    );
    let table = table(&[here, there], &mut State::default());
    assert_eq!(
        rows(&table),
        [
            "owner/b-one | 45% -",
            "owner/a-spread | 25% 25%",
            "owner/c-idle | 0% -"
        ]
    );
}

#[test]
fn the_highest_tier_of_any_machine_ranks() {
    let snaps = both();
    let forests: Vec<_> = snaps.iter().map(Forest::new).collect();
    // The second machine was busy with the notes, and with nothing else.
    let mut history = crate::history::History::default();
    let mut before = snaps[1].clone();
    for look in 0..10 {
        for process in &mut before.procs {
            process.cpu_pct = if process.pid == 20 { 50. } else { 0. };
            process.mem_rss = look;
        }
        history.push_with(&before, &forests[1]);
    }
    let machines: Vec<_> = [("", &Tiers::NOW), ("mac", &**history.tiers())]
        .into_iter()
        .enumerate()
        .map(|(at, (id, tiers))| Machine {
            id,
            name: id,
            snap: &snaps[at],
            forest: &forests[at],
            tiers,
            held: None,
        })
        .collect();
    let table = Table::new(&machines, None, &mut State::default());
    let order: Vec<_> = table.rows.iter().map(Row::text).collect();
    assert_eq!(order[0], "~/notes", "{order:?}");
    assert_eq!(table.rows[0].cpu[1].as_ref().unwrap().text, "0%");
}

#[test]
fn rows_of_every_machine_are_found_and_shown_where_they_are() {
    let snaps = both();
    let forests: Vec<_> = snaps.iter().map(Forest::new).collect();
    let machines: Vec<_> = [("", "box"), ("mac", "build-mac")]
        .into_iter()
        .enumerate()
        .map(|(at, (id, name))| Machine {
            id,
            name,
            snap: &snaps[at],
            forest: &forests[at],
            tiers: &Tiers::NOW,
            held: None,
        })
        .collect();
    let mut state = State::default();
    let mut find = |query: &str| {
        let query = Query::new(query).expect("words");
        Table::new(&machines, Some(&query), &mut state)
    };
    let table = find("engine cargo");
    assert_eq!(
        rows(&table),
        [
            "owner/engine › build-mac › ~/src/engine › cargo | - 61%",
            "owner/engine › box › ~/engine › cargo | 12% -",
        ]
    );
    assert_eq!(table.details.title, "cargo");
    assert_eq!(table.subject.as_ref().unwrap().label, "cargo");
    assert_eq!(
        table.of,
        Some(snaps.iter().map(|snap| snap.procs.len()).sum())
    );
    assert!(table
        .rows
        .iter()
        .all(|row| !row.expandable && row.section.is_none()));
    let process = table.rows[1].key.clone();
    let host = find("^build-mac$");
    assert!(!host.rows.is_empty());
    assert!(host
        .rows
        .iter()
        .all(|row| matches!(&row.key, Key::Row(id, RowKey::Process(..)) if id == "mac")));
    let work = find("^owner/site$");
    assert!(!work.rows.is_empty());
    assert!(work
        .rows
        .iter()
        .all(|row| matches!(row.key, Key::Row(_, RowKey::Process(..)))));
    let alone = find("qemu")
        .rows
        .iter()
        .find(|row| matches!(row.key, Key::Row(..)))
        .unwrap()
        .key
        .clone();
    assert!(find("zzzz").rows.is_empty());
    for (key, depth) in [(process, 3), (alone, 2)] {
        let mut state = State::default();
        state.reveal(&machines, &key);
        state.choose(key.clone());
        let table = Table::new(&machines, None, &mut state);
        let row = &table.rows[table.selected.unwrap()];
        assert_eq!((&row.key, row.depth), (&key, depth), "{:?}", rows(&table));
    }
    // What is gone opens nothing.
    let mut state = State::default();
    for key in [
        Key::Row("gone".into(), RowKey::Process(1, None)),
        Key::Row("mac".into(), RowKey::Process(1, None)),
    ] {
        state.reveal(&machines, &key);
    }
    let open = Table::new(&machines, None, &mut state);
    assert!(open.rows.iter().all(|row| row.depth == 0));
    state.clear();
    assert_eq!(Table::new(&machines, None, &mut state).selected, Some(0));
}

#[test]
fn rows_of_every_machine_are_sorted_by_what_they_use() {
    let mut snaps = both();
    let last = snaps[1].procs.last_mut().unwrap();
    last.mem_rss = 8 << 30;
    let most = last.name.clone();
    let engine = |process: &ProcTick| process.project.is_some();
    let here = snaps[0].procs.iter_mut().find(|process| engine(process));
    here.unwrap().mem_rss = 1 << 30;
    let forests: Vec<_> = snaps.iter().map(Forest::new).collect();
    let machines: Vec<_> = [("", "box"), ("mac", "build-mac")]
        .into_iter()
        .enumerate()
        .map(|(at, (id, name))| Machine {
            id,
            name,
            snap: &snaps[at],
            forest: &forests[at],
            tiers: &Tiers::NOW,
            held: None,
        })
        .collect();
    let sorted = |by, host: Option<&str>, query: Option<&str>| {
        let mut state = State::sorted(HostSort {
            by,
            host: host.map(str::to_owned),
        });
        let query = query.map(|query| Query::new(query).expect("words"));
        Table::new(&machines, query.as_ref(), &mut state)
    };
    let cpu = |row: &Row, at: usize| {
        row.cpu[at]
            .as_ref()
            .map(|share| share.cpu.unwrap().round() as i64)
    };
    let busiest = |row: &Row| row.busiest().and_then(|(at, _)| cpu(row, at));
    for query in [None, Some("n")] {
        let usual = sorted(Sort::Tiers, None, query);
        for (at, machine) in machines.iter().enumerate() {
            let table = sorted(Sort::Cpu, Some(machine.id), query);
            let shares: Vec<_> = table.rows.iter().map(|row| cpu(row, at)).collect();
            assert!(shares.is_sorted_by(|a, b| a >= b), "{shares:?}");
            assert_eq!(table.rows.len(), usual.rows.len());
            assert!(table.rows.iter().all(|row| row.section.is_none()));
        }
        for host in [None, Some("gone")] {
            let table = sorted(Sort::Cpu, host, query);
            let shares: Vec<_> = table.rows.iter().map(busiest).collect();
            assert!(shares.is_sorted_by(|a, b| a >= b), "{shares:?}");
        }
        let table = sorted(Sort::Memory, None, query);
        assert!(table.rows[0].text().contains(&most), "{:?}", rows(&table));
        assert_ne!(rows(&table), rows(&usual));
    }
    // In what is open as well.
    let mut state = State::default();
    state.sort.by = Sort::Memory;
    let work = Table::new(&machines, None, &mut state).rows;
    let both = work
        .iter()
        .find(|row| row.cpu.iter().all(Option::is_some))
        .unwrap();
    state.set_expanded(&both.key, true);
    let memory = |state: &mut State| {
        let table = Table::new(&machines, None, state);
        let hosts = table.rows.into_iter().filter(|row| row.depth == 1);
        hosts.map(|row| row.text()).collect::<Vec<_>>()
    };
    let by_memory = memory(&mut state);
    state.sort.by = Sort::Cpu;
    let mut by_cpu = memory(&mut state);
    assert!(by_memory[0].starts_with("box"), "{by_memory:?}");
    by_cpu.reverse();
    assert_eq!(by_cpu, by_memory);
}

#[test]
fn ages_are_by_the_clock_of_each_machine() {
    let mut snaps = both();
    for (at, snap) in snaps.iter_mut().enumerate() {
        // Clocks that are an hour apart.
        snap.t = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000 + at as u64 * 3_600);
        for (process, ages) in snap.procs.iter_mut().zip([[50, 70], [40, 20], [30, 900]]) {
            process.start_time = Some(snap.t - Duration::from_secs(ages[at]));
        }
    }
    let mut state = State::sorted(HostSort {
        by: Sort::Age,
        host: None,
    });
    state.set_expanded(&Key::Work(engine()), true);
    let told = table(&snaps, &mut state);
    let ages: Vec<_> = told
        .rows
        .iter()
        .map(|row| (row.text(), row.age.map(|age| age.as_secs())))
        .collect();
    let ages: Vec<_> = ages.iter().map(|(name, age)| (&**name, *age)).collect();
    assert_eq!(
        ages,
        [
            ("launchd [system]", Some(900)),
            ("owner/engine", Some(70)),
            ("build-mac  ~/src/engine", Some(70)),
            ("box  2 checkouts", Some(50)),
            ("owner/site", Some(30)),
            ("~/notes", Some(20)),
            ("qemu", None),
        ]
    );
    // As the row in the details of each machine.
    state.choose(Key::Work(engine()));
    let details = table(&snaps, &mut state).details;
    assert_eq!(details.fact("Oldest process"), Some("1m 10s"));
    assert_eq!(details.fact("Newest process"), Some("40s"));
    let parts = details.machines.iter();
    let parts: Vec<_> = parts
        .map(|part| part.row.age.map(|age| age.as_secs()))
        .collect();
    assert_eq!(parts, [Some(50), Some(70)]);
}

#[test]
fn rows_tell_where_they_rank_apart() {
    let mut state = State::default();
    let snaps = both();
    state.set_expanded(&Key::Work(engine()), true);
    let sections = |table: &Table| -> Vec<(String, String)> {
        let starts = table.rows.iter().filter_map(|row| {
            let section = row.section.as_ref()?;
            Some((row.text(), section.title.clone()))
        });
        starts.collect()
    };
    let found = sections(&table(&snaps, &mut state));
    let found: Vec<_> = found
        .iter()
        .map(|(row, title)| (row.as_str(), title.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("owner/engine", "Heavy"),
            ("owner/site", "Busy"),
            ("~/notes", "Idle"),
            ("launchd [system]", "System · Heavy",),
        ],
        "by the busiest machine"
    );
    // A repository as idle as the folder comes first, in a section they share.
    let mut idle = both();
    let here = in_repo(40, "zsh", 0., "zeta", "/home/me/zeta");
    idle[0].procs.push(here);
    let found = sections(&table(&idle, &mut state));
    let found: Vec<_> = found
        .iter()
        .map(|(row, title)| (row.as_str(), title.as_str()))
        .collect();
    assert_eq!(
        found[2..4],
        [("owner/zeta", "Idle"), ("~/notes", "Folders and apps")]
    );
    // Nothing ranks before a machine has told its cores.
    let mut unknown = both();
    for snap in &mut unknown {
        snap.cpu.per_core.clear();
    }
    assert!(sections(&table(&unknown, &mut state)).is_empty());
}

#[test]
fn directories_match_by_how_they_are_written() {
    let notes = |home: &str| {
        let vim = ProcTick {
            cwd: Some(format!("{home}/notes")),
            ..process(1, "vim", 0.)
        };
        snap(home, vec![vim])
    };
    let snaps = [notes("/home/me"), notes("/Users/me")];
    let mut state = State::default();
    let shown = table(&snaps, &mut state);
    assert_eq!(rows(&shown), ["~/notes | 0% 0%"]);
    // Each machine's own directory is under it.
    let Key::Work(group) = &shown.rows[0].key else {
        panic!()
    };
    state.set_expanded(&shown.rows[0].key, true);
    state.set_expanded(&Key::Host(group.clone(), "mac".into()), true);
    assert_eq!(
        rows(&table(&snaps, &mut state)),
        [
            "~/notes | 0% 0%",
            "  box | 0% -",
            "  build-mac | - 0%",
            "    vim | - 0%"
        ]
    );
}

#[test]
fn work_opens_into_machines_and_their_own_trees() {
    let mut state = State::default();
    let snaps = both();
    let open = |state: &mut State, key: Key| state.set_expanded(&key, true);
    open(&mut state, Key::Work(engine()));
    open(&mut state, Key::Host(engine(), "".into()));
    let shown = table(&snaps, &mut state);
    assert_eq!(
        rows(&shown)[..6],
        [
            "owner/engine | 13% 61%",
            "  build-mac  ~/src/engine | - 61%",
            "  box  2 checkouts | 13% -",
            "    ~/engine | 12% -",
            "    ~/worktrees/engine | 1% -",
            "owner/site | 22% -",
        ]
    );
    let checkout = shown.rows[3].key.clone();
    assert_eq!(checkout.machine(), Some(""));
    assert_eq!(shown.rows[0].key.machine(), None);
    open(&mut state, checkout.clone());
    let shown = table(&snaps, &mut state);
    assert_eq!(rows(&shown)[4], "      cargo | 12% -");
    assert!(!shown.rows[4].expandable, "one process");
    state.set_expanded(&checkout, false);
    assert_eq!(
        rows(&table(&snaps, &mut state))[4],
        "    ~/worktrees/engine | 1% -"
    );
    // The other machine's rows of the same process number stay closed.
    open(&mut state, Key::Host(engine(), "mac".into()));
    let shown = table(&snaps, &mut state);
    assert_eq!(rows(&shown)[2], "    ~/src/engine | - 61%");
    assert!(!shown.rows[2].expanded);
}

#[test]
fn an_application_of_one_process_is_under_its_machine() {
    let mut state = State::default();
    let snaps = both();
    let key = table(&snaps, &mut state).rows[3].key.clone();
    let Key::Work(group) = &key else { panic!() };
    state.set_expanded(&key, true);
    state.set_expanded(&Key::Host(group.clone(), "".into()), true);
    let table = table(&snaps, &mut state);
    assert_eq!(
        rows(&table)[3..6],
        ["qemu | 0% -", "  box | 0% -", "    qemu | 0% -"]
    );
    assert!(!table.rows[5].expandable);
}

#[test]
fn the_selection_moves_and_stays_near_what_is_gone() {
    let mut state = State::default();
    let snaps = both();
    let select = |state: &mut State, step: Step| {
        let shown = table(&snaps, state);
        state.step(&shown, step, false);
        table(&snaps, state).selected
    };
    assert_eq!(select(&mut state, Step::Next(2)), Some(2));
    assert_eq!(select(&mut state, Step::Last), Some(4));
    assert_eq!(select(&mut state, Step::Next(9)), Some(4));
    assert_eq!(select(&mut state, Step::Previous(1)), Some(3));
    assert_eq!(select(&mut state, Step::First), Some(0));
    assert_eq!(select(&mut state, Step::Toggle), Some(0));
    assert_eq!(table(&snaps, &mut state).rows.len(), 7, "it opened");
    assert_eq!(select(&mut state, Step::Next(1)), Some(1));
    let shown = table(&snaps, &mut state);
    assert_eq!(shown.details.title, "owner/engine");
    assert_eq!(shown.details.fact("Computer"), Some("build-mac"));
    assert_eq!(shown.details.list("Programs"), ["/usr/bin/cargo"]);
    assert_eq!(shown.details.machine.as_deref(), Some("mac"));
    let inside: Vec<_> = shown.details.tree.iter().map(|row| row.text()).collect();
    assert_eq!(inside, ["~/src/engine", "cargo"], "on that machine alone");
    // The Mac went away: the next row is the box's.
    let shown = table(&snaps[..1], &mut state);
    assert_eq!(
        shown.rows[shown.selected.unwrap()].text(),
        "box  2 checkouts"
    );
    // Nothing is left.
    let mut none = State::default();
    let empty = Table::new(&[], None, &mut none);
    assert_eq!((empty.selected, empty.rows.len()), (None, 0));
    none.step(&empty, Step::Next(1), false);
    assert_eq!(none.selected, None);
}

#[test]
fn details_of_a_process_name_its_machine() {
    let mut state = State::default();
    let snaps = both();
    let host = Key::Host(engine(), "mac".into());
    state.set_expanded(&Key::Work(engine()), true);
    state.set_expanded(&host, true);
    let directory = table(&snaps, &mut state).rows[2].key.clone();
    state.set_expanded(&directory, true);
    let shown = table(&snaps, &mut state);
    state.selected = Some(shown.rows[3].key.clone());
    let shown = table(&snaps, &mut state);
    assert_eq!(shown.details.title, "cargo");
    assert_eq!(shown.details.fact("Computer"), Some("build-mac"));
    assert_eq!(shown.details.fact("PID"), Some("10"));
    assert_eq!(shown.details.list("Folder"), ["~/src/engine"]);
    // A process is not something to open.
    state.step(&shown, Step::Toggle, false);
    assert_eq!(table(&snaps, &mut state).rows.len(), shown.rows.len());
}

#[test]
fn machines_that_do_not_tell_cpu_rank_as_idle() {
    let mut unknown = snap("/home/me", vec![process(1, "qemu", 50.)]);
    unknown.cpu.per_core.clear();
    let mut state = State::default();
    let table = table(&[unknown], &mut state);
    assert_eq!(rows(&table), ["qemu | n/a"]);
    let (_, share) = table.rows[0].busiest().unwrap();
    assert_eq!(share.cpu, None);
}

#[test]
fn chosen_rows_stand_for_the_processes_of_each_machine() {
    let mut state = State::default();
    let snaps = both();
    state.set_expanded(&Key::Work(engine()), true);
    let shown = table(&snaps, &mut state);
    let ends = |table: &Table| {
        let subject = table.subject.clone().unwrap();
        let on: Vec<_> = subject
            .on
            .iter()
            .map(|on| {
                let mut pids: Vec<_> = on.targets.iter().map(|t| t.pid).collect();
                pids.sort_unstable();
                (on.id.clone(), on.name.clone(), pids)
            })
            .collect();
        (subject.label, on)
    };
    let (label, on) = ends(&shown);
    assert_eq!(label, "owner/engine");
    let here = |pids| (String::new(), "box".to_owned(), pids);
    let there = |pids| ("mac".to_owned(), "build-mac".to_owned(), pids);
    // The same number is another process there.
    assert_eq!(on, [here(vec![10, 11]), there(vec![10])]);
    // The group, its machines and the repository after it.
    state.extend(&shown, 3);
    let shown = table(&snaps, &mut state);
    assert_eq!(shown.chosen, [0, 1, 2, 3]);
    let (label, on) = ends(&shown);
    assert_eq!(label, "4 rows");
    assert_eq!(on, [here(vec![10, 11, 12]), there(vec![10])], "each once");
    assert_eq!(shown.details.title, "4 rows");
    assert_eq!(shown.details.fact("Processes"), Some("4"));
    assert_eq!(shown.details.list("Rows")[1], "build-mac");
    // Shorter again, and one more aside.
    state.step(&shown, Step::Previous(2), true);
    let shown = table(&snaps, &mut state);
    assert_eq!(shown.chosen, [0, 1]);
    state.flip(shown.rows[4].key.clone());
    let shown = table(&snaps, &mut state);
    assert_eq!(shown.chosen, [0, 1, 4]);
    // A machine that left takes its rows with it.
    let shown = table(&snaps[..1], &mut state);
    assert!(!shown.chosen.is_empty());
    assert!(ends(&shown).1.iter().all(|(id, ..)| id.is_empty()));
    // Nor are they chosen when it comes back.
    let shown = table(&snaps, &mut state);
    let of_mac = |at: &usize| shown.rows[*at].key.machine() == Some("mac");
    assert!(!shown.chosen.iter().any(of_mac), "{:?}", shown.chosen);
    let first = shown.rows[0].key.clone();
    state.choose(first.clone());
    let shown = table(&snaps, &mut state);
    assert_eq!(shown.chosen.len(), 1);
    assert_eq!(shown.rows[shown.chosen[0]].key, first);
}

#[test]
fn folders_are_called_by_what_machines_share() {
    let at = |home: &str, path: &str| {
        let zsh = ProcTick {
            cwd: Some(format!("{home}/{path}")),
            ..process(1, "zsh", 0.)
        };
        snap(home, vec![zsh])
    };
    let snaps = [
        at("/home/me", ".t3/worktrees/a"),
        at("/Users/me", ".t3/scratch"),
    ];
    let shown = table(&snaps, &mut State::default());
    assert_eq!(rows(&shown), ["~/.t3 | 0% 0%"]);
}
