//! Text for quantities, shared by every frontend.

use std::time::Duration;

/// `34.9 GB`, in 1024-based units.
pub fn bytes(value: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut scaled = value as f64;
    let mut unit = 0;
    while scaled >= 1024.0 && unit + 1 < UNITS.len() {
        scaled /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value} B")
    } else {
        format!("{scaled:.1} {}", UNITS[unit])
    }
}

/// A graph's time span: `72s`, `12m`, `3h`, or `--` while unknown.
pub fn span(span: Option<Duration>) -> String {
    match span.map(|span| span.as_secs_f64().round() as u64) {
        None | Some(0) => "--".into(),
        Some(s) if s < 600 => format!("{s}s"),
        Some(s) if s < 5400 => format!("{}m", s / 60),
        Some(s) => format!("{}h", s / 3600),
    }
}

/// `39d 08:51`.
pub fn uptime(secs: u64) -> String {
    let (days, hours, minutes) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if days > 0 {
        format!("{days}d {hours:02}:{minutes:02}")
    } else {
        format!("{hours:02}:{minutes:02}")
    }
}

/// The chip, without the graphics and core count vendors append.
pub fn cpu_model(model: &str) -> &str {
    let model = model.trim();
    if model.is_empty() {
        return "cpu";
    }
    let model = model.split(" with ").next().unwrap_or(model).trim();
    // "… 16-Core Processor": the count of cores is shown on its own.
    match model.strip_suffix("-Core Processor") {
        Some(named) => named
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end(),
        None => model,
    }
}

/// A command line with its program reduced to a basename: the arguments are
/// what distinguish one invocation from another.
pub fn command(cmd: &str) -> String {
    let mut parts = cmd.split_whitespace();
    let Some(program) = parts.next() else {
        return String::new();
    };
    let mut out = program.rsplit('/').next().unwrap_or(program).to_string();
    for part in parts {
        out.push(' ');
        out.push_str(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;
    const TIB: u64 = GIB * 1024;

    #[test]
    fn bytes_roll_over_at_1024_and_stop_at_petabytes() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1024), "1.0 KB");
        assert_eq!(bytes(2 * GIB), "2.0 GB");
        assert_eq!(bytes(3 * TIB), "3.0 TB");
        assert!(bytes(u64::MAX).ends_with(" PB"));
    }

    #[test]
    fn spans_and_uptime() {
        let secs = |s| Some(Duration::from_secs(s));
        assert_eq!(span(None), "--");
        assert_eq!(span(secs(0)), "--");
        assert_eq!(span(secs(72)), "72s");
        assert_eq!(span(secs(176)), "176s");
        assert_eq!(span(secs(600)), "10m");
        assert_eq!(span(secs(7200)), "2h");
        assert_eq!(uptime(3660), "01:01");
        assert_eq!(uptime(39 * 86_400 + 8 * 3600 + 51 * 60), "39d 08:51");
    }

    #[test]
    fn names_keep_what_identifies_them() {
        assert_eq!(
            cpu_model(" AMD Ryzen 7 with Radeon Graphics "),
            "AMD Ryzen 7"
        );
        assert_eq!(
            cpu_model("AMD Ryzen 9 7950X 16-Core Processor"),
            "AMD Ryzen 9 7950X"
        );
        assert_eq!(cpu_model("Apple M4 Pro"), "Apple M4 Pro");
        assert_eq!(cpu_model("  "), "cpu");
        assert_eq!(
            command("/usr/bin/node  server.js --port 1"),
            "node server.js --port 1"
        );
        assert_eq!(command(""), "");
    }
}
