//! The character grid and how panels divide a window.

use ely_core::theme::{ActiveTheme as _, ControlSize, TextSize, Theme as Ely};
use gpui::{font, px, App, Pixels, Size, Window};

use crate::FONT;

/// Columns an axis label and its tick take before a graph starts.
pub const GUTTER: usize = 7;

const FONT_SIZE: Pixels = px(13.);
const LINE: Pixels = px(19.);
/// Used where the font system cannot measure, as in tests.
const FALLBACK_ADVANCE: f32 = 0.6;

const CPU_ROWS: f32 = 12.;
const MIDDLE_ROWS: f32 = 12.;
const LOWER_ROWS: f32 = 8.;
/// The process panel with its details, header and a few rows.
const MIN_PROCESS_ROWS: f32 = 9.;
/// Below this the side-by-side halves cannot hold a graph and its axis.
const MIN_COLUMNS: f32 = 100.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub font_size: Pixels,
    /// Width of one character.
    pub cell: Pixels,
    /// Height of one line.
    pub line: Pixels,
}

impl Metrics {
    pub fn measure(window: &Window) -> Self {
        let text = window.text_system();
        let id = text.resolve_font(&font(FONT));
        Self {
            font_size: FONT_SIZE,
            cell: text
                .ch_advance(id, FONT_SIZE)
                .ok()
                .filter(|advance| *advance > px(1.))
                .unwrap_or(FONT_SIZE * FALLBACK_ADVANCE),
            line: LINE,
        }
    }

    /// Scale Ely's components in `window` so a control is a line of the grid.
    pub fn apply_to_ely(window: &mut Window, cx: &mut App) {
        let rem = LINE / cx.theme().control_height(ControlSize::Md).0;
        window.set_rem_size(rem);
        Ely::update(cx, |ely| {
            ely.font_scale = 1.;
            ely.font_scale = FONT_SIZE / ely.text_size(TextSize::Sm).to_pixels(rem);
        });
    }

    pub fn cells(&self, count: usize) -> Pixels {
        self.cell * count as f32
    }

    pub fn lines(&self, count: usize) -> Pixels {
        self.line * count as f32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelId {
    Cpu,
    Mem,
    Net,
    Cores,
    Disk,
    Procs,
}

impl PanelId {
    pub const ALL: [Self; 6] = [
        Self::Cpu,
        Self::Mem,
        Self::Net,
        Self::Cores,
        Self::Disk,
        Self::Procs,
    ];

    /// The number key that zooms the panel.
    pub fn digit(self) -> usize {
        self as usize + 1
    }

    pub fn from_digit(digit: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|panel| panel.digit() == digit)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Mem => "mem",
            Self::Net => "net",
            Self::Cores => "cores",
            Self::Disk => "disk",
            Self::Procs => "procs",
        }
    }
}

/// A panel's pixel size and the character grid inside its frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub size: Size<Pixels>,
    pub columns: usize,
    pub rows: usize,
}

impl Frame {
    fn new(width: Pixels, height: Pixels, metrics: &Metrics) -> Self {
        let interior =
            |length: Pixels, unit: Pixels| ((length - unit * 2.) / unit).max(0.0).floor() as usize;
        Self {
            size: Size { width, height },
            columns: interior(width, metrics.cell),
            rows: interior(height, metrics.line),
        }
    }

    /// Columns left for a graph after its axis.
    pub fn graph_columns(&self) -> usize {
        self.columns.saturating_sub(GUTTER)
    }
}

/// Panel frames for a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// What the panels need; a smaller window scrolls.
    pub size: Size<Pixels>,
    pub padding: Pixels,
    pub gap: Pixels,
    frames: [Frame; 6],
}

