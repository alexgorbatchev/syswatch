//! Sizes shared by the window's views, and how they adapt to its width.

use gpui::{px, Pixels};

/// Between panels, and between them and the window's edge.
pub const GAP: Pixels = px(12.);
pub const PANEL_PADDING: Pixels = px(14.);
/// A panel of the overview: header, value, chart and its footer.
pub const CARD: Pixels = px(280.);
/// A machine among all: its name, three charts and a bar.
pub const TILE: Pixels = px(272.);
const TILE_WIDTH: Pixels = px(210.);
/// The least a page gives its main panel.
pub const PAGE_CHART: Pixels = px(260.);
/// The title bar.
pub const TOOLBAR: Pixels = px(46.);
/// The process panel with its header and a few rows.
const PROCESSES: Pixels = px(240.);
/// The details of the chosen rows, beside the list or under it. How wide they are is up
/// to people, within these.
pub const SIDEBAR: Pixels = px(360.);
const LEAST_SIDEBAR: Pixels = px(320.);
/// The list beside them, with what is around it.
const LEAST_LIST: Pixels = px(600.);
pub const DETAILS_BELOW: Pixels = px(192.);
pub const ROOM_FOR_SIDEBAR: Pixels = px(1020.);
/// A line of a panel's text.
pub const LINE: Pixels = px(18.);
pub const ROW: Pixels = px(26.);

/// Points across the last minutes of an overview chart and of a page's chart.
pub const CARD_DETAIL: usize = 100;
pub const PAGE_DETAIL: usize = 300;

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

/// So many machines side by side in a window `width` wide, in rows as full as
/// each other.
pub fn tiles_across(machines: usize, width: Pixels) -> usize {
    let inner = width - GAP * 2.;
    let most = (((inner + GAP) / (TILE_WIDTH + GAP)).floor() as usize).max(1);
    let rows = machines.div_ceil(most).max(1);
    machines.div_ceil(rows).max(1)
}

/// The tiles of so many machines.
pub fn tiles_height(machines: usize, width: Pixels) -> Pixels {
    let rows = machines.div_ceil(tiles_across(machines, width)).max(1);
    TILE * rows as f32 + GAP * (rows - 1) as f32
}

/// The details beside a list in a window `width` wide, where `wanted` was asked for.
pub fn sidebar(wanted: Pixels, width: Pixels) -> Pixels {
    wanted.min(width - LEAST_LIST - GAP).max(LEAST_SIDEBAR)
}

/// The least height of a process list with its details.
pub fn processes_height(width: Pixels) -> Pixels {
    match width >= ROOM_FOR_SIDEBAR {
        true => PROCESSES + px(60.),
        false => PROCESSES + GAP + DETAILS_BELOW,
    }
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
    fn details_take_height_where_they_have_no_width() {
        assert_eq!(processes_height(px(1020.)), px(300.));
        assert_eq!(processes_height(px(1019.)), px(444.));
    }

    #[test]
    fn details_leave_room_for_the_list() {
        let width = |wanted, width| f32::from(sidebar(px(wanted), px(width)));
        assert_eq!(width(360., 1400.), 360.);
        assert_eq!(width(100., 1400.), 320.);
        assert_eq!(width(5000., 1400.), 788.);
        assert_eq!(width(5000., 1020.), 408.);
        assert_eq!(width(5000., 100.), 320.);
    }

    #[test]
    fn tiles_wrap_into_rows() {
        assert_eq!(tiles_across(6, px(1400.)), 6);
        assert_eq!(tiles_across(7, px(1400.)), 4, "four and three");
        assert_eq!(tiles_across(2, px(1400.)), 2);
        assert_eq!(tiles_across(7, px(640.)), 2);
        assert_eq!(tiles_across(3, px(100.)), 1);
        assert_eq!(tiles_across(0, px(1400.)), 1);
        assert_eq!(tiles_height(6, px(1400.)), TILE);
        assert_eq!(tiles_height(7, px(1400.)), TILE * 2. + GAP);
        assert_eq!(tiles_height(0, px(1400.)), TILE);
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
