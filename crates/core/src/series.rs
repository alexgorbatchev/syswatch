//! Graph data: a visible window plus every statistic printed beside it.

/// A graph's points, oldest first, with every statistic printed beside it.
///
/// The same points feed the pixels and the labels, so a readout cannot
/// disagree with its graph: `peak` is the peak you can see, never one hiding
/// in history that is not shown.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Series {
    pub values: Vec<f64>,
    /// Where each is, as a share of the axis from its start.
    pub places: Vec<f32>,
    pub peak: f64,
    /// Of every sample, not of the points.
    pub average: f64,
    pub current: f64,
    /// Top of the axis.
    pub ceiling: f64,
}

/// How far from a point, as a share of the axis, it can be pointed at.
const REACH: f32 = 0.01;

/// Tangent shared by the plotted Bézier and its hover readout.
pub fn curve_slope(before: Option<f64>, after: Option<f64>) -> f64 {
    match (before, after) {
        (Some(a), Some(b)) if a * b > 0. => 2. * a * b / (a + b),
        (Some(slope), None) | (None, Some(slope)) => slope,
        _ => 0.,
    }
}

impl Series {
    /// A series on a meaningful ceiling, such as 100% or installed memory.
    /// These never auto-scale: the empty space above the trace is the reading.
    pub fn fixed(points: impl IntoIterator<Item = (f32, f64)>, average: f64, ceiling: f64) -> Self {
        let points = points.into_iter();
        let room = points.size_hint().0;
        let (mut places, mut values) = (Vec::with_capacity(room), Vec::with_capacity(room));
        for (place, value) in points {
            // There is one value at a place: the last.
            if places.last().is_some_and(|last| place <= *last) {
                places.pop();
                values.pop();
            }
            places.push(place);
            values.push(value);
        }
        Self {
            peak: values.iter().copied().fold(0.0, f64::max),
            average,
            current: values.last().copied().unwrap_or(0.0),
            ceiling,
            values,
            places,
        }
    }

    /// A rate, scaled to its own visible peak.
    pub fn rate(points: impl IntoIterator<Item = (f32, f64)>, average: f64) -> Self {
        let points = points.into_iter();
        let points = points.map(|(place, value)| (place, value.max(0.0)));
        let mut series = Self::fixed(points, average, 0.0);
        series.ceiling = rate_ceiling(series.peak);
        series
    }

    /// What is drawn at a share of the axis, from its start, if anything is.
    pub fn at(&self, share: f32) -> Option<f64> {
        let after = self.places.partition_point(|place| *place < share);
        if after == 0 {
            let first = *self.places.first()?;
            return (first - share <= REACH).then(|| self.values[0]);
        }
        if after == self.places.len() {
            return self.values.last().copied();
        }
        let before = after - 1;
        let secant = |i: usize| {
            let width = f64::from(self.places.get(i + 1)? - self.places[i]);
            Some((self.values[i + 1] - self.values[i]) / width)
        };
        let width = f64::from(self.places[after] - self.places[before]);
        let t = f64::from(share - self.places[before]) / width;
        let a = self.values[before];
        let b = self.values[after];
        let slope = secant(before);
        let leaving = curve_slope(before.checked_sub(1).and_then(secant), slope);
        let arriving = curve_slope(slope, secant(after));
        // Cubic Hermite interpolation with the same endpoint tangents as the line.
        let bend = (1. - t) * (width * leaving - (b - a)) + t * ((b - a) - width * arriving);
        Some(a + t * (b - a) + t * (1. - t) * bend)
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

    /// Values evenly over the whole axis.
    fn evenly(values: &[f64]) -> Vec<(f32, f64)> {
        let last = (values.len().max(2) - 1) as f32;
        let values = values.iter().enumerate();
        values
            .map(|(at, value)| (at as f32 / last, *value))
            .collect()
    }

    #[test]
    fn values_are_found_where_they_are_drawn() {
        let series = Series::fixed([(0.5, 1.0), (0.6, 2.0), (1.0, 3.0)], 0.0, 100.0);
        assert_eq!(series.at(1.0), Some(3.0));
        // The midpoint of the curved segment from 2 to 3.
        assert!((series.at(0.8).unwrap() - 2.575).abs() < 1e-6);
        assert_eq!(series.at(0.5), Some(1.0));
        assert_eq!(series.at(0.495), Some(1.0));
        assert_eq!(series.at(0.4), None, "before the first");
        assert_eq!(Series::default().at(1.0), None);
        // After the last, as on the axis of another.
        assert_eq!(Series::fixed([(0.2, 7.0)], 0.0, 1.0).at(0.9), Some(7.0));
    }

    #[test]
    fn a_place_has_one_value() {
        let series = Series::fixed([(0.5, 1.0), (0.5, 2.0), (1.0, 3.0), (1.0, 4.0)], 0.0, 9.0);
        assert_eq!(
            (series.places, series.values),
            (vec![0.5, 1.0], vec![2.0, 4.0])
        );
    }

    #[test]
    fn statistics_are_of_the_points() {
        let series = Series::fixed(evenly(&[10.0, 30.0, 20.0]), 17.0, 100.0);
        assert_eq!(series.values, [10.0, 30.0, 20.0]);
        assert_eq!(series.places, [0.0, 0.5, 1.0]);
        assert_eq!(
            (series.peak, series.average, series.current),
            (30.0, 17.0, 20.0)
        );
        assert_eq!(Series::fixed([], 0.0, 100.0).current, 0.0);
    }

    #[test]
    fn rates_scale_to_their_peak_and_ignore_negative_samples() {
        let series = Series::rate(evenly(&[-5.0, 90.0]), 0.0);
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
            assert_eq!(Series::rate([(1.0, peak)], 0.0).ceiling, ceiling, "{peak}");
        }
    }

    #[test]
    fn mirrored_series_share_the_larger_ceiling() {
        let rate = |value| Series::rate([(1.0, value)], 0.0);
        let (mut a, mut b) = (rate(9.0), rate(190.0));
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
        let series = Series::fixed(evenly(&[-5.0, 50.0, 400.0]), 0.0, 100.0);
        assert_eq!(series.shares().collect::<Vec<_>>(), [0.0, 0.5, 1.0]);
        let flat = Series::fixed([(1.0, 3.0)], 0.0, 0.0);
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
