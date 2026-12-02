//! The tree of a row's details, with what repeats folded.
//!
//! Programs that each started only the next are one row, and workers of one program
//! are one that tells how many they are. Folding goes by the shape of the tree alone,
//! so what a row uses never changes what is shown.

use std::collections::HashSet;

use crate::process_tree::{GroupKey, RowKey};
use crate::procs::{ProcessRow, Span};
use crate::tone::Tone;

/// The most that Linux tells of the name of a process.
const TOLD: usize = 15;
/// Between names of programs that each started the next.
const THEN: &str = " \u{203a} ";
/// More of them than this name the first and the last where there is no room for all.
const NAMED: usize = 2;

/// What people opened, closed and unfolded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Folds {
    /// Branches that are open or closed other than at first.
    toggled: HashSet<RowKey>,
    /// The first of programs that each started the next, shown one by one.
    unfolded: HashSet<RowKey>,
}

/// One of the programs that led to a row: the group it stands for, and the one
/// process of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub group: ProcessRow,
    pub own: ProcessRow,
}

/// A row of the details' tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Folded {
    /// The row itself, or the last of those folded into it.
    pub row: ProcessRow,
    pub depth: usize,
    /// The programs that led to it, the outermost first.
    pub through: Vec<Link>,
    /// It is the first of programs that are shown one by one.
    pub unfolded: bool,
    /// It holds nothing but so many processes of its own name.
    pub workers: Option<usize>,
    /// It is one of those.
    pub worker: bool,
}

/// A piece of a row's label.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Names(Vec<Span>),
    /// So many names that are left out.
    LeftOut(usize),
}

/// Which names a label has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    All,
    Ends,
    Last,
}

/// The characters that what stands for left out names takes.
const LEFT_OUT: usize = 5;
/// And those of a button after names.
const BUTTON: usize = 3;

/// A row and where its own rows end.
type Branch = (usize, usize);

/// Whether a row is a program with what it started, not a place.
fn program(row: &ProcessRow) -> bool {
    matches!(
        row.key,
        RowKey::Application(..) | RowKey::Helper(..) | RowKey::Group(GroupKey::Application { .. })
    )
}

/// The rows of `depth` from `from` to `end`.
fn at_depth(rows: &[ProcessRow], (from, end): Branch, depth: usize) -> Vec<Branch> {
    let mut found: Vec<Branch> = Vec::new();
    for (at, row) in rows.iter().enumerate().take(end).skip(from) {
        if row.depth == depth {
            if let Some(last) = found.last_mut() {
                last.1 = at;
            }
            found.push((at, end));
        }
    }
    found
}

/// The rows right under one.
fn under(rows: &[ProcessRow], (at, end): Branch) -> Vec<Branch> {
    at_depth(rows, (at + 1, end), rows[at].depth + 1)
}

/// The one branch of a program that only started another, and the one process of its
/// own.
fn only_started(rows: &[ProcessRow], branch: Branch) -> Option<(Branch, usize)> {
    if !program(&rows[branch.0]) {
        return None;
    }
    let (branches, own): (Vec<_>, Vec<_>) = under(rows, branch)
        .into_iter()
        .partition(|(at, _)| rows[*at].expandable);
    match (branches.as_slice(), own.as_slice()) {
        ([next], [(own, _)]) => Some((*next, *own)),
        _ => None,
    }
}

/// Whether a process has the name of a program, which Linux tells the start of.
fn called(process: &str, program: &str) -> bool {
    process == program || (process.len() == TOLD && program.starts_with(process))
}

/// How many processes a program holds, where they are all it holds and are called as
/// it is.
fn workers(rows: &[ProcessRow], branch: Branch) -> Option<usize> {
    let row = &rows[branch.0];
    let under = under(rows, branch);
    let same = |(at, _): &Branch| {
        let process = &rows[*at];
        !process.expandable && called(&process.text(), &row.text())
    };
    (under.len() > 1 && under.iter().all(same)).then_some(under.len())
}

impl Folds {
    /// Open or close a branch.
    pub fn toggle(&mut self, key: RowKey) {
        flip(&mut self.toggled, key);
    }

    /// Set every disclosure in a subtree, keeping chain folding as it is.
    pub fn expand_branch(&mut self, tree: &[ProcessRow], root: Option<&RowKey>, expanded: bool) {
        let branch = match root {
            None => (0, tree.len()),
            Some(key) => {
                let Some(at) = tree.iter().position(|row| &row.key == key) else {
                    return;
                };
                let below = tree[at + 1..]
                    .iter()
                    .take_while(|row| row.depth > tree[at].depth);
                (at, at + 1 + below.count())
            }
        };
        for at in branch.0..branch.1 {
            let row = &tree[at];
            if !row.expandable {
                continue;
            }
            let below = tree[at + 1..branch.1]
                .iter()
                .take_while(|child| child.depth > row.depth);
            if expanded == workers(tree, (at, at + 1 + below.count())).is_some() {
                self.toggled.insert(row.key.clone());
            } else {
                self.toggled.remove(&row.key);
            }
        }
    }

