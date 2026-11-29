//! A strip of vertical bars, one for each reading.

use gpui::{canvas, fill, point, prelude::*, px, size, Bounds, Canvas, Hsla, Pixels};

const MAX_GAP: Pixels = px(3.);
const MAX_RADIUS: Pixels = px(2.);

/// Each bar's left edge and width.
fn slots(count: usize, width: Pixels) -> Vec<(Pixels, Pixels)> {
    let gap = MAX_GAP.min(width / count.max(1) as f32 / 4.);
    let slot = (width + gap) / count.max(1) as f32;
    (0..count)
        .map(|index| (slot * index as f32, slot - gap))
        .collect()
}

/// Bars filled to each share, 0..=1, over a `track`.
pub fn bars(readings: Vec<(f32, Hsla)>, track: Hsla) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let height = bounds.size.height;
            for (&(share, color), (x, width)) in readings
                .iter()
                .zip(slots(readings.len(), bounds.size.width))
            {
                let radius = MAX_RADIUS.min(width / 2.);
                let left = bounds.left() + x;
                let mut bar = |tall: Pixels, color: Hsla| {
                    let top = point(left, bounds.bottom() - tall);
                    let shape = Bounds::new(top, size(width, tall));
                    window.paint_quad(fill(shape, color).corner_radii(radius));
                };
                bar(height, track);
                // Idle still shows a sliver: an empty track would read as no data.
                bar((height * share.clamp(0., 1.)).max(px(1.)), color);
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_share_the_width_without_overlapping() {
        for (count, width) in [(1, 100.), (8, 100.), (128, 100.)] {
            let slots = slots(count, px(width));
            assert_eq!(slots.len(), count);
            for pair in slots.windows(2) {
                assert!(pair[0].0 + pair[0].1 <= pair[1].0);
            }
            let (left, wide) = slots[count - 1];
            assert!(wide > px(0.));
            assert!((left + wide - px(width)).abs() < px(0.01), "to both edges");
        }
        assert!(slots(0, px(10.)).is_empty());
    }
}
