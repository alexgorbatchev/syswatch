//! Area charts.

use gpui::{
    canvas, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size, Bounds, Canvas,
    Hsla, PathBuilder, Pixels, Point, Window,
};
use syswatch_core::series::Series;

const LINE: Pixels = px(1.5);
const HAIRLINE: Pixels = px(1.);
/// The area's opacity at its line and at its baseline.
const AREA: (f32, f32) = (0.32, 0.04);
/// Grid lines, as shares of the height. The middle is a mirrored chart's baseline.
const GRID: [f32; 3] = [0., 0.5, 1.];

/// Which way a trace grows from its baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Growth {
    Up,
    Down,
}

/// One series of a chart.
#[derive(Debug, Clone)]
pub struct Trace {
    series: Series,
    color: Hsla,
    growth: Growth,
}

impl Trace {
    pub fn up(series: Series, color: Hsla) -> Self {
        Self {
            series,
            color,
            growth: Growth::Up,
        }
    }

    pub fn down(series: Series, color: Hsla) -> Self {
        Self {
            growth: Growth::Down,
            ..Self::up(series, color)
        }
    }

    pub fn color(&self) -> Hsla {
        self.color
    }

    pub fn growth(&self) -> Growth {
        self.growth
    }

    /// Its value at a place.
    pub fn value(&self, place: f32) -> Option<f64> {
        self.series.at(place)
    }

    /// How far down its part of a chart it is drawn at a place, as a share.
    pub fn height(&self, place: f32) -> Option<f32> {
        let value = self.series.at(place)?;
        let share = match self.series.ceiling {
            ceiling if ceiling > 0. => (value / ceiling).clamp(0., 1.) as f32,
            _ => 0.,
        };
        Some(match self.growth {
            Growth::Up => 1. - share,
            Growth::Down => share,
        })
    }
}

/// `traces` over one axis. The newest sample is at the right edge; a short
/// history leaves the left side empty. Grid lines need a colour.
pub fn chart(traces: impl IntoIterator<Item = Trace>, grid: Option<Hsla>) -> Canvas<()> {
    let traces: Vec<Trace> = traces.into_iter().collect();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let mirrored = traces.iter().any(|trace| trace.growth == Growth::Down);
            if let Some(color) = grid {
                paint_grid(bounds, color, window);
            }
            for trace in &traces {
                trace.paint(half(bounds, trace.growth, mirrored), window);
            }
        },
    )
    .size_full()
}

/// Where a trace is drawn: the whole chart, or its half of a mirrored one.
fn half(bounds: Bounds<Pixels>, growth: Growth, mirrored: bool) -> Bounds<Pixels> {
    if !mirrored {
        return bounds;
    }
    let height = bounds.size.height / 2.;
    let top = match growth {
        Growth::Up => bounds.top(),
        Growth::Down => bounds.top() + height,
    };
    Bounds::new(point(bounds.left(), top), size(bounds.size.width, height))
}

/// The trace's points, oldest first, kept a line's width inside `bounds`.
fn points(series: &Series, growth: Growth, bounds: Bounds<Pixels>) -> Vec<Point<Pixels>> {
    let reach = (bounds.size.height - LINE).max(px(0.));
    let points = series
        .shares()
        .zip(&series.places)
        .map(|(share, place)| {
            let rise = LINE / 2. + reach * share as f32;
            let y = match growth {
                Growth::Up => bounds.bottom() - rise,
                Growth::Down => bounds.top() + rise,
            };
            point(bounds.left() + bounds.size.width * *place, y)
        })
        .collect::<Vec<_>>();
    level(points)
}

/// How little a line moves without being seen to.
const STILL: Pixels = px(0.2);

/// The points without those in the middle of a level stretch, which draw nothing
/// of their own. Most lines are level most of the time.
fn level(points: Vec<Point<Pixels>>) -> Vec<Point<Pixels>> {
    let mut kept: Vec<Point<Pixels>> = Vec::with_capacity(points.len());
    for (at, point) in points.iter().enumerate() {
        let same = |other: &Point<Pixels>| (other.y - point.y).abs() < STILL;
        let needless = kept.last().is_some_and(same) && points.get(at + 1).is_some_and(same);
        if !needless {
            kept.push(*point);
        }
    }
    kept
}

