//! The screen that adds a host by hand.

use std::collections::HashMap;

use crate::parts::{self, enabled_button, problem, small, GAP};
use ely_core::buttons::ButtonVariant;
use ely_core::forms::{InputEvent, TextInput};
use gpui::{div, prelude::*, Context, Entity, EventEmitter, Render, Window};
use syswatch_core::remote::{Destination, Field, Hop, Host, Route};

/// Where people want to go.
pub struct Typed(pub Route);

const FIELDS: [(Field, &str, &str); 4] = [
    (Field::Host, "Host", "Name or address"),
    (Field::User, "User", "The name to sign in with"),
    (Field::Port, "Port", "22 unless typed"),
    (Field::Name, "Name", "As typed above unless named"),
];

pub struct Form {
    fields: HashMap<Field, Entity<TextInput>>,
    wrong: HashMap<Field, String>,
    failed: Option<String>,
}

impl EventEmitter<Typed> for Form {}

impl Form {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields = FIELDS.map(|(field, label, placeholder)| {
            let input = cx.new(|cx| {
                TextInput::new(window, cx)
                    .placeholder(placeholder)
                    .label(label)
            });
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Submit => this.save(cx),
                InputEvent::Changed => {
                    this.wrong.clear();
                    this.failed = None;
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => {}
            })
            .detach();
            (field, input)
        });
        Self {
            fields: fields.into(),
            wrong: HashMap::new(),
            failed: None,
        }
    }

    #[cfg(test)]
    pub fn field(&self, field: Field) -> &Entity<TextInput> {
        &self.fields[&field]
    }

    pub fn fail(&mut self, why: String, cx: &mut Context<Self>) {
        self.failed = Some(why);
        cx.notify();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let text = |field| match self.fields.get(&field) {
            Some(input) => input.read(cx).text().to_owned(),
            None => String::new(),
        };
        let typed = Host::typed(text).and_then(|host| {
            // There is no account here to take it from.
            match text(Field::User).trim() {
                "" => Err(vec![(Field::User, "Enter the name to sign in with".into())]),
                _ => Ok(host),
            }
        });
        match typed {
            Ok(host) => cx.emit(Typed(route(host))),
            Err(wrong) => {
                self.wrong = wrong.into_iter().collect();
                cx.notify();
            }
        }
    }
}

fn route(host: Host) -> Route {
    let hop = match host.destination {
        Destination::Custom(custom) => Hop {
            host: custom.host,
            port: custom.port.unwrap_or(22),
            user: custom.user.unwrap_or_default(),
            keys: Vec::new(),
        },
        Destination::Alias(_) => unreachable!("what is typed is no alias"),
    };
    Route {
        name: host.name,
        hops: vec![hop],
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let empty = |field| self.fields[&field].read(cx).text().trim().is_empty();
        let ready = !empty(Field::Host) && !empty(Field::User);
        let fields = FIELDS.map(|(field, label, _)| {
            let wrong = self.wrong.get(&field).cloned();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(small(label, cx))
                .child(parts::field(
                    format!("field-{label}"),
                    &self.fields[&field],
                    wrong.is_some(),
                ))
                .children(wrong.map(|wrong| problem(wrong, cx)))
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .px(GAP)
            .children(fields)
            .children(self.failed.clone().map(|failed| problem(failed, cx)))
            .child(enabled_button(
                "save",
                "Add Host",
                ButtonVariant::Primary,
                ready,
                move |_, cx| this.update(cx, |this, cx| this.save(cx)),
                cx,
            ))
    }
}
