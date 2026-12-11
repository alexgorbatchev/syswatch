//! What stands in for a host's views until its samples arrive, and the
//! questions asked on the way.

use ely_core::buttons::{Button, ButtonVariant};
use ely_core::feedback::{Banner, ErrorView};
use ely_core::forms::{PasswordInput, TextInput};
use ely_core::motion::Spinner;
use ely_core::overlays::Dialog;
use ely_core::primitives::{Icon, IconName, Severity, Tooltip};
use ely_core::theme::{ActiveTheme as _, ControlSize, IconSize, TextSize};
use gpui::{div, prelude::*, AnyElement, App, Context, Div, Entity, Role, SharedString, Window};
use syswatch_core::remote::askpass::Question;
use syswatch_core::remote::{Destination, Host, Status};

use super::MainWindow;
use crate::components::{marked, message};

type Run = fn(&mut MainWindow, &mut Window, &mut Context<MainWindow>);

/// The page shown for `status`.
pub(super) fn page(
    host: &Host,
    status: &Status,
    main: &Entity<MainWindow>,
    cx: &App,
) -> AnyElement {
    let name = &host.name;
    let custom = matches!(host.destination, Destination::Custom(_));
    let button = |id: &'static str, label: &'static str, variant, run: Run| {
        let main = main.clone();
        let button = Button::new(id, label)
            .variant(variant)
            .on_click(move |_, window, cx| {
                main.update(cx, |main, cx| run(main, window, cx));
            });
        marked(id).child(button)
    };
    let cancel = || {
        button(
            "host-disconnect",
            "Cancel",
            ButtonVariant::Secondary,
            |main, _, cx| main.disconnect(cx),
        )
    };
    let primary = |id, label, run| button(id, label, ButtonVariant::Primary, run);
    let connect = || primary("host-connect", "Connect", |main, _, cx| main.reconnect(cx));
    let here = button(
        "host-leave",
        "This Computer",
        ButtonVariant::Secondary,
        |main, _, cx| main.show_this_computer(cx),
    );
    let change = custom.then(|| {
        button(
            "host-change",
            "Change Host…",
            ButtonVariant::Secondary,
            MainWindow::change_shown,
        )
    });
    let content = match status {
        Status::Connecting => busy(format!("Connecting to {name}…"), cancel(), cx),
        // Until the first sample.
        Status::Live(_) => busy(format!("Measuring {name}…"), cancel(), cx),
        Status::Installing => busy(format!("Installing SysWatch on {name}…"), cancel(), cx),
        Status::Ended(reason) => ErrorView::new(
            "not-connected",
            IconName::Server,
            format!("Not connected to {name}"),
        )
        .detail(reason.clone())
        .action(here)
        .map(|page| match change {
            Some(change) => page.action(change),
            None => page,
        })
        .action(connect())
        .into_any_element(),
    };
    centered().child(content).into_any_element()
}

fn centered() -> Div {
    div()
        .flex()
        .flex_col()
        .size_full()
        .items_center()
        .justify_center()
}

fn busy(what: String, action: Div, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_4()
        .child(Spinner::new("host-busy"))
        .child(div().text_color(cx.theme().colors.fg_muted).child(what))
        .child(action)
        .into_any_element()
}

/// Says over a host's views that they no longer move.
pub(super) fn banner(
    name: &str,
    status: &Status,
    main: &Entity<MainWindow>,
    cx: &App,
) -> Option<AnyElement> {
    let banner = match status {
        Status::Ended(reason) => return Some(lost(name, reason, main, cx).into_any_element()),
        Status::Connecting => Banner::new(
            "host-lost",
            Severity::Info,
            format!("Connecting to {name}…"),
        ),
        Status::Installing => Banner::new(
            "host-lost",
            Severity::Info,
            format!("Installing SysWatch on {name}…"),
        ),
        _ => return None,
    };
    Some(banner.into_any_element())
}