/// A cubic from the point before it.
#[derive(Debug, Clone, Copy)]
struct Curve {
    leaving: Point<Pixels>,
    arriving: Point<Pixels>,
    to: Point<Pixels>,
}

/// Curves through `points`, smooth where they meet. They are monotone between
/// samples, so a curve never dips below zero or rises past a peak nobody measured.
/// Slopes are the Fritsch-Carlson harmonic means.
fn curves(points: &[Point<Pixels>]) -> Vec<Curve> {
    let secants: Vec<f32> = points
        .windows(2)
        .map(|pair| (pair[1].y - pair[0].y) / (pair[1].x - pair[0].x))
        .collect();
    let slope = |index: usize| -> f32 {
        let before = index.checked_sub(1).and_then(|at| secants.get(at));
        match (before, secants.get(index)) {
            // A turn is level: anything else would overshoot it.
            (Some(before), Some(after)) if before * after <= 0. => 0.,
            (Some(before), Some(after)) => 2. * before * after / (before + after),
            (Some(only), None) | (None, Some(only)) => *only,
            (None, None) => 0.,
        }
    };
    points
        .windows(2)
        .enumerate()
        .map(|(index, pair)| {
            let (from, to) = (pair[0], pair[1]);
            let third = (to.x - from.x) / 3.;
            Curve {
                leaving: point(from.x + third, from.y + third * slope(index)),
                arriving: point(to.x - third, to.y - third * slope(index + 1)),
                to,
            }
        })
        .collect()
}

impl Trace {
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let points = points(&self.series, self.growth, bounds);
        let [first, .., last] = points[..] else {
            return;
        };
        let (baseline, angle) = match self.growth {
            Growth::Up => (bounds.bottom(), 180.),
            Growth::Down => (bounds.top(), 0.),
        };
        let mut area = PathBuilder::fill();
        let mut line = PathBuilder::stroke(LINE);
        area.move_to(point(first.x, baseline));
        line.move_to(first);
        area.line_to(first);
        for curve in curves(&points) {
            area.cubic_bezier_to(curve.to, curve.leaving, curve.arriving);
            line.cubic_bezier_to(curve.to, curve.leaving, curve.arriving);
        }
        area.line_to(point(last.x, baseline));
        area.close();
        let (strong, faint) = AREA;
        if let Ok(area) = area.build() {
            let gradient = linear_gradient(
                angle,
                linear_color_stop(self.color.opacity(strong), 0.),
                linear_color_stop(self.color.opacity(faint), 1.),
            );
            window.paint_path(area, gradient);
        }
        if let Ok(line) = line.build() {
            window.paint_path(line, self.color);
        }
    }
}

