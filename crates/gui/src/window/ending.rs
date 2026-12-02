//! Signals, their confirmation where needed, and their results.

use ely_core::buttons::{Button, ButtonVariant};
use ely_core::overlays::Dialog;
use ely_core::primitives::{Icon, IconName, Tooltip};
use ely_core::theme::{ActiveTheme as _, IconSize, TextSize};
use gpui::{div, prelude::*, AnyElement, App, Div, Entity, FocusHandle, Hsla};
use gpui_components::{Menu, MenuItem};
use syswatch_core::signal::{Signal, Target};
use syswatch_core::tone::Tone;

use super::MainWindow;
use crate::components::marked_message;
use crate::monitor::{Monitor, Termination};

/// Processes named one by one.
const NAMED: usize = 4;

/// Processes of one machine.
#[derive(Clone)]
pub struct On {
    pub name: String,
    pub monitor: Entity<Monitor>,
    pub targets: Vec<Target>,
}

/// Processes that are to be signalled.
#[derive(Clone)]
pub struct Ending {
    pub signal: Signal,
    /// What the rows that stand for them are called, and how many there are.
    pub label: String,
    pub rows: usize,
    pub on: Vec<On>,
}

impl Ending {
    pub(super) fn send(&self, cx: &mut App) {
        for on in &self.on {
            on.monitor.update(cx, |monitor, cx| {
                monitor.signal(self.signal, on.targets.clone(), cx);
            });
        }
    }
}

pub(super) fn mark(state: &Termination, color: impl Fn(Tone) -> Hsla, cx: &App) -> Div {
    let mark = div().flex().items_center().flex_none().ml_2().gap_1();
    match state {
        Termination::Sending | Termination::Waiting(_) => mark
            .debug_selector(|| "termination-pending".into())
            .text_color(color(Tone::Warn))
            .text_size(cx.theme().text_size(TextSize::Xs))
            .child(
                Icon::new(IconName::Clock)
                    .size(IconSize::Sm)
                    .color(color(Tone::Warn)),
            )
            .child("Terminating…"),
        Termination::Failed { process, reason } => {
            let title = format!("Could not terminate {process}");
            let reason = reason.clone();
            mark.child(
                div()
                    .id("termination-failed")
                    .debug_selector(|| "termination-failed".into())
                    .tooltip(Tooltip::rich(move |_, cx| {
                        div()
                            .debug_selector(|| "termination-reason".into())
                            .font_family(cx.theme().font_family.clone())
                            .flex()
                            .flex_col()
                            .child(title.clone())
                            .child(reason.clone())
                            .into_any_element()
                    }))
                    .child(
                        Icon::new(IconName::Info)
                            .size(IconSize::Sm)
                            .color(color(Tone::Critical)),
                    ),
            )
        }
    }
}

/// What a signal is called.
pub struct Words {
    /// On its item, and on its button unless the question names the signal.
    pub label: &'static str,
    /// What it means, and what programs usually do on it.
    pub meaning: &'static str,
    /// Before the processes, in a question.
    asking: &'static str,
    /// After them, saying what would happen.
    effect: &'static str,
    /// Once it was sent, with their count for `{}`.
    sent: &'static str,
}

