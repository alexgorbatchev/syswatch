//! What the chosen rows are, beside the list they are in.

use ely_core::buttons::CopyButton;
use ely_core::primitives::IconName;
use ely_core::theme::{ActiveTheme as _, Radius, TextSize};
use ely_core::typography::Ellipsis;
use gpui::{
    div, prelude::*, px, relative, AnyElement, App, Div, FontWeight, Hsla, Pixels, ScrollHandle,
    SharedString,
};
use syswatch_core::procs::{Busy, Details, Fact, Items, List, Part, Used};
use syswatch_core::series::Series;

use crate::components::{chart, quiet, scrolled, Panel, Trace};
use crate::layout::{DETAILS_BELOW, GAP, SIDEBAR};
use crate::theme::{tone, Hue};

/// The row's icon.
const ICON: Pixels = px(32.);
const CHART: Pixels = px(56.);
/// Between the parts.
const APART: Pixels = px(16.);
/// The least a column of the details under a list takes.
const COLUMN: Pixels = px(230.);
/// Clear of the scrollbar.
const CLEAR: Pixels = px(14.);
/// A fact's line.
const FACT: Pixels = px(24.);

/// Whether a window this wide has the details beside a list, not under it.
pub(super) fn beside(width: Pixels) -> bool {
    width >= crate::layout::ROOM_FOR_SIDEBAR
}

/// The width a list gets in a window this wide.
pub(super) fn list_width(width: Pixels) -> Pixels {
    match beside(width) {
        true => width - SIDEBAR - GAP,
        false => width,
    }
}

/// `list` with its details, and the CPU history of what they are of.
pub(super) fn with(
    list: Panel,
    details: &Details,
    history: Option<Series>,
    scroll: &ScrollHandle,
    width: Pixels,
    cx: &App,
) -> Div {
    let space = div().flex().size_full().gap(GAP);
    match beside(width) {
        true => {
            let parts = parts(details, history, cx);
            let content = column().gap(APART).pr(CLEAR).children(parts);
            space.child(list.flex_1().h_full()).child(
                panel(details, content, scroll, cx)
                    .flex_none()
                    .w(SIDEBAR)
                    .h_full(),
            )
        }
        false => {
            // Next to each other where there is little height.
            let mut parts = parts(details, history, cx).into_iter();
            let first = column()
                .min_w(px(280.))
                .gap_2()
                .children(parts.by_ref().take(2));
            let columns = std::iter::once(first).chain(parts.map(|part| column().child(part)));
            let content = div()
                .flex()
                .flex_wrap()
                .gap(APART)
                .pr(CLEAR)
                .children(columns.map(|column| {
                    column
                        .flex_grow(1.)
                        .flex_shrink(1.)
                        .flex_basis(COLUMN)
                        .min_w_0()
                }));
            space
                .flex_col()
                .child(list.flex_1().w_full().min_h_0())
                .child(
                    panel(details, content, scroll, cx)
                        .flex_none()
                        .w_full()
                        .h(DETAILS_BELOW),
                )
        }
    }
}

fn panel(details: &Details, content: Div, scroll: &ScrollHandle, cx: &App) -> Panel {
    let theme = cx.theme();
    Panel::new("Details")
        .icon(IconName::Info, theme.colors.fg_muted)
        .note(details.kind.clone())
        .child(div().flex_1().min_h_0().child(scrolled(
            "details",
            scroll,
            content.text_size(theme.text_size(TextSize::Xs)),
        )))
}

fn column() -> Div {
    div().flex().flex_col()
}

/// What there is to tell, the most important first.
fn parts(details: &Details, history: Option<Series>, cx: &App) -> Vec<AnyElement> {
    let mut parts = vec![heading(details, cx).into_any_element()];
    if !details.used.is_empty() {
        parts.push(usage(&details.used, history, cx).into_any_element());
    }
    if !details.machines.is_empty() {
        let machines = details.machines.iter().map(|part| machine(part, cx));
        let part = titled("Computers", cx).gap_2().children(machines);
        parts.push(part.into_any_element());
    }
    if !details.busiest.is_empty() {
        let busiest = details.busiest.iter().map(|found| busy(found, cx));
        let part = titled("Busiest", cx).gap_2().children(busiest);
        parts.push(part.into_any_element());
    }
    if !details.facts.is_empty() {
        let last = details.facts.len() - 1;
        let facts = details.facts.iter().enumerate();
        let facts = facts.map(|(at, found)| fact(found, at == last, cx));
        parts.push(column().children(facts).into_any_element());
    }
    parts.extend(details.lists.iter().map(|found| list(found, cx)));
    parts
}

/// The row's icon and its whole name.
fn heading(details: &Details, cx: &App) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let (name, place) = match details.title.starts_with(['/', '~']) {
        true => split(&details.title),
        false => (&*details.title, None),
    };
    div()
        .flex()
        .items_center()
        .gap_2p5()
        .children(details.icon.map(|icon| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(ICON)
                .rounded(theme.radius(Radius::Md))
                .border_1()
                .border_color(colors.border)
                .bg(colors.sunken)
                .text_size(theme.text_size(TextSize::Lg))
                .text_color(colors.fg_muted)
                .child(icon.to_string())
        }))
        .child(
            column()
                .debug_selector(|| "details-title".into())
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(theme.text_size(TextSize::Md))
                        .font_weight(FontWeight::BOLD)
                        // Paths get one line each for their name and their place.
                        .map(|title| match place {
                            Some(_) => title.child(Ellipsis::new(name.to_owned())),
                            None => title.child(name.to_owned()),
                        }),
                )
                .children(place.map(|place| ending(place, cx))),
        )
}