    /// Show programs that each started the next one by one, or as one again.
    pub fn unfold(&mut self, first: RowKey) {
        flip(&mut self.unfolded, first);
    }

    /// The rows to show of a tree with all branches open.
    pub fn rows(&self, tree: &[ProcessRow]) -> Vec<Folded> {
        let mut shown = Vec::new();
        for branch in at_depth(tree, (0, tree.len()), 0) {
            self.show(tree, branch, (0, false), false, &mut shown);
        }
        shown
    }

    fn show(
        &self,
        rows: &[ProcessRow],
        branch: Branch,
        (depth, worker): (usize, bool),
        one_by_one: bool,
        shown: &mut Vec<Folded>,
    ) {
        let next = only_started(rows, branch);
        let key = &rows[branch.0].key;
        let unfolded = next.is_some() && !one_by_one && self.unfolded.contains(key);
        let one_by_one = one_by_one || unfolded;
        let (mut last, mut through) = (branch, Vec::new());
        while let Some((next, own)) = only_started(rows, last).filter(|_| !one_by_one) {
            through.push(Link {
                group: rows[last.0].clone(),
                own: rows[own].clone(),
            });
            last = next;
        }
        let row = &rows[last.0];
        let workers = workers(rows, last);
        // What is in workers is told by their row, so they are closed at first.
        let open = row.expandable && (workers.is_some() == self.toggled.contains(&row.key));
        shown.push(Folded {
            row: ProcessRow {
                expanded: open,
                ..row.clone()
            },
            depth,
            through,
            unfolded,
            workers,
            worker,
        });
        if !open {
            return;
        }
        for child in under(rows, last) {
            // Only what it started goes on one by one.
            let goes_on = next.is_some_and(|(next, _)| next == child);
            let inner = (depth + 1, workers.is_some());
            self.show(rows, child, inner, goes_on, shown);
        }
    }
}

fn flip(keys: &mut HashSet<RowKey>, key: RowKey) {
    if !keys.remove(&key) {
        keys.insert(key);
    }
}

impl Folded {
    /// What stands for all of it: the outermost of the rows folded into it.
    pub fn whole(&self) -> &ProcessRow {
        self.through.first().map_or(&self.row, |link| &link.group)
    }

    /// Every name in it, as one string.
    pub fn text(&self) -> String {
        let through = self.through.iter().map(|link| link.group.text());
        let names: Vec<_> = through.chain([self.row.text()]).collect();
        names.join(THEN)
    }

    /// Its label, with every name where `room` has that many characters. Otherwise
    /// the first and the last, and those between that are busy by themselves. Where
    /// that is too much, the last alone, which is the row's own.
    pub fn label(&self, room: usize) -> Vec<Piece> {
        // Something to unfold it with goes after names, or stands for some of them.
        let button = |pieces: &[Piece]| match self.through.is_empty() || left_out(pieces) {
            true => 0,
            false => BUTTON,
        };
        let fits = |pieces: &Vec<Piece>| width(pieces) + button(pieces) <= room;
        let named = [Named::All, Named::Ends].into_iter();
        let pieces = named.map(|named| self.pieces(named)).find(fits);
        pieces.unwrap_or_else(|| self.pieces(Named::Last))
    }

    fn pieces(&self, named: Named) -> Vec<Piece> {
        let quiet = |text: &str| Span::new(text.to_owned(), Tone::Muted);
        let mut pieces = Vec::new();
        let mut names = Vec::new();
        let mut left_out = 0;
        let mut leave_out = |left_out: &mut usize, names: &mut Vec<Span>| {
            if *left_out > 0 {
                // What stands for them has space of its own around it.
                if let Some(last) = names.last_mut() {
                    let trimmed = last.text.trim_end().len();
                    last.text.to_mut().truncate(trimmed);
                }
                if !names.is_empty() {
                    pieces.push(Piece::Names(std::mem::take(names)));
                }
                pieces.push(Piece::LeftOut(std::mem::take(left_out)));
                match named {
                    // What follows is cut where it does not fit, not this.
                    Named::Last => pieces.push(Piece::Names(vec![quiet(THEN.trim())])),
                    _ => names.push(quiet(THEN.trim_start())),
                }
            }
        };
        for (at, link) in self.through.iter().enumerate() {
            // Its own process tells whether it is busy, not what it started.
            let busy = link.own.tone() != Tone::Idle;
            let name = match named {
                Named::All => true,
                Named::Ends => self.through.len() <= NAMED || at == 0 || busy,
                Named::Last => false,
            };
            if !name {
                left_out += 1;
                continue;
            }
            leave_out(&mut left_out, &mut names);
            names.push(Span::new(
                link.group.text(),
                match busy {
                    true => link.own.tone(),
                    false => Tone::Muted,
                },
            ));
            names.push(quiet(THEN));
        }
        leave_out(&mut left_out, &mut names);
        names.extend(self.row.label.iter().cloned());
        if let Some(workers) = self.workers {
            names.push(quiet(&format!(" \u{d7}{workers}")));
        }
        // Processes of one name are told apart by their numbers.
        if let (true, Some(pid)) = (self.worker, self.row.pid) {
            names.push(quiet(&format!(" {pid}")));
        }
        pieces.push(Piece::Names(names));
        pieces
    }
}

