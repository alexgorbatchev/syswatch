//! Recent process starts and exits, indexed by process-tree row.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::collect::{ProcTick, Snapshot};
use crate::process_tree::RowKey;
use crate::row_history::RowTotals;

const RISE: Duration = Duration::from_millis(150);
const FADE: Duration = Duration::from_millis(4_850);
const FULL: f32 = 5.;
/// Minimum interval between redraws while a pulse rises.
const RISE_STEP: Duration = Duration::from_millis(150);
/// Minimum interval between redraws while a pulse fades.
const FADE_STEP: Duration = Duration::from_millis(1_050);
/// Smallest change in pulse level worth scheduling an extra redraw for.
const VISIBLE_STEP: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActivityKey(u64);

impl ActivityKey {
    pub fn of(row: &RowKey) -> Self {
        Self(RowTotals::number(row))
    }

    pub(crate) fn numbered(number: u64) -> Self {
        Self(number)
    }
}

#[derive(Default)]
pub struct Changes(HashMap<ActivityKey, Counts>);

#[derive(Default)]
struct Counts {
    started: usize,
    exited: usize,
}

impl Changes {
    pub(crate) fn started(&mut self, key: ActivityKey, count: usize) {
        self.0.entry(key).or_default().started += count;
    }

    pub(crate) fn exited(&mut self, key: ActivityKey, count: usize) {
        self.0.entry(key).or_default().exited += count;
    }
}

/// PID reuse is both an exit and a start. A move within the tree is neither.
pub(crate) fn changed(before: &Snapshot, after: &Snapshot) -> (HashSet<u32>, HashSet<u32>) {
    fn identity(process: &ProcTick) -> (u32, Option<std::time::SystemTime>) {
        (process.pid, process.start_time)
    }
    let before = before.procs.iter().map(identity);
    let after = after.procs.iter().map(identity);
    if before.clone().eq(after.clone()) {
        return Default::default();
    }
    let before: HashSet<_> = before.collect();
    let after: HashSet<_> = after.collect();
    let pids = |(pid, _): &(u32, _)| *pid;
    (
        after.difference(&before).map(pids).collect(),
        before.difference(&after).map(pids).collect(),
    )
}

/// The tint rises quickly to a signed strength and then eases out. Positive is
/// starting, negative is exiting.
#[derive(Clone, Copy)]
pub struct Pulse {
    from: f32,
    peak: f32,
    since: Instant,
}

impl Pulse {
    pub fn level(self, now: Instant) -> f32 {
        let age = now.saturating_duration_since(self.since);
        if age < RISE {
            let part = age.as_secs_f32() / RISE.as_secs_f32();
            return self.from + (self.peak - self.from) * (1. - (1. - part).powi(3));
        }
        let part = ((age - RISE).as_secs_f32() / FADE.as_secs_f32())
            .min(1.)
            .powi(2);
        self.peak * (1. - part * part * (3. - 2. * part))
    }

    pub fn peak(self) -> f32 {
        self.peak
    }