fn lost(name: &str, reason: &str, main: &Entity<MainWindow>, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let severity = Severity::Warning;
    let summary = format!("Not connected to {name}, showing its last readings");
    let reason = SharedString::from(reason.to_owned());
    let connect = main.clone();
    div()
        .id("host-lost")
        .role(Role::Alert)
        .aria_label(summary.clone())
        .aria_description(reason.clone())
        .flex()
        .flex_wrap()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_2()
        .min_h(theme.control_height(ControlSize::Lg))
        .px_3()
        .py_1()
        .bg(severity.subtle(&theme.colors))
        .border_b_1()
        .border_color(theme.colors.border)
        .text_color(theme.colors.fg)
        .text_size(theme.text_size(TextSize::Base))
        .child(
            marked("host-loss-notice")
                .id("host-loss-notice")
                .flex()
                .items_center()
                .min_w_0()
                .gap_2()
                .child(
                    div().flex_none().child(
                        Icon::new(severity.icon())
                            .size(IconSize::Sm)
                            .color(severity.color(&theme.colors)),
                    ),
                )
                .child(div().min_w_0().child(summary))
                .tooltip(Tooltip::rich(move |_, _| {
                    marked("host-loss-reason")
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(reason.lines().map(|line| div().child(line.to_owned())))
                        .into_any_element()
                })),
        )
        .child(
            marked("host-connect").flex_none().child(
                Button::new("host-connect", "Connect")
                    .size(ControlSize::Sm)
                    .icon(IconName::RefreshCw)
                    .on_click(move |_, _, cx| connect.update(cx, MainWindow::reconnect)),
            ),
        )
}

/// What the copy that comes with the app measures besides the host's own commands.
pub(super) const INSTALL_ADDS: &str = "It adds temperatures, fans and power, and on a Mac \
    the use of each core and where every process works.";

/// Asks whether to install the copy that comes with the app.
pub(super) fn install(name: &str, main: &Entity<MainWindow>, cx: &App) -> AnyElement {
    let (close, accept) = (main.clone(), main.clone());
    let title = format!("Install SysWatch on {name}?");
    Dialog::new("host-install", title, move |_, cx| {
        close.update(cx, |main, cx| main.close_dialog(cx));
    })
    .child(message(
        "This puts one file on the host, ~/.cache/syswatch/syswatch, and keeps it the \
         same as this app. It runs only while you are connected.",
        cx,
    ))
    .child(message(INSTALL_ADDS, cx))
    .action(|close| {
        Button::new("install-cancel", "Cancel")
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, window, cx| close(window, cx))
    })
    .action(move |close| {
        marked("install-ok").child(Button::new("install-ok", "Install").primary().on_click(
            move |_, window, cx| {
                close(window, cx);
                accept.update(cx, |main, cx| main.install(cx));
            },
        ))
    })
    .into_any_element()
}

/// What `ssh` asks, as a title and the button that agrees.
fn asks(name: &str, question: &Question) -> (String, &'static str) {
    let says = |word: &str| question.text.to_lowercase().contains(word);
    if question.confirm {
        return match says("authenticity") {
            true => (format!("Trust {name}?"), "Trust and Connect"),
            false => (format!("Allow this for {name}?"), "Allow"),
        };
    }
    if says("passphrase") {
        (format!("Unlock a key for {name}"), "Unlock")
    } else if says("password") {
        (format!("Password for {name}"), "Connect")
    } else {
        (format!("{name} asks"), "Continue")
    }
}

/// Asks what `ssh` asks.
pub(super) fn prompt(
    name: &str,
    question: &Question,
    field: &Entity<TextInput>,
    main: &Entity<MainWindow>,
    cx: &App,
) -> AnyElement {
    let (decline, accept) = (main.clone(), main.clone());
    let (title, agree) = asks(name, question);
    let dialog = Dialog::new("host-prompt", title, move |_, cx| {
        decline.update(cx, |main, cx| main.answer(None, cx))
    })
    .held()
    .child(message(question.text.clone(), cx));
    let dialog = match question.confirm {
        true => dialog,
        false => {
            let focus = field.read(cx).focus().clone();
            dialog.focus_first(focus).child(PasswordInput::new(field))
        }
    };
    dialog
        .action(|close| {
            Button::new("prompt-cancel", "Cancel")
                .variant(ButtonVariant::Ghost)
                .on_click(move |_, window, cx| close(window, cx))
        })
        .action(move |_| {
            marked("prompt-ok").child(
                Button::new("prompt-ok", agree)
                    .primary()
                    .on_click(move |_, _, cx| accept.update(cx, MainWindow::accept)),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_are_named_for_what_they_ask() {
        let title = |text: &str, confirm| {
            let question = Question {
                text: text.into(),
                confirm,
            };
            asks("web", &question).0
        };
        assert_eq!(title("me@web's password:", false), "Password for web");
        assert_eq!(
            title("Enter passphrase for key 'id':", false),
            "Unlock a key for web"
        );
        assert_eq!(title("Verification code:", false), "web asks");
        assert_eq!(
            title("The authenticity of host 'web' can't be established.", true),
            "Trust web?"
        );
        assert_eq!(title("Allow use of key id?", true), "Allow this for web?");
    }
}
