//! Progress of termination requests for one sampled machine.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::collect::Snapshot;
use crate::process_tree::{Forest, GroupMode, RowKey, Tree};
use crate::signal::{Refusal, Target};

const GRACE: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Termination {
    Sending,
    Waiting(Instant),
    Failed { process: String, reason: String },
}

pub struct Attempt {
    id: u64,
    targets: Vec<Target>,
}

#[derive(Default)]
pub struct Terminations {
    last: u64,
    processes: HashMap<RowKey, (u64, Termination)>,
    groups: HashMap<RowKey, Vec<RowKey>>,
}

fn key(target: &Target) -> RowKey {
    RowKey::Process(target.pid, target.start)
}

impl Terminations {
    pub fn is_empty(&self) -> bool {
        self.processes.is_empty()
    }

    pub fn get(&self, key: &RowKey) -> Option<&Termination> {
        if let Some((_, state)) = self.processes.get(key) {
            return Some(state);
        }
        self.groups
            .get(key)?
            .iter()
            .filter_map(|key| self.processes.get(key).map(|(_, state)| state))
            .max_by_key(|state| matches!(state, Termination::Failed { .. }))
    }

    pub fn group(&mut self, snapshot: &Snapshot, forest: &Forest) {
        self.groups.clear();
        if self.processes.is_empty() {
            return;
        }
        let tree = Tree::new(snapshot, forest, GroupMode::Project);
        for row in tree
            .expanded_rows(&tree.groups(None))
            .into_iter()
            .filter(|row| row.process.is_none())
        {
            let tracked: Vec<_> = row
                .members
                .into_iter()
                .map(|process| RowKey::Process(process.pid, process.start_time))
                .filter(|key| self.processes.contains_key(key))
                .collect();
            if !tracked.is_empty() {
                self.groups.insert(row.key, tracked);
            }
        }
    }

    pub fn begin(&mut self, targets: &[Target]) -> Attempt {
        self.last += 1;
        let id = self.last;
        for target in targets {
            self.processes
                .insert(key(target), (id, Termination::Sending));
        }
        Attempt {
            id,
            targets: targets.to_vec(),
        }
    }

    pub fn finish(&mut self, attempt: Attempt, refusals: &[Refusal], now: Instant) {
        let refused: HashMap<_, _> = refusals
            .iter()
            .map(|refusal| (key(&refusal.target), &refusal.reason))
            .collect();
        for target in attempt.targets {
            let key = key(&target);
            if let Some((_, state)) = self
                .processes
                .get_mut(&key)
                .filter(|(id, _)| *id == attempt.id)
            {
                let failure = refused.get(&key).map(|reason| reason.as_str()).or_else(|| {
                    target
                        .start
                        .is_none()
                        .then_some("Could not verify the process start time")
                });
                *state = match failure {
                    Some(reason) => Termination::Failed {
                        process: format!("{} ({})", target.name, target.pid),
                        reason: reason.into(),
                    },
                    None => Termination::Waiting(now + GRACE),
                };
            }
        }
    }

    pub fn observe(&mut self, snapshot: &Snapshot, now: Instant) {
        if self.processes.is_empty() {
            return;
        }
        let running: HashMap<_, _> = snapshot
            .procs
            .iter()
            .filter(|p| p.state != 'Z')
            .map(|p| (RowKey::Process(p.pid, p.start_time), p))
            .collect();
        self.processes.retain(|key, (_, state)| {
            let Some(process) = running.get(key) else {
                return false;
            };
            if matches!(state, Termination::Waiting(until) if now >= *until) {
                *state = Termination::Failed {
                    process: format!("{} ({})", process.name, process.pid),
                    reason: "Still running after SIGTERM".into(),
                };
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use crate::collect::ProcTick;

    use super::*;

    #[test]
    fn progress_follows_the_process_and_ignores_old_results() {
        let target = Target {
            pid: 123,
            start: Some(SystemTime::UNIX_EPOCH),
            name: "worker".into(),
        };
        let process = key(&target);
        let mut terminations = Terminations::default();
        let old = terminations.begin(std::slice::from_ref(&target));
        let current = terminations.begin(std::slice::from_ref(&target));
        let start = Instant::now();
        let refused = [Refusal {
            target: target.clone(),
            reason: "Permission denied".into(),
        }];
        terminations.finish(old, &refused, start);
        assert_eq!(terminations.get(&process), Some(&Termination::Sending));
        terminations.finish(current, &[], start);
        assert_eq!(
            terminations.get(&process),
            Some(&Termination::Waiting(start + GRACE))
        );
        let mut snap = Snapshot {
            procs: vec![ProcTick {
                pid: target.pid,
                name: target.name.clone(),
                start_time: target.start,
                ..ProcTick::default()
            }],
            ..Snapshot::default()
        };
        terminations.observe(&snap, start + GRACE);
        assert_eq!(
            terminations.get(&process),
            Some(&Termination::Failed {
                process: "worker (123)".into(),
                reason: "Still running after SIGTERM".into(),
            })
        );
        let retry = terminations.begin(std::slice::from_ref(&target));
        terminations.finish(retry, &refused, start);
        assert_eq!(
            terminations.get(&process),
            Some(&Termination::Failed {
                process: "worker (123)".into(),
                reason: "Permission denied".into(),
            })
        );
        let pending = terminations.begin(std::slice::from_ref(&target));
        terminations.finish(pending, &[], start);
        snap.procs[0].state = 'Z';
        terminations.observe(&snap, start + GRACE);
        assert_eq!(terminations.get(&process), None);
        terminations.begin(std::slice::from_ref(&target));
        snap.procs[0].state = 'R';
        snap.procs[0].start_time = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1));
        terminations.observe(&snap, start + GRACE);
        assert_eq!(terminations.get(&process), None);
    }

    #[test]
    fn a_target_without_a_start_time_reports_why_it_cannot_be_signalled() {
        let target = Target {
            pid: 123,
            start: None,
            name: "worker".into(),
        };
        let mut terminations = Terminations::default();
        let attempt = terminations.begin(std::slice::from_ref(&target));
        terminations.finish(attempt, &[], Instant::now());
        assert_eq!(
            terminations.get(&key(&target)),
            Some(&Termination::Failed {
                process: "worker (123)".into(),
                reason: "Could not verify the process start time".into(),
            })
        );
    }
}
