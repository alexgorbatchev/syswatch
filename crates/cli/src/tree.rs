//! `procs tree`: the Dense process table with every branch open.

use std::io::{self, Write};

use cli_command_kit::Mode;
use comfy_table::{presets, CellAlignment, ContentArrangement, Table};
use syswatch_core::collect::Snapshot;
use syswatch_core::format;
use syswatch_core::procs::{ProcessRow, ProcessTable, Span};
use syswatch_core::tone::Tone;

use crate::Environment;

pub fn write(snap: &Snapshot, environment: Environment, out: &mut impl Write) -> io::Result<()> {
    let table = ProcessTable::expanded(snap);
    match environment.mode {
        Mode::Agent => agent(snap, &table, out),
        Mode::Human => human(snap, &table, environment.color, out),
    }
}

/// One bullet per row, indented by depth, with only the fields that say
/// something: no count of one, and a PID only where there is a single process.
fn agent(snap: &Snapshot, table: &ProcessTable, out: &mut impl Write) -> io::Result<()> {
    writeln!(
        out,
        "host:{} groups:{} pids:{} cpu:{:.1}% mem:{}/{}",
        snap.host.hostname,
        table.groups,
        table.pids,
        snap.cpu.usage_pct,
        compact(&format::bytes(snap.mem.used_bytes)),
        compact(&format::bytes(snap.mem.total_bytes)),
    )?;
    for row in &table.rows {
        write!(out, "{}- {}", " ".repeat(row.depth), row.text())?;
        if row.count != 1 {
            write!(out, " procs:{}", row.count)?;
        }
        if let Some(pid) = row.pid {
            write!(out, " pid:{pid}")?;
        }
        writeln!(
            out,
            " cpu:{} mem:{}",
            row.cpu.text,
            compact(&row.memory.text)
        )?;
    }
    Ok(())
}

fn compact(quantity: &str) -> String {
    quantity.replace(' ', "")
}

/// The Dense panel's columns. Column widths follow the content rather than the
/// terminal, so a narrow terminal wraps a line instead of losing part of it.
fn human(
    snap: &Snapshot,
    table: &ProcessTable,
    color: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    let paint = Paint { color };
    writeln!(
        out,
        "{}  {} groups · {} PIDs · cpu {:.1}% · mem {} / {}",
        paint.bold(&snap.host.hostname),
        table.groups,
        table.pids,
        snap.cpu.usage_pct,
        format::bytes(snap.mem.used_bytes),
        format::bytes(snap.mem.total_bytes),
    )?;
    writeln!(out)?;

    let mut text = Table::new();
    text.load_style(presets::NOTHING)
        .set_content_arrangement(ContentArrangement::Disabled);
    text.set_header(
        ["APPLICATION / PROJECT", "PROCS", "PID", "CPU", "MEM"]
            .map(|title| paint.tone(title, Tone::Muted)),
    );
    let depths: Vec<usize> = table.rows.iter().map(|row| row.depth).collect();
    for (row, guide) in table.rows.iter().zip(guides(&depths)) {
        text.add_row([
            name(row, &guide, &paint),
            paint.tone(
                &match row.count {
                    1 => String::new(),
                    count => count.to_string(),
                },
                Tone::Muted,
            ),
            paint.tone(
                &row.pid.map_or_else(String::new, |pid| pid.to_string()),
                Tone::Muted,
            ),
            paint.span(&row.cpu),
            paint.span(&row.memory),
        ]);
    }
    for (index, column) in text.column_iter_mut().enumerate() {
        column.set_padding((0, 2));
        if index > 0 {
            column.set_cell_alignment(CellAlignment::Right);
        }
    }
    for line in text.lines() {
        writeln!(out, "{}", line.trim_end())?;
    }
    Ok(())
}

/// Branch lines for rows at these depths, in display order.
fn guides(depths: &[usize]) -> Vec<String> {
    // The next row at the same or a shallower depth decides whether a branch
    // has another sibling. Descendants do not affect that.
    let mut pending: Vec<usize> = Vec::new();
    let mut last = vec![true; depths.len()];
    for (index, &depth) in depths.iter().enumerate().rev() {
        while pending.last().is_some_and(|&next| next > depth) {
            pending.pop();
        }
        last[index] = pending.last() != Some(&depth);
        pending.push(depth);
    }
    let mut ancestors: Vec<bool> = Vec::new();
    depths
        .iter()
        .zip(last)
        .map(|(&depth, last)| {
            ancestors.truncate(depth);
            let mut guide = String::new();
            if depth > 0 {
                for &ended in ancestors.iter().skip(1) {
                    guide.push_str(if ended { "   " } else { "│  " });
                }
                guide.push_str(if last { "└─ " } else { "├─ " });
            }
            ancestors.push(last);
            guide
        })
        .collect()
}

/// Branch lines stay one quiet colour, so a line reads as one from top to
/// bottom whatever the load of the rows it passes.
fn name(row: &ProcessRow, guide: &str, paint: &Paint) -> String {
    let mut name = paint.tone(guide, Tone::Muted);
    // Fonts often draw icons wider than their cell.
    name.push_str(&paint.tone(&format!("{}  ", row.icon), row.tone()));
    for span in &row.label {
        name.push_str(&paint.span(span));
    }
    name
}

/// ANSI styling, or plain text.
struct Paint {
    color: bool,
}

impl Paint {
    fn span(&self, span: &Span) -> String {
        self.tone(&span.text, span.tone)
    }

    fn tone(&self, text: &str, tone: Tone) -> String {
        let code = match tone {
            Tone::Primary => return text.into(),
            Tone::Muted => "90",
            Tone::Good => "32",
            Tone::Warn => "33",
            Tone::Critical => "31",
            Tone::Memory => "36",
        };
        self.wrap(text, code)
    }

    fn bold(&self, text: &str) -> String {
        self.wrap(text, "1")
    }

    fn wrap(&self, text: &str, code: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_branch_line_ends_at_its_last_child() {
        assert_eq!(
            guides(&[0, 1, 2, 2, 1, 2, 3, 0, 1]),
            [
                "",
                "├─ ",
                "│  ├─ ",
                "│  └─ ",
                "└─ ",
                "   └─ ",
                "      └─ ",
                "",
                "└─ ",
            ]
        );
        assert!(guides(&[]).is_empty());
    }
}
