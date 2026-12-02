//! Live sessions associated with a selected local process.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

use gpui::{Context, Global, Task};
use serde::Deserialize;
use syswatch_core::collect::{scrubbed, ProcTick};
use syswatch_core::process_tree::{application, RowKey};
use syswatch_core::procs::{Details, Kind};

use crate::monitor::Monitor;

const HELPER: &str = "syswatch-agent-sessions";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Query(Vec<Target>);

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Target {
    harness: &'static str,
    pid: u32,
    started: u64,
}

/// A session of an agent, matched to a process or guessed.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub state: String,
    /// Why it is listed when nothing ties it to the process.
    #[serde(default)]
    pub guess: Option<Guess>,
    /// When it was last seen at work, in Unix milliseconds, if guessed.
    #[serde(default, rename = "lastActivity")]
    pub last_activity: Option<u64>,
}

/// What a session that cannot be matched to its process is guessed from.
#[derive(Debug, Copy, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Guess {
    /// A Codex app server logged work on the thread since it started.
    Logged,
    /// A Claude Code subagent wrote its transcript recently, without a final answer.
    Unfinished,
}

/// What answers lookups in place of the helper, by harness and PID: a made-up
/// computer has no sessions to look up.
#[derive(Clone, Copy)]
pub struct Answer(pub fn(&str, u32) -> Vec<Session>);

impl Global for Answer {}

pub(super) enum Result {
    Loading,
    Failed,
    Found(Vec<Session>),
}

#[derive(Default)]
pub(crate) struct Lookup {
    query: Option<Query>,
    result: Option<Result>,
    task: Option<Task<()>>,
}

impl Query {
    pub(crate) fn of(details: &Details, monitor: &Monitor) -> Option<Self> {
        if monitor.status().is_some() || monitor.look().is_some() {
            return None;
        }
        Self::selected(details, &monitor.latest()?.procs)
    }

    fn selected(details: &Details, processes: &[ProcTick]) -> Option<Self> {
        let mut targets = Vec::new();
        if let Some(RowKey::Process(pid, Some(start))) = details.key {
            let process = processes
                .iter()
                .find(|process| process.pid == pid && process.start_time == Some(start))?;
            targets.push(Target::of(process)?);
        } else if details.kind == Kind::Application {
            let processes: HashMap<_, _> = processes.iter().map(|p| (p.pid, p)).collect();
            targets.extend(details.tree.iter().filter_map(|row| {
                let RowKey::Process(pid, Some(start)) = row.key else {
                    return None;
                };
                let process = processes.get(&pid)?;
                (process.start_time == Some(start)).then(|| Target::of(process))?
            }));
            targets.sort_unstable();
            targets.dedup();
        }
        (!targets.is_empty()).then_some(Self(targets))
    }

    fn answered(&self, answer: fn(&str, u32) -> Vec<Session>) -> Vec<Session> {
        let found = self.0.iter();
        found
            .flat_map(|target| answer(target.harness, target.pid))
            .collect()
    }

    fn read(&self) -> io::Result<Vec<Session>> {
        let sibling = std::env::current_exe()?.with_file_name(HELPER);
        let output = Command::new(if sibling.is_file() {
            sibling.as_os_str()
        } else {
            HELPER.as_ref()
        })
        .args(self.0.iter().flat_map(|target| {
            [
                target.harness.to_owned(),
                target.pid.to_string(),
                target.started.to_string(),
            ]
        }))
        .output()?;
        if !output.status.success() {
            return Err(io::Error::other("agent session lookup failed"));
        }
        decode(&output.stdout)
    }
}

impl Target {
    fn of(process: &ProcTick) -> Option<Self> {
        fn harness(name: &str) -> Option<&'static str> {
            match name.to_ascii_lowercase().trim_end_matches(".exe") {
                "claude" => Some("claude-code"),
                "codex" => Some("codex"),
                "agy" | "antigravity" => Some("agy"),
                _ => None,
            }
        }
        // A CLI inside an app bundle retains its own session identity.
        let executable = process
            .exe
            .as_deref()
            .and_then(|exe| Path::new(exe).file_name());
        let harness = executable
            .and_then(|name| name.to_str())
            .and_then(harness)
            .or_else(|| harness(&application(process).1))?;
        Some(Self {
            harness,
            pid: process.pid,
            started: process
                .start_time?
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()?
                .as_secs(),
        })
    }
}

