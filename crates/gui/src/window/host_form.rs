//! The dialog that adds hosts, or changes one.

use std::collections::{BTreeSet, HashMap};

use ely_core::buttons::{Button, ButtonVariant, SegmentedControl};
use ely_core::feedback::{EmptyState, InlineMessage};
use ely_core::forms::{Checkbox, FormField, Input, InputEvent, TextInput};
use ely_core::overlays::Dialog;
use ely_core::primitives::{Icon, IconName, Severity};
use ely_core::theme::{ActiveTheme as _, TextSize};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Div, Entity, EventEmitter, Pixels, Render,
    ScrollHandle, Window,
};
use syswatch_core::remote::{Alias, Custom, Destination, Field, Host};

use crate::components::{marked, scrolled};
use crate::hosts::Hosts;

/// Room for the fields, and for the configured hosts in their place.
const BODY: Pixels = px(296.);
/// The least of the list, and what the window keeps around it.
const LEAST: Pixels = px(124.);
const AROUND: Pixels = px(276.);
/// More hosts than this get a filter.
const FILTERED: usize = 8;

/// Where a host's details come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum From {
    Config,
    Custom,
}

impl From {
    const ALL: [Self; 2] = [Self::Config, Self::Custom];

    fn title(self) -> &'static str {
        match self {
            Self::Config => "SSH config",
            Self::Custom => "Custom",
        }
    }
}

/// The dialog is done: these hosts were saved, if any.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Saved(pub Vec<Host>);

pub(super) struct HostForm {
    hosts: Entity<Hosts>,
    from: From,
    aliases: Result<Vec<Alias>, String>,
    chosen: BTreeSet<String>,
    filter: Entity<TextInput>,
    scroll: ScrollHandle,
    fields: HashMap<Field, Entity<TextInput>>,
    wrong: HashMap<Field, String>,
    failed: Option<String>,
    /// The name of the host being changed.
    changing: Option<String>,
}

impl EventEmitter<Saved> for HostForm {}

impl HostForm {
    /// Add hosts.
    pub fn add(hosts: &Entity<Hosts>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(hosts, None, window, cx)
    }

    /// Change a host whose details were typed.
    pub fn change(
        hosts: &Entity<Hosts>,
        host: &Host,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(hosts, Some(host), window, cx)
    }

