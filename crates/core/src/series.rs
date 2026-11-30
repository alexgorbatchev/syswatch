//! Graph data: a visible window plus every statistic printed beside it.

/// Points a graph draws at most. A longer stretch shows the highest sample of
/// each step.
const POINTS: usize = 400;

/// Consecutive samples.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Samples {
    pub values: Vec<f64>,
    /// How many came before them, ever. Steps start at multiples of their
    /// length, so a point keeps its samples as newer ones arrive.
    pub first: usize,
}

impl<I: IntoIterator<Item = f64>> From<I> for Samples {
    fn from(values: I) -> Self {
        Self {
            values: values.into_iter().collect(),
            first: 0,
        }
    }
}

impl Samples {
    pub fn map(mut self, change: impl Fn(f64) -> f64) -> Self {
        for value in &mut self.values {
            *value = change(*value);
        }
        self
    }
}

/// The newest samples a graph can show, oldest first.
///
/// The same samples feed the pixels and the labels, so a readout cannot
/// disagree with its graph: `peak` is the peak you can see, never one hiding
/// in history that has scrolled off.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Series {
    /// The points drawn.
    pub values: Vec<f64>,
    /// Points across the whole axis.
    pub axis: usize,
    pub peak: f64,
    /// Of every sample, not of the points.
    pub average: f64,
    pub current: f64,
    /// Top of the axis.
    pub ceiling: f64,
}

/// Samples in one point of an axis `columns` samples long.
fn step(columns: usize) -> usize {
    columns.div_ceil(POINTS).max(1)
}

impl Series {
    /// A series on a meaningful ceiling, such as 100% or installed memory.
    /// These never auto-scale: the empty space above the trace is the reading.
    pub fn fixed(samples: impl Into<Samples>, columns: usize, ceiling: f64) -> Self {
        let Samples { mut values, first } = samples.into();
        let extra = values.len().saturating_sub(columns);
        values.drain(..extra);
        let first = first + extra;
        let peak = values.iter().copied().fold(0.0, f64::max);
        let average = if values.is_empty() {
            0.0
        } else {
            values.iter().sum::<f64>() / values.len() as f64
        };
        let current = values.last().copied().unwrap_or(0.0);
        let step = step(columns);
        let mut points: Vec<f64> = Vec::with_capacity(values.len().div_ceil(step) + 1);
        let mut open = None;
        for (at, value) in (first..).zip(values) {
            let point = at / step;
            match points.last_mut() {
                Some(highest) if open == Some(point) => *highest = highest.max(value),
                _ => points.push(value),
            }
            open = Some(point);
        }
        Self {
            peak,
            average,
            current,
            ceiling,
            // Both ends of a stretch may be parts of a step.
            axis: columns.div_ceil(step).max(points.len()).max(1),
            values: points,
        }
    }

    /// A rate, scaled to its own visible peak.
    pub fn rate(samples: impl Into<Samples>, columns: usize) -> Self {
        let mut series = Self::fixed(samples.into().map(|v| v.max(0.0)), columns, 0.0);
        series.ceiling = rate_ceiling(series.peak);
        series
    }

    /// What is drawn at a share of the axis, from its start, if anything is.
    pub fn at(&self, share: f32) -> Option<f64> {
        let last = self.axis.checked_sub(1)?;
        let back = last - (last as f32 * share.clamp(0., 1.)).round() as usize;
        let at = self.values.len().checked_sub(back + 1)?;
        Some(self.values[at])
    }

    /// Two directions of one flow share a ceiling, or a small upload would
    /// draw as tall as a large download.
    pub fn share_ceiling(a: &mut Self, b: &mut Self) {
        let ceiling = a.ceiling.max(b.ceiling);
        a.ceiling = ceiling;
        b.ceiling = ceiling;
    }