fn paint_grid(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let scale = window.scale_factor();
    for share in GRID {
        let y = bounds.top() + (bounds.size.height - HAIRLINE) * share;
        // A line between device pixels can vanish.
        let y = (y * scale).floor() / scale;
        window.paint_quad(fill(
            Bounds::new(point(bounds.left(), y), size(bounds.size.width, HAIRLINE)),
            color,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Bounds<Pixels> {
        Bounds::new(point(px(10.), px(20.)), size(px(90.), px(41.5)))
    }

    /// Values evenly up to the end of an axis with room for `columns` of them.
    fn series(values: &[f64], columns: usize) -> Series {
        let last = (columns.max(2) - 1) as f32;
        let place = |at: usize| 1. - (values.len() - 1 - at) as f32 / last;
        let points = values.iter().enumerate();
        Series::fixed(points.map(|(at, value)| (place(at), *value)), 0.0, 8.0)
    }

    #[test]
    fn a_place_on_a_chart_is_at_its_value() {
        let values = [2.0, 8.0];
        let up = Trace::up(series(&values, 2), gpui::red());
        assert_eq!((up.height(0.), up.height(1.)), (Some(0.75), Some(0.)));
        let down = Trace::down(series(&values, 2), gpui::red());
        assert_eq!(down.height(0.), Some(0.25));
        assert_eq!(Trace::up(series(&[], 2), gpui::red()).height(1.), None);
        let flat = Trace::up(Series::fixed([(1.0, 1.0)], 0.0, 0.0), gpui::red());
        assert_eq!(flat.height(1.), Some(1.));
    }

    #[test]
    fn the_newest_sample_is_at_the_right_edge() {
        let short = points(&series(&[8.0, 4.0], 10), Growth::Up, bounds());
        assert_eq!(short[1].x, px(100.));
        assert_eq!(short[0].x, px(90.));
        let full = points(&series(&[8.0, 1.0, 2.0], 3), Growth::Up, bounds());
        assert_eq!(full.len(), 3);
        assert_eq!(full[0].x, px(10.));
        assert!(points(&series(&[], 10), Growth::Up, bounds()).is_empty());
    }

    #[test]
    fn level_stretches_keep_only_their_ends() {
        let xs = |values: &[f64]| -> Vec<_> {
            let drawn = points(&series(values, 7), Growth::Up, bounds());
            drawn.iter().map(|at| at.x).collect()
        };
        let all = [10., 25., 40., 55., 70., 85., 100.].map(px);
        assert_eq!(xs(&[1.; 7]), [all[0], all[6]]);
        let step = xs(&[1., 1., 1., 5., 5., 5., 5.]);
        assert_eq!(step, [all[0], all[2], all[3], all[6]]);
        // A slow climb is not level, however little each of its steps is.
        let climb = xs(&[1., 1.03, 1.06, 1.09, 1.12, 1.15, 1.18]);
        assert!(climb.len() > 2, "{climb:?}");
    }

    #[test]
    fn height_follows_the_value_from_its_baseline() {
        let up = points(&series(&[0.0, 4.0, 8.0], 3), Growth::Up, bounds());
        let heights: Vec<_> = up.iter().map(|at| bounds().bottom() - at.y).collect();
        assert_eq!(heights, [px(0.75), px(20.75), px(40.75)]);
        let down = points(&series(&[0.0, 99.0], 2), Growth::Down, bounds());
        let depths: Vec<_> = down.iter().map(|at| at.y - bounds().top()).collect();
        assert_eq!(depths, [px(0.75), px(40.75)]);
    }

    #[test]
    fn mirrored_traces_share_the_chart_around_its_middle() {
        assert_eq!(half(bounds(), Growth::Up, false), bounds());
        let up = half(bounds(), Growth::Up, true);
        let down = half(bounds(), Growth::Down, true);
        assert_eq!(up.bottom(), down.top());
        assert_eq!(
            (up.top(), down.bottom()),
            (bounds().top(), bounds().bottom())
        );
    }

    fn at(heights: &[f32]) -> Vec<Point<Pixels>> {
        let spaced = heights.iter().enumerate();
        spaced
            .map(|(index, &y)| point(px(index as f32 * 9.), px(y)))
            .collect()
    }

    #[test]
    fn curves_pass_through_every_sample() {
        let points = at(&[10., 40., 5., 5., 80.]);
        let curves = curves(&points);
        let ends: Vec<_> = curves.iter().map(|curve| curve.to).collect();
        assert_eq!(ends, points[1..]);
        assert!(super::curves(&at(&[4.])).is_empty());
    }

    #[test]
    fn curves_never_overshoot_their_samples() {
        for heights in [
            &[0., 0., 100., 0., 0.][..],
            &[0., 1., 2., 90., 91., 91., 3.],
            &[50., 20., 20., 70.],
        ] {
            let points = at(heights);
            for (from, curve) in points.iter().zip(curves(&points)) {
                let (low, high) = (from.y.min(curve.to.y), from.y.max(curve.to.y));
                for control in [curve.leaving, curve.arriving] {
                    assert!(
                        control.y >= low - px(0.01) && control.y <= high + px(0.01),
                        "{heights:?}: {control:?} outside {low:?}..{high:?}"
                    );
                    assert!(control.x > from.x && control.x < curve.to.x);
                }
            }
        }
    }

    #[test]
    fn curves_meet_without_corners() {
        let points = at(&[10., 40., 60., 75., 20.]);
        let curves = curves(&points);
        for pair in curves.windows(2) {
            let into = (pair[0].to - pair[0].arriving).y;
            let out = (pair[1].leaving - pair[0].to).y;
            assert!((into - out).abs() < px(0.01), "{into:?} {out:?}");
        }
    }
}
