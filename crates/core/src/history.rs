//! Bounded series behind the graphs.
//!
//! The last minutes are kept second by second. What is older is put together in
//! ten-second steps for the charts, and five-minute steps for rows, across the
//! configured window.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::axis::{Axis, RECENT, STEP};
use crate::collect::Snapshot;
use crate::config::HistorySettings;
use crate::process_activity::{self, Changes};
use crate::process_tree::{Forest, RowKey};
use crate::row_history::{look, RowTotals, Rows, Use};
use crate::tiers::{Standings, Tiers};

/// Recent looks at the processes are put together in these, as each holds every
/// row.
const ROW_STEP: Duration = Duration::from_secs(15);

/// What tells how much a row takes.
const MINUTE: Duration = Duration::from_secs(60);

/// A moment and how much was used, or rather the middle of a step and its average.
pub type Point = (SystemTime, f64);

/// The time between two moments, none where the clock was set back.
fn between(from: SystemTime, until: SystemTime) -> Duration {
    until.duration_since(from).unwrap_or_default()
}

/// When the step that a moment is in began.
fn step_of(t: SystemTime, step: Duration) -> SystemTime {
    let since = t.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    t - Duration::from_nanos((since.as_nanos() % step.as_nanos()) as u64)
}

/// Seconds from the epoch to a moment.
fn since_epoch(t: SystemTime) -> f64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// Which step of the clock a moment is in: whole steps since the epoch.
fn slot_of(t: SystemTime, step: Duration) -> i64 {
    let since = t.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    (since.as_nanos() / step.as_nanos()) as i64
}

/// A series by the place of each point on the axis, and when its points are.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Placed {
    /// Each point's place on the axis and the highest of what it stands for.
    pub points: Vec<(f32, f64)>,
    /// The step of the clock, in whole steps since the epoch, each point is in.
    pub slots: Vec<i64>,
    /// What every point stands for.
    pub step: Duration,
    /// What the axis covers.
    pub covers: Duration,
    /// The moment of the newest sample, in seconds since the epoch.
    pub until: f64,
}

/// What older samples of the charts' series are put together in. Rows, which
/// hold every process, use the longer [`STEP`].
const TRACK_STEP: Duration = Duration::from_secs(10);

/// Lengths a chart point may have, each a multiple of the shorter ones from ten
/// seconds on, so that a point changes seldom as the axis grows.
const POINT_LENGTHS: [u64; 9] = [1, 2, 5, 10, 20, 30, 60, 120, 300];

/// How long every point of a chart stands for, where `detail` points span the
/// whole axis and none is shorter than `shortest`, the step of the oldest samples
/// on it. Every point stands for the same time, so no stretch of the chart is
/// drawn denser than another. Points begin with multiples of their length, so
/// they keep their samples as newer ones arrive.
fn point_length(covers: Duration, detail: usize, shortest: Duration) -> Duration {
    let wanted = covers
        .as_secs()
        .div_ceil(detail.max(1) as u64)
        .max(shortest.as_secs());
    let length = POINT_LENGTHS
        .into_iter()
        .find(|&length| length >= wanted)
        .unwrap_or(STEP.as_secs());
    Duration::from_secs(length)
}

/// Samples of several series, second by second and then in steps.
#[derive(Debug, Clone, Default)]
struct Times {
    recent: VecDeque<SystemTime>,
    /// Time of the first and last sample in each step, and its sample count.
    older: VecDeque<(SystemTime, SystemTime, u32)>,
}

/// One series of those.
#[derive(Debug, Clone, Default)]
pub struct Track {
    recent: VecDeque<f64>,
    /// The sum and the highest sample of each step.
    older: VecDeque<(f64, f64)>,
}

impl Track {
    pub fn last(&self) -> Option<f64> {
        self.recent.back().copied()
    }
}

/// What every row used, put together.
#[derive(Debug, Clone)]
struct Looks {
    from: SystemTime,
    last: SystemTime,
    count: u32,
    sum: RowTotals,
}

