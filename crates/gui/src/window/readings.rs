//! What cards and pages both show.

use std::time::Duration;

use ely_core::theme::{ActiveTheme as _, Palette, TextSize};
use gpui::{div, prelude::*, px, relative, App, Div, FontWeight, Hsla, Pixels};
use syswatch_core::collect::MemPressureLevel;
use syswatch_core::format;
use syswatch_core::series::Series;
use syswatch_core::tone::Tone;

use super::cursor::Cursor;
use crate::components::{quiet, swatch, Trace};
use crate::layout::PANEL_PADDING;
use crate::theme::Hue;

/// The widest rate, so the one beside it holds still.
const DIRECTION: Pixels = px(112.);
/// A core at or above this utilisation stands out.
const BUSY: f32 = 80.0;
/// A core at or above this utilisation is near saturation.
const SATURATED: f32 = 95.0;
/// Grid lines stay behind the data.
pub(super) const GRID: f32 = 0.6;
/// Where memory and volumes turn amber, then red.
pub(super) const FULL_MEMORY: (f32, f32) = (0.8, 0.95);
pub(super) const FULL_VOLUME: (f32, f32) = (0.85, 0.95);

pub(super) fn percent(pct: f32) -> String {
    format!("{pct:.1}%")
}

pub(super) fn rate(bytes_per_second: f64) -> String {
    format!("{}/s", format::bytes(bytes_per_second.max(0.) as u64))
}

pub(super) fn degrees(celsius: f32) -> String {
    // Adding zero drops the sign a small negative rounds to.
    format!("{:.0}°C", celsius.round() + 0.)
}

/// The scale of a mirrored chart.
pub(super) fn each_way(ceiling: f64) -> String {
    format!("{} each way", rate(ceiling))
}

pub(super) fn core_color(usage: f32, colors: &Palette) -> Hsla {
    if usage >= SATURATED {
        colors.danger
    } else if usage >= BUSY {
        colors.warning
    } else {
        Hue::Cpu.color(colors)
    }
}

pub(super) fn level(level: MemPressureLevel) -> (&'static str, Tone) {
    match level {
        MemPressureLevel::Normal => ("Normal pressure", Tone::Good),
        MemPressureLevel::Warning => ("High pressure", Tone::Warn),
        MemPressureLevel::Critical => ("Critical pressure", Tone::Critical),
    }
}

/// What is written around a chart.
pub(super) struct Frame {
    /// Its name among the window's.
    pub name: &'static str,
    pub label: String,
    /// The top of the value axis.
    pub ceiling: String,
    /// The time the whole axis covers.
    pub span: Option<Duration>,
    /// How a value is written.
    pub value: fn(f64) -> String,
    /// Whether two values leave no room for the ceiling.
    pub tight: bool,
}

/// The share of an axis that a time at one end may take.
const END: f32 = 0.35;
/// The share of an axis that the time at its start takes at most.
const CLEAR: f32 = 0.25;

/// A chart and its axes, filling the space it is given.
pub(super) fn framed(traces: Vec<Trace>, frame: Frame, cursor: &Cursor, cx: &App) -> Div {
    let fg = cx.theme().colors.fg;
    let line = || div().flex().flex_none().justify_between();
    let reading = cursor.place().map(|place| {
        let several = traces.len() > 1;
        div()
            .flex()
            .min_w_0()
            .gap_3()
            .children(traces.iter().filter_map(|trace| {
                let value = quiet((frame.value)(trace.value(place)?), cx).text_color(fg);
                Some(match several {
                    true => div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(swatch(trace.color()))
                        .child(value),
                    false => value,
                })
            }))
    });
    let ceiling = match frame.tight && reading.is_some() && traces.len() > 1 {
        true => String::new(),
        false => frame.ceiling,
    };
    let (from, until) = cursor.ends(frame.span);
    let grid = cx.theme().colors.border.opacity(GRID);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_1()
        .child(
            line()
                .child(reading.unwrap_or_else(|| quiet(frame.label, cx)))
                .child(quiet(ceiling, cx)),
        )
        .child(
            // Out of the flow: a chart takes the height it is given, and a page's
            // is known only once its panels are laid out.
            div().relative().flex_1().min_h_0().child(
                cursor
                    .plot(frame.name, traces, Some(grid), cx)
                    .absolute()
                    .inset_0(),
            ),
        )
        .child(axis((from, until), cursor.recent(), cursor.time(), cx))
}

