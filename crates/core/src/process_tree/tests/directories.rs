use super::*;

fn in_directory(pid: u32, exe: &str, cwd: Option<&str>, cpu: f32) -> ProcTick {
    let mut p = process(pid, exe, cpu);
    p.cwd = cwd.map(str::to_owned);
    p.mem_rss = 1024 * u64::from(pid);
    p
}

#[test]
fn directory_groups_combine_different_applications_and_owners() {
    let mut other_user = in_directory(2, "/bin/node", Some("/scratch"), 160.0);
    other_user.user = "other".into();
    let snap = snapshot(vec![
        in_directory(1, "/bin/pi", Some("/scratch"), 80.0),
        other_user,
        in_directory(3, "/bin/node", Some("/another"), 8.0),
    ]);
    let grouped = groups(&snap, GroupMode::Project);
    assert_eq!(grouped.len(), 2);
    let directory = grouped.iter().find(|g| g.label == "/scratch").unwrap();
    assert_eq!(
        (directory.members.len(), directory.totals.cpu_pct),
        (2, Some(30.0))
    );
    let history = GroupTotals::new(&snap);
    assert_eq!(history.get(GroupMode::Project, &directory.key), 30.0);
    let mut state = TreeState::default();
    state.expanded.insert(RowKey::Group(directory.key.clone()));
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let applications: Vec<_> = visible.iter().filter(|r| r.depth == 1).collect();
    assert_eq!(
        applications
            .iter()
            .map(|r| r.label.as_str())
            .collect::<Vec<_>>(),
        ["node", "pi"]
    );
    assert!(applications.iter().all(|r| r.process.is_some()));
    assert_eq!(
        applications.iter().map(|r| r.totals.mem_rss).sum::<u64>(),
        3072
    );
    let root = visible.iter().find(|r| r.label == "/scratch").unwrap();
    assert_eq!(root.totals.mem_rss, 3072);
    let single = visible.iter().find(|r| r.label == "/another").unwrap();
    assert_eq!(single.depth, 0);
    assert!(single.process.is_none());
    state.expanded.insert(single.key.clone());
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let process = visible
        .iter()
        .find(|r| r.process.is_some_and(|p| p.pid == 3))
        .unwrap();
    assert_eq!((process.depth, process.label.as_str()), (1, "node"));
    // Application mode remains focused on owning tools across directories.
    let apps = groups(&snap, GroupMode::Application);
    assert_eq!(apps.len(), 2);
    assert_eq!(
        apps.iter()
            .find(|g| g.label == "node")
            .unwrap()
            .members
            .len(),
        2
    );
}

#[test]
fn empty_missing_and_root_directories_fall_back_to_applications() {
    let snap = snapshot(vec![
        in_directory(1, "/bin/node", None, 8.0),
        in_directory(2, "/bin/node", Some(""), 8.0),
        in_directory(3, "/bin/node", Some("/known"), 8.0),
        in_directory(4, "/bin/node", Some("/"), 8.0),
    ]);
    let grouped = groups(&snap, GroupMode::Project);
    assert_eq!(grouped.len(), 2);
    let unknown = grouped.iter().find(|g| g.label == "node").unwrap();
    assert_eq!(unknown.members.len(), 3);
    assert!(!grouped.iter().any(|g| g.label == "/"));
    let known = grouped.iter().find(|g| g.label == "/known").unwrap();
    assert_eq!(known.members[0].pid, 3);
}

#[test]
fn directory_groups_keep_system_last_and_sort_by_cpu_band_then_path() {
    let mut procs = vec![
        in_directory(1, "/bin/node", Some("/zulu"), 80.0),
        in_directory(2, "/bin/pi", Some("/alpha"), 112.0),
        in_directory(3, "/bin/daemon", Some("/system/busy"), 400.0),
        in_directory(4, "/bin/node", Some("/mixed"), 0.0),
        in_directory(5, "/bin/daemon", Some("/mixed"), 0.0),
    ];
    for p in &mut procs {
        p.scope = if matches!(p.pid, 3 | 5) {
            ProcessScope::System
        } else {
            ProcessScope::Tool
        };
    }
    let snap = snapshot(procs);
    let grouped = groups(&snap, GroupMode::Project);
    assert_eq!(
        grouped.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(),
        ["/alpha", "/zulu", "/mixed", "/system/busy"]
    );
    assert!(!system_only(&grouped[2].members));
    assert!(system_only(&grouped[3].members));
}