#[derive(Clone, Default)]
pub struct History {
    settings: HistorySettings,
    /// Earliest time still covered, including the ends of averaged buckets.
    since: Option<SystemTime>,
    times: Times,
    /// Aggregate CPU, 0..=100.
    pub cpu: Track,
    /// Memory in use, bytes.
    pub memory: Track,
    pub net_down: Track,
    pub net_up: Track,
    pub disk_read: Track,
    pub disk_write: Track,
    /// One for each logical core, 0..=100.
    pub cores: Vec<Track>,
    /// The last look at the processes.
    rows: Option<(SystemTime, RowTotals)>,
    recent_rows: VecDeque<Looks>,
    older_rows: VecDeque<Looks>,
    known: Rows,
    standings: Standings,
    tiers: Arc<Tiers>,
    /// The processes last taken in.
    look: Option<(u64, u64)>,
}

/// Put a look together with those of its step.
fn put(steps: &mut VecDeque<Looks>, step: Duration, looks: Looks) {
    match steps.back_mut() {
        Some(back) if step_of(back.from, step) == step_of(looks.from, step) => {
            back.sum.add(&looks.sum);
            back.count += looks.count;
            back.last = looks.last;
        }
        _ => steps.push_back(looks),
    }
}

impl History {
    /// Resize the rolling window immediately, including when sampling is paused.
    pub fn set_range(&mut self, settings: HistorySettings) {
        self.settings = settings;
        if let Some(now) = self.newest() {
            self.trim(now);
        }
    }

    pub fn push(&mut self, snap: &Snapshot) {
        self.push_with(snap, &Forest::new(snap));
    }

    /// Attribute starts to the new tree and exits to the previous tree.
    pub fn push_with_activity(
        &mut self,
        snap: &Snapshot,
        forest: &Forest,
        previous: Option<&Snapshot>,
    ) -> Changes {
        let same_tree = self
            .look
            .is_some_and(|(identity, _)| identity == forest.fingerprint());
        let (started, exited) = previous
            .filter(|before| !same_tree && before.t <= snap.t)
            .map(|before| process_activity::changed(before, snap))
            .unwrap_or_default();
        let mut changes = Changes::default();
        self.known
            .count(&exited, |key, count| changes.exited(key, count));
        self.push_with(snap, forest);
        self.known
            .count(&started, |key, count| changes.started(key, count));
        changes
    }

    /// As [`Self::push`], with the grouping of the snapshot's processes, which
    /// is made once for all samples and views of the same processes.
    pub fn push_with(&mut self, snap: &Snapshot, forest: &Forest) {
        if self.newest().is_some_and(|newest| snap.t < newest) {
            // The clock was set back, and the past is no longer in order.
            *self = Self {
                settings: self.settings,
                ..Self::default()
            };
        }
        // The first snapshot may precede the core count.
        let cores = self.cores.len().max(snap.cpu.per_core.len());
        let before = Track {
            recent: self.times.recent.iter().map(|_| 0.).collect(),
            older: self.times.older.iter().map(|_| (0., 0.)).collect(),
        };
        self.cores.resize(cores, before);
        self.times.recent.push_back(snap.t);
        let sum = |of: fn(&crate::collect::InterfaceTick) -> f64| snap.net.iter().map(of).sum();
        for (track, value) in [
            (&mut self.cpu, f64::from(snap.cpu.usage_pct)),
            (&mut self.memory, snap.mem.used_bytes as f64),
            (&mut self.net_down, sum(|link| link.rx_rate)),
            (&mut self.net_up, sum(|link| link.tx_rate)),
            (&mut self.disk_read, snap.disk_io.read_rate),
            (&mut self.disk_write, snap.disk_io.write_rate),
        ] {
            track.recent.push_back(value);
        }
        for (at, core) in self.cores.iter_mut().enumerate() {
            let value = snap.cpu.per_core.get(at).copied().unwrap_or_default();
            core.recent.push_back(f64::from(value));
        }
        self.put_together(snap.t);
        self.push_rows(snap, forest);
        self.trim(snap.t);
    }

