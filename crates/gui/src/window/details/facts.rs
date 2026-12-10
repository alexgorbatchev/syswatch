//! All that is known of a row.

use std::time::{Duration, SystemTime};

use ely_core::buttons::CopyButton;
use ely_core::layout::Scrollbar;
use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, IconSize, TextSize};
use ely_core::typography::Ellipsis;
use gpui::{
    div, prelude::*, px, AnyElement, App, Axis, Div, FontWeight, Pixels, SharedString, Stateful,
};
use syswatch_core::format;
use syswatch_core::procs::{Details, Fact, Items, List};

use super::sessions::{Guess, Lookup, Result, Session};
use super::tiles::{well, INSET};
use super::tip::tip;
use super::{column, cut_at_start, thumb, State, APART};
use crate::components::quiet;
use crate::layout::LINE as LINE_OF_TEXT;

/// A line of a command.
const WRAPPED: Pixels = px(16.);
/// A fact's line.
const LINE: Pixels = px(24.);
/// The most characters of a fact told in half the width.
const SHORT: usize = 22;

/// All there is to a row that has nothing in it, scrolling where it does not fit. As
/// wide as what is over it: the thumb is in the panel's margin.
pub(super) fn all_known(details: &Details, state: &State, cx: &App) -> Div {
    let bar = Scrollbar::new("details-bar", &state.page, Axis::Vertical);
    div()
        .relative()
        .pt_1()
        .child(
            div()
                .id("details")
                .size_full()
                .overflow_x_hidden()
                .overflow_y_scroll()
                .track_scroll(&state.page)
                .child(
                    column()
                        .gap(APART)
                        .children(
                            details
                                .command()
                                .map(|text| command(text, div().child(text.to_owned()), cx)),
                        )
                        .children(sessions(&state.sessions, cx))
                        .child(known(&details.clone().without_command(), cx)),
                ),
        )
        .child(thumb(bar, px(0.)))
}

pub(super) fn sessions(lookup: &Lookup, cx: &App) -> Option<Div> {
    let content = match lookup.result()? {
        Result::Loading => quiet("Looking up sessions…", cx),
        Result::Failed => quiet("Could not read local agent sessions", cx),
        Result::Found(sessions) if sessions.is_empty() => quiet("No live sessions matched", cx),
        Result::Found(sessions) => {
            column()
                .gap_2()
                .children(sessions.iter().enumerate().map(|(at, session)| {
                    let id = SharedString::from(format!("session-{at}"));
                    let name = (!session.name.is_empty() && session.name != session.id)
                        .then(|| cut_at_start(&session.name));
                    let state = match session.state.as_str() {
                        "working" => Some("Working"),
                        "waiting" => Some("Waiting"),
                        "idle" => Some("Idle"),
                        _ => None,
                    };
                    column()
                        .children(name)
                        .child(copied(id, &session.id, cut_at_start(&session.id)))
                        .children(state.map(|state| quiet(state, cx)))
                        .children(session.guess.map(|guess| guessed(at, guess, session, cx)))
                }))
        }
    };
    Some(
        column()
            .debug_selector(|| "agent-sessions".into())
            .gap_1()
            .text_size(cx.theme().text_size(TextSize::Xs))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(cx.theme().colors.fg_muted)
                    .child("Sessions"),
            )
            .child(content),
    )
}

/// That a session is only guessed to be the process's, when it was last seen at work,
/// and an (i) that tells why it may have ended.
fn guessed(at: usize, guess: Guess, session: &Session, cx: &App) -> Stateful<Div> {
    let ago = session.last_activity.map(|last| {
        let last = SystemTime::UNIX_EPOCH + Duration::from_millis(last);
        let ago = SystemTime::now().duration_since(last).unwrap_or_default();
        format!("Guessed, last active {} ago", format::short_age(ago))
    });
    let why = match guess {
        Guess::Logged => {
            "Codex records no thread its app server has open. This one is listed \
             because the app server logged work on it since it started, so it may \
             have finished."
        }
        Guess::Unfinished => {
            "Claude Code records no subagent as running. This one is listed because \
             its transcript was written recently and has no final answer, so it may \
             still run or may have been interrupted."
        }
    };
    div()
        .id(SharedString::from(format!("session-guess-{at}")))
        .debug_selector(move || format!("session-guess-{at}"))
        .flex()
        .items_center()
        .gap_1()
        .child(quiet(ago.unwrap_or_else(|| "Guessed".into()), cx))
        .child(
            Icon::new(IconName::Info)
                .size(IconSize::Xs)
                .color(cx.theme().colors.fg_subtle),
        )
        .tooltip(tip(move |_| div().child(why)))
}

