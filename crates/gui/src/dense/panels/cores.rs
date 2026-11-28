use gpui::{div, prelude::*, Div, IntoElement};
use syswatch_core::dense::{Core, CoresPanel};
use syswatch_core::format;
use syswatch_core::tone::Tone;

use super::Scene;
use crate::components::{dot_graph, readout, Growth};
use crate::metrics::{Frame, PanelId};

/// The label, utilisation and spacing before a core's graph.
const FIXED_CELLS: usize = 13;
/// Blank cells between side-by-side columns of cores.
const GAP_CELLS: usize = 2;
const MIN_BLOCK_CELLS: usize = 38;
const MAX_BLOCKS: usize = 4;
/// A core at or above this utilisation stands out.
const BUSY: f32 = 80.0;

fn blocks(frame: Frame) -> usize {
    (frame.columns / MIN_BLOCK_CELLS).clamp(1, MAX_BLOCKS)
}

/// Graph columns each core gets.
pub fn columns(frame: Frame) -> usize {
    (frame.columns / blocks(frame)).saturating_sub(FIXED_CELLS + GAP_CELLS)
}

pub fn cores(data: &CoresPanel, scene: &Scene) -> impl IntoElement {
    let frame = scene.layout.frame(PanelId::Cores);
    let blocks = blocks(frame);
    let rows = frame.rows.saturating_sub(1);
    let shown = data.cores.len().min(rows * blocks);
    let footer = if shown < data.cores.len() {
        format!("{shown} of {} · order topology", data.cores.len())
    } else {
        "order topology".into()
    };
    let graph_columns = columns(frame);
    scene
        .panel(PanelId::Cores)
        .subtitle(data.cores.len().to_string())
        .right(format!("aggregate {:.1}%", data.usage), None)
        .footer(footer)
        .child(
            scene.line().children(
                (0..blocks).map(|_| header(format::span(data.span), graph_columns, scene)),
            ),
        )
        .children(data.cores[..shown].chunks(blocks).map(|chunk| {
            scene
                .line()
                .children(chunk.iter().map(|core| row(core, graph_columns, scene)))
        }))
}

fn block(graph_columns: usize, scene: &Scene) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .w(scene.metrics.cells(FIXED_CELLS + graph_columns + GAP_CELLS))
}

fn header(span: String, graph_columns: usize, scene: &Scene) -> Div {
    let color = scene.theme.border;
    block(graph_columns, scene)
        .child(scene.colored("CORE", color).w(scene.metrics.cells(4)))
        .child(readout("UTIL", 6, color, &scene.metrics))
        .child(
            scene
                .colored(span, color)
                .ml(scene.metrics.cells(FIXED_CELLS - 10)),
        )
}

fn row(core: &Core, graph_columns: usize, scene: &Scene) -> Div {
    let tone = if core.usage >= BUSY {
        Tone::Warn
    } else {
        Tone::Primary
    };
    let graph = dot_graph(
        core.graph.clone(),
        scene.theme.inbound.clone(),
        Growth::Up,
        1,
        scene.metrics,
    );
    block(graph_columns, scene)
        .child(
            scene
                .colored(format!("C{}", core.index), scene.theme.secondary)
                .w(scene.metrics.cells(4)),
        )
        .child(readout(
            format!("{:.0}%", core.usage),
            6,
            scene.theme.tone(tone),
            &scene.metrics,
        ))
        .child(
            div()
                .ml(scene.metrics.cells(FIXED_CELLS - 10))
                .w(scene.metrics.cells(graph_columns))
                .child(graph),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};

    fn frame(columns: usize) -> Frame {
        Frame {
            size: size(px(0.), px(0.)),
            columns,
            rows: 6,
        }
    }

    #[test]
    fn blocks_follow_the_width_and_never_overflow_it() {
        assert_eq!(blocks(frame(20)), 1);
        assert_eq!(blocks(frame(80)), 2);
        assert_eq!(blocks(frame(900)), MAX_BLOCKS);
        for width in [20, 40, 77, 80, 130, 400] {
            let used = blocks(frame(width)) * (FIXED_CELLS + columns(frame(width)) + GAP_CELLS);
            assert!(used <= width, "{width}: {used}");
        }
    }
}
