//! Looking for rows of a list.

use ely_core::buttons::IconButton;
use ely_core::forms::{Input, InputEvent, TextInput};
use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, ControlSize, IconSize};
use gpui::{
    div, prelude::*, px, App, Context, Div, Entity, FocusHandle, Pixels, Subscription, Window,
};
use syswatch_core::finder::Query;

use crate::command::{Command, Finding, FIND_KEYS};
use crate::layout::LINE;

const FIELD: Pixels = px(240.);

/// The field that a list's rows are looked for with, while there is one.
pub(super) struct Finder<K> {
    field: Entity<TextInput>,
    pub query: Option<Query>,
    /// What had the keys before.
    back: Option<FocusHandle>,
    /// What was selected before.
    before: Option<K>,
    _changed: Subscription,
}

impl<K: 'static> Finder<K> {
    /// A field that has the keys. `changed` runs when something else is looked for.
    pub fn new<T: 'static>(
        before: Option<K>,
        changed: impl Fn(&mut T, Option<Query>, &mut Context<T>) + 'static,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Self {
        let back = window.focused(cx);
        let field = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Find")
                .label("Find processes")
        });
        let changed = cx.subscribe(&field, move |this, field, event: &InputEvent, cx| {
            if let InputEvent::Changed = event {
                let query = Query::new(field.read(cx).text());
                changed(this, query, cx);
            }
        });
        let finder = Self {
            field,
            query: None,
            back,
            before,
            _changed: changed,
        };
        finder.focus(window, cx);
        finder
    }

    /// Type into it, over what is there.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let keys = self.field.read(cx).focus().clone();
        window.focus(&keys, cx);
        self.field.update(cx, |field, cx| {
            let all = 0..field.text().len();
            field.select(all, cx);
        });
    }

    /// Look for this.
    pub fn look_for(&self, text: &str, cx: &mut App) {
        self.field.update(cx, |field, cx| field.set_text(text, cx));
    }

    /// Whether it has the keys.
    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.field.read(cx).focus().is_focused(window)
    }

    /// Give the keys back. Tells what was selected before.
    pub fn close(self, window: &mut Window, cx: &mut App) -> Option<K> {
        if let Some(back) = self.back {
            window.focus(&back, cx);
        }
        self.before
    }
}

/// The button that opens a finder, or its field. As high as the header it is in, which
/// does not move as one becomes the other.
pub(super) fn field<K: 'static>(finder: Option<&Finder<K>>, cx: &App) -> Div {
    let ask = |command: Command| {
        move |window: &mut Window, cx: &mut App| {
            window.dispatch_action(Box::new(Finding(command)), cx);
        }
    };
    let space = div().flex().flex_none().items_center().h(LINE);
    let Some(finder) = finder else {
        let find = ask(Command::Find);
        return space.child(
            div().debug_selector(|| "find".into()).child(
                IconButton::new("find", IconName::Search)
                    .size(ControlSize::Sm)
                    .tooltip(format!("Find (/ or {FIND_KEYS})"))
                    .on_click(move |_, window, cx| find(window, cx)),
            ),
        );
    };
    let close = ask(Command::Unfind);
    let quiet = cx.theme().colors.fg_subtle;
    let icon = Icon::new(IconName::Search).size(IconSize::Sm).color(quiet);
    // As far from the end as from the top.
    let close = div().debug_selector(|| "unfind".into()).mr(px(-11.)).child(
        IconButton::new("unfind", IconName::X)
            .size(ControlSize::Sm)
            .tooltip("Show all (Esc)")
            .on_click(move |_, window, cx| close(window, cx)),
    );
    space.child(
        div()
            .key_context("Finder")
            .debug_selector(|| "finder".into())
            .w(FIELD)
            .child(
                // Its button is inside of its frame at this size.
                Input::new(&finder.field)
                    .size(ControlSize::Md)
                    .prefix(icon)
                    .suffix(close),
            ),
    )
}

/// What a list that finds nothing says.
pub(super) fn none(cx: &App) -> Div {
    div()
        .debug_selector(|| "found-none".into())
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .text_color(cx.theme().colors.fg_subtle)
        .child("Nothing matches")
}

/// How many processes were found.
pub(super) fn count(found: usize, all: usize) -> String {
    format!("{found} of {all} processes")
}
