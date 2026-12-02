//! Semantic emphasis, resolved to colours by each frontend.

/// CPU at or above this share of the machine is worth noticing.
pub const CPU_WARN: f32 = 30.0;
/// CPU at or above this share of the machine is critical.
pub const CPU_CRITICAL: f32 = 70.0;
/// Process labels below this share of the machine recede.
pub const LABEL_ACTIVE: f32 = 10.0;
/// Pressure at or above this percentage means work is being held up.
pub const PRESSURE_HIGH: f32 = 10.0;

const KIB: f64 = 1024.0;
const GIB: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tone {
    /// Normal foreground.
    Primary,
    /// Present but not competing for attention.
    Muted,
    /// What something that uses little is called.
    Idle,
    Good,
    Warn,
    Critical,
    /// The memory accent.
    Memory,
}

impl Tone {
    /// Whole-machine CPU readout.
    pub fn cpu(pct: f32) -> Self {
        if pct >= CPU_CRITICAL {
            Self::Critical
        } else if pct >= CPU_WARN {
            Self::Warn
        } else {
            Self::Good
        }
    }

    /// Process label, by the row's whole-machine CPU.
    pub fn label(pct: Option<f32>) -> Self {
        match pct {
            Some(pct) if pct >= CPU_WARN => Self::Critical,
            Some(pct) if pct >= LABEL_ACTIVE => Self::Primary,
            _ => Self::Idle,
        }
    }

    /// Memory under 1 GiB recedes.
    pub fn memory(bytes: u64) -> Self {
        if bytes < GIB {
            Self::Muted
        } else {
            Self::Memory
        }
    }

    /// Transfer rates under 1 KiB/s recede.
    pub fn rate(bytes_per_sec: f64) -> Self {
        if bytes_per_sec < KIB {
            Self::Muted
        } else {
            Self::Primary
        }
    }

    pub fn pressure(pct: f32) -> Self {
        if pct >= PRESSURE_HIGH {
            Self::Critical
        } else {
            Self::Primary
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_are_inclusive() {
        assert_eq!(Tone::cpu(29.9), Tone::Good);
        assert_eq!(Tone::cpu(30.0), Tone::Warn);
        assert_eq!(Tone::cpu(70.0), Tone::Critical);
        assert_eq!(Tone::label(Some(9.9)), Tone::Idle);
        assert_eq!(Tone::label(Some(10.0)), Tone::Primary);
        assert_eq!(Tone::label(Some(30.0)), Tone::Critical);
        assert_eq!(Tone::label(None), Tone::Idle);
        assert_eq!(Tone::memory(GIB - 1), Tone::Muted);
        assert_eq!(Tone::memory(GIB), Tone::Memory);
        assert_eq!(Tone::rate(KIB - 0.1), Tone::Muted);
        assert_eq!(Tone::rate(KIB), Tone::Primary);
        assert_eq!(Tone::pressure(9.9), Tone::Primary);
        assert_eq!(Tone::pressure(10.0), Tone::Critical);
    }
}
