//! Area charts.

use gpui::{
    canvas, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size, App, Bounds,
    Canvas, Corners, Global, Hsla, PathBuilder, Pixels, Point, Window,
};
use syswatch_core::config::ChartStyle;
use syswatch_core::series::{curve_slope, Bar, Bars, Series};

const LINE: Pixels = px(1.5);
const HAIRLINE: Pixels = px(1.);
const LINE_DOT: Pixels = px(7.);

/// How charts are drawn across the app.
struct Style(ChartStyle);

impl Global for Style {}

/// Draw charts like this from now on.
pub fn set_style(style: ChartStyle, cx: &mut App) {
    cx.set_global(Style(style));
}

/// How charts are drawn. Lines, until it is set.
pub fn style(cx: &App) -> ChartStyle {
    cx.try_global::<Style>()
        .map_or(ChartStyle::Lines, |style| style.0)
}

/// Points to ask for in a series that a chart draws, where `lines` do for lines.
/// Bars need a point for each of the many they may have across a wide chart.
pub fn detail(lines: usize, cx: &App) -> usize {
    match style(cx) {
        ChartStyle::Lines => lines,
        _ => BAR_DETAIL,
    }
}

const BAR_DETAIL: usize = 600;
const COMPACT_BAR: u32 = 1;
/// Between adjacent bars in every chart.
const BAR_GAP: f32 = 1.;
/// The radius of the round end of a bar.
const ROUND: f32 = 1.;
const BAR_DOT: Pixels = px(3.);
/// How thick the peak held above the newest bar is.
const CAP: f32 = 2.;
/// What a mirrored chart's bars keep from its middle, and from it where it is small.
const SPLIT: (Pixels, Pixels) = (px(2.), px(1.));
const SMALL: Pixels = px(20.);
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
    /// Uses 1 px bars in either bar mode.
    compact: bool,
}

impl Trace {
    pub fn up(series: Series, color: Hsla) -> Self {
        let compact = series.timing.is_none();
        Self {
            series,
            color,
            growth: Growth::Up,
            compact,
        }
    }

    pub fn down(series: Series, color: Hsla) -> Self {
        Self {
            growth: Growth::Down,
            ..Self::up(series, color)
        }
    }

    /// Use the compact style even if this series has a clock.
    pub fn compact(self) -> Self {
        Self {
            compact: true,
            ..self
        }
    }

    /// Use the selected bar width for a full chart of a row's history.
    pub fn regular(self) -> Self {
        Self {
            compact: false,
            ..self
        }
    }

    /// Bar width in logical pixels.
    pub fn bar(&self, style: ChartStyle) -> Option<u32> {
        style
            .bar()
            .map(|width| if self.compact { COMPACT_BAR } else { width })
    }

    pub fn color(&self) -> Hsla {
        self.color
    }

    /// Its value at a place.
    pub fn value(&self, place: f32) -> Option<f64> {
        self.series.at(place)
    }

    /// How far down its part of a chart it is drawn at a place, as a share.
    fn height(&self, place: f32) -> Option<f32> {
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
pub fn chart(traces: impl AsRef<[Trace]> + 'static, grid: Option<Hsla>) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            paint_chart(traces.as_ref(), grid, bounds, None, window, cx);
        },
    )
    .size_full()
}

/// Draw the traces and return their intersections with the pointer guide.
pub(super) fn paint_chart(
    traces: &[Trace],
    grid: Option<Hsla>,
    bounds: Bounds<Pixels>,
    pointed: Option<(f32, Pixels)>,
    window: &mut Window,
    cx: &App,
) -> Vec<(Bounds<Pixels>, Hsla)> {
    let style = style(cx);
    let mirrored = traces.iter().any(|trace| trace.growth == Growth::Down);
    if let Some(color) = grid {
        paint_grid(bounds, color, window);
    }
    let mut dots = Vec::new();
    for trace in traces {
        let part = half(bounds, trace.growth, mirrored);
        let dot = match trace.bar(style) {
            Some(width) => {
                let part = if mirrored {
                    apart(part, trace.growth)
                } else {
                    part
                };
                trace.paint_bars(part, width, pointed.map(|(_, x)| x), window)
            }
            None => {
                trace.paint(part, window);
                pointed.and_then(|(share, _)| {
                    let height = trace.height(share)?;
                    let center = point(
                        bounds.left() + bounds.size.width * share,
                        trace_y(part, height),
                    );
                    Some(Bounds::centered_at(center, size(LINE_DOT, LINE_DOT)))
                })
            }
        };
        if let Some(dot) = dot {
            dots.push((dot, trace.color));
        }
    }
    dots
}

