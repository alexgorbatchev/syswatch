use gpui::{div, prelude::*, Div, IntoElement};
use syswatch_core::collect::MemPressureLevel;
use syswatch_core::dense::{MemPanel, Meter, MeterKind};
use syswatch_core::format;
use syswatch_core::tone::Tone;

use super::Scene;
use crate::components::{dot_graph, meter, plot, rule, AxisLabel, Growth, Place};
use crate::metrics::PanelId;

/// Lines around the graph: three meters, a rule and pressure.
const FIXED_LINES: usize = 5;
const MAX_SEGMENTS: usize = 36;

pub fn mem(data: &MemPanel, scene: &Scene) -> impl IntoElement {
    let frame = scene.layout.frame(PanelId::Mem);
    let lines = frame.rows.saturating_sub(FIXED_LINES).max(1);
    let segments = (frame.columns / 2).min(MAX_SEGMENTS);
    let graph = dot_graph(
        data.resident.clone(),
        scene.theme.outbound.clone(),
        Growth::Up,
        lines,
        scene.metrics,
    );
    let labels = [
        AxisLabel::new(0, format::bytes_axis(data.total)),
        AxisLabel::new(lines - 1, "0"),
    ];
    let level = data.level.map(|level| match level {
        MemPressureLevel::Normal => ("● OK", Tone::Good),
        MemPressureLevel::Warning => ("● PRESSURE", Tone::Warn),
        MemPressureLevel::Critical => ("● CRITICAL", Tone::Critical),
    });
    let mut panel = scene
        .panel(PanelId::Mem)
        .subtitle(format::bytes(data.total))
        .footer(data.footer.clone());
    if let Some((label, tone)) = level {
        panel = panel.right(label, Some(scene.theme.tone(tone)));
    }
    panel
        .children(data.meters.iter().map(|data| row(data, segments, scene)))
        .child(rule(
            None,
            [
                (Place::Start, "resident".into()),
                (
                    Place::End,
                    format!("{} avg", format::bytes(data.resident.average as u64)).into(),
                ),
            ],
            &scene.theme,
            &scene.metrics,
        ))
        .child(plot(labels, lines, graph, &scene.theme, &scene.metrics))
        .child(pressure(data, scene))
}

fn row(data: &Meter, segments: usize, scene: &Scene) -> Div {
    let theme = &scene.theme;
    let ramp = match data.kind {
        MeterKind::Load => &theme.load,
        MeterKind::Headroom => &theme.outbound,
    };
    scene
        .line()
        .child(scene.muted(data.label.clone()).w(scene.metrics.cells(7)))
        .child(meter(
            data.share,
            segments,
            ramp.clone(),
            theme.muted,
            scene.metrics,
        ))
        .child(
            scene
                .toned(format::bytes(data.bytes), Tone::Primary)
                .ml(scene.metrics.cell),
        )
        .child(div().flex_1())
        .child(scene.muted(format!("{:.0}%", data.share * 100.0)))
}

fn pressure(data: &MemPanel, scene: &Scene) -> Div {
    let row = scene
        .line()
        .gap(scene.metrics.cell)
        .child(scene.muted("psi stall"));
    let Some(pressure) = &data.pressure else {
        return row.child(scene.muted("cpu --  mem --  io --"));
    };
    let readings = [
        ("cpu", pressure.cpu_some),
        ("mem", pressure.mem_some),
        ("io", pressure.io_some),
    ];
    row.children(readings.into_iter().map(|(label, pct)| {
        div()
            .flex()
            .flex_none()
            .gap(scene.metrics.cell)
            .mr(scene.metrics.cell)
            .child(scene.colored(label, scene.theme.border))
            .child(scene.toned(format!("{pct:.1}%"), Tone::pressure(pct)))
    }))
}
