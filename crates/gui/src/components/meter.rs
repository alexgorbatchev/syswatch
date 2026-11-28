//! Bounded horizontal meters.

use gpui::{canvas, fill, point, prelude::*, px, size, Bounds, Canvas, Hsla, Pixels};

use crate::metrics::Metrics;
use crate::theme::Ramp;

const GAP: Pixels = px(1.);
const EMPTY: Pixels = px(2.);

/// Filled segments of a meter.
fn filled(share: f32, segments: usize) -> usize {
    (share.clamp(0.0, 1.0) * segments as f32).round() as usize
}

/// A meter `segments` characters wide. The ramp follows position, so the far
/// end shows its alarm colour only once the value reaches it.
pub fn meter(share: f32, segments: usize, ramp: Ramp, empty: Hsla, metrics: Metrics) -> Canvas<()> {
    let on = filled(share, segments);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let last = segments.saturating_sub(1).max(1) as f32;
            let height = metrics.line * 0.6;
            let top = bounds.center().y - height / 2.;
            for segment in 0..segments {
                let x = bounds.left() + metrics.cells(segment);
                window.paint_quad(if segment < on {
                    fill(
                        Bounds::new(point(x, top), size(metrics.cell - GAP, height)),
                        ramp.at(segment as f32 / last),
                    )
                } else {
                    let center = point(x + metrics.cell / 2. - EMPTY / 2., bounds.center().y);
                    fill(Bounds::new(center, size(EMPTY, EMPTY)), empty)
                });
            }
        },
    )
    .flex_none()
    .w(metrics.cells(segments))
    .h(metrics.line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_round_and_clamp() {
        assert_eq!(filled(-1.0, 10), 0);
        assert_eq!(filled(0.44, 10), 4);
        assert_eq!(filled(0.45, 10), 5);
        assert_eq!(filled(2.0, 10), 10);
    }
}