    fn tracks(&mut self) -> impl Iterator<Item = &mut Track> {
        [
            &mut self.cpu,
            &mut self.memory,
            &mut self.net_down,
            &mut self.net_up,
            &mut self.disk_read,
            &mut self.disk_write,
        ]
        .into_iter()
        .chain(&mut self.cores)
    }

    /// Move what is no longer recent into steps.
    fn put_together(&mut self, now: SystemTime) {
        while let Some(&t) = self.times.recent.front() {
            if between(t, now) <= RECENT {
                break;
            }
            self.times.recent.pop_front();
            let step = step_of(t, TRACK_STEP);
            let begins = self.times.older.back().is_none_or(|back| back.0 < step);
            match self.times.older.back_mut() {
                Some(back) if !begins => (back.1, back.2) = (t, back.2 + 1),
                _ => self.times.older.push_back((t, t, 1)),
            }
            for track in self.tracks() {
                let value = track.recent.pop_front().unwrap_or_default();
                match track.older.back_mut() {
                    Some((sum, highest)) if !begins => {
                        *sum += value;
                        *highest = highest.max(value);
                    }
                    _ => track.older.push_back((value, value)),
                }
            }
        }
    }

    fn push_rows(&mut self, snap: &Snapshot, forest: &Forest) {
        // Processes are looked at every few samples.
        let look = (forest.fingerprint(), look(snap));
        if self.look.replace(look) == Some(look) {
            return;
        }
        let totals = self.known.totals(snap, forest);
        self.tiers = Arc::new(self.standings.take(&totals, snap.mem.total_bytes));
        if let Some((t, last)) = self.rows.replace((snap.t, totals)) {
            let looks = Looks {
                from: t,
                last: t,
                count: 1,
                sum: last,
            };
            put(&mut self.recent_rows, ROW_STEP, looks);
        }
    }

    fn trim(&mut self, now: SystemTime) {
        // Off still has a live chart of the most recent readings.
        let keep = self.settings.keep().max(RECENT);
        let first = self.since.unwrap_or(now);
        let since = now
            .checked_sub(keep)
            .map_or(first, |cutoff| first.max(cutoff));
        self.since = Some(since);
        while let Some(&(first, last, _)) = self.times.older.front() {
            if middle(first, last) >= since {
                break;
            }
            self.times.older.pop_front();
            for track in self.tracks() {
                track.older.pop_front();
            }
        }
        while let Some(front) = self.recent_rows.front() {
            if between(front.last, now) <= RECENT {
                break;
            }
            if let Some(looks) = self.recent_rows.pop_front() {
                put(&mut self.older_rows, STEP, looks);
            }
        }
        while let Some(front) = self.older_rows.front() {
            if middle(front.from, front.last) >= since {
                break;
            }
            self.older_rows.pop_front();
        }
    }

    /// The stretch charts show. `None` before the first sample.
    pub fn axis(&self) -> Option<Axis> {
        Some(Axis::new(self.since?, self.newest()?))
    }

    /// A series, oldest first.
    pub fn points(&self, track: &Track) -> Vec<Point> {
        let older = self.times.older.iter().zip(&track.older);
        let older = older.map(|((step, last, count), (sum, _))| {
            (middle(*step, *last), sum / f64::from((*count).max(1)))
        });
        let recent = self.times.recent.iter().copied();
        older
            .chain(recent.zip(track.recent.iter().copied()))
            .collect()
    }

    /// A series by the place of each point on the axis, with about `detail` points
    /// across it, each the highest of what it stands for.
    pub fn placed(&self, track: &Track, detail: usize) -> Vec<(f32, f64)> {
        self.tracked(track, detail).points
    }

