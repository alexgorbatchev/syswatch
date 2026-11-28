//! Graph axes: a gutter of value labels and horizontal time rules.

use gpui::{div, prelude::*, px, AnyElement, Div, Hsla, IntoElement, SharedString};

use super::{line, text};
use crate::metrics::{Metrics, GUTTER};
use crate::theme::Theme;

/// A value beside a graph, on the given line from its top.
pub struct AxisLabel {
    pub line: usize,
    pub text: SharedString,
}

impl AxisLabel {
    pub fn new(line: usize, text: impl Into<SharedString>) -> Self {
        Self {
            line,
            text: text.into(),
        }
    }
}

/// A right-aligned label and the tick that joins it to the graph's edge.
fn gutter_label(
    label: impl Into<SharedString>,
    color: Hsla,
    theme: &Theme,
    metrics: &Metrics,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .w(metrics.cells(GUTTER))
        .h(metrics.line)
        .child(text(label, color).w(metrics.cells(GUTTER - 2)).text_right())
        .child(div().ml(px(2.)).w(px(3.)).h(px(1.)).bg(theme.border))
        .child(div().w(px(1.)).h(metrics.line).bg(theme.border))
}

/// A graph `lines` tall with its axis labels.
pub fn plot(
    labels: impl IntoIterator<Item = AxisLabel>,
    lines: usize,
    graph: impl IntoElement,
    theme: &Theme,
    metrics: &Metrics,
) -> Div {
    let gutter = labels.into_iter().fold(
        div()
            .relative()
            .flex_none()
            .w(metrics.cells(GUTTER))
            .h_full(),
        |gutter, label| {
            gutter.child(
                div()
                    .absolute()
                    .left_0()
                    .top(metrics.lines(label.line))
                    .child(gutter_label(label.text, theme.border, theme, metrics)),
            )
        },
    );
    div()
        .flex()
        .flex_none()
        .w_full()
        .h(metrics.lines(lines))
        .child(gutter)
        .child(div().flex_1().min_w_0().child(graph))
}

/// A horizontal line broken by captions. `start` sits in the axis gutter.
pub fn rule(
    start: Option<SharedString>,
    captions: impl IntoIterator<Item = (Place, SharedString)>,
    theme: &Theme,
    metrics: &Metrics,
) -> Div {
    let track = captions.into_iter().fold(
        div().relative().flex_1().h_full().child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(metrics.line / 2.)
                .h(px(1.))
                .bg(theme.border),
        ),
        |track, (place, caption)| track.child(place.position(caption, theme, metrics)),
    );
    line(metrics)
        .when_some(start, |row, start| {
            row.child(gutter_label(start, theme.muted, theme, metrics))
        })
        .child(track)
}

/// Where a caption breaks its rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Start,
    Middle,
    End,
}

impl Place {
    fn position(self, caption: SharedString, theme: &Theme, metrics: &Metrics) -> AnyElement {
        // A caption at an end has no rule beyond it to close.
        let (left, right) = (self != Self::Start, self != Self::End);
        let chip =
            super::panel::chip(left, right, theme, metrics).child(text(caption, theme.muted));
        let holder = div().absolute().top_0().left_0().right_0().flex();
        match self {
            Self::Start => holder.justify_start(),
            Self::Middle => holder.justify_center(),
            Self::End => holder.justify_end(),
        }
        .child(chip)
        .into_any_element()
    }
}
