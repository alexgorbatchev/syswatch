use gpui::{div, prelude::*, Div, IntoElement};
use syswatch_core::dense::{DiskPanel, Volume};
use syswatch_core::format;
use syswatch_core::series::Series;

use super::Scene;
use crate::components::{dot_graph, meter, readout, rule, Growth};
use crate::metrics::{Frame, PanelId};
use crate::theme::Ramp;

/// Cells before the sparkline: direction, name and current rate.
const LEAD_CELLS: usize = 21;
/// Cells after it for the peak.
const PEAK_CELLS: usize = 11;
const MIN_MOUNT_CELLS: usize = 10;
const MAX_MOUNT_CELLS: usize = 32;
/// The widest capacity readout: `1023.9 GB / 1023.9 GB  100%`.
const CAPACITY_CELLS: usize = 27;
const MAX_SEGMENTS: usize = 20;
/// Two directions and the rule under them.
const FIXED_LINES: usize = 3;

/// Graph columns each direction gets.
pub fn columns(frame: Frame) -> usize {
    frame.columns.saturating_sub(LEAD_CELLS + PEAK_CELLS)
}

/// Cells for a volume's mount point, from what a full meter leaves.
fn mount_cells(frame: Frame) -> usize {
    frame
        .columns
        .saturating_sub(MAX_SEGMENTS + 2 + CAPACITY_CELLS)
        .clamp(MIN_MOUNT_CELLS, MAX_MOUNT_CELLS)
}

/// Meter segments beside a volume's capacity. The readout keeps its width: a
/// meter that ran under it would hide the number it stands for.
fn segments(frame: Frame) -> usize {
    frame
        .columns
        .saturating_sub(mount_cells(frame) + 2 + CAPACITY_CELLS)
        .min(MAX_SEGMENTS)
}

pub fn disk(data: &DiskPanel, scene: &Scene) -> impl IntoElement {
    let frame = scene.layout.frame(PanelId::Disk);
    let shown = frame.rows.saturating_sub(FIXED_LINES);
    let theme = &scene.theme;
    scene
        .panel(PanelId::Disk)
        .subtitle(data.device.clone())
        .footer(if shown < data.volumes.len() {
            format!("{shown} of {} vols", data.volumes.len())
        } else {
            format!("{} vols", data.volumes.len())
        })
        .child(direction(
            "r",
            "read",
            &data.read,
            &theme.inbound,
            frame,
            scene,
        ))
        .child(direction(
            "w",
            "write",
            &data.write,
            &theme.outbound,
            frame,
            scene,
        ))
        .child(rule(None, [], theme, &scene.metrics))
        .children(
            data.volumes
                .iter()
                .take(shown)
                .map(|data| volume(data, frame, scene)),
        )
}

fn direction(
    glyph: &'static str,
    name: &'static str,
    series: &Series,
    ramp: &Ramp,
    frame: Frame,
    scene: &Scene,
) -> Div {
    let metrics = &scene.metrics;
    let graph = dot_graph(series.clone(), ramp.clone(), Growth::Up, 1, *metrics);
    scene
        .line()
        .child(scene.colored(glyph, ramp.mid()).w(metrics.cells(2)))
        .child(scene.muted(name).w(metrics.cells(6)))
        .child(scene.value(format::rate(series.current), 11))
        .child(
            div()
                .ml(metrics.cells(LEAD_CELLS - 19))
                .w(metrics.cells(columns(frame)))
                .child(graph),
        )
        .child(div().flex_1())
        .child(scene.muted(format!("pk {}", format::rate(series.peak))))
}

fn volume(data: &Volume, frame: Frame, scene: &Scene) -> Div {
    let theme = &scene.theme;
    scene
        .line()
        .child(
            scene
                .colored(
                    format::path_tail(&data.mount, mount_cells(frame)),
                    theme.secondary,
                )
                .w(scene.metrics.cells(mount_cells(frame) + 1)),
        )
        .child(meter(
            data.usage / 100.0,
            segments(frame),
            theme.load.clone(),
            theme.muted,
            scene.metrics,
        ))
        .child(div().flex_1())
        .child(readout(
            format!(
                "{} / {}  {:.0}%",
                format::bytes(data.used),
                format::bytes(data.total),
                data.usage
            ),
            CAPACITY_CELLS,
            theme.muted,
            &scene.metrics,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};

    #[test]
    fn a_volume_row_never_outgrows_its_panel() {
        for columns in [20, 47, 60, 80, 200] {
            let frame = Frame {
                size: size(px(0.), px(0.)),
                columns,
                rows: 6,
            };
            let used = mount_cells(frame) + 2 + segments(frame) + CAPACITY_CELLS;
            assert!(used <= columns.max(MIN_MOUNT_CELLS + 2 + CAPACITY_CELLS));
            assert!(segments(frame) <= MAX_SEGMENTS);
        }
        assert_eq!(format::bytes(1 << 50).len(), "1.0 PB".len());
        let widest = "1023.9 GB / 1023.9 GB  100%";
        assert_eq!(widest.len(), CAPACITY_CELLS);
    }
}
