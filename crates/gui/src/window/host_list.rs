//! The dialog that lists the saved hosts.

use ely_core::buttons::{Button, IconButton};
use ely_core::feedback::{EmptyState, InlineMessage};
use ely_core::layout::ScrollArea;
use ely_core::lists::{List, ListItem};
use ely_core::overlays::Dialog;
use ely_core::primitives::{Icon, IconName, Severity};
use ely_core::theme::{ActiveTheme as _, IconSize};
use gpui::{div, prelude::*, px, App, Entity, IntoElement};
use syswatch_core::remote::{Destination, Host};

use super::MainWindow;
use crate::command::Command;
use crate::components::marked;
use crate::hosts::Hosts;

pub(super) fn dialog(main: &Entity<MainWindow>, hosts: &Hosts, cx: &App) -> impl IntoElement {
    let quiet = cx.theme().colors.fg_muted;
    let (close, add, phone) = (main.clone(), main.clone(), main.clone());
    let dialog = Dialog::new("host-list", "Hosts", move |_, cx| {
        close.update(cx, |main, cx| main.close_dialog(cx));
    })
    .children(
        hosts
            .broken()
            .map(|error| InlineMessage::new(Severity::Danger, error.to_owned())),
    );
    let dialog = match hosts.saved() {
        [] if hosts.broken().is_some() => dialog,
        [] => dialog.child(
            EmptyState::new("no-hosts", IconName::Server, "No hosts yet")
                .body("Add a computer you reach over SSH to watch it here."),
        ),
        saved => dialog.child(
            ScrollArea::new("hosts").vertical().max_h(px(360.)).child(
                List::new()
                    .divided()
                    .children(saved.iter().map(|host| item(main, host, quiet))),
            ),
        ),
    };
    let dialog = match hosts.saved() {
        [] => dialog,
        _ => dialog.action(move |_| {
            let button = Button::new("hosts-phone", "Connect a Phone…")
                .icon(IconName::Smartphone)
                .on_click(move |_, _, cx| {
                    phone.update(cx, |main, cx| main.connect_phone(cx));
                });
            marked("hosts-phone").child(button)
        }),
    };
    dialog
        .action(move |_| {
            let button = Button::new("hosts-add", "Add Host…").on_click(move |_, window, cx| {
                add.update(cx, |main, cx| main.run(Command::AddHost, window, cx));
            });
            marked("hosts-add").child(button)
        })
        .action(|close| {
            Button::new("hosts-done", "Done")
                .primary()
                .on_click(move |_, window, cx| close(window, cx))
        })
}

fn item(main: &Entity<MainWindow>, host: &Host, quiet: gpui::Hsla) -> impl IntoElement {
    let (show, change, remove) = (main.clone(), main.clone(), main.clone());
    let name = host.name.clone();
    let description = match &host.destination {
        Destination::Alias(_) => "From your SSH config".to_owned(),
        Destination::Custom(custom) if custom.to_string() == name => "Custom".to_owned(),
        Destination::Custom(custom) => custom.to_string(),
    };
    let custom = matches!(host.destination, Destination::Custom(_));
    let (shown, changed, removed) = (name.clone(), host.clone(), name.clone());
    marked(format!("show-{name}")).child(
        ListItem::new(format!("host-{name}"), name.clone())
            .description(description)
            .leading(Icon::new(IconName::Server).size(IconSize::Sm).color(quiet))
            .on_click(move |_, _, cx| {
                show.update(cx, |main, cx| main.show_host(&shown, cx));
            })
            .trailing(
                div()
                    .flex()
                    .gap_1()
                    .when(custom, |buttons| {
                        buttons.child(
                            marked(format!("change-{name}")).child(
                                IconButton::new(format!("change-{name}"), IconName::Pencil)
                                    .tooltip("Change")
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        change.update(cx, |main, cx| {
                                            main.change_host(&changed, window, cx);
                                        });
                                    }),
                            ),
                        )
                    })
                    .child(
                        marked(format!("remove-{name}")).child(
                            IconButton::new(format!("remove-{name}"), IconName::Trash2)
                                .tooltip("Remove")
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    remove.update(cx, |main, cx| main.remove_host(&removed, cx));
                                }),
                        ),
                    ),
            ),
    )
}
