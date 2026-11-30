//! What a process row's menu offers.

use std::path::PathBuf;

use ely_core::primitives::IconName;
use gpui::{App, ClipboardItem, Entity, Window};
use gpui_components::{Menu, MenuItem};
use syswatch_core::procs::{Offer, Subject};
use syswatch_core::signal::Signal;

use super::ending;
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

/// What can be done with a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Allowed {
    /// Its files are this machine's.
    pub files: bool,
    /// Its processes run, on a machine that can be told to signal them.
    pub end: bool,
}

/// The name of the system's file manager.
const FILES: &str = if cfg!(target_os = "macos") {
    "Finder"
} else {
    "Files"
};

pub(super) fn menu(
    subject: &Subject,
    offer: &Offer,
    allowed: Allowed,
    view: &Entity<Processes>,
) -> Menu {
    let mut menu = Menu::new();
    let ask = {
        let (view, subject) = (view.clone(), subject.clone());
        move |signal, cx: &mut App| {
            let subject = subject.clone();
            view.update(cx, |_, cx| cx.emit(Asked::End { signal, subject }));
        }
    };
    let targets = subject.targets.iter();
    if subject.rows > 1 {
        return copies(menu, &offer.copies).separator().item(ending::item(
            targets,
            allowed.end,
            ask,
        ));
    }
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
    menu = copies(menu, &offer.copies).separator();
    let find = {
        let (view, name) = (view.clone(), subject.label.clone());
        move |window: &mut Window, cx: &mut App| {
            view.update(cx, |view, cx| view.look_for(&name, window, cx));
        }
    };
    menu = menu.item(
        MenuItem::new("Find by This Name")
            .icon(IconName::Search)
            .on_click(find),
    );
    if let Some(parent) = offer.parent.clone() {
        let view = view.clone();
        let item = MenuItem::new("Show Parent").icon(IconName::ArrowUp);
        menu = menu.item(item.on_click(move |window, cx| {
            view.update(cx, |view, cx| view.drill(&parent, window, cx));
        }));
    }
    if allowed.files {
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
                IconName::FileText,
                Asked::Reveal(program.into()),
            ));
        }
    }
    menu.separator()
        .item(ending::item(targets, allowed.end, ask))
}

/// With what can be copied.
pub(super) fn copies(mut menu: Menu, copies: &[(&'static str, String)]) -> Menu {
    for (at, (label, text)) in copies.iter().enumerate() {
        let text = text.clone();
        let item = MenuItem::new(*label).on_click(move |_, cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        });
        menu = menu.item(match at {
            0 => item.icon(IconName::Copy),
            _ => item,
        });
    }
    menu
}