    /// Every sample's share of the axis, 0..=1.
    pub fn shares(&self) -> impl Iterator<Item = f64> + '_ {
        let ceiling = self.ceiling;
        self.values.iter().map(move |&value| {
            if ceiling > 0.0 {
                (value / ceiling).clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
    }
}

/// Smallest "nice" value at or above `value`. Steps are at most 1.25x apart so
/// an auto-scaled graph never wastes more than a fifth of its height.
pub fn nice_ceiling(value: f64) -> f64 {
    const STEPS: [f64; 13] = [
        1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0, 7.0, 8.0,
    ];
    if value <= 1.0 {
        return 1.0;
    }
    let scale = 10f64.powf(value.log10().floor());
    STEPS
        .iter()
        .map(|step| step * scale)
        .find(|&ceiling| ceiling >= value)
        .unwrap_or(10.0 * scale)
}

/// A nice ceiling in the 1024-based unit the rate is read in.
fn rate_ceiling(peak: f64) -> f64 {
    let mut unit = 1.0;
    while peak / unit >= 1024.0 {
        unit *= 1024.0;
    }
    nice_ceiling(peak / unit).min(1024.0) * unit
}

/// Spread a 0..=1 share so the low end stays distinguishable in a short graph.
/// The square root is monotonic: a busier row never draws shorter.
pub fn perceptual(share: f64) -> f64 {
    share.clamp(0.0, 1.0).sqrt()
}

/// A displayed ceiling that rises at once and falls slowly.
///
/// Following the visible peak directly makes a graph collapse to its baseline
/// the moment one burst scrolls out of view.
#[derive(Debug, Clone, Copy, Default)]
pub struct EasedCeiling(f64);

impl EasedCeiling {
    /// The ceiling as last drawn.
    pub fn current(&self) -> f64 {
        self.0
    }

    /// Move toward `target` and return the ceiling to draw with.
    pub fn follow(&mut self, target: f64) -> f64 {
        self.0 = if target >= self.0 {
            target
        } else {
            // The floor lets it arrive instead of approaching forever.
            let step = ((self.0 - target) / 12.0).max(1.0);
            (self.0 - step).max(target)
        };
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_stretches_show_the_highest_of_each_step() {
        let samples = |first, count: usize| Samples {
            values: (0..count).map(|at| ((first + at) % 10) as f64).collect(),
            first,
        };
        let series = Series::fixed(samples(0, 4000), 4000, 100.0);
        assert_eq!((series.values.len(), series.axis), (400, 400));
        assert!(series.values.iter().all(|value| *value == 9.0));
        // The average is of what was measured.
        assert_eq!(series.average, 4.5);
        // A newer sample moves no other point.
        let before = Series::fixed(samples(3, 4000), 4000, 100.0);
        let after = Series::fixed(samples(4, 4000), 4000, 100.0);
        assert_eq!(before.values[2..399], after.values[2..399]);
        // A short stretch is drawn whole, on the same axis.
        let short = Series::fixed(samples(0, 5), 60, 100.0);
        assert_eq!((short.values.len(), short.axis), (5, 60));
    }

    #[test]
    fn values_are_found_where_they_are_drawn() {
        let series = Series::fixed([1.0, 2.0, 3.0], 5, 100.0);
        assert_eq!(series.at(1.0), Some(3.0));
        assert_eq!(series.at(0.5), Some(1.0));
        assert_eq!(series.at(0.25), None);
        assert_eq!(series.at(0.0), None);
        assert_eq!(Series::default().at(1.0), None);
        assert_eq!(Series::fixed([], 5, 1.0).at(1.0), None);
    }

    #[test]
    fn statistics_cover_only_the_visible_window() {
        let series = Series::fixed([900.0, 10.0, 20.0, 30.0], 3, 100.0);
        assert_eq!(series.values, [10.0, 20.0, 30.0]);
        assert_eq!(
            (series.peak, series.average, series.current),
            (30.0, 20.0, 30.0)
        );
        assert_eq!(Series::fixed([], 3, 100.0).average, 0.0);
    }

    #[test]
    fn rates_scale_to_their_peak_and_ignore_negative_samples() {
        let series = Series::rate([-5.0, 90.0], 10);
        assert_eq!(series.values, [0.0, 90.0]);
        assert_eq!(series.ceiling, 100.0);
    }

    #[test]
    fn rate_ceilings_are_round_in_the_units_rates_are_read_in() {
        for (peak, ceiling) in [
            (0.0, 1.0),
            (240.0 * 1024.0, 250.0 * 1024.0),
            (1.9 * 1024.0, 2.0 * 1024.0),
            (1010.0, 1024.0),
        ] {
            assert_eq!(Series::rate([peak], 4).ceiling, ceiling, "{peak}");
        }
    }

    #[test]
    fn mirrored_series_share_the_larger_ceiling() {
        let (mut a, mut b) = (Series::rate([9.0], 4), Series::rate([190.0], 4));
        Series::share_ceiling(&mut a, &mut b);
        assert_eq!((a.ceiling, b.ceiling), (200.0, 200.0));
    }

    #[test]
    fn ceilings_cover_the_value_without_wasting_the_graph() {
        assert_eq!(nice_ceiling(0.0), 1.0);
        for value in [1.1, 7.3, 81.0, 99.0, 100.0, 101.0, 4.2e6, 9.9e11] {
            let ceiling = nice_ceiling(value);
            assert!(ceiling >= value, "{value} -> {ceiling}");
            assert!(ceiling <= value * 1.26, "{value} -> {ceiling}");
        }
    }

    #[test]
    fn shares_stay_on_the_axis() {
        let series = Series::fixed([-5.0, 50.0, 400.0], 4, 100.0);
        assert_eq!(series.shares().collect::<Vec<_>>(), [0.0, 0.5, 1.0]);
        let flat = Series::fixed([3.0], 1, 0.0);
        assert_eq!(flat.shares().collect::<Vec<_>>(), [0.0]);
    }

    #[test]
    fn perceptual_scaling_preserves_order() {
        assert_eq!(perceptual(-1.0), 0.0);
        assert_eq!(perceptual(2.0), 1.0);
        assert!(perceptual(0.01) < perceptual(0.02));
        assert!(perceptual(0.04) > 0.04);
    }

    #[test]
    fn ceilings_rise_at_once_and_settle() {
        let mut ceiling = EasedCeiling::default();
        assert_eq!(ceiling.follow(1000.0), 1000.0);
        let eased = ceiling.follow(100.0);
        assert!(eased < 1000.0 && eased > 100.0);
        for _ in 0..200 {
            ceiling.follow(100.0);
        }
        assert_eq!(ceiling.follow(100.0), 100.0);
    }
}
