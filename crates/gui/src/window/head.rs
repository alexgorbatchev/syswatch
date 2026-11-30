//! Titles of columns that rows are sorted by.

use std::rc::Rc;

use ely_core::primitives::{Icon, IconName, Tooltip};
use ely_core::theme::{ActiveTheme as _, IconSize};
use gpui::{div, prelude::*, AnyElement, App, SharedString};

type Press = Rc<dyn Fn(&mut App)>;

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
    pub fn draw(&self, cx: &App) -> AnyElement {
        let colors = &cx.theme().colors;
        let (id, press) = (self.id.clone(), self.press.clone());
        let lit = colors.fg;
        div()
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
            .on_click(move |_, _, cx| press(cx))
            .into_any_element()
    }
}

/// What a press on a title does, as its tooltip tells it.
pub(super) fn told(by: &str, sorted: bool) -> SharedString {
    match sorted {
        true => "Back to the default order".into(),
        false => format!("Sort by {by}").into(),
    }
}
