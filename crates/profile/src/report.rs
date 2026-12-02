//! What work took, beside the most it may.

use std::time::Duration;

use crate::meter::Cost;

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
    /// What it would take on the computer budgets were set on.
    pub cost: Cost,
    /// How many times as long this computer took, with what else ran on it.
    pub slowness: f64,
    pub budget: Budget,
}

impl Row {
    fn share(&self, time: Duration) -> f64 {
        time.as_secs_f64() / self.every.as_secs_f64() * 100.
    }

    /// What it goes over.
    fn over(&self) -> Vec<String> {
        let mut over = Vec::new();
        let time = self.cost.time;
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
pub fn table(rows: &[Row]) -> String {
    let mut lines = vec![format!(
        "{:<44}{:>9}{:>13}{:>9}{:>13}{:>9}",
        "Share of one core, with nobody at the app",
        "CPU",
        "each",
        "at most",
        "allocations",
        "at most"
    )];
    for row in rows {
        let time = row.cost.time;
        let most = match row.budget.allocations {
            Some(most) => most.to_string(),
            None => String::new(),
        };
        lines.push(format!(
            "{:<44}{:>8.2}%{:>10.2} ms{:>8.2}%{:>13}{:>9}",
            row.name,
            row.share(time),
            time.as_secs_f64() * 1e3,
            row.share(row.budget.time),
            row.cost.allocations,
            most
        ));
    }
    let slowness: Vec<_> = rows
        .iter()
        .map(|row| format!("{:.2}", row.slowness))
        .collect();
    lines.push(format!(
        "Corrected for this computer, which took {} times as long",
        slowness.join(", ")
    ));
    lines.join("\n")
}

/// What goes over its budget.
pub fn over(rows: &[Row]) -> Vec<String> {
    rows.iter().flat_map(Row::over).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(millis: u64, allocations: u64) -> Row {
        Row {
            name: "Drawing".into(),
            every: Duration::from_secs(1),
            slowness: 1.,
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

    #[test]
    fn only_what_is_over_its_budget_is_told() {
        assert!(over(&[row(10, 100)]).is_empty());
        assert_eq!(
            over(&[row(11, 100), row(10, 101)]),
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
        assert!(over(&[free]).is_empty());
    }

    #[test]
    fn the_table_tells_shares_of_a_core() {
        let mut rare = row(6, 42);
        rare.every = Duration::from_secs(3);
        rare.budget.allocations = None;
        let table = table(&[row(5, 7), rare]);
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
}
