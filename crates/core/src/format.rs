//! Text for quantities, shared by every frontend.

use std::time::Duration;

const UNITS: [&str; 7] = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];

fn scaled(value: u64) -> (f64, usize) {
    let mut scaled = value as f64;
    let mut unit = 0;
    while scaled >= 1024.0 && unit + 1 < UNITS.len() {
        scaled /= 1024.0;
        unit += 1;
    }
    (scaled, unit)
}

/// `34.9 GB`, in 1024-based units, at most nine characters.
pub fn bytes(value: u64) -> String {
    let (scaled, unit) = scaled(value);
    if unit == 0 {
        format!("{value} B")
    } else {
        format!("{scaled:.1} {}", UNITS[unit])
    }
}

/// `1.4 MB/s`, in 1024-based units.
pub fn rate(bytes_per_sec: f64) -> String {
    let value = bytes_per_sec.max(0.0).round() as u64;
    let (scaled, unit) = scaled(value);
    if unit == 0 {
        format!("{value} B/s")
    } else {
        format!("{scaled:.1} {}/s", UNITS[unit])
    }
}

/// A graph's time span, rounded: `72s`, `12m`, `3h`, or `--` while unknown.
pub fn span(span: Option<Duration>) -> String {
    match span.map(|span| span.as_secs_f64().round() as u64) {
        None | Some(0) => "--".into(),
        Some(s) if s < 120 => format!("{s}s"),
        // A range of fifteen minutes has samples for a second less.
        Some(s) => match (s + 30) / 60 {
            minutes if minutes < 120 => format!("{minutes}m"),
            minutes => format!("{}h", minutes / 60),
        },
    }
}

/// How long something took or takes: `47s`, `5m 47s`, `3h 05m`, `2d 04h`.
pub fn age(age: Duration) -> String {
    let secs = age.as_secs();
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m {:02}s", secs / 60, secs % 60),
        3600..86_400 => format!("{}h {:02}m", secs / 3600, secs % 3600 / 60),
        _ => format!("{}d {:02}h", secs / 86_400, secs % 86_400 / 3600),
    }
}

/// The same in the largest unit alone: `47s`, `5m`, `3h`, `2d`.
pub fn short_age(age: Duration) -> String {
    let secs = age.as_secs();
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        3600..86_400 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86_400),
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

/// The local time of day, to the second.
pub fn clock(t: std::time::SystemTime) -> String {
    let seconds = t
        .duration_since(std::time::SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let seconds = libc::time_t::try_from(seconds).unwrap_or_default();
    let mut local = std::mem::MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: both pointers are valid for the call, which writes only `local`;
    // all of its fields are valid when zeroed, so it is initialized either way.
    let local = unsafe {
        libc::localtime_r(&seconds, local.as_mut_ptr());
        local.assume_init()
    };
    format!(
        "{:02}:{:02}:{:02}",
        local.tm_hour, local.tm_min, local.tm_sec
    )
}

/// A calendar date in UTC for a signed Unix timestamp.
pub fn date_utc(seconds: i64) -> Option<String> {
    let seconds = libc::time_t::try_from(i128::from(seconds)).ok()?;
    let mut date = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both pointers are valid and gmtime_r initializes date on success.
    let date = unsafe {
        if libc::gmtime_r(&seconds, date.as_mut_ptr()).is_null() {
            return None;
        }
        date.assume_init()
    };
    Some(format!(
        "{:04}-{:02}-{:02}",
        i64::from(date.tm_year) + 1900,
        date.tm_mon + 1,
        date.tm_mday
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modification_dates_accept_signed_unix_times() {
        assert_eq!(date_utc(-1).as_deref(), Some("1969-12-31"));
        assert_eq!(date_utc(1_700_000_000).as_deref(), Some("2023-11-14"));
        assert_eq!(date_utc(i64::MAX), None);
    }

    const GIB: u64 = 1024 * 1024 * 1024;
    const TIB: u64 = GIB * 1024;

    #[test]
    fn bytes_roll_over_at_1024_and_fit_in_nine_characters() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1024), "1.0 KB");
        assert_eq!(bytes(2 * GIB), "2.0 GB");
        assert_eq!(bytes(3 * TIB), "3.0 TB");
        let eib = 1 << 60;
        assert_eq!(bytes(eib - (eib >> 16)), "1024.0 PB");
        assert_eq!(bytes(eib), "1.0 EB");
        assert_eq!(bytes(u64::MAX), "16.0 EB");
        assert_eq!(rate(-5.0), "0 B/s");
        assert_eq!(rate(0.0), "0 B/s");
        assert_eq!(rate(1536.0), "1.5 KB/s");
    }

    #[test]
    fn spans_and_uptime() {
        let secs = |s| Some(Duration::from_secs(s));
        assert_eq!(span(None), "--");
        assert_eq!(span(secs(0)), "--");
        assert_eq!(span(secs(72)), "72s");
        assert_eq!(span(secs(176)), "3m");
        assert_eq!(span(secs(299)), "5m");
        assert_eq!(span(secs(600)), "10m");
        assert_eq!(span(secs(899)), "15m");
        assert_eq!(span(secs(5400)), "90m");
        assert_eq!(span(secs(7199)), "2h");
        assert_eq!(span(secs(7200)), "2h");
        let short = [0, 59, 60, 3_599, 3_600, 86_399, 86_400, 86_400 * 400];
        let short = short.map(|s| short_age(Duration::from_secs(s)));
        assert_eq!(short, ["0s", "59s", "1m", "59m", "1h", "23h", "1d", "400d"]);
        assert_eq!(uptime(3660), "01:01");
        let ages = [7, 347, 3_900, 187_300].map(|s| age(Duration::from_secs(s)));
        assert_eq!(ages, ["7s", "5m 47s", "1h 05m", "2d 04h"]);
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

    #[test]
    fn clocks_show_seconds() {
        use std::time::{Duration, SystemTime};
        let at = |secs| clock(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
        let (first, later) = (at(1_800_000_005), at(1_800_000_065));
        assert_eq!(first.len(), 8);
        assert!(
            first.ends_with(":05") && later.ends_with(":05"),
            "{first} {later}"
        );
        assert_ne!(first, later);
    }
}
