//! What rows are in the order of.

use std::cmp::Reverse;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::collect::{ProcTick, Snapshot};
use crate::process_tree::{machine_pct, GroupKey, RowKey, Totals};
use crate::row_history::{RowTotals, Use};
use crate::tiers::{Tier, Tiers};

/// What people want rows in the order of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Sort {
    /// By tier, with what belongs together side by side.
    #[default]
    Tiers,
    /// The most first.
    Cpu,
    Memory,
}

impl From<String> for Sort {
    /// A file may hold anything.
    fn from(name: String) -> Self {
        match name.as_str() {
            "cpu" => Self::Cpu,
            "memory" => Self::Memory,
            _ => Self::Tiers,
        }
    }
}

impl From<Sort> for String {
    fn from(sort: Sort) -> Self {
        match sort {
            Sort::Tiers => "tiers",
            Sort::Cpu => "cpu",
            Sort::Memory => "memory",
        }
        .into()
    }
}

/// What people want the rows of several machines in the order of.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostSort {
    pub by: Sort,
    /// The machine whose CPU it is, where it is not the one each row uses most of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

/// What rows of one machine are in the order of.
#[derive(Debug, Clone, Copy)]
pub struct Order<'a> {
    pub tiers: &'a Tiers,
    pub sort: Sort,
    /// What rows used when they were last allowed to move.
    pub held: Option<&'a RowTotals>,
}

impl<'a> Order<'a> {
    /// By what rows use now.
    pub const NOW: Order<'static> = Order::of(&Tiers::NOW);

    pub const fn of(tiers: &'a Tiers) -> Self {
        Self {
            tiers,
            sort: Sort::Tiers,
            held: None,
        }
    }

    pub(crate) fn row(&self, snap: &Snapshot, key: &RowKey, totals: &Totals) -> Weight {
        Weight {
            amount: self.amount(|| RowTotals::number(key), used(totals)),
            tier: self.tiers.row(snap, key, totals),
        }
    }

    pub(crate) fn group(&self, snap: &Snapshot, key: &GroupKey, totals: &Totals) -> Weight {
        Weight {
            amount: self.amount(|| RowTotals::group_number(key), used(totals)),
            tier: self.tiers.group(snap, key, totals),
        }
    }

    /// Of the row that one process is.
    pub(crate) fn process(&self, snap: &Snapshot, process: &ProcTick) -> Weight {
        let key = RowKey::Process(process.pid, process.start_time);
        let used = Use {
            cpu: machine_pct(snap, process.cpu_pct).unwrap_or_default(),
            memory: process.mem_rss,
        };
        Weight {
            amount: self.amount(|| RowTotals::number(&key), used),
            tier: self.tiers.process(snap, process),
        }
    }

    fn amount(&self, number: impl Fn() -> u64, now: Use) -> u64 {
        if self.sort == Sort::Tiers {
            return 0;
        }
        let held = self.held.and_then(|held| held.find_number(number()));
        let used = held.unwrap_or(now);
        match self.sort {
            // As it is told: rows that tell the same do not change places.
            Sort::Cpu => used.cpu.round() as u64,
            _ => used.memory,
        }
    }
}

fn used(totals: &Totals) -> Use {
    Use {
        cpu: totals.cpu_pct.unwrap_or_default(),
        memory: totals.mem_rss,
    }
}

/// What a row of one machine is in its place by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Weight {
    /// Of what rows are sorted by.
    pub amount: u64,
    pub tier: Tier,
}

impl Weight {
    /// Less for a row that comes before.
    pub fn place(self, system: bool) -> impl Ord {
        (Reverse(self.amount), system, Reverse(self.tier))
    }
}

/// What the rows of a list are sorted by, and what they used when they were last allowed
/// to move.
#[derive(Debug, Clone, Default)]
pub struct Sorting {
    pub sort: Sort,
    pub held: Option<Arc<RowTotals>>,
}

impl Sorting {
    pub fn order<'a>(&'a self, tiers: &'a Tiers) -> Order<'a> {
        Order {
            tiers,
            sort: self.sort,
            held: self.held.as_deref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_name_is_read() {
        for sort in [Sort::Tiers, Sort::Cpu, Sort::Memory] {
            let text = serde_json::to_string(&sort).unwrap();
            assert_eq!(serde_json::from_str::<Sort>(&text).unwrap(), sort);
        }
        let other: Sort = serde_json::from_str("\"disk\"").unwrap();
        assert_eq!(other, Sort::Tiers);
        let hosts: HostSort = serde_json::from_str("{\"by\":\"cpu\",\"host\":\"web\"}").unwrap();
        assert_eq!((hosts.by, hosts.host.as_deref()), (Sort::Cpu, Some("web")));
    }
}
