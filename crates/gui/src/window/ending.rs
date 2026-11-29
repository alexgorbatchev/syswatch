//! Ending processes, once that is confirmed.

use ely_core::buttons::{Button, ButtonVariant};
use ely_core::menus::{Menu, MenuItem};
use ely_core::overlays::Dialog;
use ely_core::primitives::IconName;
use gpui::{prelude::*, AnyElement, App, Entity};
use syswatch_core::signal::{Signal, Target};

use super::MainWindow;
use crate::components::message;
use crate::monitor::Monitor;

/// Processes named one by one.
const NAMED: usize = 4;

/// Processes of one machine.
pub(super) struct On {
    pub name: String,
    pub monitor: Entity<Monitor>,
    pub targets: Vec<Target>,
}

/// Processes that are to end.
pub(super) struct Ending {
    pub signal: Signal,
    /// What the rows that stand for them are called, and how many there are.
    pub label: String,
    pub rows: usize,
    pub on: Vec<On>,
}

/// The items that end `targets`, put to `ask`.
pub(super) fn items<'a>(
    menu: Menu,
    targets: impl Iterator<Item = &'a Target> + Clone,
    allowed: bool,
    ask: impl Fn(Signal, &mut App) + Clone + 'static,
) -> Menu {
    let count = targets.clone().count();
    let end = |signal, verb: &str, icon| {
        let label = match (count, targets.clone().next()) {
            (1, Some(target)) => format!("{verb} {}…", target.name),
            _ => format!("{verb} {count} Processes…"),
        };
        let ask = ask.clone();
        MenuItem::new(label)
            .icon(icon)
            .disabled(!allowed)
            .on_click(move |_, cx| ask(signal, cx))
    };
    menu.item(end(Signal::Terminate, "Terminate", IconName::X))
        .item(end(Signal::Kill, "Force Quit", IconName::OctagonAlert))
}

/// What is asked, and what would happen.
fn question(ending: &Ending) -> (String, String) {
    let verb = match ending.signal {
        Signal::Terminate => "Terminate",
        Signal::Kill => "Force quit",
    };
    let targets = || ending.on.iter().flat_map(|on| &on.targets);
    let count = targets().count();
    let wheres: Vec<_> = match ending.on.as_slice() {
        [on] => vec![on.name.clone()],
        several => several
            .iter()
            .map(|on| format!("{} ({})", on.name, on.targets.len()))
            .collect(),
    };
    let on = wheres.join(", ");
    let (title, who) = match (count, targets().next()) {
        (1, Some(target)) => (
            format!("{verb} {}?", target.name),
            format!("Process {} on {on}", target.pid),
        ),
        _ => {
            let who = match ending.rows {
                0 | 1 => format!("Every process in {}", ending.label),
                _ => named(targets()),
            };
            (
                format!("{verb} {count} processes?"),
                format!("{who} on {on}"),
            )
        }
    };
    let what = match ending.signal {
        Signal::Terminate => "will be asked to exit. Unsaved work may be lost.",
        Signal::Kill => "will end at once, without saving anything.",
    };
    (title, format!("{who} {what}"))
}

/// The first names, each once, and how many processes have others.
fn named<'a>(targets: impl Iterator<Item = &'a Target>) -> String {
    let mut names: Vec<(&str, usize)> = Vec::new();
    for target in targets {
        match names.iter_mut().find(|(name, _)| *name == target.name) {
            Some((_, count)) => *count += 1,
            None => names.push((&target.name, 1)),
        }
    }
    let more: usize = names.iter().skip(NAMED).map(|(_, count)| count).sum();
    let mut told: Vec<_> = names
        .iter()
        .take(NAMED)
        .map(|(name, count)| match count {
            1 => (*name).to_owned(),
            count => format!("{name} ×{count}"),
        })
        .collect();
    if more > 0 {
        told.push(format!("{more} more"));
    }
    match told.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
        None => String::new(),
    }
}

pub(super) fn dialog(ending: &Ending, main: &Entity<MainWindow>, cx: &App) -> AnyElement {
    let (title, what) = question(ending);
    let signal = ending.signal;
    let verb = match signal {
        Signal::Terminate => "Terminate",
        Signal::Kill => "Force Quit",
    };
    let on: Vec<_> = ending
        .on
        .iter()
        .map(|on| (on.monitor.clone(), on.targets.clone()))
        .collect();
    let main = main.clone();
    Dialog::new("end", title, move |_, cx| {
        main.update(cx, |main, cx| main.close_dialog(cx));
    })
    .child(message(what, cx))
    .action(|close| {
        Button::new("end-cancel", "Cancel")
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, window, cx| close(window, cx))
    })
    .action(move |close| {
        Button::new("end-confirm", verb)
            .variant(ButtonVariant::Danger)
            .on_click(move |_, window, cx| {
                close(window, cx);
                for (monitor, targets) in &on {
                    monitor.update(cx, |monitor, cx| {
                        monitor.signal(signal, targets.clone(), cx);
                    });
                }
            })
    })
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    fn targets(names: &[&str]) -> Vec<Target> {
        let targets = names.iter().zip(7..);
        targets
            .map(|(name, pid)| Target {
                pid,
                start: None,
                name: (*name).into(),
            })
            .collect()
    }

    #[gpui::test]
    fn questions_name_what_ends_and_where(cx: &mut TestAppContext) {
        let monitor = cx.new(|_| Monitor::default());
        let asked = |signal, rows, on: &[(&str, &[&str])]| {
            question(&Ending {
                signal,
                label: "owner/repo".into(),
                rows,
                on: on
                    .iter()
                    .map(|(name, names)| On {
                        name: (*name).into(),
                        monitor: monitor.clone(),
                        targets: targets(names),
                    })
                    .collect(),
            })
        };
        assert_eq!(
            asked(Signal::Terminate, 1, &[("box", &["zed"])]),
            (
                "Terminate zed?".into(),
                "Process 7 on box will be asked to exit. Unsaved work may be lost.".into()
            )
        );
        assert_eq!(
            asked(Signal::Kill, 1, &[("box", &["zed", "helper"])]),
            (
                "Force quit 2 processes?".into(),
                "Every process in owner/repo on box will end at once, without saving anything."
                    .into()
            )
        );
        assert_eq!(
            asked(
                Signal::Kill,
                3,
                &[("box", &["zed", "node", "node"]), ("web", &["zed"])]
            ),
            (
                "Force quit 4 processes?".into(),
                "zed ×2 and node ×2 on box (3), web (1) will end at once, without saving anything."
                    .into()
            )
        );
        let (_, many) = asked(
            Signal::Kill,
            6,
            &[("box", &["a", "b", "c", "d", "e", "f", "f"])],
        );
        assert!(many.starts_with("a, b, c, d and 3 more on box "), "{many}");
    }
}