    /// [`Self::placed`], and when its points are.
    pub fn tracked(&self, track: &Track, detail: usize) -> Placed {
        let Some(axis) = self.axis() else {
            return Placed::default();
        };
        let shortest = match self.times.older.is_empty() {
            true => Duration::from_secs(1),
            false => TRACK_STEP,
        };
        let step = point_length(axis.covers(), detail, shortest);
        // A step stands at its last sample with its highest, as its seconds did
        // while they were recent, so nothing moves as they are put together.
        let older = self.times.older.iter().zip(&track.older);
        let older = older.map(|((_, last, _), (_, highest))| (*last, *highest));
        let recent = self.times.recent.iter().copied();
        let samples = older.chain(recent.zip(track.recent.iter().copied()));
        let mut placed = Placed {
            points: Vec::with_capacity(detail + 2),
            slots: Vec::with_capacity(detail + 2),
            step,
            covers: axis.covers(),
            until: since_epoch(axis.until),
        };
        let mut open = None;
        for (t, value) in samples {
            let Some(place) = axis.place(t) else {
                continue;
            };
            let point = Some(step_of(t, step));
            match placed.points.last_mut() {
                Some(last) if open == point => *last = (place, last.1.max(value)),
                _ => {
                    placed.points.push((place, value));
                    placed.slots.push(slot_of(t, step));
                }
            }
            open = point;
        }
        placed
    }

    /// The average of every sample of a series.
    pub fn average(&self, track: &Track) -> f64 {
        let older = self.times.older.iter().map(|(_, _, count)| *count as usize);
        let count = older.sum::<usize>() + self.times.recent.len();
        let older = track.older.iter().map(|(sum, _)| sum);
        let sum: f64 = older.chain(&track.recent).sum();
        sum / count.max(1) as f64
    }

    /// What a row used, oldest first, without allocating.
    pub fn row_iter<'a>(&'a self, key: &RowKey) -> impl Iterator<Item = (SystemTime, Use)> + 'a {
        let number = RowTotals::number(key);
        let steps = self.older_rows.iter().chain(&self.recent_rows);
        let steps = steps.map(move |looks| {
            let used = looks.sum.get_number(number);
            (middle(looks.from, looks.last), used.over(looks.count))
        });
        // It is used until processes are looked at again.
        let now = self.newest().zip(self.rows.as_ref());
        steps.chain(now.map(move |(t, (_, rows))| (t, rows.get_number(number))))
    }

    /// What a row used, oldest first.
    pub fn row(&self, key: &RowKey) -> Vec<(SystemTime, Use)> {
        self.row_iter(key).collect()
    }

    /// How much each row takes now.
    pub fn tiers(&self) -> &Arc<Tiers> {
        &self.tiers
    }

    /// How much each row took by a moment, of a machine with `total` memory.
    pub fn tiers_at(&self, t: SystemTime, total: u64) -> Tiers {
        let steps = || self.older_rows.iter().chain(&self.recent_rows);
        // The minute before, or else the step it is in.
        let before = |looks: &&Looks| looks.last <= t && between(looks.last, t) < MINUTE;
        let around = |looks: &&Looks| looks.from <= t && t < looks.last;
        let (mut sum, mut count) = (RowTotals::default(), 0);
        let minute = steps().filter(before).count() > 0;
        for looks in steps().filter(|looks| match minute {
            true => before(looks),
            false => around(looks),
        }) {
            sum.add(&looks.sum);
            count += looks.count;
        }
        if let Some((_, rows)) = self.rows.as_ref().filter(|(at, _)| *at <= t) {
            sum.add(rows);
            count += 1;
        }
        match count {
            0 => Tiers::NOW,
            _ => Tiers::of(&sum.over(count), total),
        }
    }

    /// Time under the pointer, independent of the granularity of chart points.
    pub fn moment(&self, share: f32) -> Option<SystemTime> {
        let t = self.axis()?.time(share);
        let first = self.since?;
        // Allow a click within a second of the first sample as the chart fills.
        (between(t, first) <= Duration::from_secs(1)).then_some(t.max(first))
    }

    /// The newest sample's time.
    pub fn newest(&self) -> Option<SystemTime> {
        self.times.recent.back().copied()
    }
}