/// A path on one line, cut at its start where it does not fit.
fn ending(path: &str, cx: &App) -> Div {
    div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .text_color(cx.theme().colors.fg_subtle)
        .child(path.to_owned())
}

/// A part's title over it.
fn titled(title: &'static str, cx: &App) -> Div {
    let theme = cx.theme();
    column().child(
        div()
            .font_weight(FontWeight::BOLD)
            .text_color(theme.colors.fg_muted)
            .child(title),
    )
}

/// A bar filled to `share` of its width, and how thick it is.
fn bar(share: f32, color: Hsla, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    div()
        .h(px(4.))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(colors.border)
        .child(
            div()
                .h_full()
                .w(relative(share.clamp(0., 1.)))
                .rounded_full()
                .bg(color),
        )
}

/// Something set into the panel.
fn well(cx: &App) -> Div {
    let theme = cx.theme();
    column()
        .p_2p5()
        .rounded(theme.radius(Radius::Md))
        .border_1()
        .border_color(theme.colors.border)
        .bg(theme.colors.sunken)
}

fn hue(label: &str) -> Hue {
    match label {
        "Memory" => Hue::Memory,
        _ => Hue::Cpu,
    }
}

/// How much is used, side by side, over how that was.
fn usage(used: &[Used], history: Option<Series>, cx: &App) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let tiles = used.iter().map(|used| {
        let label = used.label;
        well(cx)
            .debug_selector(move || format!("details-{label}"))
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(quiet(label, cx))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(theme.text_size(TextSize::Lg))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tone(used.tone, colors))
                    .child(used.value.clone()),
            )
            .children(used.share.map(|share| {
                let color = match used.tone {
                    syswatch_core::tone::Tone::Primary => hue(label).color(colors),
                    on => tone(on, colors),
                };
                bar(share, color, cx)
            }))
            .children((!used.of.is_empty()).then(|| {
                div()
                    .text_color(colors.fg_subtle)
                    .child(Ellipsis::new(used.of.clone()))
            }))
    });
    column()
        .gap_2()
        .child(div().flex().gap_2().children(tiles))
        .children(history.map(|history| {
            let trace = Trace::up(history, Hue::Cpu.color(colors));
            well(cx)
                .debug_selector(|| "details-history".into())
                .gap_1()
                .child(quiet("CPU history", cx))
                .child(div().h(CHART).child(chart([trace], Some(colors.border))))
        }))
}

fn fact(fact: &Fact, last: bool, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .min_h(FACT)
        .py(px(3.))
        .when(!last, |fact| fact.border_b_1().border_color(colors.border))
        .child(quiet(fact.label, cx).flex_none())
        .child(div().min_w_0().text_right().child(fact.value.clone()))
        .into_any_element()
}

/// A name, something quiet beside it and a value over a bar.
fn measured(name: &str, beside: String, value: String, color: Hsla, bar: Div, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    column()
        .gap_1()
        .child(
            div()
                .flex()
                .gap_2()
                .child(div().min_w_0().child(Ellipsis::new(name.to_owned())))
                .child(div().flex_none().text_color(colors.fg_subtle).child(beside))
                .child(div().flex_1())
                .child(div().flex_none().text_color(color).child(value)),
        )
        .child(bar)
}

fn busy(found: &Busy, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let bar = bar(found.share, Hue::Cpu.color(colors), cx);
    let (pid, cpu) = (found.pid.to_string(), found.cpu.clone());
    measured(&found.name, pid, cpu, colors.fg, bar, cx)
}

fn machine(part: &Part, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let color = match part.tone {
        syswatch_core::tone::Tone::Good => colors.fg,
        on => tone(on, colors),
    };
    let bar = bar(part.share, Hue::Cpu.color(colors), cx);
    let beside = match part.count {
        1 => format!("{}, 1 process", part.memory),
        count => format!("{}, {count} processes", part.memory),
    };
    measured(&part.name, String::new(), part.cpu.clone(), color, bar, cx).child(quiet(beside, cx))
}

/// What a path ends with, and where that is.
fn split(path: &str) -> (&str, Option<&str>) {
    match path.rsplit_once('/') {
        Some((_, "")) | None => (path, None),
        Some(("", name)) => (name, Some("/")),
        Some((place, name)) => (name, Some(place)),
    }
}

fn list(list: &List, cx: &App) -> AnyElement {
    let items = list.items.iter().enumerate().map(|(at, item)| {
        let id = SharedString::from(format!("{}-{at}", list.label));
        match list.of {
            Items::Names => div().child(Ellipsis::new(item.clone())),
            Items::Command => copied(id, item, well(cx).child(item.clone())),
            Items::Paths => {
                let (name, place) = split(item);
                let path = column()
                    .child(Ellipsis::new(name.to_owned()))
                    .children(place.map(|place| ending(place, cx)));
                copied(id, item, path)
            }
        }
    });
    titled(list.label, cx)
        .gap_2()
        .children(items)
        .children((list.more > 0).then(|| quiet(format!("and {} more", list.more), cx)))
        .into_any_element()
}

/// Text with a button, shown under the pointer, that copies it.
fn copied(id: SharedString, text: &str, shown: Div) -> Div {
    div()
        .group(id.clone())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_split_before_what_they_end_with() {
        assert_eq!(split("/usr/bin/zsh"), ("zsh", Some("/usr/bin")));
        assert_eq!(split("~/src"), ("src", Some("~")));
        assert_eq!(split("/tmp"), ("tmp", Some("/")));
        for whole in ["~", "/", "/odd/", "name"] {
            assert_eq!(split(whole), (whole, None));
        }
    }
}