/// What is said of `signal`, but for its name.
pub fn words(signal: Signal) -> Words {
    let (label, meaning, asking, effect, sent) = match signal {
        Signal::Terminate => (
            "Terminate",
            "Asks a process to exit. Most programs clean up first, though unsaved work \
             may be lost.",
            "Terminate",
            "will be asked to exit. Unsaved work may be lost.",
            "Asked {} to exit",
        ),
        Signal::Kill => (
            "Force Quit",
            "Ends a process at once, without saving anything. No program can catch or \
             ignore it.",
            "Force quit",
            "will end at once, without saving anything.",
            "Ended {}",
        ),
        Signal::Interrupt => (
            "Interrupt",
            "Interrupts a process, as Ctrl-C does in a terminal. Most programs exit.",
            "Interrupt",
            "will be interrupted, as by Ctrl-C. Most programs exit.",
            "Sent SIGINT to {}",
        ),
        Signal::HangUp => (
            "Hang Up",
            "Tells a process that its terminal closed. Many services reload their \
             configuration, and most other programs exit.",
            "Send SIGHUP to",
            "will be told that the terminal closed. Many services reload their \
             configuration. Other programs exit.",
            "Sent SIGHUP to {}",
        ),
        Signal::Quit => (
            "Quit with Core Dump",
            "Asks a process to quit, as Ctrl-\\ does in a terminal. Most programs end \
             without saving anything, and may leave a core dump.",
            "Send SIGQUIT to",
            "will end without saving anything, and may leave a core dump.",
            "Sent SIGQUIT to {}",
        ),
        Signal::Abort => (
            "Abort",
            "Ends a process as if it had crashed. Most programs save nothing, and may \
             leave a core dump.",
            "Abort",
            "will end as if it had crashed, and may leave a core dump.",
            "Sent SIGABRT to {}",
        ),
        Signal::Pause => (
            "Pause",
            "Halts a process until it is resumed, and it answers nothing meanwhile. No \
             program can catch or ignore it.",
            "Pause",
            "will halt until resumed, and answer nothing meanwhile.",
            "Paused {}",
        ),
        Signal::Resume => (
            "Resume",
            "Lets a paused process go on where it halted. Most programs that are not \
             paused take no notice.",
            "Resume",
            "will go on after being paused.",
            "Resumed {}",
        ),
        Signal::User1 => (
            "User Signal 1",
            "Does what a program has this signal for, such as opening its logs anew. \
             A program that has nothing for it ends.",
            "Send SIGUSR1 to",
            "will do what the program has this signal for. One that has nothing for it ends.",
            "Sent SIGUSR1 to {}",
        ),
        Signal::User2 => (
            "User Signal 2",
            "Does what a program has this second signal of its own for. A program that \
             has nothing for it ends.",
            "Send SIGUSR2 to",
            "will do what the program has this signal for. One that has nothing for it ends.",
            "Sent SIGUSR2 to {}",
        ),
    };
    Words {
        label,
        meaning,
        asking,
        effect,
        sent,
    }
}

/// What can be sent, in runs of what belongs together.
pub const OFFERED: [&[Signal]; 4] = [
    &[Signal::Terminate, Signal::Kill],
    &[
        Signal::Interrupt,
        Signal::HangUp,
        Signal::Quit,
        Signal::Abort,
    ],
    &[Signal::Pause, Signal::Resume],
    &[Signal::User1, Signal::User2],
];

/// What sets it apart from the others in the menu.
pub fn icon(signal: Signal) -> Option<IconName> {
    match signal {
        Signal::Terminate => Some(IconName::X),
        Signal::Kill => Some(IconName::OctagonAlert),
        Signal::Pause => Some(IconName::Pause),
        Signal::Resume => Some(IconName::Play),
        _ => None,
    }
}

/// What confirms the question.
pub fn button(signal: Signal) -> &'static str {
    let words = words(signal);
    words.asking.strip_suffix(" to").unwrap_or(words.label)
}

/// How processes are counted.
fn counted(count: usize) -> String {
    match count {
        1 => "1 process".into(),
        _ => format!("{count} processes"),
    }
}

/// What is said once `signal` was sent to processes that all took it.
pub fn sent(signal: Signal, count: usize) -> String {
    words(signal).sent.replace("{}", &counted(count))
}

/// What is said when `refused` of `asked` processes did not take a signal.
pub fn not_sent(refused: usize, asked: usize) -> String {
    match asked {
        1 => "The process was not signalled".into(),
        _ if refused == 1 => format!("1 process of {asked} was not signalled"),
        _ => format!("{} of {asked} were not signalled", counted(refused)),
    }
}

/// The submenu that signals `targets`, put to `ask`.
pub(super) fn item<'a>(
    targets: impl Iterator<Item = &'a Target> + Clone,
    allowed: bool,
    ask: impl Fn(Signal, &mut App) + Clone + 'static,
) -> MenuItem {
    let count = targets.clone().count();
    let label = match (count, targets.clone().next()) {
        (1, Some(target)) => format!("Kill {}", target.name),
        _ => format!("Kill {count} Processes"),
    };
    let mut menu = Menu::new();
    for (at, signals) in OFFERED.iter().enumerate() {
        if at > 0 {
            menu = menu.separator();
        }
        for &signal in *signals {
            let ask = ask.clone();
            let Words { label, meaning, .. } = words(signal);
            let item = MenuItem::new(label)
                .trailing(format!("SIG{}", signal.name()))
                .tooltip(meaning)
                .on_click(move |_, cx| ask(signal, cx));
            menu = menu.item(match icon(signal) {
                Some(icon) => item.icon(icon),
                None => item,
            });
        }
    }
    MenuItem::submenu(label, menu)
        .icon(IconName::Zap)
        .disabled(!allowed)
}

