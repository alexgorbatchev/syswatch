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
        })
        .collect();
    Table::new(&machines, state)
}

fn rows(table: &Table) -> Vec<String> {
    let cell = |share: &Option<Share>| share.as_ref().map_or("-".into(), |s| s.text.clone());
    table
        .rows
        .iter()
        .map(|row| {
            let cpu: Vec<_> = row.cpu.iter().map(cell).collect();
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
    assert_eq!(table.details.summary, "owner/engine · 3 processes");
    assert_eq!(table.details.context, "on build-mac, box");
}

#[test]
fn the_busiest_machine_counts_not_their_sum() {
    let here = snap(
        "/home/me",
        vec![
            in_repo(1, "cargo", 30., "a-spread", "/home/me/a"),
            in_repo(2, "cargo", 45., "b-one", "/home/me/b"),
            in_repo(3, "cargo", 0., "c-idle", "/home/me/c"),
        ],
    );
    let there = snap(
        "/Users/me",
        vec![in_repo(1, "cargo", 30., "a-spread", "/Users/me/a")],
    );
    let table = table(&[here, there], &mut State::default());
    assert_eq!(
        rows(&table),
        [
            "owner/b-one | 45% -",
            "owner/a-spread | 30% 30%",
            "owner/c-idle | 0% -"
        ]
    );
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
        state.step(&shown, step);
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
    assert_eq!(
        shown.details.summary,
        "owner/engine on build-mac · 1 process"
    );
    assert_eq!(shown.details.context, "executables /usr/bin/cargo");
    // The Mac went away: the next row is the box's.
    let shown = table(&snaps[..1], &mut state);
    assert_eq!(
        shown.rows[shown.selected.unwrap()].text(),
        "box  2 checkouts"
    );
    // Nothing is left.
    let mut none = State::default();
    let empty = Table::new(&[], &mut none);
    assert_eq!((empty.selected, empty.rows.len()), (None, 0));
    none.step(&empty, Step::Next(1));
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
    assert!(
        shown
            .details
            .summary
            .starts_with("build-mac · cargo · pid 10"),
        "{}",
        shown.details.summary
    );
    assert!(shown.details.context.starts_with("cwd ~/src/engine"));
    // A process is not something to open.
    state.step(&shown, Step::Toggle);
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
