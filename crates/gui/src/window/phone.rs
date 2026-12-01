//! The dialog that hands the hosts to a phone.
//!
//! Only while it is open does this computer listen. Nothing is changed on a host until
//! that is asked for, once a phone has proved that it was told the code.

use std::path::PathBuf;

use ely_core::buttons::{Button, ButtonVariant};
use ely_core::feedback::InlineMessage;
use ely_core::overlays::Dialog;
use ely_core::primitives::{Icon, IconName, Severity};
use ely_core::theme::{ActiveTheme as _, IconSize, TextSize};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Div, EventEmitter, FontWeight, Render,
    ScrollHandle, Task, Window,
};
use syswatch_core::remote::{authorize, Authorized, Host, Route, SignIn, Ssh};
use syswatch_pairing::{own_address, told, Announcement, Event, Listener, Offer, Phone};

use crate::components::{marked, message, quiet, scrolled};

/// What is done with it.
pub struct Close;

/// What became of a host that was to let the phone in.
pub type LetIn = (String, Result<Authorized, String>);

enum Stage {
    /// Finding out how hosts are reached.
    Preparing,
    Failed(String),
    Waiting(Waiting),
    Taken(Taken),
}

struct Waiting {
    listener: Listener,
    _announcement: Option<Announcement>,
    code: String,
    /// A phone tried another code.
    wrong: bool,
}

struct Taken {
    phone: Phone,
    /// Whether hosts are told to let it in, and what became of those that were.
    asked: bool,
    let_in: Vec<LetIn>,
    done: bool,
}

pub struct PhoneDialog {
    /// What phones are told this computer is called.
    computer: String,
    hosts: Vec<Host>,
    ssh: Ssh,
    stage: Stage,
    left_out: Vec<(String, String)>,
    scroll: ScrollHandle,
    work: Task<()>,
}

impl EventEmitter<Close> for PhoneDialog {}

impl PhoneDialog {
    pub fn new(computer: String, hosts: Vec<Host>, ssh: Ssh, cx: &mut Context<Self>) -> Self {
        let work = {
            let offering = {
                let (computer, hosts, program) =
                    (computer.clone(), hosts.clone(), ssh.program.clone());
                cx.background_executor()
                    .spawn(async move { offer(computer, &hosts, program) })
            };
            cx.spawn(async move |this, cx| {
                let offer = offering.await;
                // It is gone where nobody waited for it.
                let _ = this.update(cx, |this, cx| this.wait(offer, cx));
            })
        };
        Self {
            computer,
            hosts,
            ssh,
            stage: Stage::Preparing,
            left_out: Vec::new(),
            scroll: ScrollHandle::new(),
            work,
        }
    }

