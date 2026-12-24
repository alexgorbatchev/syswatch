//! Which version of the app this is, and the way to a newer one.
//!
//! Nothing is looked for until people press the button.

use std::rc::Rc;

use async_channel::Receiver;
use ely_core::buttons::ButtonVariant;
use ely_core::primitives::IconName;
use ely_core::theme::ActiveTheme as _;
use gpui::{div, prelude::*, AnyElement, App, Div, Hsla, Window};
use gpui_mobile_updater::{Reason, State};
use syswatch_core::format;
use syswatch_gui::components::{marked, meter, Panel};

use crate::parts::{button, enabled_button, small};

/// What the platform is asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Look for a newer version, once.
    Check,
    /// Take the next step towards having it.
    Install,
    /// Go back to offering it.
    Cancel,
}

/// The platform's side.
pub struct Updater {
    /// The version that runs.
    pub installed: String,
    /// What it reports, in order.
    pub states: Receiver<State>,
    pub ask: Rc<dyn Fn(Ask)>,
}

/// What people see of it.
pub struct Updates {
    installed: String,
    state: State,
    ask: Rc<dyn Fn(Ask)>,
}

/// What people are told of a state, and what they can press.
struct Told {
    text: Option<(String, Tint)>,
    /// Bytes that are here.
    done: Option<u64>,
    act: Option<(&'static str, Ask)>,
    cancel: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tint {
    Quiet,
    Good,
    Wrong,
}

impl Updates {
    pub fn new(installed: String, ask: Rc<dyn Fn(Ask)>) -> Self {
        Self {
            installed,
            state: State::Idle,
            ask,
        }
    }

    pub fn report(&mut self, state: State) {
        self.state = state;
    }

    fn told(&self) -> Told {
        let check = Some(("Check for Updates", Ask::Check));
        let told = |text: &str, tint, act, cancel| Told {
            text: Some((text.into(), tint)),
            done: None,
            act,
            cancel,
        };
        match &self.state {
            State::Idle | State::Checking => Told {
                text: None,
                done: None,
                act: check.filter(|_| self.state == State::Idle),
                cancel: false,
            },
            State::Current => told("This is the newest version.", Tint::Good, check, false),
            State::Unreachable => told(
                "Could not look for a newer version. Try again later, or check your connection.",
                Tint::Wrong,
                Some(("Try Again", Ask::Check)),
                false,
            ),
            State::Available(_) => Told {
                text: None,
                done: None,
                act: Some(("Update", Ask::Install)),
                cancel: false,
            },
            State::Permission(_) => told(
                "Android has to let SysWatch install its updates. Turn on \"Allow from this \
                 source\", then come back.",
                Tint::Quiet,
                Some(("Open Settings", Ask::Install)),
                true,
            ),
            State::Downloading { done, .. } => Told {
                done: Some(*done),
                ..told(CLOSES, Tint::Quiet, None, true)
            },
            State::Installing(_) => told(CLOSES, Tint::Quiet, None, false),
            State::Confirming(_) => told(
                "Agree in Android's prompt. SysWatch will close to install it. Open it again if it does \
                 not come back.",
                Tint::Quiet,
                Some(("Install", Ask::Install)),
                true,
            ),
            State::Failed(_, reason) => told(
                match reason {
                    Reason::Network => "The download stopped. Check your connection.",
                    Reason::Storage => "There is not enough free space on this phone.",
                    Reason::Damaged => "The download arrived damaged.",
                    Reason::Rejected => "The download is not a newer version of this app.",
                    Reason::Blocked => "This phone does not allow the update.",
                    Reason::Incompatible => "The new version does not run on this phone.",
                    Reason::System => "Android refused the update.",
                },
                Tint::Wrong,
                Some(("Try Again", Ask::Install)),
                true,
            ),
        }
    }

    /// The version that runs, the newer one where there is one, and what can be done.
    pub fn view(&self, cx: &App) -> AnyElement {
        let colors = &cx.theme().colors;
        let told = self.told();
        let update = self.state.update();
        let press = |ask: Ask| {
            let asks = Rc::clone(&self.ask);
            move |_: &mut Window, _: &mut App| asks(ask)
        };
        let new = update.map(|update| {
            let size = format::bytes(update.size);
            let value = format!("{} · {size}", update.version);
            marked("version-new").child(line("New version", value, colors.success, cx))
        });
        let progress = told.done.zip(update).map(|(done, update)| {
            let share = done as f32 / update.size.max(1) as f32;
            let of = format!("{} of {}", format::bytes(done), format::bytes(update.size));
            let calm = colors.info;
            marked("update-progress").child(meter("Downloading", of, share, None, calm, cx))
        });
        let text = told.text.map(|(text, tint)| {
            marked("update-text").child(small(text, cx).text_color(match tint {
                Tint::Quiet => colors.fg_muted,
                Tint::Good => colors.success,
                Tint::Wrong => colors.warning,
            }))
        });
        let act = told.act.map(|(name, ask)| {
            let variant = match ask {
                Ask::Install => ButtonVariant::Primary,
                _ => ButtonVariant::Secondary,
            };
            button("update-act", name, variant, press(ask), cx)
        });
        // Its place is kept, so nothing moves under the finger.
        let waits = (self.state == State::Checking).then(|| {
            let quiet = ButtonVariant::Secondary;
            enabled_button("update-wait", "Checking…", quiet, false, |_, _| {}, cx)
        });
        let cancel = told.cancel.then(|| {
            let quiet = ButtonVariant::Secondary;
            button("update-cancel", "Cancel", quiet, press(Ask::Cancel), cx)
        });
        // They are read before deciding, and in nobody's way afterwards.
        let offered = match &self.state {
            State::Available(update) if !update.notes.is_empty() => Some(update),
            _ => None,
        };
        let notes = offered.map(|update| {
            marked("update-notes")
                .flex()
                .flex_col()
                .gap_1()
                .child(small("What's new", cx).text_color(colors.fg))
                .children(update.notes.lines().map(|text| note(text, cx)))
        });
        marked("updates")
            .child(
                Panel::new("This App")
                    .icon(IconName::Smartphone, colors.fg_muted)
                    .w_full()
                    .child(marked("version-installed").child(line(
                        "Installed",
                        self.installed.clone(),
                        colors.fg,
                        cx,
                    )))
                    .children(new)
                    .children(text)
                    .children(progress)
                    .children(act)
                    .children(waits)
                    .children(cancel)
                    .children(notes),
            )
            .into_any_element()
    }
}

const CLOSES: &str = "SysWatch will close to install it. Open it again if it does not come back.";

fn line(name: &'static str, value: String, color: Hsla, cx: &App) -> Div {
    div()
        .flex()
        .justify_between()
        .gap_3()
        .child(small(name, cx))
        .child(small(value, cx).text_color(color))
}

/// A line of the notes. What wraps of a bullet starts under its text.
fn note(text: &str, cx: &App) -> Div {
    let (bullet, text) = match text.strip_prefix("• ") {
        Some(text) => (Some("•"), text),
        None => (None, text),
    };
    small("", cx)
        .flex()
        .gap_2()
        .children(bullet)
        .child(div().flex_1().min_w_0().child(text.to_owned()))
}

#[cfg(test)]
mod tests;