    fn new(
        hosts: &Entity<Hosts>,
        host: Option<&Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let aliases = hosts.read(cx).aliases();
        let filter = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Filter")
                .label("Filter hosts")
        });
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        let fields = Field::ALL
            .map(|field| {
                let input = cx.new(|cx| {
                    TextInput::new(window, cx)
                        .placeholder(placeholder(field))
                        .label(label(field))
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
            })
            .into();
        let mut this = Self {
            hosts: hosts.clone(),
            // With nothing to pick from, there is only typing.
            from: match (&aliases, host) {
                (Ok(aliases), None) if !aliases.is_empty() => From::Config,
                (Err(_), None) => From::Config,
                _ => From::Custom,
            },
            aliases,
            chosen: BTreeSet::new(),
            filter,
            scroll: ScrollHandle::new(),
            fields,
            wrong: HashMap::new(),
            failed: None,
            changing: host.map(|host| host.name.clone()),
        };
        if let Some(host) = host {
            this.fill(host, cx);
        }
        this
    }

    fn fill(&mut self, host: &Host, cx: &mut Context<Self>) {
        let Destination::Custom(custom) = &host.destination else {
            return;
        };
        let Custom {
            host: address,
            user,
            port,
            identity,
            jump,
        } = custom.clone();
        // A name taken from the details follows them.
        let name = (host.name != custom.to_string()).then(|| host.name.clone());
        for (field, text) in [
            (Field::Name, name),
            (Field::Host, Some(address)),
            (Field::User, user),
            (Field::Port, port.map(|port| port.to_string())),
            (Field::Identity, identity),
            (Field::Jump, jump),
        ] {
            self.fields[&field]
                .update(cx, |input, cx| input.set_text(text.unwrap_or_default(), cx));
        }
    }

    fn focus_first(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.fields[&Field::Host].read(cx).focus().clone();
        window.focus(&focus, cx);
    }

    fn show(&mut self, from: From, cx: &mut Context<Self>) {
        self.from = from;
        self.failed = None;
        cx.notify();
    }

    fn choose(&mut self, alias: String, chosen: bool, cx: &mut Context<Self>) {
        match chosen {
            true => self.chosen.insert(alias),
            false => self.chosen.remove(&alias),
        };
        cx.notify();
    }

    fn filtered(&self) -> bool {
        matches!(&self.aliases, Ok(aliases) if aliases.len() > FILTERED)
    }

    /// Whether there is anything to save.
    fn ready(&self, cx: &App) -> bool {
        match self.from {
            From::Config => !self.chosen.is_empty(),
            From::Custom => !self.fields[&Field::Host].read(cx).text().trim().is_empty(),
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let added: Vec<Host> = match self.from {
            From::Config => self.chosen.iter().map(Host::alias).collect(),
            From::Custom => {
                match Host::typed(|field| self.fields[&field].read(cx).text().to_owned()) {
                    Ok(host) => vec![host],
                    Err(wrong) => {
                        self.wrong = wrong.into_iter().collect();
                        cx.notify();
                        return;
                    }
                }
            }
        };
        let kept = added.clone();
        let saved = self
            .hosts
            .update(cx, |hosts, cx| match (&self.changing, added) {
                (Some(name), mut added) => match added.pop() {
                    Some(host) => hosts.replace(name, host, cx),
                    None => Ok(()),
                },
                (None, added) => hosts.add(added, cx),
            });
        match saved {
            Ok(()) => cx.emit(Saved(kept)),
            Err(error) => {
                self.failed = Some(error);
                cx.notify();
            }
        }
    }

    fn configured(&self, cx: &mut Context<Self>) -> AnyElement {
        let aliases = match &self.aliases {
            Ok(aliases) if aliases.is_empty() => {
                return EmptyState::new(
                    "no-aliases",
                    IconName::Server,
                    "No hosts in your SSH config",
                )
                .body("Hosts named in ~/.ssh/config and the files it includes are listed here.")
                .into_any_element();
            }
            Ok(aliases) => aliases,
            Err(error) => {
                return InlineMessage::new(Severity::Danger, error.clone()).into_any_element();
            }
        };
        let filter = self.filter.read(cx).text().trim().to_lowercase();
        let quiet = cx.theme().colors.fg_subtle;
        let small = cx.theme().text_size(TextSize::Sm);
        let saved = self.hosts.read(cx);
        let rows: Vec<Div> = aliases
            .iter()
            .filter(|alias| {
                let leads_to = alias.leads_to.as_deref().unwrap_or_default();
                alias.name.to_lowercase().contains(&filter)
                    || leads_to.to_lowercase().contains(&filter)
            })
            .map(|alias| {
                let added = saved.get(&alias.name).is_some();
                let name = alias.name.clone();
                let form = cx.entity();
                let selector = format!("alias-{name}");
                div()
                    .debug_selector(move || selector)
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_h(px(30.))
                    .pr_3()
                    .child(
                        div().flex_1().min_w_0().child(
                            Checkbox::new(
                                format!("alias-{name}"),
                                added || self.chosen.contains(&name),
                            )
                            .label(name.clone())
                            .disabled(added)
                            .on_change(move |on, _, cx| {
                                form.update(cx, |form, cx| form.choose(name.clone(), on, cx));
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex_shrink_1()
                            .min_w_0()
                            .truncate()
                            .text_size(small)
                            .text_color(quiet)
                            .child(match added {
                                true => "Added".to_owned(),
                                false => alias.leads_to.clone().unwrap_or_default(),
                            }),
                    )
            })
            .collect();
        let none = rows.is_empty();
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .when(self.filtered(), |list| {
                list.child(
                    marked("host-filter").child(
                        Input::new(&self.filter)
                            .prefix(Icon::new(IconName::Search))
                            .clearable(),
                    ),
                )
            })
            .child(div().flex_1().min_h_0().child(scrolled(
                "aliases",
                &self.scroll,
                div().flex().flex_col().children(rows).when(none, |list| {
                    list.child(div().py_2().text_color(quiet).child("No matching hosts"))
                }),
            )))
            .into_any_element()
    }

    fn typed(&self) -> AnyElement {
        let field = |field| {
            let wrong = self.wrong.get(&field);
            let mut form = FormField::new(id(field), label(field));
            if field == Field::Host {
                form = form.required();
            }
            if let Some(wrong) = wrong {
                form = form.error(wrong.clone());
            }
            let input = Input::new(&self.fields[&field]).invalid(wrong.is_some());
            div()
                .flex_1()
                .min_w_0()
                .child(form.child(marked(id(field)).child(input)))
        };
        let row = || div().flex().gap_3();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                row()
                    .child(field(Field::Host))
                    .child(field(Field::Port).flex_none().w(px(96.))),
            )
            .child(row().child(field(Field::User)).child(field(Field::Name)))
            .child(field(Field::Identity))
            .child(field(Field::Jump))
            .into_any_element()
    }
}

impl Render for HostForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity();
        let (close, submit) = (form.clone(), form.clone());
        let (title, action) = match (&self.changing, self.from) {
            (Some(_), _) => ("Change host", "Save".to_owned()),
            (None, From::Config) if self.chosen.len() > 1 => {
                ("Add hosts", format!("Add {} Hosts", self.chosen.len()))
            }
            (None, _) => ("Add host", "Add Host".to_owned()),
        };
        let ready = self.ready(cx);
        let room = (window.viewport_size().height - AROUND).clamp(LEAST, BODY);
        let body = match self.from {
            From::Config => div().h(room).child(self.configured(cx)),
            From::Custom => div().min_h(room).child(self.typed()),
        };
        let first = match self.from {
            From::Config if self.filtered() => Some(&self.filter),
            From::Config => None,
            From::Custom => Some(&self.fields[&Field::Host]),
        };
        let first = first.map(|field| field.read(cx).focus().clone());
        let switch = self.changing.is_none().then(|| {
            From::ALL
                .into_iter()
                .fold(
                    SegmentedControl::new("host-from", self.from.title()),
                    |control, from| control.segment(from.title(), from.title(), None),
                )
                .on_change(move |title, window, cx| {
                    let from = From::ALL
                        .into_iter()
                        .find(|from| from.title() == title.as_ref());
                    form.update(cx, |form, cx| {
                        form.show(from.unwrap_or(From::Custom), cx);
                        if form.from == From::Custom {
                            form.focus_first(window, cx);
                        }
                    });
                })
        });
        Dialog::new("host-form", title, move |_, cx| {
            close.update(cx, |_, cx| cx.emit(Saved(Vec::new())));
        })
        .children(switch.map(|switch| div().flex().child(switch)))
        .when_some(first, Dialog::focus_first)
        .child(body)
        .children(
            self.failed
                .clone()
                .map(|failed| InlineMessage::new(Severity::Danger, failed)),
        )
        .action(|close| {
            Button::new("host-cancel", "Cancel")
                .variant(ButtonVariant::Ghost)
                .on_click(move |_, window, cx| close(window, cx))
        })
        .action(move |_| {
            marked("host-save").child(
                Button::new("host-save", action)
                    .primary()
                    .disabled(!ready)
                    .on_click(move |_, _, cx| submit.update(cx, |form, cx| form.save(cx))),
            )
        })
    }
}

fn id(field: Field) -> &'static str {
    match field {
        Field::Name => "field-host-name",
        Field::Host => "field-host-address",
        Field::User => "field-host-user",
        Field::Port => "field-host-port",
        Field::Identity => "field-host-identity",
        Field::Jump => "field-host-jump",
    }
}

fn label(field: Field) -> &'static str {
    match field {
        Field::Name => "Name",
        Field::Host => "Host",
        Field::User => "User",
        Field::Port => "Port",
        Field::Identity => "Private key",
        Field::Jump => "Connect through",
    }
}

fn placeholder(field: Field) -> &'static str {
    match field {
        Field::Name => "Same as the host",
        Field::Host => "server.example.com",
        Field::User => "From SSH config",
        Field::Port => "22",
        Field::Identity => "From SSH config or the agent",
        Field::Jump => "user@bastion.example.com",
    }
}