#[test]
fn repositories_precede_other_groups_only_within_their_cpu_bucket() {
    let mut procs = vec![
        in_directory(1, "/bin/fast-tool", None, 80.0),
        in_directory(2, "/bin/node", None, 112.0),
        in_directory(3, "/bin/alpha-tool", None, 32.0),
        in_directory(4, "/bin/node", None, 8.0),
        in_directory(5, "/bin/node", None, 24.0),
        in_directory(6, "/bin/node", None, 16.0),
        in_directory(7, "/bin/daemon", None, 800.0),
        in_directory(8, "/bin/node", None, 0.0),
        in_directory(9, "/bin/node", None, 8.0),
        in_directory(10, "/bin/node", Some("/scratch"), 8.0),
    ];
    for (index, host, repo) in [
        (1, "github.com", "z/fast"),
        (3, "github.com", "z/slow"),
        (4, "github.com", "b/slow"),
        (5, "gitlab.com", "a/other"),
        (7, "github.com", "a/system"),
        (8, "", "c/local"),
    ] {
        procs[index].project = Some(ProjectIdentity {
            host: host.into(),
            repo: repo.into(),
            checkout: format!("/work/{repo}"),
        });
    }
    procs[6].scope = ProcessScope::System;
    procs[7].scope = ProcessScope::System;
    let snap = snapshot(procs);
    for input in [
        snap.clone(),
        snapshot(snap.procs.into_iter().rev().collect()),
    ] {
        let grouped = groups(&input, GroupMode::Project);
        assert_eq!(
            grouped.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(),
            [
                "z/fast",
                "fast-tool",
                "a/other",
                "b/slow",
                "c/local",
                "z/slow",
                "/scratch",
                "alpha-tool",
                "daemon",
                "a/system",
            ]
        );
    }
}

#[test]
fn changing_directories_updates_current_groups_without_rewriting_history() {
    let first = snapshot(vec![
        in_directory(1, "/bin/node", Some("/first"), 80.0),
        in_directory(2, "/bin/node", Some("/first"), 8.0),
    ]);
    let before = groups(&first, GroupMode::Project);
    let history = GroupTotals::new(&first);
    let mut second = first.clone();
    second.procs[1].cwd = Some("/second".into());
    let after = groups(&second, GroupMode::Project);
    assert_eq!((before.len(), after.len()), (1, 2));
    assert_eq!(history.get(GroupMode::Project, &before[0].key), 11.0);
    let moved = after.iter().find(|g| g.label == "/second").unwrap();
    assert_eq!(history.get(GroupMode::Project, &moved.key), 0.0);
    assert_eq!(
        GroupTotals::new(&second).get(GroupMode::Project, &before[0].key),
        10.0
    );
    assert_eq!(moved.members[0].pid, 2);
}