/// A command line and a button that copies it.
fn command(text: &str, shown: Div, cx: &App) -> Div {
    let theme = cx.theme();
    column()
        .debug_selector(|| "details-command".into())
        .gap_1()
        .text_size(theme.text_size(TextSize::Xs))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(LINE_OF_TEXT)
                .font_weight(FontWeight::BOLD)
                .text_color(theme.colors.fg_muted)
                .child("Command")
                // Its sign ends where what is under it does.
                .child(
                    div()
                        .mr(px(-6.))
                        .child(CopyButton::new("copy-command", text.to_owned())),
                ),
        )
        .child(well(cx).child(shown.line_height(WRAPPED)))
}

/// The same over a tree, of which so many lines are in view.
pub(super) fn command_of_tree(text: &str, state: &State, lines: usize, cx: &App) -> Div {
    let bar = Scrollbar::new("command-bar", &state.command, Axis::Vertical);
    let scrolled = div()
        .id("command")
        .max_h(WRAPPED * lines as f32)
        .overflow_y_scroll()
        .track_scroll(&state.command)
        .child(text.to_owned());
    let shown = div()
        .relative()
        .child(scrolled)
        .child(div().absolute().top_0().bottom_0().right(-INSET).child(bar));
    command(text, shown, cx).flex_none()
}

/// Facts in two columns, those that are too long on lines of their own, and then where
/// the row is and what it runs.
pub(super) fn known(details: &Details, cx: &App) -> Div {
    let long = |fact: &&Fact| fact.label.len() + fact.value.chars().count() > SHORT;
    let (whole, short): (Vec<&Fact>, Vec<&Fact>) = details.facts.iter().partition(long);
    let (first, second) = short.split_at(short.len().div_ceil(2));
    // Ruled off while more follow under them.
    let facts = |facts: &[&Fact], more: bool| {
        let last = facts.len().saturating_sub(1);
        let drawn = facts.iter().enumerate();
        column()
            .flex_1()
            .min_w_0()
            .children(drawn.map(|(at, found)| fact(found, at < last || more, cx)))
    };
    let more = !whole.is_empty();
    column()
        .gap(APART)
        .text_size(cx.theme().text_size(TextSize::Xs))
        .child(
            column()
                .child(
                    div()
                        .flex()
                        .gap_4()
                        .child(facts(first, more || first.len() > second.len()))
                        .child(facts(second, more)),
                )
                .child(facts(&whole, false)),
        )
        .children(details.lists.iter().map(|found| list(found, cx)))
}

fn fact(fact: &Fact, ruled: bool, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .min_h(LINE)
        .when(ruled, |fact| fact.border_b_1().border_color(colors.border))
        .child(quiet(fact.label, cx).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_right()
                .child(cut_at_start(&fact.value)),
        )
        .into_any_element()
}

/// The container's image and Compose identity, above its member processes.
pub(super) fn docker(details: &Details, cx: &App) -> Option<Div> {
    if details.kind != syswatch_core::procs::Kind::Container {
        return None;
    }
    let mut fields = details
        .facts
        .iter()
        .filter(|f| matches!(f.label, "Image" | "Compose project" | "Compose service"))
        .peekable();
    fields.peek()?;
    let mut section = column()
        .flex_none()
        .text_size(cx.theme().text_size(TextSize::Xs))
        .debug_selector(|| "docker-metadata".into());
    while let Some(field) = fields.next() {
        section = section.child(fact(field, fields.peek().is_some(), cx));
    }
    Some(section)
}

fn list(list: &List, cx: &App) -> AnyElement {
    let items = list.items.iter().enumerate().map(|(at, item)| {
        let id = SharedString::from(format!("{}-{at}", list.label));
        match list.of {
            Items::Names => div().child(Ellipsis::new(item.clone())),
            Items::Command => copied(id, item, well(cx).child(item.clone())),
            Items::Paths => copied(id, item, cut_at_start(item)),
        }
    });
    column()
        .gap_1()
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(cx.theme().colors.fg_muted)
                .child(list.label),
        )
        .children(items)
        .children((list.more > 0).then(|| quiet(format!("and {} more", list.more), cx)))
        .into_any_element()
}

/// Text with a button, shown under the pointer, that copies it.
fn copied(id: SharedString, text: &str, shown: Div) -> Div {
    div()
        .group(id.clone())
        .debug_selector({
            let id = id.clone();
            move || format!("details-copy-{id}")
        })
        .relative()
        .child(shown.w_full())
        .child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .invisible()
                .group_hover(id.clone(), |button| button.visible())
                .child(CopyButton::new(id, text.to_owned())),
        )
}
