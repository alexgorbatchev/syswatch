//! What tells more of something pointed at.

use std::rc::Rc;

use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, IconSize, Radius, TextSize};
use gpui::{div, prelude::*, px, AnyView, App, Context, Div, FontWeight, Pixels, Render, Window};
use syswatch_core::folds::Folded;
use syswatch_core::process_tree::RowKey;
use syswatch_core::procs::Details;

use super::facts::known;
use super::tiles::{own, tiles, LOW};
use super::tree::{cpu, memory, MEMORY};
use super::{column, cut_at_start, Source};
use crate::components::quiet;

const WIDTH: Pixels = px(360.);

struct Tip(Rc<dyn Fn(&App) -> Div>);

pub(super) fn tip(
    content: impl Fn(&App) -> Div + 'static,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let content: Rc<dyn Fn(&App) -> Div> = Rc::new(content);
    move |_, cx| {
        let content = content.clone();
        cx.new(|_| Tip(content)).into()
    }
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let colors = &theme.colors;
        // Clear of the pointer.
        div().pt_2().pl_2().child(
            div()
                .debug_selector(|| "tip".into())
                .w(WIDTH)
                .p_3()
                .rounded(theme.radius(Radius::Md))
                .border_1()
                .border_color(colors.border_strong)
                .bg(colors.overlay)
                // It is drawn outside of what has the window's font.
                .font_family(theme.font_family.clone())
                .text_color(colors.fg)
                .text_size(theme.text_size(TextSize::Xs))
                .shadow_lg()
                .child((self.0)(cx)),
        )
    }
}

/// A name, and quietly what it is the name of.
fn named(name: &str, of: &'static str, cx: &App) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .font_weight(FontWeight::BOLD)
                .child(cut_at_start(name)),
        )
        .child(quiet(of, cx).flex_none())
}

/// Tells what a row is, what it used and all that is known of it. A computer tells
/// what the row in the details is and uses there.
pub(super) fn of_row(
    key: RowKey,
    machine: Option<String>,
    computer: Option<String>,
    source: &Source,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let (about, recent) = (source.about.clone(), source.recent.clone());
    move |window, cx| {
        let found = about(machine.as_deref(), &key, cx);
        let used = recent(machine.as_deref(), &key, cx);
        let computer = computer.clone();
        tip(move |cx| {
            let Some(found) = &found else {
                return column()
                    .debug_selector(|| "tip-ended".into())
                    .child("It has ended.");
            };
            let name = match &computer {
                Some(computer) => named(computer, "Computer", cx),
                None => named(&found.title, found.kind.name(), cx),
            };
            let meters = own(&found.used, used.as_ref(), &cx.theme().colors);
            // What is in a tooltip cannot be copied.
            let found = found.clone().without_command();
            let more: Details = match computer {
                // Its programs are its rows, a press away.
                Some(_) => found.without_programs(),
                None => found.clone(),
            };
            column()
                .gap_2()
                .child(name)
                .child(tiles(meters, LOW, cx))
                .child(known(&more, cx))
        })(window, cx)
    }
}

/// Tells of programs that each started the next: every one, with its PID and what it
/// uses by itself.
pub(super) fn of_chain(folded: Folded) -> impl Fn(&mut Window, &mut App) -> AnyView {
    tip(move |cx| {
        let colors = &cx.theme().colors;
        let line = |at: usize, name: Div, pid: String, cpu: Div, memory: Div| {
            let arrow = Icon::new(IconName::CornerDownRight)
                .size(IconSize::Xs)
                .color(colors.fg_subtle);
            let end = |width: Pixels| div().flex().flex_none().justify_end().w(width);
            div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(22.))
                .child(
                    div()
                        .flex_none()
                        .w(px(12.))
                        .children((at > 0).then_some(arrow)),
                )
                .child(name.flex_1().min_w_0())
                .child(
                    end(px(46.))
                        .whitespace_nowrap()
                        .text_color(colors.fg_subtle)
                        .child(pid),
                )
                .child(end(px(32.)).child(cpu))
                .child(end(MEMORY).child(memory))
        };
        let own = folded.through.iter().enumerate().map(|(at, link)| {
            let own = &link.own;
            let pid = own.pid.map_or_else(String::new, |pid| pid.to_string());
            // As its row in the list is called.
            let name = cut_at_start(&link.group.text());
            line(at, name, pid, cpu(own, cx), memory(own, cx))
        });
        let last = &folded.row;
        // The last one is the row, with all that it started.
        let end = line(
            folded.through.len(),
            cut_at_start(&last.text()),
            format!("\u{d7}{}", last.count),
            cpu(last, cx),
            memory(last, cx),
        );
        column()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(cut_at_start(&folded.text())),
            )
            .child(quiet("Each started the next. What each uses itself:", cx))
            .child(column().children(own).child(end))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn tooltips_have_the_font_of_the_app(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| crate::init(cx).expect("the app"));
        let (seen, found) = std::sync::mpsc::channel();
        cx.add_window(move |_, _| {
            Tip(Rc::new(move |_| {
                let seen = seen.clone();
                let text = gpui::canvas(
                    move |_, window, _| seen.send(window.text_style().font_family),
                    |_, _, _, _| (),
                );
                div().child(text)
            }))
        });
        cx.run_until_parked();
        assert_eq!(found.recv().expect("a tooltip"), crate::FONT);
    }
}