fn middle(from: SystemTime, last: SystemTime) -> SystemTime {
    from + between(from, last) / 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::{InterfaceTick, ProcTick};
    use crate::process_tree::{GroupKey, Totals};
    use crate::tiers::Tier;

    fn time(secs: u64) -> SystemTime {
        // A step begins with it.
        SystemTime::UNIX_EPOCH + Duration::from_secs(300_000 + secs)
    }

    fn snap(secs: u64) -> Snapshot {
        let mut snap = Snapshot {
            t: time(secs),
            ..Default::default()
        };
        snap.cpu.usage_pct = secs as f32;
        snap.cpu.per_core = vec![10.0, 20.0];
        snap.net = vec![
            InterfaceTick {
                rx_rate: 1.0,
                tx_rate: 2.0,
                ..Default::default()
            },
            InterfaceTick {
                rx_rate: 10.0,
                tx_rate: 20.0,
                ..Default::default()
            },
        ];
        snap.procs = vec![ProcTick {
            pid: 1,
            name: "zed".into(),
            cwd: Some("/work".into()),
            cpu_pct: (secs / 3) as f32,
            mem_rss: 100,
            ..Default::default()
        }];
        snap
    }

    fn after(seconds: u64) -> History {
        let mut history = History::default();
        for second in 0..seconds {
            history.push(&snap(second));
        }
        history
    }

    #[test]
    fn a_push_records_every_series() {
        let history = after(5);
        assert_eq!(history.net_down.last(), Some(11.0));
        assert_eq!(history.net_up.last(), Some(22.0));
        assert_eq!(history.cores.len(), 2);
        assert_eq!(history.cores[1].last(), Some(20.0));
        let points = history.points(&history.cpu);
        assert_eq!(points[0], (time(0), 0.));
        assert_eq!(points[4], (time(4), 4.));
        assert_eq!(history.average(&history.cpu), 2.);
        assert!(History::default().axis().is_none());
    }

    #[test]
    fn a_core_known_later_was_idle_before() {
        let mut history = History::default();
        let mut first = snap(0);
        first.cpu.per_core.clear();
        history.push(&first);
        history.push(&snap(1));
        let points = history.points(&history.cores[1]);
        assert_eq!(points, [(time(0), 0.), (time(1), 20.)]);
    }

    #[test]
    fn what_is_older_is_put_together() {
        let history = after(1_000);
        let points = history.points(&history.cpu);
        // Seconds 699 to 999, and 0 to 698 in steps of ten seconds.
        assert_eq!(points.len(), 301 + 70);
        assert_eq!(points[0], (time(4) + Duration::from_millis(500), 4.5));
        assert_eq!(points[1], (time(14) + Duration::from_millis(500), 14.5));
        assert_eq!(points[69], (time(694), 694.));
        assert_eq!(points[70], (time(699), 699.));
        assert_eq!(points.last(), Some(&(time(999), 999.)));
        assert_eq!(history.average(&history.cpu), 499.5, "of every sample");
        assert!(points.is_sorted_by_key(|point| point.0));
        assert_eq!(history.axis().unwrap().until, time(999));
    }

    #[test]
    fn an_hour_is_kept() {
        let history = after(9_000);
        let points = history.points(&history.cpu);
        assert!(points.len() <= 301 + 331, "{}", points.len());
        let covered = between(points[0].0, time(8_999));
        let keep = HistorySettings::default().keep();
        assert!(
            covered <= keep && covered > keep - TRACK_STEP * 2,
            "{covered:?}"
        );
        assert!(history.axis().unwrap().covers() == keep);
        for track in [&history.cpu, &history.disk_write, &history.cores[1]] {
            assert_eq!(history.points(track).len(), points.len());
        }
    }

    #[test]
    fn a_pause_leaves_a_gap() {
        let mut history = after(10);
        history.push(&snap(2_000));
        let points = history.points(&history.cpu);
        assert_eq!(points.len(), 2);
        assert_eq!(points[1].0, time(2_000));
        // Nothing is left of what is too old.
        history.push(&snap(9_000));
        assert_eq!(history.points(&history.cpu).len(), 1);
    }

    #[test]
    fn a_clock_that_was_set_back_starts_over() {
        let mut history = after(50);
        history.push(&snap(10));
        assert_eq!(history.points(&history.cpu), [(time(10), 10.)]);
    }

    #[test]
    fn rows_rank_by_the_minute_before() {
        let mut history = History::default();
        let key = RowKey::Group(GroupKey::Directory {
            path: "/work".into(),
        });
        assert_eq!(history.tiers().as_ref(), &Tiers::NOW);
        let mut last = snap(0);
        last.mem.total_bytes = 1_000_000;
        // Busy for five minutes, then not, with a look a second.
        for second in 0..600 {
            last.t = time(second);
            last.procs[0].cpu_pct = if second < 300 { 30. } else { 0. };
            last.procs[0].mem_rss = second;
            history.push(&last);
        }
        let totals = |cpu| Totals {
            cpu_pct: Some(cpu),
            ..Totals::default()
        };
        let tier = |tiers: &Tiers| tiers.row(&last, &key, &totals(99.));
        // Of two cores.
        assert_eq!(tier(&history.tiers_at(time(175), 1_000_000)), Tier::Busy);
        assert_eq!(tier(&history.tiers_at(time(400), 1_000_000)), Tier::Idle);
        assert_eq!(tier(history.tiers()), Tier::Idle);
        // Memory tells as much.
        assert_eq!(tier(&history.tiers_at(time(400), 1_000)), Tier::Heavy);
        // Nothing is known of the time before.
        assert_eq!(history.tiers_at(time(0) - MINUTE, 1), Tiers::NOW);
    }

    #[test]
    fn rows_have_each_look_at_the_processes_in_steps() {
        let key = RowKey::Group(GroupKey::Directory {
            path: "/work".into(),
        });
        let history = after(1_000);
        let row = history.row(&key);
        // Of two cores, and changing every three seconds.
        assert_eq!(
            row.last(),
            Some(&(
                time(999),
                Use {
                    cpu: 166.5,
                    memory: 100,
                    ..Use::default()
                }
            ))
        );
        assert!(row.is_sorted_by_key(|point| point.0));
        assert!(row.len() <= 1 + 22 + 4, "{}", row.len());
        // The first step is of seconds 0 to 299.
        assert!((row[0].1.cpu - 24.75).abs() < 1., "{:?}", row[0]);
        assert_eq!(row[0].1.memory, 100);
        let none = history.row(&RowKey::Group(GroupKey::Docker));
        assert!(none.iter().all(|(_, used)| *used == Use::default()));
        let long = after(9_000).row(&key);
        assert!(long.len() <= 1 + 22 + 13, "{}", long.len());
    }

    #[test]
    fn the_processes_of_one_look_are_taken_once() {
        let mut history = History::default();
        let key = RowKey::Group(GroupKey::Directory {
            path: "/work".into(),
        });
        for second in [3, 4, 5] {
            history.push(&snap(second));
        }
        assert_eq!(history.row(&key).len(), 1);
        assert_eq!(history.row(&key)[0].0, time(5), "it lasts");
        history.push(&snap(6));
        assert_eq!(history.row(&key).len(), 2);
    }

    /// With a second of far more than those around it.
    fn later_spike(history: &History) -> History {
        let mut history = history.clone();
        let mut high = snap(1_000);
        high.cpu.usage_pct = 5_000.;
        history.push(&high);
        for second in [1_001, 1_002, 1_003] {
            history.push(&snap(second));
        }
        history
    }

    #[test]
    fn points_are_placed_and_put_together_for_small_charts() {
        let history = after(1_000);
        // Before anything is put together, every second has room.
        let young = after(200);
        let all = young.placed(&young.cpu, 300);
        assert_eq!(all.len(), 200);
        assert_eq!(all.last(), Some(&(1., 199.)));
        assert!(all.is_sorted_by(|a, b| a.0 < b.0));
        // No point is shorter than an older step: ten seconds a point, the
        // highest of them, recent or not.
        let few = history.placed(&history.cpu, 120);
        let values = |points: &[(f32, f64)]| points.iter().map(|point| point.1).collect::<Vec<_>>();
        let tens: Vec<f64> = (0..100).map(|ten| f64::from(ten * 10 + 9)).collect();
        assert_eq!(values(&few), tens);
        assert_eq!(few.last(), Some(&(1., 999.)));
        // Newer samples change no other point, as seconds are put together too.
        let mut later = history.clone();
        later.push(&snap(1_000));
        let later = later.placed(&later.cpu, 120);
        assert_eq!(values(&later)[..100], tens[..]);
        let mut spike = later_spike(&history);
        spike.push(&snap(1_004));
        let spike = spike.placed(&spike.cpu, 120);
        assert_eq!(
            spike.last().map(|point| point.1),
            Some(5_000.),
            "also before lower ones"
        );
        assert!(History::default().placed(&Track::default(), 10).is_empty());
    }

    #[test]
    fn points_say_which_step_of_the_clock_they_are_in() {
        let history = after(1_000);
        let tracked = history.tracked(&history.cpu, 120);
        assert_eq!(tracked.points, history.placed(&history.cpu, 120));
        assert_eq!(
            (tracked.step, tracked.covers),
            (TRACK_STEP, Duration::from_secs(999))
        );
        assert_eq!(tracked.slots.len(), tracked.points.len());
        // Every ten seconds, from the first, which begins with a step.
        assert_eq!(tracked.slots[0], 30_000);
        assert!(tracked.slots.windows(2).all(|pair| pair[1] == pair[0] + 1));
        // Where a step has no samples, its slot is skipped.
        let mut gap = after(100);
        for second in 200..250 {
            gap.push(&snap(second));
        }
        let tracked = gap.tracked(&gap.cpu, 120);
        let jump = tracked
            .slots
            .windows(2)
            .filter(|pair| pair[1] > pair[0] + 1);
        assert_eq!(jump.count(), 1);
        assert_eq!(
            History::default().tracked(&Track::default(), 10),
            Placed::default()
        );
    }

    #[test]
    fn points_are_evenly_spread_across_recent_and_older_samples() {
        for (seconds, detail, length) in [(3_600, 100, 60.), (900, 300, 10.), (1_000, 120, 10.)] {
            let history = after(seconds);
            let covers = history.axis().unwrap().covers().as_secs_f32();
            let points = history.placed(&history.cpu, detail);
            // An hour across 100 points is a minute a point, the last five
            // minutes included, not a band of seconds crammed at the end.
            let gaps = points.windows(2).map(|pair| pair[1].0 - pair[0].0);
            for gap in gaps {
                assert!(
                    (gap * covers - length).abs() < 0.5,
                    "{seconds} {detail}: {gap}"
                );
            }
        }
    }

    #[test]
    fn a_point_is_as_long_as_its_share_of_the_axis_rounded_up() {
        let secs = Duration::from_secs;
        let second = secs(1);
        assert_eq!(point_length(secs(60), 300, second), secs(1));
        assert_eq!(point_length(secs(300), 100, second), secs(5));
        assert_eq!(point_length(secs(900), 300, TRACK_STEP), secs(10));
        assert_eq!(point_length(secs(999), 120, TRACK_STEP), secs(10));
        assert_eq!(point_length(secs(3_600), 100, TRACK_STEP), secs(60));
        assert_eq!(point_length(secs(7_200), 0, TRACK_STEP), STEP);
    }

    #[test]
    fn clicks_between_averages_use_the_time_under_the_pointer() {
        let history = after(1_001);
        assert_eq!(history.moment(0.25), Some(time(250)));
        assert_eq!(history.moment(0.), Some(time(0)));
        assert_eq!(history.moment(1.), Some(time(1_000)));
        assert_eq!(History::default().moment(0.), None);
        let young = after(10);
        assert_eq!(young.moment(0.5), None);
        assert_eq!(young.moment(1.), Some(time(9)));
    }
}
