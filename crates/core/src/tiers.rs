//! How much of the machine each row takes, told by its last minute rather than by the
//! last look, so that rows hold still while what they use moves.

use std::collections::HashMap;

use crate::collect::{ProcTick, Snapshot};
use crate::process_tree::{machine_pct, GroupKey, RowKey, Totals};
use crate::row_history::{RowTotals, Use};

/// How much a row takes: the larger of its CPU over the last minute and its memory,
/// each as a share of the machine's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// Under 2%.
    #[default]
    Idle,
    /// From 2%.
    Light,
    /// From 10%.
    Busy,
    /// From 30%.
    Heavy,
}

/// The tiers that have an edge, and the share it is at, in percent.
const EDGES: [(Tier, f32); 3] = [(Tier::Light, 2.), (Tier::Busy, 10.), (Tier::Heavy, 30.)];
/// A row stays in a tier until it takes less than this of the share at its edge.
const LEAVES: f32 = 0.6;
/// Looks that the last minute has, as processes are looked at every three seconds.
const MINUTE: usize = 20;
/// A row leaves a tier it reached so many looks ago, though it takes a little less.
const STAYS: u64 = 100;
/// So many looks in a row over an edge put a row over it at once, and keep it there
/// for a minute.
const PROMOTES: u8 = 3;

impl Tier {
    /// Of a share in percent, whatever it was before.
    fn of(share: f32) -> Self {
        let reached = EDGES.iter().rev().find(|(_, edge)| share >= *edge);
        reached.map_or(Self::Idle, |(tier, _)| *tier)
    }
}

/// A share of the memory of a machine in percent, none while that is unknown.
fn memory(used: u64, total: u64) -> f32 {
    match total {
        0 => 0.,
        _ => (used as f64 * 100. / total as f64) as f32,
    }
}

/// The tier of every row at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tiers(
    /// By the rows' numbers. `None` where there is no past, and what rows use now
    /// tells.
    Option<HashMap<u64, Tier>>,
);

impl Tiers {
    /// By what rows use now.
    pub const NOW: Self = Self(None);

    /// By what rows used on average, of a machine with `total` memory.
    pub(crate) fn of(totals: &RowTotals, total: u64) -> Self {
        let tier = |used: Use| Tier::of(used.cpu.max(memory(used.memory, total)));
        let rows = totals.iter().map(|(number, used)| (number, tier(used)));
        Self(Some(rows.collect()))
    }

    /// The tier of a row that uses `totals` now.
    pub(crate) fn row(&self, snap: &Snapshot, key: &RowKey, totals: &Totals) -> Tier {
        self.number(|| RowTotals::number(key), snap, totals)
    }

    /// The tier of the row of a group that uses `totals` now.
    pub(crate) fn group(&self, snap: &Snapshot, key: &GroupKey, totals: &Totals) -> Tier {
        self.number(|| RowTotals::group_number(key), snap, totals)
    }

    fn number(&self, number: impl Fn() -> u64, snap: &Snapshot, totals: &Totals) -> Tier {
        self.get(number).unwrap_or_else(|| {
            let cpu = totals.cpu_pct.unwrap_or_default();
            Tier::of(cpu.max(memory(totals.mem_rss, snap.mem.total_bytes)))
        })
    }

    /// The tier of the row that one process is.
    pub(crate) fn process(&self, snap: &Snapshot, process: &ProcTick) -> Tier {
        let key = RowKey::Process(process.pid, process.start_time);
        let number = || RowTotals::number(&key);
        self.get(number).unwrap_or_else(|| {
            let cpu = machine_pct(snap, process.cpu_pct).unwrap_or_default();
            Tier::of(cpu.max(memory(process.mem_rss, snap.mem.total_bytes)))
        })
    }

    /// `None` where there is no past. Rows that are new are idle.
    fn get(&self, number: impl Fn() -> u64) -> Option<Tier> {
        let rows = self.0.as_ref()?;
        Some(rows.get(&number()).copied().unwrap_or_default())
    }
}

/// What tells the tiers of every row, look by look.
#[derive(Clone, Default)]
pub(crate) struct Standings {
    rows: HashMap<u64, Standing>,
    /// Looks so far.
    looks: u64,
}

#[derive(Clone, Default)]
struct Standing {
    /// CPU at the last looks, each at the place of its number.
    cpu: [f32; MINUTE],
    /// The look that last reached each edge, while the row is over it.
    reached: [Option<u64>; EDGES.len()],
    /// How many looks in a row its CPU was over each edge.
    over: [u8; EDGES.len()],
    /// The look until which that keeps it over the edge.
    kept: [u64; EDGES.len()],
}

