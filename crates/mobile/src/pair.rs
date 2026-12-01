//! The screen that takes hosts from a computer.

use ely_core::buttons::ButtonVariant;
use ely_core::forms::{InputEvent, TextInput};
use ely_core::primitives::IconName;
use ely_core::theme::ActiveTheme as _;
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Div, Entity, EventEmitter, Render, Task, Window,
};
use syswatch_gui::components::marked;
use syswatch_pairing::{take, typed, Finder, Found, Offer, Phone, Problem, DIGITS, PORT};

use crate::parts::{choice, choices, enabled_button, field, heading, problem, small, text, GAP};

/// Taken from a computer.
pub struct Taken(pub Offer);

enum Stage {
    /// Which computer it is.
    Which,
    /// What code it shows.
    Code(Found),
    Taking(Found),
}

pub struct Pair {
    phone: Phone,
    _finder: Option<Finder>,
    found: Vec<Found>,
    stage: Stage,
    address: Entity<TextInput>,
    code: Entity<TextInput>,
    wrong: Option<String>,
    _work: Vec<Task<()>>,
}

impl EventEmitter<Taken> for Pair {}

impl Pair {
    pub fn new(
        phone: Phone,
        finder: Option<Finder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("e.g. 192.168.1.20")
                .label("Address of the computer")
        });
        let code = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Code")
                .label("Code the computer shows")
                .filter(|c| c.is_ascii_digit())
                .max_len(DIGITS)
        });
        cx.subscribe_in(
            &address,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if *event == InputEvent::Submit {
                    this.go_to_typed(window, cx);
                }
                cx.notify();
            },
        )
        .detach();
        cx.subscribe_in(&code, window, |this, code, event: &InputEvent, _, cx| {
            match event {
                // The last digit is as good as a press.
                InputEvent::Changed if code.read(cx).text().len() == DIGITS => this.take(cx),
                InputEvent::Submit => this.take(cx),
                _ => {}
            }
            cx.notify();
        })
        .detach();
        let heard = finder.as_ref().map(|finder| {
            let found = finder.found();
            cx.spawn(async move |this, cx| {
                while let Ok(found) = found.recv().await {
                    let told = this.update(cx, |this: &mut Self, cx| {
                        this.found = found;
                        cx.notify();
                    });
                    if told.is_err() {
                        return;
                    }
                }
            })
        });
        Self {
            phone,
            _finder: finder,
            found: Vec::new(),
            stage: Stage::Which,
            address,
            code,
            wrong: None,
            _work: heard.into_iter().collect(),
        }
    }

    /// The computers that were found.
    pub fn show(&mut self, found: Vec<Found>, cx: &mut Context<Self>) {
        self.found = found;
        cx.notify();
    }

    /// What went wrong, as it is told.
    pub fn said(&self) -> Option<&str> {
        self.wrong.as_deref()
    }

    #[cfg(test)]
    pub fn typed(&self, cx: &gpui::App) -> String {
        self.address.read(cx).text().to_owned()
    }

    /// Go a step back. Whether there was one.
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if matches!(self.stage, Stage::Which) {
            return false;
        }
        self.stage = Stage::Which;
        self.wrong = None;
        cx.notify();
        true
    }

    fn go_to_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.address.read(cx).text().to_owned();
        match typed(&address) {
            Some((host, port)) => {
                let found = Found {
                    name: address.trim().to_owned(),
                    host,
                    port,
                };
                self.go_to(found, window, cx);
            }
            None => {
                self.wrong = Some("Use a name or an address, such as 192.168.1.20".into());
                cx.notify();
            }
        }
    }

    pub fn go_to(&mut self, found: Found, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::Code(found);
        self.wrong = None;
        self.code.update(cx, |code, cx| code.set_text("", cx));
        let focus = self.code.read(cx).focus().clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn take(&mut self, cx: &mut Context<Self>) {
        let code = self.code.read(cx).text().to_owned();
        let Stage::Code(found) = &self.stage else {
            return;
        };
        if code.len() != DIGITS {
            self.wrong = Some(format!("A code has {DIGITS} digits"));
            cx.notify();
            return;
        }
        let (found, phone) = (found.clone(), self.phone.clone());
        self.stage = Stage::Taking(found.clone());
        self.wrong = None;
        let (tx, taken) = async_channel::bounded(1);
        let (host, port) = (found.host.clone(), found.port);
        std::thread::spawn(move || {
            let _ = tx.try_send(take(&host, port, &code, &phone));
        });
        let heard = cx.spawn(async move |this, cx| {
            if let Ok(outcome) = taken.recv().await {
                // It was left meanwhile.
                let _ = this.update(cx, |this, cx| this.took(found, outcome, cx));
            }
        });
        self._work.push(heard);
        cx.notify();
    }

    fn took(&mut self, found: Found, outcome: Result<Offer, Problem>, cx: &mut Context<Self>) {
        match outcome {
            Ok(offer) => cx.emit(Taken(offer)),
            Err(problem) => {
                self.wrong = Some(problem.to_string());
                self.code.update(cx, |code, cx| code.set_text("", cx));
                self.stage = Stage::Code(found);
            }
        }
        cx.notify();
    }

    fn which(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let computers: Vec<_> = self
            .found
            .iter()
            .enumerate()
            .map(|(at, found)| {
                let (this, chosen) = (cx.entity(), found.clone());
                let place = match found.port {
                    PORT => found.host.clone(),
                    port => format!("{}:{port}", found.host),
                };
                let name = found.name.clone();
                marked(format!("computer-{name}"))
                    .child(choice(
                        ("computer", at),
                        name,
                        place,
                        (IconName::Monitor, cx.theme().colors.fg_muted),
                        move |window, cx| {
                            this.update(cx, |this, cx| this.go_to(chosen.clone(), window, cx));
                        },
                        cx,
                    ))
                    .into_any_element()
            })
            .collect();
        let listed = match computers.is_empty() {
            true => div()
                .py_4()
                .child(small("Looking for computers…", cx))
                .into_any_element(),
            false => choices(computers, cx).into_any_element(),
        };
        let this = cx.entity();
        let elsewhere = div()
            .flex()
            .items_center()
            .gap_2()
            .child(field("address", &self.address, false).flex_1().min_w_0())
            .child(
                enabled_button(
                    "address-next",
                    "Next",
                    ButtonVariant::Secondary,
                    !self.address.read(cx).is_empty(),
                    move |window, cx| this.update(cx, |this, cx| this.go_to_typed(window, cx)),
                    cx,
                )
                .w(px(96.)),
            );
        vec![
            text(
                "In SysWatch on your computer, open Hosts and press Connect a Phone. It is \
                 listed here if it is in the same network.",
                cx,
            )
            .into_any_element(),
            listed,
            small(
                "Or type the address it shows, with a port if it shows one:",
                cx,
            )
            .into_any_element(),
            elsewhere.into_any_element(),
        ]
    }

    /// Asks for the code of the computer that was chosen, over the computers.
    pub fn code(this: &Entity<Self>, cx: &App) -> Option<Div> {
        let pair = this.read(cx);
        let (found, taking) = match &pair.stage {
            Stage::Which => return None,
            Stage::Code(found) => (found, false),
            Stage::Taking(found) => (found, true),
        };
        let this = this.clone();
        let label = if taking {
            "Taking Hosts…"
        } else {
            "Take Hosts"
        };
        let body = div()
            .child(heading(format!("Take Hosts from {}", found.name), cx))
            .child(text("Type the code it shows.", cx))
            .child(field("code", &pair.code, pair.wrong.is_some()))
            .children(pair.wrong.clone().map(|wrong| problem(wrong, cx)))
            .child(enabled_button(
                "take",
                label,
                ButtonVariant::Primary,
                !taking && pair.code.read(cx).text().len() == DIGITS,
                move |_, cx| this.update(cx, |this, cx| this.take(cx)),
                cx,
            ))
            .child(small(
                "The computer tells which hosts there are, how they are reached and the keys \
                 they are known by. This phone signs in with a key of its own.",
                cx,
            ));
        Some(body)
    }
}

impl Render for Pair {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // What is wrong with a code is told where that is asked for.
        let which = matches!(self.stage, Stage::Which);
        let wrong = self.wrong.clone().filter(|_| which);
        div()
            .flex()
            .flex_col()
            .gap_4()
            .px(GAP)
            .children(self.which(cx))
            .children(wrong.map(|wrong| problem(wrong, cx)))
    }
}
