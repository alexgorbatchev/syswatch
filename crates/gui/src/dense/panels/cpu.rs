use gpui::{prelude::*, Div, FontWeight, IntoElement};
use syswatch_core::dense::{CpuPanel, Throttle, Vitals};
use syswatch_core::format;
use syswatch_core::tone::Tone;

use super::Scene;
use crate::components::{dot_graph, meter, plot, rule, AxisLabel, Growth, Place};
use crate::metrics::PanelId;

/// Lines around the graph: headline, time axis and vitals.
const FIXED_LINES: usize = 3;
const THERMAL_SEGMENTS: usize = 14;

pub fn cpu(data: &CpuPanel, scene: &Scene) -> impl IntoElement {
    let metrics = &scene.metrics;
    let lines = scene
        .layout
        .frame(PanelId::Cpu)
        .rows
        .saturating_sub(FIXED_LINES)
        .max(1);
    let labels = [(0, "100%"), (lines / 2, "50%"), (lines - 1, "0")]
        .map(|(line, label)| AxisLabel::new(line, label));
    let graph = dot_graph(
        data.graph.clone(),
        scene.theme.inbound.clone(),
        Growth::Up,
        lines,
        *metrics,
    );
    let back = if scene.zoomed {
        ("esc", "back")
    } else {
        ("1-6", "zoom")
    };
    let pause = ("p", if scene.paused { "resume" } else { "pause" });
    scene
        .panel(PanelId::Cpu)
        .subtitle(data.subtitle.clone())
        .right(data.host.clone(), None)
        .hints([back, pause, ("?", "keys")])
        .footer(if scene.paused {
            "paused"
        } else {
            "axis 0-100% fixed"
        })
        .child(headline(data, scene))
        .child(plot(labels, lines, graph, &scene.theme, metrics))
        .child(rule(
            Some(format::span(data.span).into()),
            [
                (
                    Place::Middle,
                    format::span(data.span.map(|span| span / 2)).into(),
                ),
                (Place::End, "now".into()),
            ],
            &scene.theme,
            metrics,
        ))
        .child(vitals(&data.vitals, scene))
}

fn headline(data: &CpuPanel, scene: &Scene) -> Div {
    let metrics = &scene.metrics;
    let statistic = |label: &'static str, value: f64| {
        scene.muted(label).flex().ml(metrics.cells(3)).child(
            scene
                .muted(format!("{value:.1}"))
                .w(metrics.cells(7))
                .text_right(),
        )
    };
    scene
        .line()
        .child(scene.colored("▲", scene.theme.inbound.mid()))
        .child(scene.value(format!("{:.1}", data.usage), 7))
        .child(scene.muted("% cpu").ml(metrics.cell))
        .child(statistic("peak", data.graph.peak))
        .child(statistic("avg", data.graph.average))
        .child(gpui::div().flex_1())
        .child(scene.muted(format!(
            "load {:.2}  {:.2}  {:.2}",
            data.load[0], data.load[1], data.load[2]
        )))
}

fn vitals(vitals: &Vitals, scene: &Scene) -> Div {
    let metrics = &scene.metrics;
    let theme = &scene.theme;
    let row = scene
        .line()
        .gap(metrics.cells(2))
        .child(scene.muted("vitals"));
    let row = match vitals.temperature {
        Some(temperature) => row
            .child(
                scene
                    .toned(
                        format!("{:.0}°C", temperature.celsius),
                        if temperature.hot {
                            Tone::Critical
                        } else {
                            Tone::Primary
                        },
                    )
                    .font_weight(FontWeight::BOLD),
            )
            .child(scene.muted("thermal"))
            .child(meter(
                temperature.share,
                THERMAL_SEGMENTS,
                theme.load.clone(),
                theme.muted,
                *metrics,
            )),
        None => row.child(scene.muted("temp --")),
    };
    let labelled = |label: &'static str, value: Div| {
        gpui::div()
            .flex()
            .flex_none()
            .gap(metrics.cell)
            .child(scene.muted(label))
            .child(value)
    };
    row.when_some(vitals.fan_rpm, |row, rpm| {
        row.child(labelled(
            "fan",
            scene.toned(format!("{rpm}rpm"), Tone::Primary),
        ))
    })
    .when_some(vitals.power_w, |row, watts| {
        row.child(scene.toned(format!("{watts:.1}W"), Tone::Primary))
    })
    .child(labelled(
        "psi cpu",
        match vitals.cpu_pressure {
            Some(pct) => scene.toned(format!("{pct:.1}%"), Tone::pressure(pct)),
            None => scene.muted("--"),
        },
    ))
    .child(gpui::div().flex_1())
    .when_some(vitals.throttle, |row, throttle| {
        row.child(match throttle {
            Throttle::None => scene.muted("throttle none"),
            Throttle::Capped(limit) => scene.toned(
                format!("throttle ACTIVE · clocks capped {limit}%"),
                Tone::Critical,
            ),
        })
    })
}