impl Standing {
    /// Take in the look with this number.
    fn take(&mut self, used: Use, total: u64, look: u64) -> Tier {
        self.cpu[look as usize % MINUTE] = used.cpu;
        // Right after the start there are only so many looks.
        let looks = (look + 1).min(MINUTE as u64) as f32;
        let mean = self.cpu.iter().sum::<f32>() / looks;
        let share = mean.max(memory(used.memory, total));
        let mut tier = Tier::Idle;
        for (at, (of, edge)) in EDGES.into_iter().enumerate() {
            if share >= edge {
                self.reached[at] = Some(look);
            } else if share < edge * LEAVES
                || self.reached[at].is_some_and(|reached| look - reached > STAYS)
            {
                self.reached[at] = None;
            }
            self.over[at] = match used.cpu >= edge {
                true => self.over[at].saturating_add(1),
                false => 0,
            };
            // What takes a little shows soon enough by itself.
            if of > Tier::Light && self.over[at] >= PROMOTES {
                self.kept[at] = look + MINUTE as u64;
            }
            if self.reached[at].is_some() || self.kept[at] > look {
                tier = of;
            }
        }
        tier
    }

    /// Nothing is left of what it used.
    fn forgotten(&self) -> bool {
        self.cpu.iter().all(|cpu| *cpu == 0.)
    }
}

