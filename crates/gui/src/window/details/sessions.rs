//! Live sessions associated with a selected local process.

use std::io;
use std::process::Command;
use std::time::{Duration, SystemTime};

use gpui::{Context, Task};
use serde::Deserialize;
use syswatch_core::collect::scrubbed;
use syswatch_core::process_tree::{application, RowKey};
use syswatch_core::procs::Details;

use crate::monitor::Monitor;

const HELPER: &str = "syswatch-agent-sessions";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) struct Query {
    harness: &'static str,
    pid: u32,
    started: u64,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub(super) struct Session {
    pub id: String,
    pub name: String,
    pub state: String,
}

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
        let RowKey::Process(pid, Some(started)) = details.key.as_ref()? else {
            return None;
        };
        let process = monitor
            .latest()?
            .procs
            .iter()
            .find(|p| p.pid == *pid && p.start_time == Some(*started))?;
        let harness = match application(process).1.to_ascii_lowercase().as_str() {
            "claude" => "claude-code",
            "codex" => "codex",
            "agy" | "antigravity" => "agy",
            _ => return None,
        };
        let started = started
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_secs();
        Some(Self {
            harness,
            pid: *pid,
            started,
        })
    }

    fn read(self) -> io::Result<Vec<Session>> {
        let sibling = std::env::current_exe()?.with_file_name(HELPER);
        let output = Command::new(if sibling.is_file() {
            sibling.as_os_str()
        } else {
            HELPER.as_ref()
        })
        .args([
            self.harness,
            &self.pid.to_string(),
            &self.started.to_string(),
        ])
        .output()?;
        if !output.status.success() {
            return Err(io::Error::other("agent session lookup failed"));
        }
        decode(&output.stdout)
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
        self.query = query;
        self.result = query.map(|_| Result::Loading);
        self.task = query.map(|query| {
            cx.spawn(async move |this, cx| {
                let background = cx.background_executor();
                background.timer(Duration::from_millis(150)).await;
                let result = background.spawn(async move { query.read() }).await;
                let _ = this.update(cx, |this, cx| {
                    let lookup = get(this);
                    if lookup.query == Some(query) {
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

    #[test]
    fn session_data_is_decoded_and_scrubbed() {
        let sessions = decode(br#"[{"id":"one","name":"Review\u001b","state":"working"},{"id":"","name":"missing","state":""}]"#).unwrap();
        assert_eq!(
            sessions,
            [Session {
                id: "one".into(),
                name: "Review·".into(),
                state: "working".into(),
            }]
        );
        assert!(decode(b"something else").is_err());
    }
}