    pub fn active(self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) < RISE + FADE
    }

    /// Delay until this pulse changes enough to justify another redraw, or
    /// `None` once it has finished.
    pub fn next_step(self, now: Instant) -> Option<Duration> {
        let total = RISE + FADE;
        let age = now.saturating_duration_since(self.since);
        if age >= total {
            return None;
        }
        if age < RISE {
            return Some((RISE - age).min(RISE_STEP));
        }
        let earliest = (age + FADE_STEP).min(total);
        let current = self.level(now).abs();
        if earliest == total || (current - self.level(self.since + earliest).abs()) >= VISIBLE_STEP
        {
            return Some(earliest - age);
        }
        let mut low = earliest.as_millis() as u64;
        let mut high = total.as_millis() as u64;
        while low < high {
            let mid = low + (high - low) / 2;
            let level = self.level(self.since + Duration::from_millis(mid)).abs();
            if current - level >= VISIBLE_STEP {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        Some(Duration::from_millis(low) - age)
    }
}

#[derive(Default)]
pub struct Activity(HashMap<ActivityKey, Pulse>);

impl Activity {
    pub fn record(&mut self, changes: Changes, now: Instant) {
        self.0.retain(|_, pulse| pulse.active(now));
        for (key, counts) in changes.0 {
            // A replacement still shows activity when the row's count stays the same.
            let step = if counts.started >= counts.exited {
                counts.started as f32 / FULL
            } else {
                -(counts.exited as f32 / FULL)
            };
            let previous = self.0.get(&key);
            let from = previous.map_or(0., |pulse| pulse.level(now));
            let carry = previous
                .filter(|pulse| pulse.peak.signum() == step.signum())
                .map_or(0., |pulse| pulse.level(now.max(pulse.since + RISE)));
            let peak = (carry + step).clamp(-1., 1.);
            self.0.insert(
                key,
                Pulse {
                    from,
                    peak,
                    since: now,
                },
            );
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn pulse(&self, key: ActivityKey) -> Option<Pulse> {
        self.0.get(&key).copied()
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;
    use crate::history::History;
    use crate::process_tree::Forest;
    use crate::procs::ProcessTable;

    fn snapshot(count: u32, seconds: u64) -> Snapshot {
        Snapshot {
            t: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
            procs: (1..=count)
                .map(|pid| ProcTick {
                    pid,
                    name: "worker".into(),
                    start_time: Some(SystemTime::UNIX_EPOCH),
                    ..ProcTick::default()
                })
                .collect(),
            ..Snapshot::default()
        }
    }

    fn sample(
        history: &mut History,
        activity: &mut Activity,
        before: Option<&Snapshot>,
        snap: &Snapshot,
        now: Instant,
    ) {
        let changes = history.push_with_activity(snap, &Forest::new(snap), before);
        activity.record(changes, now);
    }

    #[test]
    fn bursts_accumulate_and_a_burst_of_exits_reaches_full_blue_after_the_rise() {
        let mut history = History::default();
        let mut activity = Activity::default();
        let now = Instant::now();
        let first = snapshot(2, 0);
        sample(&mut history, &mut activity, None, &first, now);
        assert!(activity.is_empty());

        let one_more = snapshot(3, 1);
        let key = ProcessTable::expanded(&one_more).rows[0].activity_key();
        sample(&mut history, &mut activity, Some(&first), &one_more, now);
        let warm = activity.pulse(key).unwrap();
        assert_eq!(warm.level(now), 0.);
        assert_eq!(warm.level(now + RISE), 0.2);

        let three_more = snapshot(6, 2);
        let later = now + Duration::from_secs(1);
        sample(
            &mut history,
            &mut activity,
            Some(&one_more),
            &three_more,
            later,
        );
        let warmer = activity.pulse(key).unwrap();
        assert_eq!(warmer.level(later), warm.level(later));
        assert!(warmer.peak() > 0.75);

        let one_left = snapshot(1, 3);
        let later = later + Duration::from_secs(1);
        sample(
            &mut history,
            &mut activity,
            Some(&three_more),
            &one_left,
            later,
        );
        let collapsed = &ProcessTable::expanded(&one_left).rows[0];
        assert_eq!(collapsed.pid, Some(1));
        let cold = activity.pulse(collapsed.activity_key()).unwrap();
        assert_eq!(cold.level(later + RISE), -1.);
        let fading = cold.level(later + Duration::from_secs(2));
        assert!(fading > -1. && fading < 0.);
        assert_eq!(cold.level(later + RISE + FADE), 0.);

        sample(
            &mut history,
            &mut activity,
            Some(&one_left),
            &one_left,
            later + RISE + FADE,
        );
        assert!(activity.is_empty());
    }

    #[test]
    fn reused_pids_and_tree_moves_are_distinct() {
        let first = snapshot(2, 1);
        let mut moved = first.clone();
        moved.procs[0].cwd = Some("/work".into());
        moved.procs.swap(0, 1);
        assert_eq!(changed(&first, &moved), Default::default());

        moved.procs[0].start_time = Some(moved.t);
        let (started, exited) = changed(&first, &moved);
        assert_eq!(started, HashSet::from([2]));
        assert_eq!(exited, HashSet::from([2]));
    }

    #[test]
    fn next_step_paces_rise_skips_flat_plateau_and_bounds_redraws() {
        let start = Instant::now();
        let trace = |peak: f32| {
            let pulse = Pulse {
                from: 0.,
                peak,
                since: start,
            };
            let mut at = start;
            let mut steps = Vec::new();
            while let Some(delay) = pulse.next_step(at) {
                assert!(delay > Duration::ZERO);
                at += delay;
                steps.push(at.duration_since(start));
                assert!(steps.len() < 100, "pulse must terminate quickly");
            }
            assert_eq!(at, start + RISE + FADE);
            assert_eq!(pulse.level(at), 0.);
            steps
        };

        let single = trace(0.2);
        assert_eq!(single[0], RISE);
        assert!(
            single[1] - single[0] >= Duration::from_secs(2),
            "flat plateau should skip idle redraws: {single:?}"
        );
        assert!(
            single.len() <= 5,
            "single-process pulse should need <= 5 steps, got {}: {single:?}",
            single.len()
        );

        let burst = trace(1.0);
        assert_eq!(burst[0], RISE);
        assert!(
            burst.len() <= 6,
            "full burst pulse should ride ~1 Hz pacing, got {}: {burst:?}",
            burst.len()
        );
    }
}
