//! Graph data: a visible window plus every statistic printed beside it.

/// The newest samples a graph can show, oldest first, one per column.
///
/// The same value feeds the pixels and the labels, so a readout cannot
/// disagree with its graph: `peak` is the peak you can see, never one hiding
/// in history that has scrolled off.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Series {
    pub values: Vec<f64>,
    pub peak: f64,
    pub average: f64,
    pub current: f64,
    /// Top of the axis.
    pub ceiling: f64,
}

impl Series {
    /// A series on a meaningful ceiling, such as 100% or installed memory.
    /// These never auto-scale: the empty space above the trace is the reading.
    pub fn fixed(samples: impl IntoIterator<Item = f64>, columns: usize, ceiling: f64) -> Self {
        let all: Vec<f64> = samples.into_iter().collect();
        let values = all[all.len().saturating_sub(columns)..].to_vec();
        let peak = values.iter().copied().fold(0.0, f64::max);
        let average = if values.is_empty() {
            0.0
        } else {
            values.iter().sum::<f64>() / values.len() as f64
        };
        Self {
            peak,
            average,
            current: values.last().copied().unwrap_or(0.0),
            ceiling,
            values,
        }
    }

    /// A rate, scaled to its own visible peak.
    pub fn rate(samples: impl IntoIterator<Item = f64>, columns: usize) -> Self {
        let mut series = Self::fixed(samples.into_iter().map(|v| v.max(0.0)), columns, 0.0);
        series.ceiling = nice_ceiling(series.peak);
        series
    }

    /// Two directions of one flow share a ceiling, or a small upload would
    /// draw as tall as a large download.
    pub fn share_ceiling(a: &mut Self, b: &mut Self) {
        let ceiling = a.ceiling.max(b.ceiling);
        a.ceiling = ceiling;
        b.ceiling = ceiling;
    }

    /// Dot height of every sample on a grid `dots` tall. A zero still draws its
    /// baseline dot: a hole would read as "no data" rather than "quiet".
    pub fn dot_heights(&self, dots: usize) -> impl Iterator<Item = usize> + '_ {
        let ceiling = self.ceiling;
        self.values.iter().map(move |&value| {
            let share = if ceiling > 0.0 {
                (value / ceiling).clamp(0.0, 1.0)
            } else {
                0.0
            };
            ((share * dots as f64).round() as usize).max(1)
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

/// Spread a 0..=1 share so the low end stays distinguishable in a few dots.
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
    fn quiet_samples_keep_a_baseline_dot() {
        let series = Series::fixed([0.0, 50.0, 100.0, 400.0], 4, 100.0);
        assert_eq!(series.dot_heights(8).collect::<Vec<_>>(), [1, 4, 8, 8]);
        let flat = Series::fixed([0.0], 1, 0.0);
        assert_eq!(flat.dot_heights(8).collect::<Vec<_>>(), [1]);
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
