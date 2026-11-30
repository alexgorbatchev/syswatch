//! A titled surface.

use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, IconSize, Radius};
use gpui::{
    div, prelude::*, AnyElement, App, Div, FontWeight, Hsla, IntoElement, RenderOnce, Role,
    SharedString, StyleRefinement, Window,
};

use super::note;
use crate::layout::{LINE, PANEL_PADDING};

type OnOpen = Box<dyn Fn(&mut Window, &mut App)>;

/// A surface with an icon, a title and a quiet note. Given a handler, all of it
/// is a button.
#[derive(IntoElement)]
pub struct Panel {
    base: Div,
    title: SharedString,
    headless: bool,
    icon: Option<(IconName, Hsla)>,
    aside: Option<SharedString>,
    note: Option<SharedString>,
    trailing: Option<AnyElement>,
    on_open: Option<OnOpen>,
    children: Vec<AnyElement>,
}

impl Panel {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            base: div(),
            title: title.into(),
            headless: false,
            icon: None,
            aside: None,
            note: None,
            trailing: None,
            on_open: None,
            children: Vec::new(),
        }
    }

    /// Without its header, where its content has one.
    pub fn headless(mut self) -> Self {
        self.headless = true;
        self
    }

    pub fn icon(mut self, icon: IconName, color: Hsla) -> Self {
        self.icon = Some((icon, color));
        self
    }

    /// What its title is of, beside it.
    pub fn aside(mut self, aside: impl Into<SharedString>) -> Self {
        self.aside = Some(aside.into());
        self
    }

    /// Quiet text at the end of the header, cut where it does not fit.
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Something after the note.
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    /// Run when the panel is pressed.
    pub fn on_open(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Box::new(handler));
        self
    }
}

impl Styled for Panel {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl ParentElement for Panel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Panel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let colors = &theme.colors;
        let (name, hover) = (self.title.clone(), colors.border_strong);
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .children(
                self.icon
                    .map(|(icon, color)| Icon::new(icon).size(IconSize::Sm).color(color)),
            )
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::BOLD)
                    .child(self.title),
            )
            .children(self.aside.map(|aside| {
                div()
                    .flex_none()
                    .debug_selector(|| "panel-aside".into())
                    .text_color(colors.focus)
                    .child(aside)
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .children(self.note.map(|content| note(content, cx))),
            )
            .children(self.trailing);
        self.base
            .id(name.clone())
            .debug_selector({
                let name = name.clone();
                move || format!("panel-{name}")
            })
            .flex()
            .flex_col()
            .min_w_0()
            .overflow_hidden()
            .p(PANEL_PADDING)
            .line_height(LINE)
            .gap_2()
            .rounded(theme.radius(Radius::Lg))
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .when(!self.headless, |panel| panel.child(header))
            .children(self.children)
            .when_some(self.on_open, |panel, open| {
                panel
                    .role(Role::Button)
                    .aria_label(format!("Show {name}"))
                    .cursor_pointer()
                    .hover(move |style| style.border_color(hover))
                    .on_click(move |_, window, cx| open(window, cx))
            })
    }
}
