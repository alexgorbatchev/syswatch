//! A framed panel carrying its metadata in its border.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, Div, FontWeight, Hsla, Pixels, SharedString, Size, Window,
};

use super::text;
use crate::metrics::{Frame, Metrics, PanelId};
use crate::theme::Theme;

/// Called with the panel whose number was clicked.
pub type ZoomHandler = Rc<dyn Fn(PanelId, &mut Window, &mut App)>;

/// A break in a border or rule, closed by a tick on each side it meets one.
pub(super) fn chip(left: bool, right: bool, theme: &Theme, metrics: &Metrics) -> Div {
    let tick = || {
        div()
            .absolute()
            .top(metrics.line * 0.15)
            .w(px(1.))
            .h(metrics.line * 0.7)
            .bg(theme.border)
    };
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .h(metrics.line)
        .bg(theme.background)
        .when(left, |chip| chip.pl(metrics.cell).child(tick().left_0()))
        .when(right, |chip| chip.pr(metrics.cell).child(tick().right_0()))
}

/// A panel's frame, header and footer around its lines.
#[derive(IntoElement)]
pub struct Panel {
    id: PanelId,
    size: Size<Pixels>,
    metrics: Metrics,
    subtitle: Option<SharedString>,
    right: Option<(SharedString, Option<Hsla>)>,
    hints: Vec<(SharedString, SharedString)>,
    footer: Option<SharedString>,
    on_zoom: Option<ZoomHandler>,
    children: Vec<AnyElement>,
}

impl Panel {
    pub fn new(id: PanelId, frame: Frame, metrics: Metrics) -> Self {
        Self {
            id,
            size: frame.size,
            metrics,
            subtitle: None,
            right: None,
            hints: Vec::new(),
            footer: None,
            on_zoom: None,
            children: Vec::new(),
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Information at the right of the top border.
    pub fn right(mut self, right: impl Into<SharedString>, color: Option<Hsla>) -> Self {
        self.right = Some((right.into(), color));
        self
    }

    /// Keys at the left of the bottom border.
    pub fn hints<K, L>(mut self, hints: impl IntoIterator<Item = (K, L)>) -> Self
    where
        K: Into<SharedString>,
        L: Into<SharedString>,
    {
        self.hints = hints
            .into_iter()
            .map(|(key, label)| (key.into(), label.into()))
            .collect();
        self
    }

    /// Information at the right of the bottom border.
    pub fn footer(mut self, footer: impl Into<SharedString>) -> Self {
        self.footer = Some(footer.into());
        self
    }

    /// Run when the panel's number is clicked.
    pub fn on_zoom(mut self, handler: ZoomHandler) -> Self {
        self.on_zoom = Some(handler);
        self
    }
}

impl ParentElement for Panel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Panel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let metrics = self.metrics;
        let id = self.id;
        let chip = || chip(true, true, theme, &metrics);
        let strong =
            |content: SharedString| text(content, theme.accent).font_weight(FontWeight::BOLD);
        let key = chip()
            .id(id.title())
            .child(strong(id.digit().to_string().into()))
            .when_some(self.on_zoom, |key, on_zoom| {
                key.cursor_pointer()
                    .on_click(move |_, window, cx| on_zoom(id, window, cx))
            });
        // Borders run through the middle of the header and footer lines.
        let bar = || {
            div()
                .absolute()
                .left(metrics.cells(2))
                .right(metrics.cells(2))
                .h(metrics.line)
                .flex()
                .gap(metrics.cell)
                .overflow_hidden()
        };
        let header = bar()
            .top_0()
            .child(key)
            .child(chip().child(strong(id.title().into())))
            .when_some(self.subtitle, |bar, subtitle| {
                bar.child(chip().child(text(subtitle, theme.muted)))
            })
            .child(div().flex_1())
            .when_some(self.right, |bar, (right, color)| {
                bar.child(chip().child(text(right, color.unwrap_or(theme.muted))))
            });
        let footer = bar()
            .bottom_0()
            .when(!self.hints.is_empty(), |bar| {
                bar.child(
                    chip()
                        .gap(metrics.cells(2))
                        .children(self.hints.into_iter().map(|(key, label)| {
                            div()
                                .flex()
                                .flex_none()
                                .gap(metrics.cell)
                                .child(strong(key))
                                .child(text(label, theme.muted))
                        })),
                )
            })
            .child(div().flex_1())
            .when_some(self.footer, |bar, footer| {
                bar.child(chip().child(text(footer, theme.muted)))
            });
        div()
            .relative()
            .flex_none()
            .w(self.size.width)
            .h(self.size.height)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(metrics.line / 2.)
                    .bottom(metrics.line / 2.)
                    .border_1()
                    .rounded(px(5.))
                    .border_color(theme.border),
            )
            .child(
                div()
                    .absolute()
                    .left(metrics.cell)
                    .right(metrics.cell)
                    .top(metrics.line)
                    .bottom(metrics.line)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .children(self.children),
            )
            .child(header)
            .child(footer)
    }
}