#[test]
fn git_projects_combine_working_subdirectories_under_the_checkout() {
    let mut procs = vec![
        in_directory(1, "/bin/node", Some("/work/main/src"), 8.0),
        in_directory(2, "/bin/git", Some("/work/main/src"), 8.0),
        in_directory(3, "/bin/yazi", Some("/work/main/docs"), 8.0),
        in_directory(4, "/bin/pi", None, 8.0),
    ];
    for p in &mut procs {
        p.project = Some(project("github.com", "/work/main"));
    }
    procs[1].user = "other".into();
    let snap = snapshot(procs);
    let grouped = groups(&snap, GroupMode::Project);
    assert_eq!(
        (
            grouped.len(),
            grouped[0].label.as_str(),
            grouped[0].members.len()
        ),
        (1, "acme/web", 4)
    );
    let mut state = TreeState::default();
    state.expanded.insert(RowKey::Group(grouped[0].key.clone()));
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let directories: Vec<_> = visible.iter().filter(|r| r.depth == 1).collect();
    assert_eq!(
        directories
            .iter()
            .map(|r| r.label.as_str())
            .collect::<Vec<_>>(),
        ["/work/main"]
    );
    assert_eq!(directories.iter().map(|r| r.count).sum::<usize>(), 4);
    assert_eq!(directories[0].totals.cpu_pct, Some(4.0));
    state.expanded.insert(directories[0].key.clone());
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    assert_eq!(
        visible
            .iter()
            .filter(|r| r.depth == 2)
            .map(|r| r.label.as_str())
            .collect::<Vec<_>>(),
        ["git", "node", "pi", "yazi"]
    );
    assert_eq!(visible.iter().filter(|r| r.process.is_some()).count(), 4);
}

#[test]
fn local_repositories_with_matching_names_share_a_group_and_keep_their_checkouts() {
    let mut procs = vec![
        in_directory(1, "/bin/yazi", Some("/synced/engine-dj-app"), 8.0),
        in_directory(2, "/bin/node", Some("/projects/engine-dj-app/src"), 16.0),
        in_directory(3, "/bin/pi", Some("/projects/engine-dj-app"), 24.0),
        in_directory(4, "/bin/node", Some("/projects/another-app"), 0.0),
        in_directory(5, "/bin/node", Some("/remote/engine-dj-app"), 0.0),
    ];
    for (index, host, repo, checkout) in [
        (0, "", "engine-dj-app", "/synced/engine-dj-app"),
        (1, "", "engine-dj-app", "/projects/engine-dj-app"),
        (2, "", "engine-dj-app", "/projects/engine-dj-app"),
        (3, "", "another-app", "/projects/another-app"),
        (
            4,
            "git.example.com",
            "engine-dj-app",
            "/remote/engine-dj-app",
        ),
    ] {
        procs[index].project = Some(ProjectIdentity {
            host: host.into(),
            repo: repo.into(),
            checkout: checkout.into(),
        });
    }
    let snap = snapshot(procs);
    let grouped = groups(&snap, GroupMode::Project);
    assert_eq!(grouped.len(), 3);
    let local = grouped
        .iter()
        .find(|g| {
            matches!(&g.key,
                GroupKey::Project { host, repo } if host.is_empty() && repo == "engine-dj-app"
            )
        })
        .unwrap();
    assert_eq!((local.members.len(), local.totals.cpu_pct), (3, Some(6.0)));
    let mut state = TreeState::default();
    state.expanded.insert(RowKey::Group(local.key.clone()));
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let root = visible
        .iter()
        .find(|row| row.key == RowKey::Group(local.key.clone()))
        .unwrap();
    assert_eq!(
        (root.label.as_str(), root.count, root.totals.mem_rss),
        ("engine-dj-app", 3, 6 * 1024)
    );
    let checkouts: Vec<_> = visible.iter().filter(|row| row.depth == 1).collect();
    assert_eq!(
        checkouts
            .iter()
            .map(|row| (row.label.as_str(), row.count))
            .collect::<Vec<_>>(),
        [("/projects/engine-dj-app", 2), ("/synced/engine-dj-app", 1)]
    );
    assert_eq!(
        checkouts.iter().map(|row| row.totals.mem_rss).sum::<u64>(),
        root.totals.mem_rss
    );
    state.expanded.insert(checkouts[1].key.clone());
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let leaves: Vec<_> = visible
        .iter()
        .filter_map(|row| row.process.map(|p| p.pid))
        .collect();
    assert_eq!(leaves, [1]);
    state.expanded.insert(checkouts[0].key.clone());
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let mut leaves: Vec<_> = visible
        .iter()
        .filter_map(|row| row.process.map(|p| p.pid))
        .collect();
    leaves.sort_unstable();
    assert_eq!(leaves, [1, 2, 3]);
    assert_eq!(
        GroupTotals::new(&snap).get(GroupMode::Project, &local.key),
        6.0
    );
}