impl Layout {
    pub fn new(window: Size<Pixels>, metrics: &Metrics, zoom: Option<PanelId>) -> Self {
        // Whole pixels, so facing borders line up.
        let padding = metrics.cell.round();
        let gap = padding;
        let width = window.width.max(metrics.cell * MIN_COLUMNS);
        let inner = width - padding * 2.;
        let height = if zoom.is_some() {
            window.height
        } else {
            window.height.max(
                padding * 2.
                    + metrics.line * (CPU_ROWS + MIDDLE_ROWS + LOWER_ROWS + MIN_PROCESS_ROWS),
            )
        };
        let full = height - padding * 2.;
        let half = ((inner - gap) / 2.).floor();
        let frame = |panel: PanelId| {
            let (width, rows) = match panel {
                _ if zoom == Some(panel) => return Frame::new(inner, full, metrics),
                PanelId::Cpu => (inner, CPU_ROWS),
                PanelId::Mem => (half, MIDDLE_ROWS),
                PanelId::Net => (inner - gap - half, MIDDLE_ROWS),
                PanelId::Cores => (half, LOWER_ROWS),
                PanelId::Disk => (inner - gap - half, LOWER_ROWS),
                PanelId::Procs => {
                    let above = metrics.line * (CPU_ROWS + MIDDLE_ROWS + LOWER_ROWS);
                    return Frame::new(inner, full - above, metrics);
                }
            };
            Frame::new(width, metrics.line * rows, metrics)
        };
        Self {
            size: Size { width, height },
            padding,
            gap,
            frames: PanelId::ALL.map(frame),
        }
    }

    pub fn frame(&self, panel: PanelId) -> Frame {
        self.frames[panel as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    const METRICS: Metrics = Metrics {
        font_size: px(13.),
        cell: px(8.),
        line: px(20.),
    };

    #[test]
    fn digits_name_every_panel() {
        for panel in PanelId::ALL {
            assert_eq!(PanelId::from_digit(panel.digit()), Some(panel));
        }
        assert_eq!(PanelId::from_digit(0), None);
        assert_eq!(PanelId::from_digit(7), None);
    }

    #[test]
    fn panels_tile_the_window() {
        let layout = Layout::new(size(px(1616.), px(1016.)), &METRICS, None);
        let frame = |panel| layout.frame(panel);
        assert_eq!(frame(PanelId::Cpu).size, size(px(1600.), px(240.)));
        assert_eq!(frame(PanelId::Mem).size.width, px(796.));
        assert_eq!(
            frame(PanelId::Mem).size.width + frame(PanelId::Net).size.width + layout.gap,
            px(1600.)
        );
        let heights = [PanelId::Cpu, PanelId::Net, PanelId::Disk, PanelId::Procs]
            .map(|panel| frame(panel).size.height);
        assert_eq!(heights.into_iter().fold(px(0.), |a, b| a + b), px(1000.));
        assert_eq!(
            (frame(PanelId::Cpu).columns, frame(PanelId::Cpu).rows),
            (198, 10)
        );
        assert_eq!(frame(PanelId::Cpu).graph_columns(), 191);
    }

    #[test]
    fn fractional_characters_still_tile_whole_pixels() {
        let metrics = Metrics {
            cell: px(7.8),
            ..METRICS
        };
        let layout = Layout::new(size(px(1401.), px(940.)), &metrics, None);
        let (mem, net) = (layout.frame(PanelId::Mem), layout.frame(PanelId::Net));
        assert_eq!(mem.size.width, mem.size.width.round());
        assert_eq!(
            mem.size.width + layout.gap + net.size.width,
            layout.frame(PanelId::Cpu).size.width
        );
    }

    #[test]
    fn a_small_window_keeps_panels_legible() {
        let layout = Layout::new(size(px(100.), px(100.)), &METRICS, None);
        assert_eq!(layout.size.width, px(800.));
        assert!(layout.frame(PanelId::Procs).rows >= 7);
        assert!(layout.frame(PanelId::Net).graph_columns() > 30);
    }

    #[test]
    fn zoom_gives_one_panel_the_window() {
        let layout = Layout::new(size(px(1616.), px(1016.)), &METRICS, Some(PanelId::Net));
        assert_eq!(layout.frame(PanelId::Net).size, size(px(1600.), px(1000.)));
        assert_eq!(layout.frame(PanelId::Net).rows, 48);
    }
}
