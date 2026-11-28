//! Dotted area graphs.

use gpui::{canvas, fill, point, prelude::*, px, size, Bounds, Canvas, Pixels, Window};
use syswatch_core::series::Series;

use crate::metrics::Metrics;
use crate::theme::Ramp;

/// Dot rows in one line of text.
const DOTS: usize = 4;
/// Dot columns in one character. Both belong to the same sample.
const DOTS_WIDE: usize = 2;
const DOT: Pixels = px(2.);
/// The share of a cell its dots span; the rest separates neighbouring cells.
const SPREAD: f32 = 0.82;

/// Which way a graph grows from its baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Growth {
    Up,
    Down,
}

/// Where one line of a sample's column starts, and how many dots it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    column: usize,
    /// Lines from the baseline.
    level: usize,
    /// Dots filled, counted from the baseline side.
    dots: usize,
}

/// Whole columns in a width. A width built from a column count must give that
/// count back despite rounding.
fn columns(width: Pixels, metrics: &Metrics) -> usize {
    (width / metrics.cell + 0.05).floor() as usize
}

/// The cells a series fills on a `columns` by `lines` grid. The newest sample
/// is always the last column; a short history leaves the left side empty.
fn cells(series: &Series, columns: usize, lines: usize) -> Vec<Cell> {
    let skip = series.values.len().saturating_sub(columns);
    let empty = columns.saturating_sub(series.values.len());
    series
        .dot_heights(lines * DOTS)
        .skip(skip)
        .enumerate()
        .flat_map(|(index, height)| {
            (0..height.div_ceil(DOTS)).map(move |level| Cell {
                column: empty + index,
                level,
                dots: (height - level * DOTS).min(DOTS),
            })
        })
        .collect()
}

/// A graph filling its width, `lines` tall. Colour follows height, so a spike
/// stands out before its axis is read.
pub fn dot_graph(
    series: Series,
    ramp: Ramp,
    growth: Growth,
    lines: usize,
    metrics: Metrics,
) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| paint(bounds, &series, &ramp, growth, lines, metrics, window),
    )
    .w_full()
    .flex_none()
    .h(metrics.lines(lines))
}

fn paint(
    bounds: Bounds<Pixels>,
    series: &Series,
    ramp: &Ramp,
    growth: Growth,
    lines: usize,
    metrics: Metrics,
    window: &mut Window,
) {
    let columns = columns(bounds.size.width, &metrics);
    if columns == 0 || lines == 0 {
        return;
    }
    let left = bounds.right() - metrics.cells(columns);
    let (step_x, step_y) = (
        metrics.cell * SPREAD / DOTS_WIDE as f32,
        metrics.line * SPREAD / DOTS as f32,
    );
    // Centre each line's dots on its text.
    let inset = metrics.line * ((1.0 - SPREAD) / 2.0);
    for cell in cells(series, columns, lines) {
        let color = ramp.at((cell.level as f32 + 0.5) / lines as f32);
        let x = left + metrics.cells(cell.column);
        for dot in 0..cell.dots {
            let rise = inset + metrics.lines(cell.level) + step_y * (dot as f32 + 0.5);
            let y = match growth {
                Growth::Up => bounds.bottom() - rise,
                Growth::Down => bounds.top() + rise,
            };
            for across in 0..DOTS_WIDE {
                let origin = point(x + step_x * (across as f32 + 0.5), y - DOT / 2.);
                window.paint_quad(fill(Bounds::new(origin, size(DOT, DOT)), color));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(values: &[f64]) -> Series {
        Series::fixed(values.iter().copied(), usize::MAX, 8.0)
    }

    #[test]
    fn the_newest_sample_is_the_last_column() {
        let short = cells(&series(&[8.0]), 3, 2);
        assert!(short.iter().all(|cell| cell.column == 2));
        let long = cells(&series(&[8.0, 1.0, 1.0, 1.0]), 3, 2);
        assert!(long.iter().all(|cell| cell.dots == 1), "{long:?}");
        assert_eq!(long.len(), 3);
    }

    #[test]
    fn a_width_made_of_columns_holds_that_many() {
        for advance in [7.8, 7.801, 8.0, 8.33] {
            let metrics = Metrics {
                font_size: px(13.),
                cell: px(advance),
                line: px(19.),
            };
            for count in 0..300 {
                let width = metrics.cells(count);
                assert_eq!(columns(width, &metrics), count);
                assert_eq!(columns(width - px(0.1), &metrics), count);
            }
        }
    }

    #[test]
    fn columns_fill_whole_lines_before_a_partial_one() {
        let cell = |level, dots| Cell {
            column: 0,
            level,
            dots,
        };
        assert_eq!(cells(&series(&[6.0]), 1, 2), [cell(0, 4), cell(1, 2)]);
        assert_eq!(cells(&series(&[0.0]), 1, 2), [cell(0, 1)]);
        assert_eq!(cells(&series(&[99.0]), 1, 2), [cell(0, 4), cell(1, 4)]);
    }
}