/// The part of a mirrored chart that a trace's bars keep to, clear of its middle.
fn apart(part: Bounds<Pixels>, growth: Growth) -> Bounds<Pixels> {
    let split = if part.size.height < SMALL {
        SPLIT.1
    } else {
        SPLIT.0
    };
    let mut part = part;
    part.size.height -= split;
    if growth == Growth::Down {
        part.origin.y += split;
    }
    part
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

/// Map a height from the top of a trace to the center of its stroke.
fn trace_y(bounds: Bounds<Pixels>, height: f32) -> Pixels {
    bounds.top() + LINE / 2. + (bounds.size.height - LINE).max(px(0.)) * height
}

/// The trace's points, oldest first, kept a line's width inside `bounds`.
fn points(series: &Series, growth: Growth, bounds: Bounds<Pixels>) -> Vec<Point<Pixels>> {
    let points = series.shares().zip(&series.places).map(|(share, place)| {
        let height = match growth {
            Growth::Up => 1. - share as f32,
            Growth::Down => share as f32,
        };
        point(
            bounds.left() + bounds.size.width * *place,
            trace_y(bounds, height),
        )
    });
    level(points)
}

/// How little a line moves without being seen to.
const STILL: Pixels = px(0.2);

/// The points without those in the middle of a level stretch, which draw nothing
/// of their own. Most lines are level most of the time.
fn level(points: impl Iterator<Item = Point<Pixels>>) -> Vec<Point<Pixels>> {
    let mut kept: Vec<Point<Pixels>> = Vec::with_capacity(points.size_hint().0);
    let mut points = points.peekable();
    while let Some(point) = points.next() {
        let same = |other: &Point<Pixels>| (other.y - point.y).abs() < STILL;
        let needless = kept.last().is_some_and(same) && points.peek().is_some_and(same);
        if !needless {
            kept.push(point);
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
fn curves(points: &[Point<Pixels>]) -> impl Iterator<Item = Curve> + '_ {
    let secants: Vec<f32> = points
        .windows(2)
        .map(|pair| (pair[1].y - pair[0].y) / (pair[1].x - pair[0].x))
        .collect();
    let slope = move |index: usize| -> f32 {
        let secant = |at| secants.get(at).copied().map(f64::from);
        curve_slope(index.checked_sub(1).and_then(secant), secant(index)) as f32
    };
    points.windows(2).enumerate().map(move |(index, pair)| {
        let (from, to) = (pair[0], pair[1]);
        let third = (to.x - from.x) / 3.;
        Curve {
            leaving: point(from.x + third, from.y + third * slope(index)),
            arriving: point(to.x - third, to.y - third * slope(index + 1)),
            to,
        }
    })
}

/// How strongly a part of a bar is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shade {
    /// A bar that is over, at the highest of what it stands for.
    Past,
    /// The newest bar, which is as high as the newest reading.
    Live,
    /// The way from the newest reading up to the highest it has been, which a
    /// cap marks the top of.
    Held,
    /// The highest that the newest bar's reading has been, held above it.
    Peak,
}

impl Shade {
    fn opacity(self) -> f32 {
        match self {
            Self::Held => 0.22,
            Self::Past => 0.6,
            Self::Live => 0.9,
            Self::Peak => 1.,
        }
    }
}

/// The parts of `bars` drawn in `bounds` that a bar `width` pixels wide keeps to,
/// the newest at the right edge and the others at a fixed device-pixel pitch. A
/// bar is at least a device pixel high, so that one nothing was read in still shows.
pub(super) fn blocks(
    bars: &Bars,
    ceiling: f64,
    growth: Growth,
    bounds: Bounds<Pixels>,
    width: f32,
    scale: f32,
) -> Vec<(Bounds<Pixels>, Shade)> {
    let (across, deep) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let tall = |value: f64| -> f32 {
        let share = match ceiling {
            ceiling if ceiling > 0. => (value / ceiling).clamp(0., 1.) as f32,
            _ => 0.,
        };
        ((share * deep * scale).round().max(1.) / scale).min(deep.max(0.))
    };
    let spacing = bars.spacing * across;
    // A rounded pitch can fit an extra slot belonging to an earlier time window.
    let oldest = (1.0_f32.next_up() / bars.spacing).floor();
    let width = (width * scale).round();
    let pitch = (spacing * scale).round().max(width + 1.);
    let left = (f32::from(bounds.left()) * scale).round();
    let newest = (f32::from(bounds.right()) * scale).round() - width;
    let block = |x: f32, from: f32, high: f32, shade| {
        let top = match growth {
            Growth::Up => bounds.bottom() - px(from + high),
            Growth::Down => bounds.top() + px(from),
        };
        (
            Bounds::new(point(px(x / scale), top), size(px(width / scale), px(high))),
            shade,
        )
    };
    let mut blocks = Vec::with_capacity(bars.bars.len() + 1);
    for bar in &bars.bars {
        let age = bar.age as f32;
        let x = newest - age * pitch;
        if x < left || age > oldest {
            continue;
        }
        if bar.age > 0 {
            blocks.push(block(x, 0., tall(bar.peak), Shade::Past));
            continue;
        }
        let peak = tall(bar.peak);
        blocks.push(block(x, 0., peak, Shade::Held));
        blocks.push(block(x, 0., tall(bars.latest), Shade::Live));
        let cap = CAP.min(peak);
        blocks.push(block(x, peak - cap, cap, Shade::Peak));
    }
    blocks
}

/// A dot at the tip of the solid bar under the guide. The translucent hold and peak
/// cap are separate indicators, and the space between bars has no tip.
fn bar_dot(parts: &[(Bounds<Pixels>, Shade)], growth: Growth, x: Pixels) -> Option<Bounds<Pixels>> {
    let (part, _) = parts.iter().find(|(part, shade)| {
        matches!(shade, Shade::Past | Shade::Live) && part.left() <= x && x < part.right()
    })?;
    let y = match growth {
        Growth::Up => part.top(),
        Growth::Down => part.bottom(),
    };
    Some(Bounds::centered_at(point(x, y), size(BAR_DOT, BAR_DOT)))
}

/// The corners of a part of a bar: round at the end it grows to, which is the top
/// of a trace that grows up and the bottom of one that grows down, and square at
/// its baseline. A radius is never more than the part has room for.
pub(super) fn rounding(growth: Growth, part: Bounds<Pixels>) -> Corners<Pixels> {
    let room = (f32::from(part.size.width) / 2.).min(f32::from(part.size.height));
    let radius = px(ROUND.min(room).max(0.));
    match growth {
        Growth::Up => Corners {
            top_left: radius,
            top_right: radius,
            ..Corners::default()
        },
        Growth::Down => Corners {
            bottom_left: radius,
            bottom_right: radius,
            ..Corners::default()
        },
    }
}

/// The fraction of the time axis between bars at the shared device-pixel pitch.
fn bar_spacing(across: f32, scale: f32, width: u32) -> f64 {
    let pitch = (width as f32 * scale).round() + (BAR_GAP * scale).round().max(1.);
    f64::from(pitch) / (f64::from(scale) * f64::from(across))
}

/// Keep the highest point in each bin and sample the existing curve where a
/// bin falls between points.
fn pixel_bars(series: &Series, spacing: f32) -> Option<Bars> {
    let age = |place: f32| ((1. - place) / spacing).round() as u32;
    let oldest = age(*series.places.first()?);
    let newest = age(*series.places.last()?);
    let last = *series.values.last()?;
    let latest = series.timing.as_ref().map_or(last, |timing| timing.latest);
    let mut samples = series.places.iter().zip(&series.values).peekable();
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
        if let Some(peak) = peak.or_else(|| series.at(1. - spacing * bin as f32)) {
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

impl Trace {
    fn fitted_bars(&self, across: f32, scale: f32, width: u32) -> Option<Bars> {
        let spacing = bar_spacing(across, scale, width).min(1.);
        if self.compact || self.series.timing.is_none() {
            pixel_bars(&self.series, spacing as f32)
        } else {
            self.series.bars(spacing)
        }
    }

    /// Bars of `width` pixels, each for as long as there is room for. The newest is
    /// the reading as it is now, with the highest it has been held above.
    fn paint_bars(
        &self,
        bounds: Bounds<Pixels>,
        width: u32,
        pointed: Option<Pixels>,
        window: &mut Window,
    ) -> Option<Bounds<Pixels>> {
        let across = f32::from(bounds.size.width);
        if across <= width as f32 {
            return None;
        }
        let scale = window.scale_factor();
        let bars = self.fitted_bars(across, scale, width)?;
        let parts = blocks(
            &bars,
            self.series.ceiling,
            self.growth,
            bounds,
            width as f32,
            scale,
        );
        let paint = |&(part, shade): &(Bounds<Pixels>, Shade), window: &mut Window| {
            let bar = fill(part, self.color.opacity(shade.opacity()));
            window.paint_quad(bar.corner_radii(rounding(self.growth, part)));
        };
        let (past, newest) =
            parts.split_at(parts.partition_point(|(_, shade)| *shade == Shade::Past));
        // Past bars do not overlap. The live reading and its cap do, so paint them in order.
        if !past.is_empty() {
            window.paint_layer(bounds, |window| {
                for part in past {
                    paint(part, window);
                }
            });
        }
        for part in newest {
            paint(part, window);
        }
        pointed.and_then(|x| bar_dot(&parts, self.growth, x))
    }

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

    fn bars_of(peaks: &[(u32, f64)], latest: f64) -> Bars {
        Bars {
            bars: peaks
                .iter()
                .map(|&(age, peak)| syswatch_core::series::Bar { age, peak })
                .collect(),
            spacing: 0.1,
            latest,
        }
    }

    /// Where blocks are, and how high, as numbers.
    fn seen(blocks: &[(Bounds<Pixels>, Shade)]) -> Vec<(f32, f32, f32, Shade)> {
        let seen = blocks.iter().map(|(part, shade)| {
            let (left, top) = (f32::from(part.origin.x), f32::from(part.origin.y));
            (left, top, f32::from(part.size.height), *shade)
        });
        seen.collect()
    }

    #[test]
    fn bars_stand_in_a_row_from_the_right_edge() {
        let bars = bars_of(&[(2, 2.), (1, 4.), (0, 8.)], 6.);
        let up = blocks(&bars, 8., Growth::Up, bounds(), 3., 1.);
        // Nine pixels from one bar to the next, the newest flush right.
        assert_eq!(
            seen(&up),
            [
                (79., 51.5, 10., Shade::Past),
                (88., 40.5, 21., Shade::Past),
                (97., 20., 41.5, Shade::Held),
                (97., 30.5, 31., Shade::Live),
                (97., 20., 2., Shade::Peak),
            ]
        );
        let down = blocks(&bars, 8., Growth::Down, bounds(), 3., 1.);
        let tops: Vec<_> = seen(&down).iter().map(|block| block.1).collect();
        assert_eq!(tops, [20., 20., 20., 20., 59.5]);
    }

    #[test]
    fn a_bar_is_a_device_pixel_high_and_stays_on_the_pixels() {
        let bars = bars_of(&[(1, 0.), (0, 0.)], 0.);
        let heights = |scale| -> Vec<f32> {
            let blocks = blocks(&bars, 8., Growth::Up, bounds(), 3., scale);
            seen(&blocks).iter().map(|block| block.2).collect()
        };
        assert_eq!(heights(1.), [1., 1., 1., 1.]);
        assert_eq!(heights(2.), [0.5, 0.5, 0.5, 0.5]);
        let flat = blocks(&bars, 0., Growth::Up, bounds(), 3., 1.);
        assert!(seen(&flat).iter().all(|block| block.2 == 1.));
        // 87 - 9.225 = 77.775 is 78 on the pixels of a 2x display.
        let moved = Bars {
            spacing: 0.1025,
            ..bars_of(&[(1, 4.), (0, 4.)], 4.)
        };
        let drawn = blocks(&moved, 8., Growth::Up, bounds(), 3., 2.);
        let lefts: Vec<f32> = seen(&drawn).iter().map(|block| block.0).collect();
        assert_eq!(lefts[0], 88.);
        assert!(
            lefts.iter().all(|left| (left * 2.).fract() == 0.),
            "{lefts:?}"
        );
    }

    #[test]
    fn fractional_chart_spacing_uses_an_even_device_pixel_pitch() {
        let bounds = Bounds::new(point(px(10.3), px(20.)), size(px(100.), px(40.)));
        let bars = Bars {
            spacing: 0.051,
            ..bars_of(&[(5, 4.), (4, 4.), (2, 4.), (1, 4.), (0, 4.)], 4.)
        };
        for (scale, pitch) in [(1., 5.), (1.25, 6.), (2., 10.)] {
            let drawn = blocks(&bars, 8., Growth::Up, bounds, 3., scale);
            let pixels = |x: Pixels| (f32::from(x) * scale).round();
            let right = pixels(bounds.right());
            let width = (3_f32 * scale).round();
            for ((part, _), age) in drawn.iter().zip([5., 4., 2., 1., 0., 0., 0.]) {
                assert_eq!(pixels(part.left()), right - width - age * pitch);
                assert_eq!(pixels(part.right()), right - age * pitch);
            }
            assert_eq!(drawn.len(), 7);
        }
    }

    fn oldest_bar_left(start: i64, seconds: i64, across: f32, width: f32) -> Pixels {
        let slots: Vec<_> = (start..=start + seconds).collect();
        let points = slots
            .iter()
            .map(|t| ((t - start) as f32 / seconds as f32, 7.));
        let series = Series::fixed(points, 7., 10.).timed(syswatch_core::series::Timing {
            step: 1,
            slots,
            covers: seconds as f64,
            until: (start + seconds) as f64,
            latest: 7.,
        });
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(across), px(40.)));
        let bars = Trace::up(series, gpui::red())
            .fitted_bars(across, 1., width as u32)
            .unwrap();
        blocks(&bars, 10., Growth::Up, bounds, width, 1.)[0]
            .0
            .left()
    }

    #[test]
    fn oldest_bar_stays_on_the_pixel_grid_as_history_grows() {
        for seconds in 66..=68 {
            for width in [3., 5.] {
                assert_eq!(oldest_bar_left(1, seconds, 240., width), px(1.));
            }
        }
    }

    #[test]
    fn a_partial_oldest_interval_does_not_blink_as_the_window_rolls() {
        for start in 0..4 {
            for (width, inset) in [(3., 3.), (5., 1.)] {
                assert_eq!(oldest_bar_left(start, 67, 246., width), px(inset));
            }
        }
    }

    #[test]
    fn a_three_pixel_dot_follows_the_guide_at_the_solid_bar_tip_only() {
        let bars = bars_of(&[(1, 4.), (0, 8.)], 2.);
        let dot = |x, y| {
            Some(Bounds::centered_at(
                point(px(x), px(y)),
                size(px(3.), px(3.)),
            ))
        };
        let up = blocks(&bars, 8., Growth::Up, bounds(), 3., 1.);
        assert_eq!(bar_dot(&up, Growth::Up, px(89.)), dot(89., 40.5));
        assert_eq!(bar_dot(&up, Growth::Up, px(92.)), None);
        assert_eq!(bar_dot(&up, Growth::Up, px(98.)), dot(98., 51.5));
        let down = blocks(&bars, 8., Growth::Down, bounds(), 3., 1.);
        assert_eq!(bar_dot(&down, Growth::Down, px(98.)), dot(98., 30.));
    }

    #[test]
    fn what_is_older_than_the_chart_is_not_drawn() {
        let bars = bars_of(&[(40, 8.), (9, 8.), (0, 8.)], 8.);
        let blocks = blocks(&bars, 8., Growth::Up, bounds(), 3., 1.);
        let lefts: Vec<f32> = seen(&blocks).iter().map(|block| block.0).collect();
        assert_eq!(lefts, [16., 97., 97., 97.]);
    }

    #[test]
    fn the_peak_is_held_above_the_newest_bar_alone() {
        let high = blocks(&bars_of(&[(0, 8.)], 2.), 8., Growth::Up, bounds(), 5., 1.);
        let parts = seen(&high);
        assert_eq!(parts.len(), 3);
        assert_eq!((parts[0].2, parts[0].3), (41.5, Shade::Held));
        assert_eq!((parts[1].2, parts[1].3), (10., Shade::Live));
        assert_eq!((parts[2].2, parts[2].3), (2., Shade::Peak));
        assert_eq!(f32::from(high[0].0.size.width), 5.);
        let older = blocks(&bars_of(&[(1, 8.)], 2.), 8., Growth::Up, bounds(), 3., 1.);
        assert!(seen(&older).iter().all(|block| block.3 == Shade::Past));
        assert!(Shade::Held.opacity() < Shade::Past.opacity());
        assert!(Shade::Past.opacity() < Shade::Live.opacity());
        assert!(Shade::Live.opacity() < Shade::Peak.opacity());
    }

    #[test]
    fn bars_are_round_at_the_end_they_grow_to() {
        let part = |width, height| Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
        let radii = |corners: Corners<Pixels>| {
            let all = [
                corners.top_left,
                corners.top_right,
                corners.bottom_right,
                corners.bottom_left,
            ];
            all.map(f32::from)
        };
        // Top and top for what grows up, bottom and bottom for what grows down.
        for width in [3., 5.] {
            let up = radii(rounding(Growth::Up, part(width, 30.)));
            assert_eq!(up, [1., 1., 0., 0.]);
            let down = radii(rounding(Growth::Down, part(width, 30.)));
            assert_eq!(down, [0., 0., 1., 1.]);
        }
        // Never more than half the width, or the height of a part.
        let narrow = radii(rounding(Growth::Up, part(1., 30.)));
        assert_eq!(narrow, [0.5, 0.5, 0., 0.]);
        let low = radii(rounding(Growth::Down, part(5., 0.5)));
        assert_eq!(low, [0., 0., 0.5, 0.5]);
        assert_eq!(radii(rounding(Growth::Up, part(5., 0.))), [0.; 4]);
    }

    #[test]
    fn mirrored_bars_keep_clear_of_the_middle() {
        let up = apart(half(bounds(), Growth::Up, true), Growth::Up);
        let down = apart(half(bounds(), Growth::Down, true), Growth::Down);
        assert_eq!(down.top() - up.bottom(), px(4.));
        assert_eq!(
            (up.top(), down.bottom()),
            (bounds().top(), bounds().bottom())
        );
        let small = Bounds::new(point(px(0.), px(0.)), size(px(90.), px(30.)));
        let up = apart(half(small, Growth::Up, true), Growth::Up);
        let down = apart(half(small, Growth::Down, true), Growth::Down);
        assert_eq!(down.top() - up.bottom(), px(2.));
    }

    fn timed(series: Series) -> Series {
        let timing = syswatch_core::series::Timing {
            step: 1,
            slots: vec![1; series.values.len()],
            covers: 60.,
            until: 1.5,
            latest: 1.,
        };
        series.timed(timing)
    }

    #[test]
    fn bar_modes_draw_compact_histories_at_one_pixel() {
        let clocked = timed(series(&[1.0, 2.0], 2));
        let trace = Trace::up(clocked.clone(), gpui::red());
        assert_eq!(trace.bar(ChartStyle::Bars3), Some(3));
        assert_eq!(trace.bar(ChartStyle::Bars5), Some(5));
        assert_eq!(trace.bar(ChartStyle::Lines), None);
        let compact = trace.compact();
        assert_eq!(compact.bar(ChartStyle::Bars3), Some(1));
        assert_eq!(compact.bar(ChartStyle::Bars5), Some(1));
        assert_eq!(compact.bar(ChartStyle::Lines), None);
        let plain = Trace::down(series(&[1.0, 2.0], 2), gpui::red());
        assert_eq!(plain.bar(ChartStyle::Bars3), Some(1));
        assert_eq!(plain.bar(ChartStyle::Bars5), Some(1));
        assert_eq!(plain.bar(ChartStyle::Lines), None);
    }

    #[test]
    fn compact_bars_preserve_peaks_and_show_the_latest_reading() {
        let points = [(0.4, 2.), (0.77, 5.), (0.83, 3.), (0.96, 8.), (1., 4.)];
        let series = Series::fixed(points, 0., 8.);
        let bars = pixel_bars(&series, 0.2).unwrap();
        assert_eq!(bars.spacing, 0.2);
        assert_eq!(bars.latest, 4.);
        let peaks: Vec<_> = bars.bars.iter().map(|bar| (bar.age, bar.peak)).collect();
        assert_eq!(
            peaks,
            [(3, 2.), (2, series.at(0.6).unwrap()), (1, 5.), (0, 8.)]
        );

        let bars = pixel_bars(&timed(series), 0.2).unwrap();
        assert_eq!(bars.latest, 1.);
        assert_eq!(bars.bars.last().unwrap().peak, 8.);
        assert!(pixel_bars(&Series::default(), 0.2).is_none());
    }

    #[test]
    fn timespan_and_chart_width_do_not_change_the_gap_between_bars() {
        let points = (0..=173).map(|t| (t as f32 / 173., 4.));
        let history = Series::fixed(points, 0., 8.);
        let clocked = history.clone().timed(syswatch_core::series::Timing {
            step: 1,
            slots: (0..=173).collect(),
            covers: 173.,
            until: 173.,
            latest: 4.,
        });
        for (series, across, width, scale) in [
            (history, 60., 3, 1.5),
            (clocked.clone(), 123., 3, 1.5),
            (clocked.clone(), 186., 5, 2.),
            (clocked, 123., 5, 1.),
        ] {
            let trace = Trace::up(series, gpui::red()).regular();
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(across), px(20.)));
            let bars = trace.fitted_bars(across, scale, width).unwrap();
            let parts = blocks(
                &bars,
                trace.series.ceiling,
                Growth::Up,
                bounds,
                width as f32,
                scale,
            );
            let solid: Vec<_> = parts
                .iter()
                .filter(|(_, shade)| matches!(shade, Shade::Live | Shade::Past))
                .map(|(bounds, _)| bounds)
                .collect();
            let expected = (width as f32 * scale).round();
            assert!(solid.len() > 2);
            for part in &solid {
                assert!((f32::from(part.size.width) * scale - expected).abs() < 0.001);
            }
            for neighbors in solid.windows(2) {
                let gap = f32::from(neighbors[1].left() - neighbors[0].right()) * scale;
                assert!((gap - scale.round()).abs() < 0.001);
            }
            let right = (across * scale).round();
            let drawn = f32::from(solid.last().unwrap().right()) * scale;
            assert!((drawn - right).abs() < 0.001);
        }
    }

    #[gpui::test]
    fn charts_are_lines_until_the_app_says_otherwise(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert_eq!(style(cx), ChartStyle::Lines);
            assert_eq!(detail(100, cx), 100);
            set_style(ChartStyle::Bars3, cx);
            assert_eq!(style(cx), ChartStyle::Bars3);
            assert_eq!(detail(100, cx), BAR_DETAIL);
            set_style(ChartStyle::Lines, cx);
            assert_eq!(detail(300, cx), 300);
        });
    }

    #[test]
    fn curves_pass_through_every_sample() {
        let points = at(&[10., 40., 5., 5., 80.]);
        let ends: Vec<_> = curves(&points).map(|curve| curve.to).collect();
        assert_eq!(ends, points[1..]);
        assert!(curves(&at(&[4.])).next().is_none());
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
        let curves: Vec<_> = curves(&points).collect();
        for pair in curves.windows(2) {
            let into = (pair[0].to - pair[0].arriving).y;
            let out = (pair[1].leaving - pair[0].to).y;
            assert!((into - out).abs() < px(0.01), "{into:?} {out:?}");
        }
    }
}