impl Standings {
    /// Take in what rows use at a look, of a machine with `total` memory.
    pub fn take(&mut self, totals: &RowTotals, total: u64) -> Tiers {
        let look = self.looks;
        self.looks += 1;
        for (number, _) in totals.iter() {
            self.rows.entry(number).or_default();
        }
        let mut tiers = HashMap::with_capacity(self.rows.len());
        self.rows.retain(|number, row| {
            // Work that stops for a moment comes back to where it was.
            let used = totals.find_number(*number);
            let tier = row.take(used.unwrap_or_default(), total, look);
            tiers.insert(*number, tier);
            used.is_some() || tier > Tier::Idle || !row.forgotten()
        });
        Tiers(Some(tiers))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOTAL: u64 = 1_000;

    fn key(pid: u32) -> RowKey {
        RowKey::Process(pid, None)
    }

    fn tier_of(tiers: &Tiers, pid: u32) -> Tier {
        let number = || RowTotals::number(&key(pid));
        tiers.get(number).expect("there is a past")
    }

    /// What some rows use: CPU in percent, and memory of a thousand.
    fn totals(rows: &[(u32, f32, u64)]) -> RowTotals {
        rows.iter()
            .map(|(pid, cpu, memory)| {
                let used = Use {
                    cpu: *cpu,
                    memory: *memory,
                    ..Use::default()
                };
                (RowTotals::number(&key(*pid)), used)
            })
            .collect()
    }

    /// The tier of a row at each look, from what its CPU is then, after a minute idle.
    fn tiers(cpu: &[f32]) -> Vec<Tier> {
        let mut standings = Standings::default();
        for _ in 0..MINUTE {
            standings.take(&totals(&[(1, 0., 0)]), TOTAL);
        }
        let look = |cpu: &f32| {
            let tiers = standings.take(&totals(&[(1, *cpu, 0)]), TOTAL);
            tier_of(&tiers, 1)
        };
        cpu.iter().map(look).collect()
    }

    /// How many looks of each tier come one after the other.
    fn runs(tiers: &[Tier]) -> Vec<(Tier, usize)> {
        let mut runs: Vec<(Tier, usize)> = Vec::new();
        for tier in tiers {
            match runs.last_mut() {
                Some((last, count)) if last == tier => *count += 1,
                _ => runs.push((*tier, 1)),
            }
        }
        runs
    }

    #[test]
    fn a_tier_is_told_by_the_last_minute() {
        // 3% for a minute is 2% of it after 14 looks.
        let steady = tiers(&[3.; 30]);
        assert_eq!(runs(&steady), [(Tier::Idle, 13), (Tier::Light, 17)]);
        // What is over now and then is not over it.
        let mut now_and_then = [0.; 60];
        for at in [5, 25, 45] {
            now_and_then[at] = 30.;
        }
        assert_eq!(runs(&tiers(&now_and_then)), [(Tier::Idle, 60)]);
    }

    #[test]
    fn what_takes_much_is_promoted_at_once() {
        let heavy = tiers(&[40.; 25]);
        // A second at 40% is 2% of a minute, and two are over a tenth of one.
        assert_eq!(heavy[0], Tier::Light);
        assert_eq!(heavy[2], Tier::Heavy, "three looks in a row");
        assert!(heavy[2..].iter().all(|tier| *tier == Tier::Heavy));
        assert_eq!(tiers(&[12.; 3])[2], Tier::Busy);
        // Two in a row may be anything.
        assert!(tiers(&[40., 40., 0., 40., 40., 0.])
            .iter()
            .all(|tier| *tier < Tier::Heavy));
        // It stays a minute, though its mean is under the edge.
        let mut burst = [0.; 40];
        burst[..3].fill(35.);
        let burst = tiers(&burst);
        assert_eq!(burst[2 + MINUTE - 1], Tier::Heavy);
        assert!(burst[2 + MINUTE] < Tier::Heavy);
        assert_eq!(burst[39], Tier::Idle);
    }

    #[test]
    fn a_row_near_an_edge_keeps_its_tier() {
        let mut near = vec![10.; 20];
        near.extend([7.; 60]);
        let near = tiers(&near);
        assert!(near[19..].iter().all(|tier| *tier == Tier::Busy));
        let mut well_under = vec![10.; 20];
        well_under.extend([5.; 60]);
        assert_eq!(tiers(&well_under).last(), Some(&Tier::Light));
        // Not for ever.
        let mut long = vec![10.; 20];
        long.extend([7.; 130]);
        let long = tiers(&long);
        let left = long.iter().rposition(|tier| *tier == Tier::Busy).unwrap();
        assert!((118..=122).contains(&left), "{left}");
    }

    #[test]
    fn memory_counts_at_once_and_nothing_is_added_up() {
        let mut standings = Standings::default();
        let rows = [(1, 0., 350), (2, 9., 90), (3, 0., 19), (4, 4., 5)];
        let tiers = standings.take(&totals(&rows), TOTAL);
        let tier = |pid| tier_of(&tiers, pid);
        assert_eq!(
            [1, 2, 3, 4].map(tier),
            [Tier::Heavy, Tier::Light, Tier::Idle, Tier::Light],
            "the first look tells as much as a minute"
        );
        assert_eq!(tier(9), Tier::Idle, "there is no such row");
        assert_eq!(tiers, Tiers::of(&totals(&rows), TOTAL));
    }

    #[test]
    fn a_new_row_was_idle_before() {
        let mut standings = Standings::default();
        for _ in 0..40 {
            standings.take(&totals(&[(1, 0., 0)]), TOTAL);
        }
        let tiers = standings.take(&totals(&[(1, 0., 0), (2, 100., 0)]), TOTAL);
        assert_eq!(tier_of(&tiers, 2), Tier::Light, "a twentieth of 100%");
    }

    #[test]
    fn rows_that_stop_are_known_for_a_while() {
        let mut standings = Standings::default();
        for _ in 0..MINUTE {
            standings.take(&totals(&[(1, 50., 0), (2, 0., 0)]), TOTAL);
        }
        let tiers = standings.take(&totals(&[]), TOTAL);
        assert_eq!(standings.rows.len(), 1, "what used nothing is not");
        assert_eq!(tier_of(&tiers, 1), Tier::Heavy);
        standings.take(&totals(&[(1, 1., 0)]), TOTAL);
        for _ in 0..MINUTE + 2 {
            standings.take(&totals(&[]), TOTAL);
        }
        assert!(standings.rows.is_empty());
    }

    #[test]
    fn without_a_past_the_present_tells() {
        let mut snap = Snapshot::default();
        snap.cpu.per_core = vec![0.; 2];
        snap.mem.total_bytes = TOTAL;
        let process = |cpu_pct, mem_rss| ProcTick {
            cpu_pct,
            mem_rss,
            ..ProcTick::default()
        };
        for (process, tier) in [
            (process(0., 0), Tier::Idle),
            (process(4., 0), Tier::Light),
            (process(0., 100), Tier::Busy),
            (process(80., 100), Tier::Heavy),
        ] {
            let totals = Totals::of(&snap, [&process]);
            assert_eq!(Tiers::NOW.process(&snap, &process), tier);
            assert_eq!(Tiers::NOW.row(&snap, &key(0), &totals), tier);
            // A past tells for itself.
            let past = Tiers(Some(HashMap::new()));
            assert_eq!(past.process(&snap, &process), Tier::Idle);
            assert_eq!(past.row(&snap, &key(0), &totals), Tier::Idle);
        }
    }
}