/// The ends of a time axis and a time on it, which takes the place of an end it
/// would be over.
fn axis(
    ends: (String, String),
    recent: Option<(f32, String)>,
    time: Option<(f32, String)>,
    cx: &App,
) -> Div {
    let (from, until) = ends;
    let place = time.as_ref().map(|(place, _)| *place);
    let end = |text: String, covered: bool| quiet(if covered { String::new() } else { text }, cx);
    div()
        .relative()
        .flex()
        .flex_none()
        .justify_between()
        .child(end(from, place.is_some_and(|place| place < END)))
        .child(end(until, place.is_some_and(|place| place > 1. - END)))
        // Where the axis is no longer even, once that is clear of its start.
        .children(
            recent
                .filter(|(recent, _)| {
                    let before = recent - END / 2.;
                    let covered = |place| place > before && place < recent + END;
                    *recent > CLEAR && !place.is_some_and(covered)
                })
                .map(|(recent, label)| {
                    div()
                        .absolute()
                        .inset_0()
                        .left(relative(recent))
                        .debug_selector(|| "axis-recent".into())
                        .child(quiet(label, cx))
                }),
        )
        .children(time.map(|(place, time)| {
            let before = |share: f32| {
                let mut space = div();
                space.style().flex_grow = Some(share);
                space
            };
            div()
                .absolute()
                .inset_0()
                // To be under its place also near the ends.
                .left(-PANEL_PADDING)
                .right(-PANEL_PADDING)
                .flex()
                .child(before(place))
                .child(quiet(time, cx).flex_none().text_color(cx.theme().colors.fg))
                .child(before(1. - place))
        }))
}

/// Two directions of one flow, keyed to their chart colours.
pub(super) fn duplex(directions: [(&'static str, &Series, Hsla); 2], cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_none()
        .gap_6()
        .children(directions.map(|(label, series, color)| {
            div()
                .flex()
                .flex_col()
                .min_w(DIRECTION)
                .whitespace_nowrap()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(swatch(color))
                        .child(quiet(label, cx)),
                )
                .child(
                    div()
                        .text_size(theme.text_size(TextSize::Lg))
                        .font_weight(FontWeight::BOLD)
                        .child(rate(series.current)),
                )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_read_as_sizes_per_second() {
        assert_eq!(rate(2048.0), "2.0 KB/s");
        assert_eq!(rate(-1.0), rate(0.0));
        assert_eq!(each_way(100.0), "100 B/s each way");
    }

    #[test]
    fn temperatures_never_read_minus_zero() {
        assert_eq!(degrees(-0.2), "0°C");
        assert_eq!(degrees(90.6), "91°C");
    }

    #[test]
    fn busy_cores_stand_out() {
        for colors in [Palette::light(false), Palette::dark(false)] {
            assert_eq!(core_color(79.9, &colors), Hue::Cpu.color(&colors));
            assert_eq!(core_color(80.0, &colors), colors.warning);
            assert_eq!(core_color(94.9, &colors), colors.warning);
            assert_eq!(core_color(95.0, &colors), colors.danger);
            assert_eq!(core_color(100.0, &colors), colors.danger);
        }
    }

    #[test]
    fn pressure_levels_carry_their_urgency() {
        assert_eq!(level(MemPressureLevel::Normal).1, Tone::Good);
        assert_eq!(level(MemPressureLevel::Warning).1, Tone::Warn);
        assert_eq!(level(MemPressureLevel::Critical).1, Tone::Critical);
    }
}
