//! What top-level rows rank by before their names, and the sections that makes.
use std::cmp::Ordering;

use super::GroupKey;
use crate::tiers::Tier;

/// Where a top-level row ranks, whatever its name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rank {
    pub system: bool,
    pub tier: Tier,
    pub repository: bool,
}

impl Rank {
    /// Less for a row that comes before.
    pub fn compare(self, other: Self) -> Ordering {
        self.system
            .cmp(&other.system)
            .then_with(|| other.tier.cmp(&self.tier))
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
    /// It goes on with the tier of the rows before it.
    pub within: bool,
    /// Its rows'. Tiers may have sections of one title.
    rank: Rank,
}

impl Section {
    /// The section that a row starts.
    pub(crate) fn between(before: Option<Rank>, rank: Rank) -> Option<Self> {
        let system = before.map(|before| before.system);
        let tier = before.map(|before| before.tier);
        let same = system == Some(rank.system) && tier == Some(rank.tier);
        if same && before.is_some_and(|before| before.repository == rank.repository) {
            return None;
        }
        let title = match (same, rank.system) {
            (true, _) => "Folders and apps".into(),
            (false, false) => named(rank.tier),
            (false, true) if rank.tier == Tier::Idle && system != Some(true) => "System".into(),
            (false, true) => format!("System · {}", named(rank.tier)),
        };
        Some(Self {
            title,
            within: same,
            rank,
        })
    }
}

/// What a tier holds.
fn named(tier: Tier) -> String {
    match tier {
        Tier::Heavy => "Heavy · 30% or more of CPU or memory",
        Tier::Busy => "Busy · 10–30%",
        Tier::Light => "Light · 2–10%",
        Tier::Idle => "Idle · under 2%",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(system: bool, tier: Tier, repository: bool) -> Rank {
        Rank {
            system,
            tier,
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
            rank(false, Tier::Heavy, false),
            rank(false, Tier::Busy, true),
            rank(false, Tier::Busy, true),
            rank(false, Tier::Light, true),
            rank(false, Tier::Light, false),
            rank(false, Tier::Idle, true),
            rank(false, Tier::Idle, false),
            rank(false, Tier::Idle, false),
            rank(true, Tier::Busy, false),
            rank(true, Tier::Idle, false),
        ];
        assert!(ranks.is_sorted_by(|a, b| a.compare(*b).is_le()));
        let section = |title: &str, within, rows| (title.to_owned(), within, rows);
        assert_eq!(
            sections(&ranks),
            [
                section("Heavy · 30% or more of CPU or memory", false, 1),
                section("Busy · 10–30%", false, 2),
                section("Light · 2–10%", false, 1),
                section("Folders and apps", true, 1),
                section("Idle · under 2%", false, 1),
                section("Folders and apps", true, 2),
                section("System · Busy · 10–30%", false, 1),
                section("System · Idle · under 2%", false, 1),
            ]
        );
    }

    #[test]
    fn idle_system_rows_are_just_system() {
        let idle = [
            rank(false, Tier::Idle, false),
            rank(true, Tier::Idle, false),
        ];
        let titles: Vec<_> = sections(&idle).into_iter().map(|found| found.0).collect();
        assert_eq!(titles, ["Idle · under 2%", "System"]);
        // Also where nothing else runs.
        assert_eq!(sections(&idle[1..])[0].0, "System");
    }

    #[test]
    fn ranks_put_tools_then_load_then_repositories_first() {
        let tool = rank(false, Tier::Idle, false);
        assert!(tool.compare(rank(true, Tier::Heavy, true)).is_lt());
        assert!(tool.compare(rank(false, Tier::Light, false)).is_gt());
        assert!(tool.compare(rank(false, Tier::Idle, true)).is_gt());
        assert!(tool.compare(tool).is_eq());
    }
}
