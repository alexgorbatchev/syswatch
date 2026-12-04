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
    /// When the points are, where they are kept in steps of the clock.
    pub timing: Option<Timing>,
}

/// When a series' points are, which is what lets them be drawn as bars that
/// keep what they hold as time passes.
#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
    /// Seconds each point stands for.
    pub step: u64,
    /// The step of the clock each point is in, in whole steps since the epoch.
    pub slots: Vec<i64>,
    /// Seconds the axis covers.
    pub covers: f64,
    /// The moment of the newest sample, in seconds since the epoch.
    pub until: f64,
    /// The newest reading itself. The last point holds the highest of its step.
    pub latest: f64,
}

/// Seconds a bar may stand for: round, and each at most a third more than the one
/// before, so that bars regroup seldom while the axis grows.
const BAR_LENGTHS: [i64; 23] = [
    1, 2, 3, 4, 5, 6, 8, 10, 12, 15, 20, 24, 30, 36, 45, 60, 72, 90, 120, 150, 180, 240, 300,
];

/// One bar of a chart, which stands for the same time as every other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// The bars between it and the newest.
    pub age: u32,
    /// The highest of what it stands for.
    pub peak: f64,
}

/// A series as bars.
#[derive(Debug, Clone, PartialEq)]
pub struct Bars {
    /// Oldest first. Short sampling jitter is interpolated, with gaps where
    /// readings were further apart.
    pub bars: Vec<Bar>,
    /// How far a bar is from the next, as a share of the axis.
    pub spacing: f32,
    /// The newest reading, which the newest bar is at while its peak is held
    /// above it. Never above that peak.
    pub latest: f64,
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
            timing: None,
        }
    }

    /// This, with the clock its points keep. Without a step for each point, there
    /// is no clock to keep.
    pub fn timed(mut self, timing: Timing) -> Self {
        if timing.slots.len() == self.values.len() && timing.covers > 0. {
            self.timing = Some(timing);
        }
        self
    }

    /// The points as bars of about `wanted`, a share of the axis, from one to the
    /// next. Every bar stands for as long as another and begins with a multiple of
    /// that time, so the bars keep what they hold while newer ones arrive, and
    /// the newest is the one that is not over yet.
    ///
    /// Where the points stand for longer than that, as those of the older past
    /// do, a bar is between the points on either side of it.
    pub fn bars(&self, wanted: f32) -> Option<Bars> {
        let timing = self.timing.as_ref()?;
        let step = timing.step.max(1) as i64;
        let seconds = f64::from(wanted.max(0.)) * timing.covers;
        let length = BAR_LENGTHS
            .into_iter()
            .find(|&length| length as f64 >= seconds)
            .unwrap_or_else(|| seconds.ceil() as i64);
        let bars = match length >= step {
            true => self.binned(timing, length),
            false => self.resampled(timing, length),
        };
        let held = bars.last()?.peak;
        Some(Bars {
            bars,
            spacing: (length as f64 / timing.covers) as f32,
            latest: timing.latest.min(held),
        })
    }

    /// Fit compact bars to the chart's pixel grid. Keep the highest point in each
    /// bin and sample the existing curve where a bin falls between points.
    pub fn compact_bars(&self, across: f32, scale: f32) -> Option<Bars> {
        let spacing = (scale.round() * 2.).max(2.) / (scale * across);
        let age = |place: f32| ((1. - place) / spacing).round() as u32;
        let oldest = age(*self.places.first()?);
        let newest = age(*self.places.last()?);
        let last = *self.values.last()?;
        let latest = self.timing.as_ref().map_or(last, |timing| timing.latest);
        let mut samples = self.places.iter().zip(&self.values).peekable();
        let mut bars = Vec::with_capacity((oldest - newest + 1) as usize);
        for bin in (newest..=oldest).rev() {
            let mut peak: Option<f64> = None;
            while let Some(&(&place, &value)) = samples.peek() {
                if age(place) < bin {
                    break;
                }
                peak = Some(peak.map_or(value, |old| old.max(value)));
                samples.next();
            }
            if let Some(peak) = peak.or_else(|| self.at(1. - spacing * bin as f32)) {
                bars.push(Bar {
                    age: bin,
                    peak: if bin == 0 { peak.max(latest) } else { peak },
                });
            }
        }
        Some(Bars {
            bars,
            spacing,
            latest,
        })
    }

    /// Each stretch of `length` seconds, from multiples of it, with the highest of
    /// the points in it.
    fn binned(&self, timing: &Timing, length: i64) -> Vec<Bar> {
        let step = timing.step.max(1) as i64;
        let bin = |slot: i64| (slot * step).div_euclid(length);
        let newest = timing.slots.last().map_or(0, |slot| bin(*slot));
        let time = |place: f32| timing.until - (1. - f64::from(place)) * timing.covers;
        let mut bars: Vec<Bar> = Vec::with_capacity(self.values.len());
        for (index, (value, slot)) in self.values.iter().zip(&timing.slots).enumerate() {
            let bucket = bin(*slot);
            let age = (newest - bucket).max(0) as u32;
            match bars.last_mut() {
                Some(last) if last.age == age => {
                    last.peak = last.peak.max(*value);
                    continue;
                }
                Some(last) if last.age.checked_sub(age) == Some(2) => {
                    let before = time(self.places[index - 1]);
                    let after = time(self.places[index]);
                    let middle = (bucket as f64 - 0.5) * length as f64;
                    // A slightly late sample can straddle an entire bin even
                    // though less than one and a half point intervals elapsed.
                    if before < middle && middle < after && after - before < 1.5 * step as f64 {
                        let way = (middle - before) / (after - before);
                        let previous = self.values[index - 1];
                        bars.push(Bar {
                            age: age + 1,
                            peak: previous + way * (*value - previous),
                        });
                    }
                }
                _ => {}
            }
            bars.push(Bar { age, peak: *value });
        }
        bars
    }

    /// Each stretch of `length` seconds, shorter than a point, from multiples of
    /// it, at what lies in a line between the points around its middle. The newest
    /// is the newest point, and where points are further apart than two of their
    /// steps nothing was measured between them.
    fn resampled(&self, timing: &Timing, length: i64) -> Vec<Bar> {
        let step = timing.step.max(1) as f64;
        let length = length as f64;
        let middle = |slot: i64| (slot as f64 + 0.5) * step;
        let (Some(first), Some(last)) = (timing.slots.first(), self.values.last()) else {
            return Vec::new();
        };
        let (from, until) = (middle(*first), (timing.until / length).floor() as i64);
        let mut bars = Vec::new();
        let mut after = 0;
        for bin in (from / length).floor() as i64..=until {
            let at = (bin as f64 + 0.5) * length;
            while after + 1 < timing.slots.len() && middle(timing.slots[after + 1]) <= at {
                after += 1;
            }
            let age = (until - bin) as u32;
            let value = match timing.slots.get(after + 1) {
                _ if bin == until => *last,
                _ if at < from => continue,
                None => self.values[after],
                Some(next) => {
                    let (before, behind) = (middle(timing.slots[after]), middle(*next));
                    if behind - before > 2. * step {
                        continue;
                    }
                    let way = (at - before) / (behind - before);
                    self.values[after] + way * (self.values[after + 1] - self.values[after])
                }
            };
            bars.push(Bar { age, peak: value });
        }
        bars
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

    /// One point for each of `slots`, of `step` seconds, on an axis of `covers`
    /// seconds, with `value` of each.
    fn clocked(slots: &[i64], step: u64, covers: f64, value: impl Fn(i64) -> f64) -> Series {
        let places = slots.iter().enumerate().map(|(at, slot)| {
            let place = (at + 1) as f32 / slots.len() as f32;
            (place, value(*slot))
        });
        let latest = value(*slots.last().unwrap());
        let timing = Timing {
            step,
            slots: slots.to_vec(),
            covers,
            until: (*slots.last().unwrap() as f64 + 0.5) * step as f64,
            latest,
        };
        Series::fixed(places, 0.0, 100.0).timed(timing)
    }

    fn peaks(bars: &Bars) -> Vec<f64> {
        bars.bars.iter().map(|bar| bar.peak).collect()
    }

    #[test]
    fn bars_are_the_highest_of_equal_stretches() {
        let slots: Vec<i64> = (100..112).collect();
        let series = clocked(&slots, 1, 12., |slot| (slot % 7) as f64);
        let bars = series.bars(0.25).unwrap();
        // Three seconds each, from multiples of three: 99.., 102.., ... 111.
        near(bars.spacing, 0.25);
        assert_eq!(
            bars.bars.iter().map(|bar| bar.age).collect::<Vec<_>>(),
            [4, 3, 2, 1, 0]
        );
        assert_eq!(peaks(&bars), [3.0, 6.0, 2.0, 5.0, 6.0]);
        assert_eq!(bars.latest, 6.0);
    }

    #[test]
    fn bars_keep_what_they_hold_while_newer_ones_arrive() {
        let value = |slot: i64| ((slot * 37) % 11) as f64;
        let at = |last: i64| clocked(&(60..=last).collect::<Vec<_>>(), 1, 40., value);
        let before = at(120).bars(0.09).unwrap();
        // Four seconds each: the bar of 120..123 is still open at 121 and at 123.
        for last in [121, 122, 123] {
            let after = at(last).bars(0.09).unwrap();
            let kept = after.bars.len() - 1;
            assert_eq!(peaks(&after)[..kept], peaks(&before)[..kept], "{last}");
            let (old, new) = (before.bars[kept - 1].age, after.bars[kept - 1].age);
            assert_eq!(old, new, "{last}: nothing moved yet");
        }
        // At 124 a bar begins, and every other is one further from the newest.
        let after = at(124).bars(0.09).unwrap();
        assert_eq!(after.bars.len(), before.bars.len() + 1);
        let done = before.bars.len() - 1;
        assert_eq!(peaks(&after)[..done], peaks(&before)[..done]);
        for (old, new) in before.bars.iter().zip(&after.bars) {
            assert_eq!(old.age + 1, new.age);
        }
    }

    #[test]
    fn a_stretch_that_was_not_measured_has_no_bar() {
        let series = clocked(&[10, 11, 20], 1, 11., |_| 5.0);
        let bars = series.bars(0.05).unwrap();
        assert_eq!(
            bars.bars.iter().map(|bar| bar.age).collect::<Vec<_>>(),
            [10, 9, 0]
        );
    }

    fn near(found: f32, expected: f64) {
        assert!((f64::from(found) - expected).abs() < 1e-6, "{found}");
    }

    #[test]
    fn a_bar_longer_than_a_point_is_of_a_round_length() {
        let slots: Vec<i64> = (0..6).collect();
        let series = clocked(&slots, 10, 3_600., |_| 1.0);
        // A bar of 40 s is one of 45, from multiples of that.
        let wide = series.bars(40. / 3_600.).unwrap();
        near(wide.spacing, 45. / 3_600.);
        assert_eq!(wide.bars.len(), 2);
        let long = clocked(&slots, 1, 1_000_000., |_| 1.0).bars(1.).unwrap();
        near(long.spacing, 1.);
    }

    #[test]
    fn a_bar_shorter_than_a_point_is_between_the_points_around_it() {
        // Points of ten seconds, whose middles are 5, 15, ... 55 s, as high as that.
        let slots: Vec<i64> = (0..6).collect();
        let series = clocked(&slots, 10, 3_600., |slot| (slot * 10) as f64);
        let bars = series.bars(0.0).unwrap();
        near(bars.spacing, 1. / 3_600.);
        assert_eq!(bars.bars.len(), 51);
        assert_eq!(bars.bars[0].age, 50);
        let peak = |at: usize| bars.bars[at].peak;
        // From the first point's middle on: 5.5 s is half a second past it.
        assert!((peak(0) - 0.5).abs() < 1e-9);
        assert!((peak(10) - 10.5).abs() < 1e-9);
        assert!((peak(49) - 49.5).abs() < 1e-9);
        assert_eq!((bars.bars[50].age, peak(50)), (0, 50.));
        assert!(bars
            .bars
            .windows(2)
            .all(|pair| pair[0].peak <= pair[1].peak));
        // Bars keep their height while a newer point arrives.
        let later = clocked(&(0..7).collect::<Vec<_>>(), 10, 3_600., |slot| {
            (slot * 10) as f64
        });
        let later = later.bars(0.0).unwrap();
        assert_eq!(peaks(&later)[..50], peaks(&bars)[..50]);
        assert_eq!(later.bars[0].age, 60);
    }

    #[test]
    fn nothing_is_drawn_between_points_that_are_far_apart() {
        let series = clocked(&[0, 1, 5], 10, 3_600., |_| 1.0);
        let ages: Vec<u32> = series
            .bars(0.0)
            .unwrap()
            .bars
            .iter()
            .map(|bar| bar.age)
            .collect();
        // The ten seconds from the first to the second point, and the newest.
        assert_eq!(ages, [50, 49, 48, 47, 46, 45, 44, 43, 42, 41, 0]);
    }

    #[test]
    fn bars_are_of_round_lengths_that_grow_slowly() {
        let slots: Vec<i64> = (0..3).collect();
        let series = clocked(&slots, 1, 3_600., |_| 1.0);
        let seconds = |wanted: f32| f64::from(series.bars(wanted).unwrap().spacing) * 3_600.;
        for (wanted, length) in [(0.5, 1.), (1.5, 2.), (7., 8.), (36., 36.), (37., 45.)] {
            assert!((seconds(wanted / 3_600.) - length).abs() < 0.01, "{wanted}");
        }
        for pair in BAR_LENGTHS.windows(2).skip(2) {
            assert!(pair[1] as f64 <= pair[0] as f64 * 4. / 3., "{pair:?}");
        }
    }

    #[test]
    fn the_newest_reading_is_never_above_the_peak_held() {
        let slots: Vec<i64> = (0..4).collect();
        let mut series = clocked(&slots, 1, 4., |slot| slot as f64);
        series.timing.as_mut().unwrap().latest = 99.;
        assert_eq!(series.bars(0.25).unwrap().latest, 3.0);
        series.timing.as_mut().unwrap().latest = 1.;
        assert_eq!(series.bars(0.25).unwrap().latest, 1.0);
    }

    #[test]
    fn without_a_clock_there_are_no_bars() {
        assert_eq!(Series::default().bars(0.1), None);
        let fixed = || Series::fixed([(0.5, 1.0), (1.0, 2.0)], 0.0, 4.0);
        assert_eq!(fixed().bars(0.1), None);
        let timing = |slots: Vec<i64>, covers| Timing {
            step: 1,
            slots,
            covers,
            until: 2.0,
            latest: 1.0,
        };
        assert_eq!(fixed().timed(timing(vec![1], 60.)).timing, None);
        assert_eq!(fixed().timed(timing(vec![1, 2], 0.)).timing, None);
        assert!(fixed().timed(timing(vec![1, 2], 60.)).timing.is_some());
        let empty = Series::default().timed(timing(vec![], 60.));
        assert_eq!(empty.bars(0.1), None);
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