#[test]
fn helpers_use_their_own_directories_and_preserve_ancestry_inside_a_directory() {
    let owner = in_directory(100, "/bin/pi", Some("/tool"), 8.0);
    let mut helper = in_directory(101, "/bin/node", Some("/helper"), 80.0);
    helper.ppid = 100;
    let mut nested = in_directory(102, "/bin/git", Some("/helper"), 8.0);
    nested.ppid = 101;
    let mut unknown = in_directory(103, "/bin/python", None, 8.0);
    unknown.ppid = 100;
    let snap = snapshot(vec![owner, helper, nested, unknown]);
    let grouped = groups(&snap, GroupMode::Project);
    assert_eq!(grouped.len(), 3);
    let directory = grouped.iter().find(|g| g.label == "/helper").unwrap();
    assert_eq!(
        (directory.members.len(), directory.totals.cpu_pct),
        (2, Some(11.0))
    );
    let mut state = TreeState::default();
    state.expanded.insert(RowKey::Group(directory.key.clone()));
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let apps: Vec<_> = visible.iter().filter(|r| r.depth == 1).collect();
    assert_eq!(apps.len(), 1);
    assert_eq!((apps[0].label.as_str(), apps[0].count), ("node", 2));
    state.expanded.insert(apps[0].key.clone());
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let leaf = visible
        .iter()
        .find(|r| r.process.is_some_and(|p| p.pid == 101))
        .unwrap();
    assert_eq!(leaf.owner.unwrap().pid, 100);
    let missing = grouped.iter().find(|g| g.label == "python").unwrap();
    assert_eq!(missing.members[0].pid, 103);
    let normal = groups(&snap, GroupMode::Application);
    assert_eq!(
        (
            normal.len(),
            normal[0].label.as_str(),
            normal[0].members.len()
        ),
        (1, "pi", 4)
    );
}

#[test]
fn application_expansion_is_independent_in_each_directory_and_survives_reordering() {
    let mut snap = snapshot(vec![
        in_directory(1, "/bin/node", Some("/alpha"), 80.0),
        in_directory(2, "/bin/node", Some("/alpha"), 8.0),
        in_directory(3, "/bin/node", Some("/beta"), 80.0),
        in_directory(4, "/bin/node", Some("/beta"), 8.0),
    ]);
    let grouped = groups(&snap, GroupMode::Project);
    let mut state = TreeState::default();
    state
        .expanded
        .extend(grouped.iter().map(|g| RowKey::Group(g.key.clone())));
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let apps: Vec<_> = visible.iter().filter(|r| r.depth == 1).collect();
    assert_eq!(apps.len(), 2);
    assert_ne!(apps[0].key, apps[1].key);
    let selected = apps[0].key.clone();
    state.expanded.insert(selected.clone());
    state.selected = Some(selected.clone());
    // Move beta into a higher CPU band so alpha's selected app changes position.
    snap.procs[2].cpu_pct = 160.0;
    let grouped = groups(&snap, GroupMode::Project);
    let later = rows(&snap, GroupMode::Project, &grouped, &state);
    assert_eq!(later[state.selected_index(&later)].key, selected);
    assert_eq!(later[0].label, "/beta");
    let leaves: Vec<_> = later
        .iter()
        .filter_map(|r| r.process.map(|p| p.pid))
        .collect();
    assert_eq!(leaves, [1, 2]);
}

