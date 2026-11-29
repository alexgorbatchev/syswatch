//! What cards and pages both show.

use std::time::Duration;

use ely_core::theme::{ActiveTheme as _, Palette, TextSize};
use gpui::{div, prelude::*, px, App, Div, FontWeight, Hsla, Pixels};
use syswatch_core::collect::MemPressureLevel;
use syswatch_core::format;
use syswatch_core::series::Series;
use syswatch_core::tone::Tone;

use crate::components::{chart, quiet, swatch, Trace};
use crate::theme::Hue;

/// The widest rate, so the one beside it holds still.
const DIRECTION: Pixels = px(112.);
/// A core at or above this utilisation stands out.
const BUSY: f32 = 80.0;
/// Grid lines stay behind the data.
const GRID: f32 = 0.6;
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
    if usage >= BUSY {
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
    pub label: String,
    /// The top of the value axis.
    pub ceiling: String,
    /// The time the whole axis covers.
    pub span: Option<Duration>,
}

/// A chart and its axes, filling the space it is given.
pub(super) fn framed(
    traces: impl IntoIterator<Item = Trace>,
    samples: usize,
    frame: Frame,
    cx: &App,
) -> Div {
    let ends = |start: String, end: String| {
        div()
            .flex()
            .flex_none()
            .justify_between()
            .child(quiet(start, cx))
            .child(quiet(end, cx))
    };
    let started = match format::span(frame.span).as_str() {
        "--" => String::new(),
        span => format!("{span} ago"),
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_1()
        .child(ends(frame.label, frame.ceiling))
        .child(
            // Out of the flow: a chart takes the height it is given, and a page's
            // is known only once its panels are laid out.
            div().relative().flex_1().min_h_0().child(
                chart(
                    traces,
                    samples,
                    Some(cx.theme().colors.border.opacity(GRID)),
                )
                .absolute()
                .inset_0(),
            ),
        )
        .child(ends(started, "now".into()))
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
        }
    }

    #[test]
    fn pressure_levels_carry_their_urgency() {
        assert_eq!(level(MemPressureLevel::Normal).1, Tone::Good);
        assert_eq!(level(MemPressureLevel::Warning).1, Tone::Warn);
        assert_eq!(level(MemPressureLevel::Critical).1, Tone::Critical);
    }
}
