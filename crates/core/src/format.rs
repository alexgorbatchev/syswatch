//! Text for quantities, shared by every frontend.

use std::time::Duration;

const KIB: u64 = 1024;
const MIB: u64 = KIB * 1024;
const GIB: u64 = MIB * 1024;
const TIB: u64 = GIB * 1024;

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

/// `124G`: the terse form axis gutters have room for.
pub fn bytes_axis(value: u64) -> String {
    match value {
        v if v >= TIB => format!("{}T", v / TIB),
        v if v >= GIB => format!("{}G", v / GIB),
        v if v >= MIB => format!("{}M", v / MIB),
        v if v >= KIB => format!("{}K", v / KIB),
        v => v.to_string(),
    }
}

/// Bytes per second in the narrowest honest form. Stable width matters more
/// than precision: a readout that jitters as values change is unreadable.
pub fn rate(bytes_per_sec: f64) -> String {
    let value = bytes_per_sec.max(0.0);
    let scaled = |unit: u64| value / unit as f64;
    match value as u64 {
        b if b >= GIB => format!("{:.1}G", scaled(GIB)),
        b if b >= 100 * MIB => format!("{:.0}M", scaled(MIB)),
        b if b >= MIB => format!("{:.1}M", scaled(MIB)),
        b if b >= 100 * KIB => format!("{:.0}K", scaled(KIB)),
        b if b >= KIB => format!("{:.1}K", scaled(KIB)),
        b => format!("{b}B"),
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

/// The chip, without the integrated-graphics suffix vendors append.
pub fn cpu_model(model: &str) -> &str {
    let model = model.trim();
    if model.is_empty() {
        return "cpu";
    }
    model.split(" with ").next().unwrap_or(model).trim()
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

/// The last `max` characters of a path, marked when shortened: the tail is
/// what tells two mounts apart.
pub fn path_tail(path: &str, max: usize) -> String {
    let count = path.chars().count();
    if count <= max {
        return path.into();
    }
    let keep = max.saturating_sub(1);
    let tail: String = path.chars().skip(count - keep).collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn axis_bytes_fit_the_gutter() {
        let cases = [
            (7, "7"),
            (2 * KIB, "2K"),
            (3 * MIB, "3M"),
            (124 * GIB, "124G"),
            (5 * TIB, "5T"),
        ];
        for (value, text) in cases {
            assert_eq!(bytes_axis(value), text);
        }
    }

    #[test]
    fn rates_never_grow_past_five_characters() {
        let cases = [
            (-1.0, "0B"),
            (512.0, "512B"),
            (1536.0, "1.5K"),
            (200.0 * 1024.0, "200K"),
            (2.5 * MIB as f64, "2.5M"),
            (625.0 * MIB as f64, "625M"),
            (1.5 * GIB as f64, "1.5G"),
        ];
        for (value, text) in cases {
            assert_eq!(rate(value), text);
        }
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
        assert_eq!(cpu_model("  "), "cpu");
        assert_eq!(
            command("/usr/bin/node  server.js --port 1"),
            "node server.js --port 1"
        );
        assert_eq!(command(""), "");
        assert_eq!(path_tail("/mnt/ssd", 10), "/mnt/ssd");
        assert_eq!(path_tail("/mnt/storage/ssd", 8), "…age/ssd");
        assert_eq!(path_tail("/é/ü/storage", 4), "…age");
    }
}
