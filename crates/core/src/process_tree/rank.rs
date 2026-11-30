//! What top-level rows rank by before their names, and the sections that makes.
use std::cmp::Ordering;

use super::{system_only, GroupKey, Metric, Totals};
use crate::collect::ProcTick;

/// Where a top-level row ranks, whatever its name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rank {
    pub system: bool,
    /// Its measure, or the band that is in.
    pub used: f64,
    pub repository: bool,
}

impl Rank {
    /// The rank of a row that stands for `members`, by its CPU band.
    pub fn by_cpu(key: &GroupKey, members: &[&ProcTick], totals: &Totals) -> Self {
        Self {
            system: system_only(members),
            used: Metric::Cpu.band(totals),
            repository: is_repository(key),
        }
    }

    /// Less for a row that comes before.
    pub fn compare(self, other: Self) -> Ordering {
        self.system
            .cmp(&other.system)
            .then_with(|| other.used.total_cmp(&self.used))
            .then_with(|| other.repository.cmp(&self.repository))
    }
}

pub(crate) fn is_repository(key: &GroupKey) -> bool {
    matches!(key, GroupKey::Project { .. })
}

/// The start of rows that rank apart from those before them.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub title: String,
    /// It goes on with the band of the rows before it.
    pub within: bool,
    /// Its rows'. Bands may have sections of one title.
    rank: Rank,
}

impl Section {
    /// The section that a row starts, where rows rank by CPU band.
    pub(crate) fn between(before: Option<Rank>, rank: Rank) -> Option<Self> {
        let system = before.map(|before| before.system);
        let used = before.map(|before| before.used);
        let same = system == Some(rank.system) && used == Some(rank.used);
        if same && before.is_some_and(|before| before.repository == rank.repository) {
            return None;
        }
        let title = match (same, rank.system) {
            (true, _) => "Folders and apps".into(),
            (false, false) => load(rank.used, "Under"),
            (false, true) if rank.used == 0. && system != Some(true) => "System".into(),
            (false, true) => format!("System · {}", load(rank.used, "under")),
        };
        Some(Self {
            title,
            within: same,
            rank,
        })
    }
}

/// What a CPU band holds.
fn load(band: f64, under: &str) -> String {
    let from = band * 5.;
    match band {
        0. => format!("{under} 5% CPU"),
        // No machine has more.
        20.0.. => "100% CPU".into(),
        _ => format!("{from:.0}–{:.0}% CPU", from + 5.),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(system: bool, used: f64, repository: bool) -> Rank {
        Rank {
            system,
            used,
            repository,
        }
    }

    /// The sections a list of ranks falls in, each with how many rows it has.
    fn sections(ranks: &[Rank]) -> Vec<(String, bool, usize)> {
        let mut found: Vec<(String, bool, usize)> = Vec::new();
        let mut before = None;
        for rank in ranks {
            match Section::between(before, *rank) {
                Some(section) => found.push((section.title, section.within, 1)),
                None => found.last_mut().expect("the first row starts one").2 += 1,
            }
            before = Some(*rank);
        }
        found
    }

    #[test]
    fn rows_fall_into_sections_where_their_rank_changes() {
        let ranks = [
            rank(false, 20., false),
            rank(false, 8., true),
            rank(false, 8., true),
            rank(false, 1., true),
            rank(false, 1., false),
            rank(false, 0., true),
            rank(false, 0., false),
            rank(false, 0., false),
            rank(true, 3., false),
            rank(true, 0., false),
        ];
        assert!(ranks.is_sorted_by(|a, b| a.compare(*b).is_le()));
        let section = |title: &str, within, rows| (title.to_owned(), within, rows);
        assert_eq!(
            sections(&ranks),
            [
                section("100% CPU", false, 1),
                section("40–45% CPU", false, 2),
                section("5–10% CPU", false, 1),
                section("Folders and apps", true, 1),
                section("Under 5% CPU", false, 1),
                section("Folders and apps", true, 2),
                section("System · 15–20% CPU", false, 1),
                section("System · under 5% CPU", false, 1),
            ]
        );
    }

    #[test]
    fn idle_system_rows_are_just_system() {
        let idle = [rank(false, 0., false), rank(true, 0., false)];
        let titles: Vec<_> = sections(&idle).into_iter().map(|found| found.0).collect();
        assert_eq!(titles, ["Under 5% CPU", "System"]);
        // Also where nothing else runs.
        assert_eq!(sections(&idle[1..])[0].0, "System");
    }

    #[test]
    fn ranks_put_tools_then_load_then_repositories_first() {
        let tool = rank(false, 0., false);
        assert!(tool.compare(rank(true, 9., true)).is_lt());
        assert!(tool.compare(rank(false, 1., false)).is_gt());
        assert!(tool.compare(rank(false, 0., true)).is_gt());
        assert!(tool.compare(tool).is_eq());
    }
}