#[test]
fn home_directories_sort_before_other_names_after_repositories_in_each_cpu_band() {
    let home = std::path::Path::new("/home/alex");
    let mut procs = vec![
        in_directory(1, "/bin/node", home.to_str(), 8.0),
        in_directory(2, "/bin/node", home.join("alpha").to_str(), 8.0),
        in_directory(3, "/bin/node", home.join("Zulu").to_str(), 8.0),
        in_directory(4, "/bin/node", Some("/work/main"), 8.0),
        in_directory(5, "/bin/node", Some("/work/busy"), 80.0),
        in_directory(6, "/bin/daemon", home.join("system").to_str(), 400.0),
    ];
    procs[3].project = Some(project("github.com", "/work/main"));
    procs[4].project = Some(project("github.com", "/work/busy"));
    procs[4].project.as_mut().unwrap().repo = "busy/repo".into();
    procs[5].scope = ProcessScope::System;
    let mut snap = snapshot(procs);
    snap.host.home = Some("/home/alex".into());
    let grouped = groups(&snap, GroupMode::Project);
    assert_eq!(
        grouped.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(),
        [
            "busy/repo",
            "acme/web",
            "~",
            "~/alpha",
            "~/Zulu",
            "~/system"
        ]
    );
}

#[test]
fn checkout_sorting_uses_displayed_home_paths_and_cpu_bands() {
    let home = "/home/alex/checkout";
    let mut procs = vec![
        in_directory(1, "/bin/node", Some(home), 8.0),
        in_directory(2, "/bin/node", Some("/a-checkout"), 8.0),
    ];
    procs[0].project = Some(project("github.com", home));
    procs[1].project = Some(project("github.com", "/a-checkout"));
    let mut snap = snapshot(procs);
    snap.host.home = Some("/home/alex".into());
    let grouped = groups(&snap, GroupMode::Project);
    let mut state = TreeState::default();
    state.expanded.insert(RowKey::Group(grouped[0].key.clone()));
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let paths = |rows: &[TreeRow<'_>]| {
        rows.iter()
            .filter(|r| r.depth == 1)
            .map(|r| r.label.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(paths(&visible), ["~/checkout", "/a-checkout"]);
    snap.procs[1].cpu_pct = 80.0;
    let grouped = groups(&snap, GroupMode::Project);
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    assert_eq!(paths(&visible), ["/a-checkout", "~/checkout"]);
}

fn opened(snap: &Snapshot) -> Vec<String> {
    let forest = Forest::new(snap);
    let tree = Tree::new(snap, &forest, GroupMode::Project, Metric::Cpu);
    tree.expanded_rows(&tree.groups(None))
        .iter()
        .map(|row| format!("{}{} {}", "  ".repeat(row.depth), row.label, row.count))
        .collect()
}

#[test]
fn folders_nest_under_the_one_they_share() {
    let mut snap = snapshot(vec![
        in_directory(
            1,
            "/bin/zsh",
            Some("/home/me/.t3/worktrees/ui/a (deleted)"),
            0.0,
        ),
        in_directory(
            2,
            "/bin/zsh",
            Some("/home/me/.t3/worktrees/ui/b (deleted)"),
            0.0,
        ),
        in_directory(
            3,
            "/bin/zsh",
            Some("/home/me/.t3/worktrees/ui/b (deleted)"),
            0.0,
        ),
        in_directory(4, "/bin/vim", Some("/home/me/.t3/worktrees/dom/c"), 8.0),
        in_directory(5, "/bin/node", Some("/home/me/.t3/worktrees"), 0.0),
        in_directory(6, "/bin/zsh", Some("/home/me"), 0.0),
        in_directory(7, "/bin/top", Some("/home/me/notes/deep/inside"), 0.0),
    ]);
    snap.host.home = Some("/home/me".into());
    assert_eq!(
        opened(&snap),
        [
            "~ 1",
            "  zsh 1",
            "~/.t3/worktrees 5",
            "  dom/c 1",
            "    vim 1",
            "  node 1",
            "  ui 3",
            "    a (deleted) 1",
            "      zsh 1",
            "    b (deleted) 2",
            "      zsh 2",
            "        zsh 1",
            "        zsh 1",
            "~/notes/deep/inside 1",
            "  top 1",
        ]
    );
    // Each process is counted once.
    let grouped = groups(&snap, GroupMode::Project);
    assert_eq!(grouped.iter().map(|g| g.members.len()).sum::<usize>(), 7);
    let memory: u64 = snap.procs.iter().map(|p| p.mem_rss).sum();
    assert_eq!(
        grouped.iter().map(|g| g.totals.mem_rss).sum::<u64>(),
        memory
    );
}

#[test]
fn a_group_keeps_its_identity_as_folders_come_and_go() {
    let mut snap = snapshot(vec![in_directory(1, "/bin/zsh", Some("/tmp/a/b"), 0.0)]);
    let before = groups(&snap, GroupMode::Project)[0].key.clone();
    assert_eq!(groups(&snap, GroupMode::Project)[0].label, "/tmp/a/b");
    let mut state = TreeState::default();
    state.expanded.insert(RowKey::Group(before.clone()));
    snap.procs
        .push(in_directory(2, "/bin/zsh", Some("/tmp/c"), 0.0));
    let grouped = groups(&snap, GroupMode::Project);
    assert_eq!((grouped.len(), &grouped[0].key), (1, &before));
    assert_eq!(grouped[0].label, "/tmp");
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    let labels: Vec<_> = visible.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["/tmp", "a/b", "c"], "it stays open");
    // Only what is asked for opens.
    state.expanded.insert(visible[1].key.clone());
    let visible = rows(&snap, GroupMode::Project, &grouped, &state);
    assert_eq!(visible.len(), 4);
    assert_eq!(folder_of(&visible[1]).as_deref(), Some("/tmp/a/b"));
    assert_eq!(folder_of(&visible[0]).as_deref(), Some("/tmp"));
}

#[test]
fn folders_rank_with_the_applications_beside_them() {
    let mut system = in_directory(3, "/bin/daemon", Some("/tmp/busy"), 640.0);
    system.scope = ProcessScope::System;
    let snap = snapshot(vec![
        in_directory(1, "/bin/app", Some("/tmp"), 80.0),
        in_directory(2, "/bin/zsh", Some("/tmp/quiet"), 0.0),
        system,
        in_directory(4, "/bin/zsh", Some("/tmp/loud"), 160.0),
    ]);
    let order: Vec<_> = opened(&snap)
        .into_iter()
        .filter(|row| row.starts_with("  ") && !row.starts_with("    "))
        .collect();
    assert_eq!(order, ["  loud 1", "  app 1", "  quiet 1", "  busy 1"]);
}

#[test]
fn a_folder_that_is_gone_is_not_one_to_open() {
    let snap = snapshot(vec![
        in_directory(1, "/bin/zsh", Some("/tmp/a (deleted)"), 0.0),
        in_directory(2, "/bin/zsh", None, 0.0),
    ]);
    let forest = Forest::new(&snap);
    let tree = Tree::new(&snap, &forest, GroupMode::Project, Metric::Cpu);
    let grouped = tree.groups(None);
    let visible = tree.rows(&grouped, &TreeState::default());
    let gone = visible.iter().find(|row| row.label == "/tmp/a (deleted)");
    assert_eq!(folder_of(gone.unwrap()), None);
}

#[test]
fn only_the_folder_itself_tells_that_it_is_gone() {
    let labels = |folders: &[&str]| {
        let processes = (1..).zip(folders);
        let processes = processes.map(|(pid, path)| in_directory(pid, "/bin/zsh", Some(path), 0.0));
        groups(&snapshot(processes.collect()), GroupMode::Project)[0]
            .label
            .clone()
    };
    assert_eq!(labels(&["/tmp/a (deleted)", "/tmp/b (deleted)"]), "/tmp");
    assert_eq!(
        labels(&["/tmp/a (deleted)", "/tmp/a/b"]),
        "/tmp/a (deleted)"
    );
    assert_eq!(
        labels(&["/tmp/a/b", "/tmp/a (deleted)"]),
        "/tmp/a (deleted)"
    );
    assert_eq!(
        labels(&["/tmp/a (deleted)", "/tmp/a (deleted)"]),
        "/tmp/a (deleted)"
    );
    assert_eq!(
        labels(&["/tmp/a (deleted)", "/tmp/a"]),
        "/tmp/a",
        "made anew"
    );
}