    /// Offer the hosts to who is told the code.
    fn wait(&mut self, offer: Offer, cx: &mut Context<Self>) {
        self.left_out.clone_from(&offer.left_out);
        let listener = match Listener::open(offer) {
            Ok(listener) => listener,
            Err(error) => {
                self.stage = Stage::Failed(format!("This computer cannot listen: {error}"));
                cx.notify();
                return;
            }
        };
        let events = listener.events();
        // Tests are nobody's business.
        let announcement = (!cx.is_test())
            .then(|| Announcement::new(&self.computer, listener.port()))
            .flatten();
        self.stage = Stage::Waiting(Waiting {
            listener,
            _announcement: announcement,
            code: String::new(),
            wrong: false,
        });
        self.work = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update(cx, |this, cx| this.take(event, cx)).is_err() {
                    break;
                }
            }
        });
        cx.notify();
    }

    fn take(&mut self, event: Event, cx: &mut Context<Self>) {
        match (event, &mut self.stage) {
            (Event::Code(code), Stage::Waiting(waiting)) => waiting.code = code,
            (Event::WrongCode, Stage::Waiting(waiting)) => waiting.wrong = true,
            (Event::Taken(phone), Stage::Waiting(_)) => {
                // Nobody else is waited for.
                self.stage = Stage::Taken(Taken {
                    phone,
                    asked: false,
                    let_in: Vec::new(),
                    done: false,
                });
            }
            _ => {}
        }
        cx.notify();
    }

    /// Have every host let the phone in.
    pub fn let_in(&mut self, cx: &mut Context<Self>) {
        let Stage::Taken(taken) = &mut self.stage else {
            return;
        };
        let Some(sign_in) = SignIn::new(&taken.phone.key, &taken.phone.name) else {
            self.stage = Stage::Failed("The phone has no key that hosts know".into());
            cx.notify();
            return;
        };
        taken.asked = true;
        let (tx, told) = async_channel::unbounded();
        let ssh = self.ssh.clone();
        let reached = |host: &&Host| !self.left_out.iter().any(|(name, _)| *name == host.name);
        let hosts: Vec<_> = self.hosts.iter().filter(reached).cloned().collect();
        // Each host takes a while. Those that were not told yet are not once this is
        // closed.
        std::thread::spawn(move || {
            authorize(&ssh, &hosts, &sign_in, |host, outcome| {
                tx.try_send((host.name.clone(), outcome)).is_ok()
            });
        });
        self.work = cx.spawn(async move |this, cx| {
            while let Ok(outcome) = told.recv().await {
                let heard = this.update(cx, |this, cx| {
                    if let Stage::Taken(taken) = &mut this.stage {
                        taken.let_in.push(outcome);
                    }
                    cx.notify();
                });
                if heard.is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if let Stage::Taken(taken) = &mut this.stage {
                    taken.done = true;
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Where it waits for a phone, and the code.
    pub fn waiting(&self) -> Option<(u16, String)> {
        match &self.stage {
            Stage::Waiting(waiting) if !waiting.code.is_empty() => {
                Some((waiting.listener.port(), waiting.code.clone()))
            }
            _ => None,
        }
    }

    /// What hosts said to a phone that took them, and whether that is all.
    pub fn let_in_so_far(&self) -> Option<(&[LetIn], bool)> {
        match &self.stage {
            Stage::Taken(taken) => Some((&taken.let_in, taken.done)),
            _ => None,
        }
    }

    fn waiting_for(&self, waiting: &Waiting, cx: &App) -> Vec<AnyElement> {
        let theme = cx.theme();
        let port = waiting.listener.port();
        let address = own_address().map(|ip| told((ip, port).into()));
        let code = match waiting.code.split_at_checked(3) {
            Some((first, last)) => format!("{first} {last}"),
            None => waiting.code.clone(),
        };
        let place = match address {
            Some(address) => format!("It is {} at {address}.", self.computer),
            None => format!("It is {}.", self.computer),
        };
        vec![
            message(
                "Open SysWatch on an Android phone in the same network, choose this computer \
                 and type the code.",
                cx,
            )
            .into_any_element(),
            div()
                .debug_selector(|| "phone-code".into())
                .w_full()
                .py_2()
                .flex()
                .justify_center()
                .text_size(theme.text_size(TextSize::Display))
                .font_weight(FontWeight::BOLD)
                .child(code)
                .into_any_element(),
            quiet(format!("{place} It listens only while this is open."), cx)
                .whitespace_normal()
                .into_any_element(),
        ]
        .into_iter()
        .chain(waiting.wrong.then(|| {
            InlineMessage::new(Severity::Warning, "A phone tried another code").into_any_element()
        }))
        .chain((!self.left_out.is_empty()).then(|| {
            let left_out: Vec<_> = self
                .left_out
                .iter()
                .map(|(name, why)| format!("{name} is left out. {why}."))
                .collect();
            let text = left_out.join(" ");
            InlineMessage::new(Severity::Info, text).into_any_element()
        }))
        .collect()
    }

    fn taken(&self, taken: &Taken, cx: &App) -> Vec<AnyElement> {
        let name = &taken.phone.name;
        let hosts = match self.hosts.len() - self.left_out.len() {
            1 => "1 host".to_owned(),
            count => format!("{count} hosts"),
        };
        let said = match taken.done {
            false => format!("{name} has {hosts} now."),
            true => {
                let let_in = taken.let_in.iter().filter(|(_, outcome)| outcome.is_ok());
                let (count, all) = (let_in.count(), taken.let_in.len());
                format!("{name} can sign in to {count} of {all}.")
            }
        };
        let mut body = vec![message(said, cx).into_any_element()];
        if !taken.asked {
            let text = "To sign in there it needs a key of its own on each of them, also on \
                        those that lead there. Its key only lets it run commands: it gets no \
                        terminal, and forwards nothing but through hosts that lead to others. \
                        It is added to ~/.ssh/authorized_keys.";
            body.push(message(text, cx).into_any_element());
        }
        let rows = taken.let_in.iter().map(|row| outcome(row, cx));
        if !taken.let_in.is_empty() {
            let list = div().flex().flex_col().gap_2().children(rows);
            let list = scrolled("phone-hosts", &self.scroll, list).max_h(px(240.));
            body.push(list.into_any_element());
        }
        if taken.asked && !taken.done {
            body.push(quiet("Telling the hosts…", cx).into_any_element());
        }
        body
    }
}

/// What a phone is offered.
fn offer(computer: String, hosts: &[Host], ssh: PathBuf) -> Offer {
    let mut offer = Offer {
        computer,
        ..Offer::default()
    };
    for host in hosts {
        match Route::to(&ssh, host) {
            Ok(route) => offer.routes.push(route),
            Err(why) => offer.left_out.push((host.name.clone(), why)),
        }
    }
    offer
}

fn outcome((name, outcome): &LetIn, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let (icon, color, text) = match outcome {
        Ok(Authorized::Added) => (IconName::Check, colors.success, "Added".to_owned()),
        Ok(Authorized::Known) => (
            IconName::Check,
            colors.success,
            "It could sign in before".to_owned(),
        ),
        Err(why) => (IconName::X, colors.danger, why.clone()),
    };
    div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_none()
                .pt_0p5()
                .child(Icon::new(icon).size(IconSize::Sm).color(color)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(name.clone())
                .child(quiet(text, cx).whitespace_normal()),
        )
}

impl Render for PhoneDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let body = match &self.stage {
            Stage::Preparing => {
                vec![message("Finding out how hosts are reached…", cx).into_any_element()]
            }
            Stage::Failed(why) => {
                vec![InlineMessage::new(Severity::Danger, why.clone()).into_any_element()]
            }
            Stage::Waiting(waiting) => self.waiting_for(waiting, cx),
            Stage::Taken(taken) => self.taken(taken, cx),
        };
        let asks = matches!(&self.stage, Stage::Taken(taken) if !taken.asked);
        let working = matches!(&self.stage, Stage::Taken(taken) if taken.asked && !taken.done);
        let (close, agree) = (this.clone(), this);
        let dialog = Dialog::new("phone", "Connect a Phone", move |_, cx| {
            close.update(cx, |_, cx| cx.emit(Close));
        })
        .children(body);
        let end = match (asks, working, &self.stage) {
            (true, ..) => "Not Now",
            (_, true, _) => "Stop",
            (_, _, Stage::Taken(_) | Stage::Failed(_)) => "Done",
            _ => "Cancel",
        };
        let dialog = dialog.action(move |close| {
            let button = Button::new("phone-close", end).on_click(move |_, window, cx| {
                close(window, cx);
            });
            marked("phone-close").child(match asks || working || end == "Cancel" {
                true => button.variant(ButtonVariant::Ghost),
                false => button.primary(),
            })
        });
        match asks {
            false => dialog,
            true => dialog.action(move |_| {
                let button = Button::new("phone-let-in", "Let It Sign In")
                    .primary()
                    .on_click(move |_, _, cx| {
                        agree.update(cx, |this, cx| this.let_in(cx));
                    });
                marked("phone-let-in").child(button)
            }),
        }
    }
}