/// Whether a label has something that stands for names.
pub fn left_out(pieces: &[Piece]) -> bool {
    pieces
        .iter()
        .any(|piece| matches!(piece, Piece::LeftOut(_)))
}

/// How many characters pieces of a label take. What stands for names that are left out
/// takes a few.
pub fn width(pieces: &[Piece]) -> usize {
    let wide = |piece: &Piece| match piece {
        Piece::Names(spans) => spans.iter().map(|span| span.text.chars().count()).sum(),
        Piece::LeftOut(_) => LEFT_OUT,
    };
    pieces.iter().map(wide).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::{ProcTick, ProjectIdentity, Snapshot};
    use crate::procs::ProcessTable;

    /// A shell that started a runner of a build, which started a compiler with three
    /// workers, and an editor with a server.
    fn snap() -> Snapshot {
        let process = |pid, ppid, name: &str, cpu| ProcTick {
            pid,
            ppid,
            name: name.into(),
            exe: Some(format!("/usr/bin/{name}")),
            // A shell without a command is a session, which starts nothing.
            cmd: format!("{name} -c build"),
            cwd: Some("/work/repo".into()),
            project: Some(ProjectIdentity {
                host: "github.com".into(),
                repo: "owner/repo".into(),
                checkout: "/work/repo".into(),
            }),
            cpu_pct: cpu,
            mem_rss: 1,
            ..ProcTick::default()
        };
        let mut snap = Snapshot {
            procs: vec![
                process(101, 0, "just", 0.),
                process(102, 101, "dash", 0.),
                process(103, 102, "runner", 0.),
                process(104, 103, "cargo", 1.),
                process(105, 104, "rustc", 30.),
                process(106, 104, "rustc", 30.),
                process(107, 104, "rustc", 30.),
                process(108, 104, "sccache", 0.),
                process(120, 0, "zed", 0.),
                process(121, 120, "gopls", 0.),
                process(122, 120, "zls", 0.),
                process(130, 0, "zsh", 0.),
                process(131, 0, "zsh", 0.),
            ],
            ..Snapshot::default()
        };
        snap.cpu.per_core = vec![0.; 4];
        snap
    }

    /// The rows in the repository.
    fn inside(snap: &Snapshot) -> Vec<ProcessRow> {
        let rows = ProcessTable::expanded(snap).rows;
        rows.into_iter()
            .filter(|row| row.depth > 0)
            .map(|row| ProcessRow {
                depth: row.depth - 1,
                ..row
            })
            .collect()
    }

    fn pictured(shown: &[Folded]) -> Vec<String> {
        let one = |shown: &Folded| format!("{}{}", "  ".repeat(shown.depth), label(shown, 99));
        shown.iter().map(one).collect()
    }

    fn label(shown: &Folded, room: usize) -> String {
        let text = |piece: &Piece| match piece {
            Piece::Names(spans) => spans.iter().map(Span::as_str).collect(),
            Piece::LeftOut(count) => format!("[+{count}]"),
        };
        shown.label(room).iter().map(text).collect()
    }

    #[test]
    fn programs_that_each_started_the_next_are_one_row() {
        let rows = inside(&snap());
        let shown = Folds::default().rows(&rows);
        assert_eq!(
            pictured(&shown),
            [
                "/work/repo",
                "  just › dash › runner › cargo",
                "    rustc ×3",
                "    cargo",
                "    sccache",
                "  zed",
                "    gopls",
                "    zed",
                "    zls",
                "  zsh ×2",
            ]
        );
        let chain = &shown[1];
        assert_eq!(chain.whole().cpu.text, "23%", "what all of it uses");
        let own: Vec<_> = chain.through.iter().map(|link| link.own.pid).collect();
        assert_eq!(own, [Some(101), Some(102), Some(103)]);
        assert_eq!(chain.text(), "just › dash › runner › cargo");
        assert_eq!(chain.row.text(), "cargo");
    }

    #[test]
    fn names_that_do_not_fit_are_left_out_between_the_first_and_the_last() {
        let mut snap = snap();
        let chain = |snap: &Snapshot| Folds::default().rows(&inside(snap))[1].clone();
        let shown = chain(&snap);
        assert_eq!(width(&shown.label(99)), 28);
        assert_eq!(label(&shown, 31), "just › dash › runner › cargo");
        assert_eq!(label(&shown, 30), "just ›[+2]› cargo");
        assert_eq!(label(&shown, 18), "just ›[+2]› cargo");
        assert_eq!(label(&shown, 17), "[+3]›cargo");
        let tones: Vec<_> = match &shown.label(31)[0] {
            Piece::Names(spans) => spans.iter().map(|span| span.tone).collect(),
            other => panic!("{other:?}"),
        };
        assert!(tones[..6].iter().all(|tone| *tone == Tone::Muted));
        assert_eq!(tones[6], shown.row.tone(), "the last is the row's own");
        // One that is busy by itself is named.
        snap.procs[2].cpu_pct = 80.;
        assert_eq!(label(&chain(&snap), 27), "just ›[+1]› runner › cargo");
        // Two that led to it are few.
        snap.procs.remove(0);
        assert_eq!(label(&chain(&snap), 17), "runner › cargo");
        assert_eq!(label(&chain(&snap), 16), "[+1]›cargo");
    }

    #[test]
    fn branches_open_and_close_and_workers_are_closed_at_first() {
        let rows = inside(&snap());
        let mut folds = Folds::default();
        let workers = folds.rows(&rows)[2].clone();
        assert!(!workers.row.expanded);
        assert_eq!(workers.workers, Some(3));
        folds.toggle(workers.row.key.clone());
        let shown = folds.rows(&rows);
        assert_eq!(
            pictured(&shown)[2..6],
            [
                "    rustc ×3",
                "      rustc 105",
                "      rustc 106",
                "      rustc 107"
            ]
        );
        assert!(shown[3].worker);
        // A row of several programs folded is closed by the last one's key.
        folds.toggle(shown[1].row.key.clone());
        let shown = folds.rows(&rows);
        assert_eq!(shown[2].row.text(), "zed");
        folds.toggle(shown[0].row.key.clone());
        assert_eq!(folds.rows(&rows).len(), 1);
        folds.toggle(shown[0].row.key.clone());
        folds.toggle(shown[1].row.key.clone());
        folds.toggle(workers.row.key);
        assert_eq!(folds, Folds::default());
    }

    #[test]
    fn folded_programs_are_shown_one_by_one() {
        let rows = inside(&snap());
        let mut folds = Folds::default();
        folds.unfold(folds.rows(&rows)[1].whole().key.clone());
        let shown = folds.rows(&rows);
        assert_eq!(
            pictured(&shown)[..10],
            [
                "/work/repo",
                "  just",
                "    dash",
                "      runner",
                "        cargo",
                "          rustc ×3",
                "          cargo",
                "          sccache",
                "        runner",
                "      dash",
            ]
        );
        assert!(shown[1].unfolded && !shown[2].unfolded);
        assert!(shown.iter().all(|shown| shown.through.is_empty()));
        folds.unfold(shown[1].row.key.clone());
        assert_eq!(folds, Folds::default());
    }

    #[test]
    fn workers_are_known_by_the_start_of_their_name() {
        for (process, program, same) in [
            ("rustc", "rustc", true),
            ("chrome-headless", "chrome-headless-shell", true),
            ("chrome", "chrome-headless-shell", false),
            ("chrome-crashpad", "chrome-headless-shell", false),
        ] {
            assert_eq!(called(process, program), same, "{process}");
        }
    }

    #[test]
    fn places_never_fold() {
        let mut snap = snap();
        snap.procs.truncate(1);
        let shown = Folds::default().rows(&inside(&snap));
        assert_eq!(pictured(&shown), ["/work/repo", "  just"]);
        // Nor one that has a program and a process.
        let mut snap = self::snap();
        snap.procs.drain(4..);
        snap.procs[3].ppid = 101;
        snap.procs[3].name = "zsh".into();
        snap.procs[3].exe = Some("/usr/bin/zsh".into());
        snap.procs[3].ppid = 0;
        let shown = Folds::default().rows(&inside(&snap));
        assert_eq!(shown[0].text(), "/work/repo");
        assert!(shown[0].through.is_empty());
        assert_eq!(shown.iter().filter(|row| row.depth == 1).count(), 2);
        assert!(Folds::default().rows(&[]).is_empty());
    }
}
