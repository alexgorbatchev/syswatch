//! Where on a chart a moment is.
//!
//! The last minutes have most of a chart, second by second. What is older moves
//! together at its start, the sooner the more of it there is, until it is an hour.

use std::time::{Duration, SystemTime};

/// What is told second by second.
pub const RECENT: Duration = Duration::from_secs(300);
/// What older samples are put together in.
pub const STEP: Duration = Duration::from_secs(300);
/// All that is kept.
pub const KEPT: Duration = Duration::from_secs(3_600);
/// The least a chart shows, so that the first samples do not leap across it.
const LEAST: Duration = Duration::from_secs(60);
/// The share of a chart that all but the last minutes of an hour takes.
const OLDER: f32 = 0.45;

/// The stretch of the past a chart shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    /// The last moment.
    pub until: SystemTime,
    /// The time from the first moment.
    covers: Duration,
}

impl Axis {
    /// From the first moment there is to the last.
    pub fn new(from: SystemTime, until: SystemTime) -> Self {
        let covers = until.duration_since(from).unwrap_or_default();
        Self {
            until,
            covers: covers.clamp(LEAST, KEPT),
        }
    }

    /// The time it covers.
    pub fn covers(&self) -> Duration {
        self.covers
    }

    fn older(&self) -> f32 {
        self.covers.saturating_sub(RECENT).as_secs_f32()
    }

    /// Where the last minutes begin, as a share from its start, once there is
    /// something before them.
    pub fn recent(&self) -> Option<f32> {
        let older = self.older();
        (older > 0.).then(|| OLDER * older / (KEPT - RECENT).as_secs_f32())
    }

    /// Where a moment is, as a share from its start.
    pub fn place(&self, t: SystemTime) -> Option<f32> {
        let age = self.until.duration_since(t).ok()?;
        if age > self.covers {
            return None;
        }
        let starts = self.recent().unwrap_or_default();
        let recent = self.covers.min(RECENT).as_secs_f32();
        let age = age.as_secs_f32();
        Some(match age - recent {
            older if older > 0. => starts * (1. - older / self.older()),
            _ => 1. - age / recent * (1. - starts),
        })
    }

    /// The moment at a share from its start.
    pub fn time(&self, share: f32) -> SystemTime {
        let share = share.clamp(0., 1.);
        let starts = self.recent().unwrap_or_default();
        let recent = self.covers.min(RECENT).as_secs_f32();
        let age = match share < starts {
            true => recent + self.older() * (1. - share / starts),
            false => recent * (1. - share) / (1. - starts),
        };
        let age = Duration::from_secs_f32(age.max(0.));
        self.until.checked_sub(age).unwrap_or(self.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(second: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(10_000 + second)
    }

    fn near(found: Option<f32>, expected: f32) {
        let found = found.expect("a place");
        assert!((found - expected).abs() < 0.001, "{found}, not {expected}");
    }

    #[test]
    fn the_first_minutes_fill_the_chart_evenly() {
        let young = Axis::new(at(0), at(10));
        assert_eq!(young.covers(), LEAST);
        near(young.place(at(10)), 1.);
        near(young.place(at(0)), 1. - 10. / 60.);
        assert_eq!(young.recent(), None);
        let full = Axis::new(at(0), at(300));
        near(full.place(at(0)), 0.);
        near(full.place(at(150)), 0.5);
        assert_eq!(full.recent(), None);
        assert_eq!(full.place(at(301)), None, "it is later");
    }

    #[test]
    fn what_is_older_moves_together() {
        let hour = Axis::new(at(0), at(3_600));
        near(hour.recent(), 0.45);
        near(hour.place(at(0)), 0.);
        near(hour.place(at(3_300)), 0.45);
        near(hour.place(at(1_650)), 0.225);
        near(hour.place(at(3_450)), 0.45 + 0.55 / 2.);
        near(hour.place(at(3_600)), 1.);
        // It takes room as there is more of it.
        let quarter = Axis::new(at(0), at(900));
        near(quarter.recent(), 0.45 * 600. / 3_300.);
        // An hour is all that is shown.
        let long = Axis::new(at(0), at(9_000));
        assert_eq!(long.covers(), KEPT);
        assert_eq!(long.place(at(0)), None);
        near(long.place(at(5_400)), 0.);
    }

    #[test]
    fn places_and_moments_are_each_others() {
        for covers in [20, 200, 301, 900, 3_600] {
            let axis = Axis::new(at(0), at(covers));
            for second in (0..=covers).step_by(7) {
                let place = axis.place(at(second)).expect("it is covered");
                let back = axis.time(place);
                let off = match back.duration_since(at(second)) {
                    Ok(later) => later,
                    Err(earlier) => earlier.duration(),
                };
                assert!(off < Duration::from_millis(50), "{covers} {second} {off:?}");
            }
            let places: Vec<_> = (0..=covers).map(|second| axis.place(at(second))).collect();
            assert!(places.is_sorted(), "{covers}");
        }
        assert_eq!(Axis::new(at(0), at(300)).time(2.), at(300));
        // A clock that was set back.
        assert_eq!(Axis::new(at(50), at(0)).covers(), LEAST);
    }
}
