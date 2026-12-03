//! Where on a chart a moment is.

use std::time::{Duration, SystemTime};

/// What is told second by second.
pub const RECENT: Duration = Duration::from_secs(300);
/// What older looks at the processes are put together in. Chart series use shorter steps.
pub const STEP: Duration = Duration::from_secs(300);
/// The least a chart shows, so that the first samples do not leap across it.
const LEAST: Duration = Duration::from_secs(60);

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
            covers: covers.max(LEAST),
        }
    }

    /// The time it covers.
    pub fn covers(&self) -> Duration {
        self.covers
    }

    /// Where a moment is, as a share from its start.
    pub fn place(&self, t: SystemTime) -> Option<f32> {
        let age = self.until.duration_since(t).ok()?;
        if age > self.covers {
            return None;
        }
        Some(1. - (age.as_secs_f64() / self.covers.as_secs_f64()) as f32)
    }

    /// The moment at a share from its start.
    pub fn time(&self, share: f32) -> SystemTime {
        let share = share.clamp(0., 1.);
        let age = self.covers.mul_f64(1. - f64::from(share));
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
        let full = Axis::new(at(0), at(300));
        near(full.place(at(0)), 0.);
        near(full.place(at(150)), 0.5);
        assert_eq!(full.place(at(301)), None, "it is later");
    }

    #[test]
    fn equal_intervals_have_equal_width_at_every_range() {
        for minutes in [5, 15, 30, 45, 60, 120] {
            let axis = Axis::new(at(0), at(minutes * 60));
            near(axis.place(at(minutes * 15)), 0.25);
            near(axis.place(at(minutes * 45)), 0.75);
            assert_eq!(axis.time(0.5), at(minutes * 30));
        }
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
