//! What work took, beside the most it may.

use std::time::Duration;

use crate::meter::{Cost, Reference};

/// The most that some work may take.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    /// On the computer budgets were set on.
    pub time: Duration,
    /// None where they depend on what runs on this computer.
    pub allocations: Option<u64>,
}

/// Work the app does again and again.
#[derive(Debug, Clone)]
pub struct Row {
    pub name: String,
    /// How often.
    pub every: Duration,
    /// What it is mostly made of.
    pub like: Reference,
    pub cost: Cost,
    pub budget: Budget,
}

/// How many times as long as elsewhere this computer takes.
#[derive(Debug, Clone, Copy)]
pub struct Slowness {
    pub system: f64,
    pub memory: f64,
}

impl Slowness {
    pub fn measure() -> Self {
        Self {
            system: Reference::System.slowness(),
            memory: Reference::Memory.slowness(),
        }
    }

    /// The least disturbed of two measurements.
    pub fn least(self, other: Self) -> Self {
        Self {
            system: self.system.min(other.system),
            memory: self.memory.min(other.memory),
        }
    }

    fn of(self, like: Reference) -> f64 {
        match like {
            Reference::System => self.system,
            Reference::Memory => self.memory,
        }
    }
}

impl Row {
    /// What it would take on the computer budgets were set on.
    fn time(&self, slowness: Slowness) -> Duration {
        self.cost.time.div_f64(slowness.of(self.like))
    }

    fn share(&self, time: Duration) -> f64 {
        time.as_secs_f64() / self.every.as_secs_f64() * 100.
    }

    /// What it goes over.
    fn over(&self, slowness: Slowness) -> Vec<String> {
        let mut over = Vec::new();
        let time = self.time(slowness);
        if time > self.budget.time {
            over.push(format!(
                "{} takes {:.1} ms of CPU time, and may take {:.1}",
                self.name,
                time.as_secs_f64() * 1e3,
                self.budget.time.as_secs_f64() * 1e3
            ));
        }
        let most = self.budget.allocations.unwrap_or(u64::MAX);
        if self.cost.allocations > most {
            over.push(format!(
                "{} allocates {} times, and may {most} times",
                self.name, self.cost.allocations
            ));
        }
        over
    }
}

/// The table to print.
pub fn table(rows: &[Row], slowness: Slowness) -> String {
    let mut lines = vec![format!(
        "{:<44}{:>9}{:>10}{:>9}{:>13}{:>9}",
        "Share of one core, with nobody at the app",
        "CPU",
        "each",
        "at most",
        "allocations",
        "at most"
    )];
    for row in rows {
        let time = row.time(slowness);
        let most = match row.budget.allocations {
            Some(most) => most.to_string(),
            None => String::new(),
        };
        lines.push(format!(
            "{:<44}{:>8.2}%{:>7.2} ms{:>8.2}%{:>13}{:>9}",
            row.name,
            row.share(time),
            time.as_secs_f64() * 1e3,
            row.share(row.budget.time),
            row.cost.allocations,
            most
        ));
    }
    lines.push(format!(
        "Corrected for this computer, which takes {:.2} times as long to read files and {:.2} times \
         in memory",
        slowness.system, slowness.memory
    ));
    lines.join("\n")
}

/// What goes over its budget.
pub fn over(rows: &[Row], slowness: Slowness) -> Vec<String> {
    rows.iter().flat_map(|row| row.over(slowness)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(millis: u64, allocations: u64) -> Row {
        Row {
            name: "Drawing".into(),
            every: Duration::from_secs(1),
            like: Reference::Memory,
            cost: Cost {
                time: Duration::from_millis(millis),
                allocations,
            },
            budget: Budget {
                time: Duration::from_millis(10),
                allocations: Some(100),
            },
        }
    }

    const SAME: Slowness = Slowness {
        system: 1.,
        memory: 1.,
    };

    #[test]
    fn only_what_is_over_its_budget_is_told() {
        assert!(over(&[row(10, 100)], SAME).is_empty());
        assert_eq!(
            over(&[row(11, 100), row(10, 101)], SAME),
            [
                "Drawing takes 11.0 ms of CPU time, and may take 10.0",
                "Drawing allocates 101 times, and may 100 times"
            ]
        );
        let free = Row {
            budget: Budget {
                allocations: None,
                ..row(1, 1).budget
            },
            ..row(1, 1_000_000)
        };
        assert!(over(&[free], SAME).is_empty());
    }

    #[test]
    fn a_slow_computer_is_no_excuse_and_no_offence() {
        let slow = Slowness {
            system: 1.,
            memory: 3.,
        };
        assert!(over(&[row(29, 1)], slow).is_empty());
        assert_eq!(over(&[row(31, 1)], slow).len(), 1);
        let reads = Row {
            like: Reference::System,
            ..row(29, 1)
        };
        assert_eq!(over(&[reads], slow).len(), 1);
        let fast = Slowness {
            memory: 0.5,
            ..SAME
        };
        assert_eq!(over(&[row(6, 1)], fast).len(), 1);
    }

    #[test]
    fn the_table_tells_shares_of_a_core() {
        let mut rare = row(6, 42);
        rare.every = Duration::from_secs(3);
        rare.budget.allocations = None;
        let table = table(&[row(5, 7), rare], SAME);
        let lines: Vec<Vec<_>> = table
            .lines()
            .map(|line| line.split_whitespace().collect())
            .collect();
        assert_eq!(
            lines[1],
            ["Drawing", "0.50%", "5.00", "ms", "1.00%", "7", "100"]
        );
        assert_eq!(lines[2], ["Drawing", "0.20%", "6.00", "ms", "0.33%", "42"]);
        assert_eq!(lines.len(), 4);
    }

    #[test]
    fn this_computer_is_measured() {
        let slowness = Slowness::measure();
        assert!(slowness.of(Reference::System) > 0. && slowness.of(Reference::Memory) > 0.);
        let other = Slowness {
            system: 1e9,
            memory: 0.,
        };
        let least = slowness.least(other);
        assert_eq!((least.system, least.memory), (slowness.system, 0.));
    }
}
