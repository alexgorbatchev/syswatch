//! Titles and dividers of process columns.

use std::rc::Rc;

use ely_core::primitives::{Icon, IconName, Tooltip};
use ely_core::theme::{ActiveTheme as _, IconSize};
use gpui::{
    div, point, prelude::*, px, rems, size, AnyElement, App, Bounds, Div, Hsla, Pixels, Rems, Role,
    SharedString,
};
use gpui_components::{Align, Column};

type Press = Rc<dyn Fn(&mut App)>;

pub(super) const COUNT: &str = "# procs";
pub(super) const NAME: &str =
    "The name of this process or group, such as an app, folder, repository, or container.";
pub(super) const PROCS: &str =
    "Number of processes in this row, including processes in collapsed branches.";
pub(super) const AGE: &str =
    "Time since the oldest process in this row started. Blank if its age is unknown.";
pub(super) const CPU: &str = "Percentage of this computer’s total CPU capacity used by the row. The line shows recent usage.";
pub(super) const BUSIEST: &str =
    "The computer where this row uses the highest share of CPU capacity, and that percentage.";
pub(super) const MEMORY: &str =
    "Combined resident memory of the processes in this row. The line shows recent usage.";
pub(super) const NETWORK: &str =
    "Combined network download and upload rate of the processes in this row. The mirrored line shows download above and upload below.";
pub(super) const DISK: &str =
    "Combined disk read and write rate of the processes in this row. The mirrored line shows reads above and writes below.";
pub(super) const RULE: Pixels = px(7.);
pub(super) const CPU_WITH_CHART: Pixels = px(38.);
// The divided cell gains 2 px, giving nine 13 px Maple Mono characters room
// beside 5 px of border and padding.
pub(super) const MEMORY_WITH_CHART: Pixels = px(74.);
pub(super) const RATE_WITH_CHART: Pixels = px(82.);
pub(super) const CHART_END: Rems = rems(0.375);
const RULE_INSET: Pixels = px(5.);

/// A title that sorts rows when it is pressed, and tells whether they are sorted by it.
#[derive(Clone)]
pub(super) struct Head {
    /// Tells it from the others of its list.
    pub id: SharedString,
    pub title: SharedString,
    pub sorted: bool,
    /// What a press does.
    pub tip: SharedString,
    pub press: Press,
}

impl Head {
    pub fn draw(&self, measurement: &'static str, cx: &App) -> AnyElement {
        let colors = &cx.theme().colors;
        let (id, press) = (self.id.clone(), self.press.clone());
        let lit = colors.fg;
        let title = div()
            .id(id.clone())
            .debug_selector(move || format!("head-{id}"))
            .flex()
            .items_center()
            .gap_0p5()
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |head| head.text_color(lit))
            .when(self.sorted, |head| {
                let icon = Icon::new(IconName::ArrowDown);
                head.text_color(lit)
                    .child(icon.size(IconSize::Xs).color(lit))
            })
            .child(self.title.clone())
            .tooltip(Tooltip::text(self.tip.clone()))
            .on_click(move |_, _, cx| press(cx));
        with_info(self.id.clone(), title, measurement, cx)
    }
}

fn with_info(
    id: SharedString,
    title: impl IntoElement,
    measurement: &'static str,
    cx: &App,
) -> AnyElement {
    let color = cx.theme().colors.fg_subtle;
    div()
        .flex()
        .items_center()
        .gap_1()
        .whitespace_nowrap()
        .child(title)
        .child(
            div()
                .id(SharedString::from(format!("measurement-{id}")))
                .debug_selector(move || format!("head-info-{id}"))
                .flex()
                .flex_none()
                .items_center()
                .role(Role::Image)
                .aria_label(measurement)
                .child(Icon::new(IconName::Info).size(IconSize::Xs).color(color))
                .tooltip(Tooltip::text(measurement)),
        )
        .into_any_element()
}

pub(super) fn count(cx: &App) -> AnyElement {
    with_info(COUNT.into(), div().child(COUNT), PROCS, cx)
}

pub(super) fn chart(width: Pixels, color: Hsla) -> Column {
    Column::new("", width)
        .align(Align::End)
        .pr(CHART_END)
        .text_color(color)
}

pub(super) fn divided<T: Styled>(cell: T, width: Pixels, color: Hsla) -> T {
    cell.flex()
        .items_center()
        .justify_end()
        .w(width - RULE_INSET)
        .h_full()
        .border_l_1()
        .border_color(color)
}

pub(super) fn readout(cell: Div, width: Pixels, color: Hsla, charted: bool) -> Div {
    divided(cell, width, color).when(charted, |cell| cell.pl_1())
}

/// Where the rules continue through a section heading. The names stretch, so
/// the fixed-width columns and their rules are measured from the right edge.
pub(super) struct ColumnRules {
    from_right: Vec<Pixels>,
}

impl ColumnRules {
    pub fn new(columns: impl DoubleEndedIterator<Item = (Pixels, bool)>) -> Self {
        let mut end = Pixels::ZERO;
        let from_right = columns
            .rev()
            .filter_map(|(width, divided)| {
                end += width;
                divided.then_some(end - RULE_INSET)
            })
            .collect();
        Self { from_right }
    }

    pub fn strokes(
        &self,
        bounds: Bounds<Pixels>,
        scale: f32,
    ) -> impl Iterator<Item = Bounds<Pixels>> + '_ {
        self.from_right.iter().filter_map(move |offset| {
            let x = ((bounds.right() - *offset) * scale).floor() / scale;
            (x >= bounds.left())
                .then(|| Bounds::new(point(x, bounds.top()), size(px(1.), bounds.size.height)))
        })
    }
}

/// What a press on a title does, as its tooltip tells it.
pub(super) fn told(by: &str, sorted: bool) -> SharedString {
    match sorted {
        true => "Back to the default order".into(),
        false => format!("Sort by {by}").into(),
    }
}
