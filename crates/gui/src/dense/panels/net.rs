use gpui::{div, prelude::*, Div, IntoElement};
use syswatch_core::dense::NetPanel;
use syswatch_core::format;
use syswatch_core::series::Series;

use super::Scene;
use crate::components::{dot_graph, plot, rule, AxisLabel, Growth, Place};
use crate::metrics::PanelId;
use crate::theme::Ramp;

/// Lines around the graphs: two readouts and the shared axis.
const FIXED_LINES: usize = 3;

/// The mirror: two directions of one flow around a shared axis and scale, so
/// asymmetry is visible as a shape.
pub fn net(data: &NetPanel, scene: &Scene) -> impl IntoElement {
    let lines = scene
        .layout
        .frame(PanelId::Net)
        .rows
        .saturating_sub(FIXED_LINES)
        .max(2);
    let down_lines = lines.div_ceil(2);
    let up_lines = lines - down_lines;
    let theme = &scene.theme;
    scene
        .panel(PanelId::Net)
        .subtitle(data.interface.clone())
        .footer(format!("{} up", data.interfaces_up))
        .child(headline("↓", "down", &data.down, &theme.inbound, scene))
        .child(half(
            &data.down,
            &theme.inbound,
            Growth::Up,
            down_lines,
            scene,
        ))
        .child(rule(
            Some(format::span(data.span).into()),
            [(Place::End, "now".into())],
            theme,
            &scene.metrics,
        ))
        .child(half(
            &data.up,
            &theme.outbound,
            Growth::Down,
            up_lines,
            scene,
        ))
        .child(headline("↑", "up", &data.up, &theme.outbound, scene))
}

fn headline(
    glyph: &'static str,
    name: &'static str,
    series: &Series,
    ramp: &Ramp,
    scene: &Scene,
) -> Div {
    scene
        .line()
        .child(scene.colored(glyph, ramp.mid()))
        .child(scene.value(format::rate(series.current), 8))
        .child(scene.muted(name).ml(scene.metrics.cell))
        .child(div().flex_1())
        .child(scene.muted(format!("peak {}", format::rate(series.peak))))
}

/// One direction. The ceiling label sits at the end away from the shared axis.
fn half(series: &Series, ramp: &Ramp, growth: Growth, lines: usize, scene: &Scene) -> Div {
    let (ceiling, zero) = match growth {
        Growth::Up => (0, lines - 1),
        Growth::Down => (lines - 1, 0),
    };
    let labels = [
        AxisLabel::new(ceiling, format::rate(series.ceiling)),
        AxisLabel::new(zero, "0"),
    ];
    plot(
        labels,
        lines,
        dot_graph(series.clone(), ramp.clone(), growth, lines, scene.metrics),
        &scene.theme,
        &scene.metrics,
    )
}
