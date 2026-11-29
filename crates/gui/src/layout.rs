//! Sizes shared by the window's views, and how they adapt to its width.

use gpui::{px, Pixels};

/// Between panels, and between them and the window's edge.
pub const GAP: Pixels = px(12.);
pub const PANEL_PADDING: Pixels = px(14.);
/// A panel of the overview: header, value, chart and its footer.
pub const CARD: Pixels = px(280.);
/// The least a page gives its main panel.
pub const PAGE_CHART: Pixels = px(260.);
/// The title bar.
pub const TOOLBAR: Pixels = px(46.);
/// The process panel with its header, details and a few rows.
pub const MIN_PROCESSES: Pixels = px(300.);
/// A line of a panel's text.
pub const LINE: Pixels = px(18.);
pub const ROW: Pixels = px(26.);

/// Samples across an overview chart and a page's chart.
pub const CARD_SAMPLES: usize = 60;
pub const PAGE_SAMPLES: usize = 300;

const FOUR_CARDS: Pixels = px(1120.);
const TWO_CARDS: Pixels = px(560.);
const CORE: Pixels = px(150.);
const MAX_CORE_COLUMNS: usize = 8;
const VOLUME: Pixels = px(420.);
const MAX_VOLUME_COLUMNS: usize = 3;

/// Panels side by side on the overview of a window `width` wide.
pub fn cards_across(width: Pixels) -> usize {
    if width >= FOUR_CARDS {
        4
    } else if width >= TWO_CARDS {
        2
    } else {
        1
    }
}

/// The overview's panels, without the processes.
pub fn cards_height(width: Pixels) -> Pixels {
    let rows = 4 / cards_across(width);
    CARD * rows as f32 + GAP * (rows - 1) as f32
}

/// Columns of at least `least` that fit, with a gap between them.
fn fit(width: Pixels, least: Pixels, most: usize) -> usize {
    let inner = width - (GAP + PANEL_PADDING) * 2.;
    (((inner + GAP) / (least + GAP)).floor() as usize).clamp(1, most)
}

pub fn core_columns(width: Pixels) -> usize {
    fit(width, CORE, MAX_CORE_COLUMNS)
}

pub fn volume_columns(width: Pixels) -> usize {
    fit(width, VOLUME, MAX_VOLUME_COLUMNS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_windows_stack_the_cards() {
        for (width, across) in [(1400., 4), (1120., 4), (1119., 2), (640., 2), (400., 1)] {
            assert_eq!(cards_across(px(width)), across, "{width}");
        }
        assert_eq!(cards_height(px(1400.)), CARD);
        assert_eq!(cards_height(px(800.)), CARD * 2. + GAP);
        assert_eq!(cards_height(px(400.)), CARD * 4. + GAP * 3.);
    }

    #[test]
    fn grids_never_outgrow_the_window() {
        for width in [200., 640., 820., 1400., 2400.] {
            let width = px(width);
            let inner = width - (GAP + PANEL_PADDING) * 2.;
            for (columns, least) in [(core_columns(width), CORE), (volume_columns(width), VOLUME)] {
                assert!(columns >= 1);
                let used = least * columns as f32 + GAP * (columns - 1) as f32;
                assert!(columns == 1 || used <= inner, "{width} {columns}");
            }
        }
        assert_eq!(core_columns(px(4000.)), MAX_CORE_COLUMNS);
    }
}