/// What is asked, which processes on which machines, and what would happen to them.
pub fn question(ending: &Ending) -> (String, String, &'static str) {
    let Words { asking, effect, .. } = words(ending.signal);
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
            format!("{asking} {}?", target.name),
            format!("Process {} on {on}", target.pid),
        ),
        _ => {
            let who = match ending.rows {
                0 | 1 => format!("Every process in {}", ending.label),
                _ => named(targets()),
            };
            (
                format!("{asking} {count} processes?"),
                format!("{who} on {on}"),
            )
        }
    };
    (title, who, effect)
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

/// Asks before a signal is sent. `confirm` is the confirming button's focus: it takes focus
/// when the dialog opens, so Enter sends the signal and Tab reaches Cancel.
pub(super) fn dialog(
    ending: &Ending,
    confirm: &FocusHandle,
    main: &Entity<MainWindow>,
    cx: &App,
) -> AnyElement {
    let (title, target, effect) = question(ending);
    let signal = ending.signal;
    let verb = button(signal);
    let variant = match signal {
        Signal::Resume => ButtonVariant::Primary,
        _ => ButtonVariant::Danger,
    };
    let ending = ending.clone();
    let main = main.clone();
    let confirm = confirm.clone();
    Dialog::new("end", title, move |_, cx| {
        main.update(cx, |main, cx| main.close_dialog(cx));
    })
    .focus_first(confirm.clone())
    .child(marked_message(target, effect, cx))
    .action(|close| {
        Button::new("end-cancel", "Cancel")
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, window, cx| close(window, cx))
    })
    .action(move |close| {
        Button::new("end-confirm", verb)
            .variant(variant)
            .focus_handle(&confirm)
            .on_click(move |_, window, cx| {
                close(window, cx);
                ending.send(cx);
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

    #[test]
    fn every_signal_says_what_it_does() {
        let offered: Vec<_> = OFFERED.concat();
        assert_eq!(offered.len(), 10);
        for (at, &signal) in offered.iter().enumerate() {
            assert!(!offered[..at].contains(&signal));
            let one = words(signal);
            let sentences = one.meaning.matches(". ").count() + 1;
            assert!(sentences <= 2 && one.meaning.ends_with('.'), "{signal:?}");
            assert!(one.effect.starts_with("will ") && one.effect.ends_with('.'));
            for &other in &offered[..at] {
                let other = words(other);
                assert!(one.label != other.label && one.asking != other.asking);
                assert!(one.sent != other.sent && one.meaning != other.meaning);
            }
            // Where only the name tells what is sent, it is the right one.
            for said in [one.asking, one.sent] {
                if let Some((_, rest)) = said.split_once("SIG") {
                    assert_eq!(rest.split(' ').next(), Some(signal.name()));
                }
            }
            assert!(one.sent.contains("{}"));
        }
        assert_eq!(button(Signal::Kill), "Force Quit");
        assert_eq!(
            button(Signal::HangUp),
            "Send SIGHUP",
            "as the question says"
        );
        assert_eq!(sent(Signal::Pause, 1), "Paused 1 process");
        assert_eq!(sent(Signal::User2, 3), "Sent SIGUSR2 to 3 processes");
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
                "Process 7 on box".into(),
                "will be asked to exit. Unsaved work may be lost."
            )
        );
        assert_eq!(
            asked(Signal::Kill, 1, &[("box", &["zed", "helper"])]),
            (
                "Force quit 2 processes?".into(),
                "Every process in owner/repo on box".into(),
                "will end at once, without saving anything."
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
                "zed ×2 and node ×2 on box (3), web (1)".into(),
                "will end at once, without saving anything."
            )
        );
        assert_eq!(
            asked(Signal::HangUp, 1, &[("box", &["caddy"])]),
            (
                "Send SIGHUP to caddy?".into(),
                "Process 7 on box".into(),
                "will be told that the terminal closed. Many services reload \
                 their configuration. Other programs exit."
            )
        );
        let (_, many, _) = asked(
            Signal::Kill,
            6,
            &[("box", &["a", "b", "c", "d", "e", "f", "f"])],
        );
        assert_eq!(many, "a, b, c, d and 3 more on box");
    }
}