fn decode(bytes: &[u8]) -> io::Result<Vec<Session>> {
    let mut sessions: Vec<Session> = serde_json::from_slice(bytes)?;
    for session in &mut sessions {
        session.id = scrubbed(std::mem::take(&mut session.id));
        session.name = scrubbed(std::mem::take(&mut session.name));
        session.state = scrubbed(std::mem::take(&mut session.state));
    }
    sessions.retain(|session| !session.id.is_empty());
    Ok(sessions)
}

impl Lookup {
    pub(super) fn result(&self) -> Option<&Result> {
        self.result.as_ref()
    }

    pub(crate) fn refresh<T: 'static>(
        &mut self,
        query: Option<Query>,
        get: fn(&mut T) -> &mut Self,
        cx: &mut Context<T>,
    ) {
        if self.query == query {
            return;
        }
        self.query.clone_from(&query);
        self.result = query.as_ref().map(|_| Result::Loading);
        self.task = query.map(|query| {
            cx.spawn(async move |this, cx| {
                let background = cx.background_executor();
                background.timer(Duration::from_millis(150)).await;
                let request = query.clone();
                let answer = cx.update(|cx| cx.try_global::<Answer>().copied());
                let result = background
                    .spawn(async move {
                        match answer {
                            Some(Answer(answer)) => Ok(request.answered(answer)),
                            None => request.read(),
                        }
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let lookup = get(this);
                    if lookup.query.as_ref() == Some(&query) {
                        lookup.result = Some(result.map_or(Result::Failed, Result::Found));
                        cx.notify();
                    }
                });
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, ppid: u32, exe: &str) -> ProcTick {
        ProcTick {
            pid,
            ppid,
            name: Path::new(exe).file_name().unwrap().to_str().unwrap().into(),
            exe: Some(exe.into()),
            start_time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(100)),
            ..ProcTick::default()
        }
    }

    #[test]
    fn embedded_codex_uses_its_executable_identity() {
        let codex = process(
            2,
            1,
            "/Applications/ChatGPT.app/Contents/Frameworks/CodexCLI.app/Contents/MacOS/codex",
        );
        let details = Details {
            key: Some(RowKey::Process(codex.pid, codex.start_time)),
            ..Details::default()
        };
        let query = Query::selected(&details, &[codex]).expect("embedded Codex can be queried");
        assert_eq!(
            query.0[0],
            Target {
                harness: "codex",
                pid: 2,
                started: 100
            }
        );
    }

    #[test]
    fn application_details_query_matching_member_processes() {
        use syswatch_core::collect::Snapshot;
        use syswatch_core::process_tree::{Forest, TreeState};
        use syswatch_core::procs::ProcessTable;
        use syswatch_core::tiers::Tiers;

        let mut snap = Snapshot {
            procs: vec![process(2, 1, "/bin/claude"), process(3, 2, "/bin/helper")],
            ..Snapshot::default()
        };
        snap.cpu.per_core = vec![0.];
        let forest = Forest::new(&snap);
        let table = ProcessTable::navigable(&snap, &forest, &Tiers::NOW, &mut TreeState::default());
        assert_eq!(table.details.kind, Kind::Application);
        let query =
            Query::selected(&table.details, &snap.procs).expect("Claude group can be queried");
        assert_eq!(
            query.0,
            [Target {
                harness: "claude-code",
                pid: 2,
                started: 100
            }]
        );

        snap.procs[0].start_time = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(101));
        assert!(Query::selected(&table.details, &snap.procs).is_none());
    }

    #[test]
    fn session_data_is_decoded_and_scrubbed() {
        let sessions = decode(br#"[{"id":"one","name":"Review\u001b","state":"working"},{"id":"","name":"missing","state":""},{"id":"agent-1","name":"Search\u0007","state":"","guess":"unfinished","lastActivity":1700000000000},{"id":"thread","name":"","state":"","guess":"logged"}]"#).unwrap();
        assert_eq!(
            sessions,
            [
                Session {
                    id: "one".into(),
                    name: "Review·".into(),
                    state: "working".into(),
                    guess: None,
                    last_activity: None,
                },
                Session {
                    id: "agent-1".into(),
                    name: "Search·".into(),
                    state: String::new(),
                    guess: Some(Guess::Unfinished),
                    last_activity: Some(1_700_000_000_000),
                },
                Session {
                    id: "thread".into(),
                    name: String::new(),
                    state: String::new(),
                    guess: Some(Guess::Logged),
                    last_activity: None,
                },
            ]
        );
        assert!(decode(b"something else").is_err());
        assert!(decode(br#"[{"id":"x","name":"","state":"","guess":"hoped"}]"#).is_err());
    }
}
