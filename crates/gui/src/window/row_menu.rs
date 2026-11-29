//! What a process row's menu offers.

use std::path::PathBuf;

use ely_core::menus::{Menu, MenuItem};
use ely_core::primitives::IconName;
use gpui::{App, ClipboardItem, Entity};
use syswatch_core::procs::Subject;
use syswatch_core::signal::Signal;

use super::processes::Processes;

/// What a process row's menu asks of the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    End {
        signal: Signal,
        subject: Subject,
    },
    /// Open a folder in the system's file manager.
    Open(PathBuf),
    /// Show a file there.
    Reveal(PathBuf),
}

/// Where the row's machine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// Its files are this machine's.
    Here,
    Elsewhere,
    /// On a machine that cannot be told anything now.
    Unreachable,
}

/// The name of the system's file manager.
const FILES: &str = if cfg!(target_os = "macos") {
    "Finder"
} else {
    "Files"
};

pub(super) fn menu(subject: &Subject, place: Place, view: &Entity<Processes>) -> Menu {
    let mut menu = Menu::new();
    if let Some(open) = subject.open {
        let item = |label: &'static str, expanded: bool, all: bool| {
            let (view, key) = (view.clone(), subject.key.clone());
            MenuItem::new(label).on_click(move |_, cx| {
                view.update(cx, |view, cx| view.expand(&key, expanded, all, cx));
            })
        };
        menu = menu
            .item(match open {
                true => item("Collapse", false, false),
                false => item("Expand", true, false),
            })
            .item(item("Expand All", true, true))
            .item(item("Collapse All", false, true))
            .separator();
    }
    menu = menu.item(MenuItem::submenu("Copy", copies(subject)).icon(IconName::Copy));
    if place == Place::Here {
        let item = |label: String, icon: IconName, asked: Asked| {
            let view = view.clone();
            MenuItem::new(label).icon(icon).on_click(move |_, cx| {
                view.update(cx, |_, cx| cx.emit(asked.clone()));
            })
        };
        if let Some(folder) = &subject.folder {
            menu = menu.item(item(
                "Open Folder".into(),
                IconName::FolderOpen,
                Asked::Open(folder.into()),
            ));
        }
        if let Some(program) = &subject.executable {
            menu = menu.item(item(
                format!("Show Program in {FILES}"),
                IconName::Search,
                Asked::Reveal(program.into()),
            ));
        }
    }
    let count = subject.targets.len();
    let end = |signal, verb: &str, icon| {
        let label = match subject.targets.as_slice() {
            [target] => format!("{verb} {}…", target.name),
            _ => format!("{verb} {count} Processes…"),
        };
        let (view, subject) = (view.clone(), subject.clone());
        MenuItem::new(label)
            .icon(icon)
            .disabled(place == Place::Unreachable)
            .on_click(move |_, cx| {
                let asked = Asked::End {
                    signal,
                    subject: subject.clone(),
                };
                view.update(cx, |_, cx| cx.emit(asked));
            })
    };
    menu.separator()
        .item(end(Signal::Terminate, "Terminate", IconName::X))
        .item(end(Signal::Kill, "Force Quit", IconName::OctagonAlert))
}

fn copies(subject: &Subject) -> Menu {
    let item = |menu: Menu, label: &'static str, text: Option<String>| match text {
        None => menu,
        Some(text) => menu.item(MenuItem::new(label).on_click(move |_, cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        })),
    };
    let menu = item(Menu::new(), "Name", Some(subject.label.clone()));
    let menu = item(menu, "PID", subject.pid.map(|pid| pid.to_string()));
    let menu = item(menu, "Command", subject.command.clone());
    let menu = item(menu, "Program Path", subject.executable.clone());
    item(menu, "Folder Path", subject.folder.clone())
}

/// What ending `subject` is called and what it does, for its confirmation.
pub(super) fn question(signal: Signal, subject: &Subject, machine: &str) -> (String, String) {
    let verb = match signal {
        Signal::Terminate => "Terminate",
        Signal::Kill => "Force quit",
    };
    let count = subject.targets.len();
    let (title, who) = match subject.targets.as_slice() {
        [target] => (
            format!("{verb} {}?", target.name),
            format!("Process {} on {machine}", target.pid),
        ),
        _ => (
            format!("{verb} {count} processes?"),
            format!("Every process in {} on {machine}", subject.label),
        ),
    };
    let what = match signal {
        Signal::Terminate => "will be asked to exit. Unsaved work may be lost.",
        Signal::Kill => "will end at once, without saving anything.",
    };
    (title, format!("{who} {what}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use syswatch_core::process_tree::RowKey;
    use syswatch_core::signal::Target;

    fn subject(names: &[&str]) -> Subject {
        Subject {
            key: RowKey::Container("x".into()),
            label: "owner/repo".into(),
            targets: names
                .iter()
                .zip(7..)
                .map(|(name, pid)| Target {
                    pid,
                    start: None,
                    name: (*name).into(),
                })
                .collect(),
            pid: None,
            command: None,
            executable: None,
            folder: None,
            open: None,
        }
    }

    #[test]
    fn questions_name_what_ends_and_where() {
        assert_eq!(
            question(Signal::Terminate, &subject(&["zed"]), "box"),
            (
                "Terminate zed?".into(),
                "Process 7 on box will be asked to exit. Unsaved work may be lost.".into()
            )
        );
        assert_eq!(
            question(Signal::Kill, &subject(&["zed", "helper"]), "box"),
            (
                "Force quit 2 processes?".into(),
                "Every process in owner/repo on box will end at once, without saving anything."
                    .into()
            )
        );
    }
}
