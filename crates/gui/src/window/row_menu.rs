//! What a process row's menu offers.

use std::path::PathBuf;

use ely_core::primitives::IconName;
use gpui::{App, ClipboardItem, Entity, Keystroke, Window};
use gpui_components::{Menu, MenuItem};
use syswatch_core::procs::{Offer, Subject};
use syswatch_core::signal::Signal;

use super::ending;
use super::processes::Processes;
use crate::command::{COLLAPSE_ALL_KEYS, EXPAND_ALL_KEYS};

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
    cx: &App,
) -> Menu {
    let ask = {
        let (view, subject) = (view.clone(), subject.clone());
        move |signal, cx: &mut App| {
            let subject = subject.clone();
            view.update(cx, |_, cx| cx.emit(Asked::End { signal, subject }));
        }
    };
    let targets = subject.targets.iter();
    let mut menu = Menu::new()
        .item(ending::item(targets, allowed.end, ask))
        .separator();
    if subject.rows > 1 {
        return copies(menu, &offer.copies);
    }
    if let Some(open) = subject.open {
        menu = branch_items(menu, open, cx, |expanded, all| {
            let (view, key) = (view.clone(), subject.key.clone());
            move |_: &mut Window, cx: &mut App| {
                view.update(cx, |view, cx| view.expand(&key, expanded, all, cx));
            }
        })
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
    menu
}

pub(super) fn branch_items<F>(
    mut menu: Menu,
    open: bool,
    cx: &App,
    handler: impl Fn(bool, bool) -> F,
) -> Menu
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let (label, key) = if open {
        ("Collapse", "left")
    } else {
        ("Expand", "right")
    };
    for (label, key, expanded, all) in [
        (label, key, !open, false),
        ("Expand All", EXPAND_ALL_KEYS, true, true),
        ("Collapse All", COLLAPSE_ALL_KEYS, false, true),
    ] {
        let item = MenuItem::new(label).on_click(handler(expanded, all));
        let item = match Keystroke::parse(key) {
            Ok(key) => item.trailing(key.display(cx.platform_info().os).to_string()),
            Err(_) => item,
        };
        menu = menu.item(item);
    }
    menu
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
