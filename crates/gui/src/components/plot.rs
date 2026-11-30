//! A chart that can be pointed at.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, fill, point, prelude::*, px, size, App, Bounds, Hsla, MouseButton, Pixels,
    Stateful, Window,
};

use super::chart::{chart, Growth, Trace};

/// How much of the colour of the place pointed at is in the line before the last
/// minutes.
const RECENT: f32 = 0.4;
const MARK: Pixels = px(1.);
const DOT: Pixels = px(7.);

/// What is told a place on a chart, as a share from its start.
pub type OnPlace = Rc<dyn Fn(f32, &mut Window, &mut App)>;
/// What is told the place pointed at, while one is.
pub type OnPoint = Rc<dyn Fn(Option<f32>, &mut Window, &mut App)>;

/// Places marked on a chart, as shares from its start.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Marks {
    /// Where the pointer is, on this chart or another of the same stretch.
    pub pointed: Option<f32>,
    /// The moment shown.
    pub shown: Option<f32>,
    /// Where the last minutes begin, after what is older.
    pub recent: Option<f32>,
}

/// The place `x` is at.
fn share(x: Pixels, bounds: Bounds<Pixels>) -> f32 {
    if bounds.size.width <= px(0.) {
        return 1.;
    }
    ((x - bounds.left()) / bounds.size.width).clamp(0., 1.)
}

/// A height in a trace's own part of a chart, as a share of the whole of it.
fn within(trace: &Trace, height: f32, mirrored: bool) -> f32 {
    match (mirrored, trace.growth()) {
        (false, _) => height,
        (true, Growth::Up) => height / 2.,
        (true, Growth::Down) => 0.5 + height / 2.,
    }
}

/// `traces` over a grid, with marks in `quiet` and `strong`.
pub fn plot(
    name: &'static str,
    traces: Vec<Trace>,
    grid: Option<Hsla>,
    marks: Marks,
    (quiet, strong): (Hsla, Hsla),
    (on_point, on_pick): (OnPoint, OnPlace),
) -> Stateful<gpui::Div> {
    let drawn = Rc::new(Cell::new(Bounds::default()));
    let (measured, moved, pressed) = (drawn.clone(), drawn.clone(), drawn);
    let point_at = on_point.clone();
    let mirrored = traces.iter().any(|trace| trace.growth() == Growth::Down);
    let heights: Vec<_> = traces
        .iter()
        .map(|trace| {
            let height = marks.pointed.and_then(|at| trace.height(at));
            (
                trace.color(),
                height.map(|height| within(trace, height, mirrored)),
            )
        })
        .collect();
    div()
        .id(name)
        .debug_selector(|| name.into())
        .relative()
        .size_full()
        .cursor_crosshair()
        .child(chart(traces, grid).absolute().inset_0())
        .child(
            canvas(
                move |bounds, _, _| measured.set(bounds),
                move |bounds, (), window, _| {
                    let scale = window.scale_factor();
                    let x = |share: f32| {
                        let x = bounds.left() + (bounds.size.width - MARK) * share;
                        // A line between device pixels can vanish.
                        (x * scale).floor() / scale
                    };
                    let mut line = |share: f32, color: Hsla| {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(x(share), bounds.top()),
                                size(MARK, bounds.size.height),
                            ),
                            color,
                        ));
                    };
                    if let Some(share) = marks.recent {
                        line(share, quiet.opacity(RECENT));
                    }
                    if let Some(share) = marks.shown {
                        line(share, strong);
                    }
                    let Some(share) = marks.pointed else { return };
                    line(share, quiet);
                    for (color, height) in heights {
                        let Some(height) = height else { continue };
                        let center = point(
                            x(share) + MARK / 2.,
                            bounds.top() + bounds.size.height * height,
                        );
                        let dot = Bounds::centered_at(center, size(DOT, DOT));
                        window.paint_quad(fill(dot, color).corner_radii(DOT / 2.));
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .on_mouse_move(move |event, window, cx| {
            on_point(Some(share(event.position.x, moved.get())), window, cx);
        })
        .on_hover(move |over, window, cx| {
            if !over {
                point_at(None, window, cx);
            }
        })
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            // Not a press on what the chart is in.
            cx.stop_propagation();
            on_pick(share(event.position.x, pressed.get()), window, cx);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_shares_of_the_width() {
        let bounds = Bounds::new(point(px(10.), px(0.)), size(px(200.), px(50.)));
        assert_eq!(share(px(10.), bounds), 0.);
        assert_eq!(share(px(110.), bounds), 0.5);
        assert_eq!(share(px(999.), bounds), 1.);
        assert_eq!(share(px(0.), bounds), 0.);
        assert_eq!(share(px(0.), Bounds::default()), 1.);
    }
}
