//! The app's screens, and the way between them.

use async_channel::Receiver;
use ely_core::buttons::ButtonVariant;
use ely_core::forms::{InputEvent, TextInput};
use ely_core::primitives::IconName;
use ely_core::theme::{ActiveTheme as _, TextSize};
use gpui::{
    div, prelude::*, px, AnyElement, App, ClipboardItem, Context, Div, Edges, Entity, FocusHandle,
    Focusable, Hsla, KeyDownEvent, Pixels, Render, ScrollHandle, Subscription, Task, Window,
};
use syswatch_core::format;
use syswatch_core::panels::HostPanel;
use syswatch_core::process_tree::RowKey;
use syswatch_core::procs::Details;
use syswatch_core::remote::Status;
use syswatch_core::signal::{Signal, Target};
use syswatch_gui::components::{marked, scrolled, Panel};
use syswatch_gui::monitor::Monitor;
use syswatch_gui::window::{ending, readings};
use syswatch_gui::{theme, FONT};
use syswatch_pairing::{Finder, Phone};

use crate::form::{Form, Typed};
use crate::hosts::{Hosts, Machine, Notice};
use crate::list::{self, Asked, List};
use crate::pair::{Pair, Taken};
use crate::parts::{
    self, bar, button, choice, choices, heading, problem, sheet, small, symbol, text,
    tinted_symbol, GAP,
};
use crate::ssh;
use crate::update::{Updater, Updates};

/// Points of a chart.
const DETAIL: usize = 100;
/// How large everything is: a phone is held further away than it is small.
const REM: Pixels = px(18.);
/// How long people are told something.
const NOTICE: std::time::Duration = std::time::Duration::from_secs(6);

/// What fills the window.
#[derive(Clone)]
pub enum Screen {
    Hosts,
    Host(String, Entity<List>),
    Row(String, Entity<List>, RowKey),
    Pair(Entity<Pair>),
    Form(Entity<Form>),
}

/// What is over the screen.
enum Over {
    /// What can be done with a host.
    Host(String),
    /// Whether a host is to be removed.
    Remove(String),
    /// The ways to have hosts.
    Add,
    /// The key this phone signs in with.
    Key,
    /// The row shown is not there any more.
    Gone,
    Signals,
    Signal(Signal, Vec<Target>),
}

pub struct Phones {
    hosts: Entity<Hosts>,
    /// What phones are called.
    name: String,
    finds: fn() -> Option<Finder>,
    /// The last is shown.
    screens: Vec<Screen>,
    over: Option<Over>,
    /// Where a password is typed, for the question of this host with this number.
    secret: Option<(String, u64, Entity<TextInput>)>,
    notice: Option<(String, Task<()>)>,
    /// The row whose processes were signalled last.
    signalled: Option<RowKey>,
    watching: Vec<Subscription>,
    /// What lies over the edges, in dots of the screen.
    insets: Edges<f32>,
    _told: Option<Task<()>>,
    /// Where the platform can put a newer version in place of this one.
    updates: Option<Updates>,
    _reports: Option<Task<()>>,
    raw_keys: bool,
    leave: fn(&mut App),
    /// What a key says is being typed.
    typing: bool,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl Phones {
    pub fn new(
        hosts: Entity<Hosts>,
        name: String,
        finds: fn() -> Option<Finder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_appearance(window, |_, window, cx| {
            theme::follow(window.appearance(), cx);
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            let awake = window.is_window_active();
            this.hosts.update(cx, |hosts, cx| match awake {
                true => hosts.wake(cx),
                false => hosts.rest(cx),
            });
        })
        .detach();
        cx.observe(&hosts, |this, _, cx| {
            this.watch(cx);
            cx.notify();
        })
        .detach();
        cx.subscribe(&hosts, |this, _, Notice(text), cx| {
            this.tell(text.clone(), cx)
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            hosts,
            name,
            finds,
            screens: vec![Screen::Hosts],
            over: None,
            secret: None,
            notice: None,
            signalled: None,
            watching: Vec::new(),
            insets: Edges::default(),
            _told: None,
            updates: None,
            _reports: None,
            raw_keys: false,
            leave: |cx| cx.quit(),
            typing: false,
            scroll: ScrollHandle::new(),
            focus,
        };
        this.watch(cx);
        this
    }

    /// Stay clear of what lies over the edges.
    pub fn keep_clear_of(&mut self, insets: Receiver<Edges<f32>>, cx: &mut Context<Self>) {
        self._told = Some(cx.spawn(async move |this, cx| {
            while let Ok(insets) = insets.recv().await {
                let told = this.update(cx, |this, cx| {
                    this.insets = insets;
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
            }
        }));
    }

    /// Show which version this is, and offer newer ones.
    pub fn update_with(&mut self, updater: Updater, cx: &mut Context<Self>) {
        let Updater {
            installed,
            states,
            ask,
        } = updater;
        self.updates = Some(Updates::new(installed, ask));
        self._reports = Some(cx.spawn(async move |this, cx| {
            while let Ok(state) = states.recv().await {
                let told = this.update(cx, |this, cx| {
                    if let Some(updates) = &mut this.updates {
                        updates.report(state);
                    }
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    /// Go back from the first screen so.
    pub fn leave_with(&mut self, leave: fn(&mut App)) {
        self.leave = leave;
    }

    /// Type what keys say. Some keyboards on the screen send digits as keys, and all
    /// that are none send everything so.
    pub fn type_raw_keys(&mut self) {
        self.raw_keys = true;
    }

    fn on_raw_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = event.keystroke.clone();
        let modifiers = &keystroke.modifiers;
        let commands = modifiers.control || modifiers.alt || modifiers.platform;
        let typed = keystroke.key_char.as_deref().unwrap_or_default();
        let types = !typed.is_empty() && !typed.chars().any(char::is_control);
        if !self.raw_keys || self.typing || commands || !types {
            return;
        }
        cx.stop_propagation();
        self.typing = true;
        let this = cx.entity();
        // Once this event is done with.
        window.defer(cx, move |window, cx| {
            window.dispatch_keystroke(keystroke, cx);
            this.update(cx, |this, _| this.typing = false);
        });
    }

    fn clear(&self, window: &Window) -> Edges<Pixels> {
        let scale = window.scale_factor();
        self.insets.map(|inset| px(inset / scale))
    }

    /// Draw with what hosts measure.
    fn watch(&mut self, cx: &mut Context<Self>) {
        let machines = self.hosts.read(cx).machines().iter();
        let monitors: Vec<_> = machines.map(|machine| machine.monitor.clone()).collect();
        self.watching = monitors
            .iter()
            .map(|monitor| cx.observe(monitor, |_, _, cx| cx.notify()))
            .collect();
    }

    pub fn hosts(&self) -> &Entity<Hosts> {
        &self.hosts
    }

    pub fn screen(&self) -> &Screen {
        self.screens.last().unwrap_or(&Screen::Hosts)
    }

    fn go(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        self.screens.push(screen);
        self.arrive(window, cx);
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.over = None;
        self.scroll = ScrollHandle::new();
        // A field that is left takes no keys.
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Go back by one thing. Whether there was one.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(over) = self.over.take() {
            // There is nothing under it to go back to.
            if matches!(over, Over::Gone) {
                self.screens.pop();
            }
            self.arrive(window, cx);
            return true;
        }
        if let Screen::Pair(pair) = self.screen().clone() {
            if pair.update(cx, |pair, cx| pair.back(cx)) {
                window.focus(&self.focus, cx);
                return true;
            }
        }
        if self.screens.len() < 2 {
            return false;
        }
        self.screens.pop();
        self.arrive(window, cx);
        true
    }

    fn home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screens.truncate(1);
        self.arrive(window, cx);
    }

    fn tell(&mut self, text: String, cx: &mut Context<Self>) {
        let gone = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            });
        });
        self.notice = Some((text, gone));
        cx.notify();
    }

    pub fn show_host(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let hosts = self.hosts.read(cx);
        let Some(machine) = hosts.get(name) else {
            return;
        };
        // There is nothing to fill a screen with yet.
        if !measured(machine, cx) {
            return self.show(Over::Host(name.to_owned()), cx);
        }
        let (monitor, store) = (machine.monitor.clone(), hosts.store().clone());
        let list = cx.new(|cx| List::new(monitor, store, cx));
        cx.subscribe_in(&list, window, Self::asked).detach();
        cx.observe_in(&list, window, Self::moved).detach();
        self.go(Screen::Host(name.to_owned(), list), window, cx);
    }

    /// Tell of a row that is shown once it is gone, or leave it where that was wanted.
    fn moved(&mut self, list: Entity<List>, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Row(_, shown, key) = self.screen() else {
            return;
        };
        if *shown != list || !list.read(cx).is_gone() {
            return;
        }
        if self.signalled.as_ref() == Some(key) {
            self.signalled = None;
            self.screens.pop();
            self.arrive(window, cx);
        } else if !matches!(self.over, Some(Over::Gone)) {
            self.show(Over::Gone, cx);
        }
    }

    fn asked(
        &mut self,
        list: &Entity<List>,
        asked: &Asked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Screen::Host(host, _) = self.screen().clone() else {
            return;
        };
        match asked {
            Asked::Row(key) => self.go(Screen::Row(host, list.clone(), key.clone()), window, cx),
        }
    }

    /// Offer what can be sent to the processes of the row shown.
    pub fn show_signals(&mut self, cx: &mut Context<Self>) {
        self.show(Over::Signals, cx);
    }

    fn show(&mut self, over: Over, cx: &mut Context<Self>) {
        self.over = Some(over);
        cx.notify();
    }

    /// Ask whether to send a signal to the processes of the row shown.
    pub fn ask_to_signal(&mut self, signal: Signal, cx: &App) {
        if let Screen::Row(_, list, key) = self.screen() {
            let subject = list.read(cx).table().subject.as_ref();
            let same = subject.filter(|subject| subject.key == *key);
            self.over = same.map(|subject| Over::Signal(signal, subject.targets.clone()));
        }
    }

    /// Show what this phone signs in with.
    pub fn show_key(&mut self, cx: &mut Context<Self>) {
        self.show(Over::Key, cx);
    }

    pub fn add(&mut self, cx: &mut Context<Self>) {
        self.show(Over::Add, cx);
    }

    pub fn pair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let phone = Phone {
            name: self.name.clone(),
            key: self.hosts.read(cx).store().public_key(),
        };
        let finder = (self.finds)();
        let pair = cx.new(|cx| Pair::new(phone, finder, window, cx));
        cx.subscribe_in(&pair, window, |this, _, Taken(offer), window, cx| {
            let (count, computer) = (offer.routes.len(), offer.computer.clone());
            let left: Vec<_> = offer
                .left_out
                .iter()
                .map(|(name, _)| name.clone())
                .collect();
            let offer = offer.clone();
            let taken = this.hosts.update(cx, |hosts, cx| hosts.take(offer, cx));
            let hosts = if count == 1 { "host" } else { "hosts" };
            this.tell(
                match taken {
                    Err(error) => error,
                    Ok(()) if left.is_empty() => format!("{count} {hosts} from {computer}"),
                    Ok(()) => format!(
                        "{count} {hosts} from {computer}, without {}",
                        left.join(", ")
                    ),
                },
                cx,
            );
            this.home(window, cx);
        })
        .detach();
        self.go(Screen::Pair(pair), window, cx);
    }

    pub fn fill_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| Form::new(window, cx));
        cx.subscribe_in(&form, window, |this, form, Typed(route), window, cx| {
            let (name, route) = (route.name.clone(), route.clone());
            match this.hosts.update(cx, |hosts, cx| hosts.add(route, cx)) {
                Err(error) => form.update(cx, |form, cx| form.fail(error, cx)),
                Ok(()) => {
                    // It is new here, so it has something to ask.
                    this.hosts.update(cx, |hosts, cx| hosts.connect(&name, cx));
                    this.home(window, cx);
                }
            }
        })
        .detach();
        self.go(Screen::Form(form), window, cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // So the platform tells of the way back.
        if event.keystroke.key != "escape" {
            return;
        }
        cx.stop_propagation();
        if self.asking(cx).is_some() {
            return self.answer(None, cx);
        }
        if !self.back(window, cx) {
            (self.leave)(cx);
        }
    }

    fn asking(&self, cx: &App) -> Option<(String, u64)> {
        let machine = self.hosts.read(cx).asking(cx)?;
        let (number, _) = machine.monitor.read(cx).question()?;
        Some((machine.name().to_owned(), number))
    }

    /// Answer what a host asks, or decline to.
    fn answer(&mut self, answer: Option<String>, cx: &mut Context<Self>) {
        let asking = self.hosts.read(cx).asking(cx);
        if let Some(monitor) = asking.map(|machine| machine.monitor.clone()) {
            monitor.update(cx, |monitor, cx| monitor.answer(answer, cx));
        }
        self.secret = None;
        cx.notify();
    }

    /// Answer with what was typed, or agree.
    fn accept(&mut self, cx: &mut Context<Self>) {
        let Some(machine) = self.hosts.read(cx).asking(cx) else {
            return;
        };
        let monitor = machine.monitor.read(cx);
        let confirm = monitor.question().is_some_and(|(_, asked)| asked.confirm);
        let answer = match (&self.secret, confirm) {
            (_, true) => "yes".to_owned(),
            (Some((.., field)), false) => field.read(cx).text().to_owned(),
            (None, false) => return,
        };
        self.answer(Some(answer), cx);
    }

    /// What a host asks, over everything else.
    fn question(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some((host, number)) = self.asking(cx) else {
            self.secret = None;
            return None;
        };
        let field = match &self.secret {
            Some((asks, seen, field)) if (asks, *seen) == (&host, number) => field.clone(),
            _ => {
                let field = cx.new(|cx| TextInput::new(window, cx).masked().label("Answer"));
                cx.subscribe(&field, |this, _, event: &InputEvent, cx| {
                    if *event == InputEvent::Submit {
                        this.accept(cx);
                    }
                })
                .detach();
                let focus = field.read(cx).focus().clone();
                window.focus(&focus, cx);
                self.secret = Some((host.clone(), number, field.clone()));
                field
            }
        };
        let machine = self.hosts.read(cx).asking(cx)?;
        let (_, question) = machine.monitor.read(cx).question()?;
        let (this, declines) = (cx.entity(), cx.entity());
        let yes = if question.confirm {
            "Trust"
        } else {
            "Continue"
        };
        let title = match question.confirm {
            true => format!("Trust {host}?"),
            false => host,
        };
        let body = div()
            .child(heading(title, cx))
            .child(text(question.text.clone(), cx))
            .children((!question.confirm).then(|| parts::field("answer", &field, false)))
            .child(button(
                "accept",
                yes,
                ButtonVariant::Primary,
                move |_, cx| {
                    this.update(cx, |this, cx| this.accept(cx));
                },
                cx,
            ))
            .child(button(
                "decline",
                "Cancel",
                ButtonVariant::Secondary,
                move |_, cx| declines.update(cx, |this, cx| this.answer(None, cx)),
                cx,
            ));
        // A press beside it is as likely by mistake.
        Some(sheet(
            "question",
            |_, _| {},
            (body, None),
            self.clear(window),
            cx,
        ))
    }

    fn over(
        &self,
        over: &Over,
        clear: Edges<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let this = cx.entity();
        let close = {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.back(window, cx);
                });
            }
        };
        let cancel = button(
            "cancel",
            if matches!(over, Over::Key) {
                "Close"
            } else {
                "Cancel"
            },
            ButtonVariant::Secondary,
            close.clone(),
            cx,
        );
        let foot = (!matches!(over, Over::Gone)).then_some(cancel);
        let body = match over {
            Over::Add => div().child(heading("Add Hosts", cx)).child(self.ways(cx)),
            Over::Key => self.key(cx),
            Over::Gone => {
                let Screen::Row(host, list, _) = self.screen() else {
                    return None;
                };
                let name = list.read(cx).about().map(|about| about.title.clone());
                div()
                    .debug_selector(|| "row-gone".into())
                    .child(heading(
                        format!("{} has ended", name.unwrap_or_default()),
                        cx,
                    ))
                    .child(text(format!("Nothing of it runs on {host} any more."), cx))
                    .child(button(
                        "gone",
                        "Back to the Processes",
                        ButtonVariant::Primary,
                        close.clone(),
                        cx,
                    ))
            }
            Over::Host(name) => {
                let machine = self.hosts.read(cx).get(name)?;
                let ended = matches!(machine.monitor.read(cx).status(), Some(Status::Ended(_)));
                let (connect, remove) = (this.clone(), this.clone());
                let unknown = matches!(
                    machine.monitor.read(cx).status(),
                    Some(Status::Ended(reason)) if reason.ends_with(ssh::UNKNOWN)
                );
                let (connects, removed) = (name.clone(), name.clone());
                let label = if ended { "Connect" } else { "Disconnect" };
                div()
                    .child(heading(name.clone(), cx))
                    .child(small(way(machine), cx))
                    .children((!measured(machine, cx)).then(|| {
                        let status = machine.monitor.read(cx).status();
                        text(
                            match status {
                                Some(Status::Ended(reason)) => reason.clone(),
                                Some(Status::Connecting) => "Connecting…".into(),
                                _ => "Measuring…".into(),
                            },
                            cx,
                        )
                    }))
                    .child(button(
                        "host-connect",
                        label,
                        if ended {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        move |_, cx| {
                            connect.update(cx, |this, cx| {
                                this.over = None;
                                this.connect_or_leave(&connects, ended, cx);
                            });
                        },
                        cx,
                    ))
                    .children(unknown.then(|| {
                        let shows = this.clone();
                        button(
                            "host-key",
                            "This Phone's Key",
                            ButtonVariant::Secondary,
                            move |_, cx| shows.update(cx, |this, cx| this.show(Over::Key, cx)),
                            cx,
                        )
                    }))
                    .child(button(
                        "host-remove",
                        "Remove…",
                        ButtonVariant::Danger,
                        move |_, cx| {
                            remove.update(cx, |this, cx| {
                                this.show(Over::Remove(removed.clone()), cx);
                            });
                        },
                        cx,
                    ))
            }
            Over::Remove(name) => {
                let removed = name.clone();
                div()
                    .child(heading(format!("Remove {name}?"), cx))
                    .child(text(
                        "This phone forgets how to reach it. Nothing changes on the host.",
                        cx,
                    ))
                    .child(button(
                        "remove-confirm",
                        "Remove",
                        ButtonVariant::Danger,
                        move |window, cx| {
                            this.update(cx, |this, cx| this.remove(&removed, window, cx));
                        },
                        cx,
                    ))
            }
            Over::Signals => {
                let all = ending::OFFERED.concat();
                let all = all.into_iter().map(|signal| {
                    let (this, words) = (this.clone(), ending::words(signal));
                    marked(format!("signal-{}", signal.name()))
                        .child(choice(
                            signal.name(),
                            words.label,
                            format!("SIG{}. {}", signal.name(), words.meaning),
                            (
                                ending::icon(signal).unwrap_or(IconName::Zap),
                                ends(signal, cx),
                            ),
                            move |_, cx| {
                                this.update(cx, |this, cx| {
                                    this.ask_to_signal(signal, cx);
                                    cx.notify();
                                });
                            },
                            cx,
                        ))
                        .into_any_element()
                });
                div()
                    .child(
                        heading(kill_title(self.screen(), cx), cx)
                            .text_color(cx.theme().colors.danger),
                    )
                    .children(match self.screen() {
                        Screen::Row(host, list, _) => list
                            .read(cx)
                            .about()
                            .map(|about| small(format!("{} on {host}", about.title), cx)),
                        _ => None,
                    })
                    .child(choices(all.collect::<Vec<_>>(), cx))
            }
            Over::Signal(signal, targets) => {
                let Screen::Row(host, list, key) = self.screen() else {
                    return None;
                };
                let key = key.clone();
                let monitor = self.hosts.read(cx).get(host)?.monitor.clone();
                let subject = list.read(cx).table().subject.as_ref();
                let label = subject.map(|subject| subject.label.clone());
                let (title, target, effect) = ending::question(&ending::Ending {
                    signal: *signal,
                    label: label.unwrap_or_default(),
                    rows: 1,
                    on: vec![ending::On {
                        name: host.clone(),
                        monitor: monitor.clone(),
                        targets: targets.clone(),
                    }],
                });
                let (signal, targets) = (*signal, targets.clone());
                let variant = match signal {
                    Signal::Resume => ButtonVariant::Primary,
                    _ => ButtonVariant::Danger,
                };
                div()
                    .child(heading(title, cx))
                    .child(text(format!("{target} {effect}"), cx))
                    .child(button(
                        "signal-confirm",
                        ending::button(signal),
                        variant,
                        move |_, cx| {
                            monitor.update(cx, |monitor, cx| {
                                monitor.signal(signal, targets.clone(), cx);
                            });
                            this.update(cx, |this, cx| {
                                this.over = None;
                                this.signalled = Some(key.clone());
                                cx.notify();
                            });
                        },
                        cx,
                    ))
            }
        };
        Some(sheet("over", close, (body, foot), clear, cx))
    }

    fn connect_or_leave(&mut self, name: &str, connect: bool, cx: &mut Context<Self>) {
        self.hosts.update(cx, |hosts, cx| match connect {
            true => hosts.connect(name, cx),
            false => hosts.leave(name, cx),
        });
        cx.notify();
    }

    fn remove(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = self.hosts.update(cx, |hosts, cx| hosts.remove(name, cx)) {
            self.tell(error, cx);
        }
        self.home(window, cx);
    }

    fn back_symbol(&self, cx: &Context<Self>) -> AnyElement {
        let this = cx.entity();
        symbol(
            "back",
            IconName::ArrowLeft,
            move |window, cx| {
                this.update(cx, |this, cx| {
                    this.back(window, cx);
                });
            },
            cx,
        )
    }

    fn all_hosts(&self, cx: &Context<Self>) -> Div {
        let this = cx.entity();
        let machines = self.hosts.read(cx).machines();
        let live = machines
            .iter()
            .filter(|machine| machine.monitor.read(cx).is_live() && measured(machine, cx))
            .count();
        let note = match machines.len() {
            0 => None,
            count => Some(format!("{live} of {count} connected")),
        };
        let add = {
            let this = this.clone();
            symbol(
                "add",
                IconName::Plus,
                move |_, cx| this.update(cx, |this, cx| this.add(cx)),
                cx,
            )
        };
        let head = bar("SysWatch", note, None, vec![add], cx);
        let updates = self.updates.as_ref().map(|updates| updates.view(cx));
        let content = match machines {
            [] => div()
                .flex()
                .flex_col()
                .gap_4()
                .pt_6()
                .px(GAP)
                .child(heading("Watch your computers", cx))
                .child(text(
                    "SysWatch on this phone shows computers you reach over SSH. Nothing has to \
                     be installed on them.",
                    cx,
                ))
                .child(self.ways(cx))
                .children(updates)
                .pb(GAP),
            machines => div()
                .flex()
                .flex_col()
                .gap(GAP)
                .p(GAP)
                .children(machines.iter().map(|machine| self.tile(machine, cx)))
                .children(updates),
        };
        self.screen_of(head, content)
    }

    /// A screen that scrolls under its bar.
    fn screen_of(&self, head: Div, content: Div) -> Div {
        div().flex().flex_col().size_full().child(head).child(
            div()
                .flex_1()
                .min_h_0()
                .child(scrolled("screen", &self.scroll, content)),
        )
    }

    fn tile(&self, machine: &Machine, cx: &Context<Self>) -> AnyElement {
        let name = machine.name().to_owned();
        let colors = &cx.theme().colors;
        let monitor = machine.monitor.read(cx);
        let (this, shown) = (cx.entity(), name.clone());
        let panel = Panel::new(name.clone())
            .icon(
                IconName::Server,
                match monitor.is_live() {
                    true => colors.fg_muted,
                    false => colors.fg_subtle,
                },
            )
            .on_open(move |window, cx| {
                this.update(cx, |this, cx| this.show_host(&shown, window, cx));
            });
        let panel = match (monitor.latest(), monitor.status()) {
            (Some(snap), Some(Status::Live(_))) => {
                let data = HostPanel::new(snap, &monitor.history, DETAIL);
                panel
                    .note(format!("up {}", format::uptime(snap.host.uptime_secs)))
                    .children(readings(&data, cx))
            }
            (_, status) => panel.child(self.waiting(&name, status, cx)),
        };
        marked(format!("host-{name}"))
            .child(panel.w_full())
            .into_any_element()
    }

    /// Why there are no readings, and what can be done about it.
    fn waiting(&self, name: &str, status: Option<&Status>, cx: &Context<Self>) -> Div {
        let column = div().flex().flex_col().gap_3();
        let reason = match status {
            Some(Status::Ended(reason)) => reason,
            Some(Status::Connecting) => return column.child(small("Connecting…", cx)),
            _ => return column.child(small("Measuring…", cx)),
        };
        let (this, shows, connects) = (cx.entity(), cx.entity(), name.to_owned());
        let warning = cx.theme().colors.warning;
        let unknown = reason.ends_with(ssh::UNKNOWN);
        column
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(small("Not connected", cx).text_color(warning))
                    .child(small(reason.clone(), cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    // Not a press on the tile.
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(button(
                        format!("connect-{name}"),
                        "Connect",
                        ButtonVariant::Secondary,
                        move |_, cx| {
                            this.update(cx, |this, cx| {
                                this.connect_or_leave(&connects, true, cx);
                            });
                        },
                        cx,
                    ))
                    .children(unknown.then(|| {
                        button(
                            format!("key-{name}"),
                            "This Phone's Key",
                            ButtonVariant::Secondary,
                            move |_, cx| {
                                shows.update(cx, |this, cx| this.show(Over::Key, cx));
                            },
                            cx,
                        )
                    })),
            )
    }

    fn host(&self, name: &str, list: &Entity<List>, cx: &Context<Self>) -> Div {
        let Some(machine) = self.hosts.read(cx).get(name) else {
            return div();
        };
        let monitor = machine.monitor.read(cx);
        let more = {
            let (this, name) = (cx.entity(), name.to_owned());
            symbol(
                "more",
                IconName::EllipsisVertical,
                move |_, cx| {
                    this.update(cx, |this, cx| {
                        this.show(Over::Host(name.clone()), cx);
                    });
                },
                cx,
            )
        };
        let head = bar(
            name.to_owned(),
            Some(about(monitor)),
            Some(self.back_symbol(cx)),
            vec![more],
            cx,
        );
        let ended = match monitor.status() {
            Some(Status::Live(_)) => None,
            status => Some(div().px(GAP).pb_2().child(self.waiting(name, status, cx))),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(head)
            .children(ended)
            .children(
                monitor
                    .shown()
                    .map(|_| div().flex_1().min_h_0().child(list.clone())),
            )
    }

    fn row(&self, host: &str, list: &Entity<List>, cx: &Context<Self>) -> Div {
        let (title, what) = list::title(list.read(cx)).unwrap_or_default();
        let live = self
            .hosts
            .read(cx)
            .get(host)
            .is_some_and(|machine| machine.monitor.read(cx).is_live());
        let actions = {
            let (kill, copy) = (cx.entity(), cx.entity());
            let danger = cx.theme().colors.danger;
            let kill = tinted_symbol(
                "kill",
                IconName::Zap,
                danger,
                move |_, cx| {
                    kill.update(cx, |this, cx| this.show_signals(cx));
                },
                cx,
            );
            let text = list.read(cx).about().map(Details::text).unwrap_or_default();
            let copy = symbol(
                "copy",
                IconName::Copy,
                move |_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    copy.update(cx, |this, cx| this.tell("Copied".into(), cx));
                },
                cx,
            );
            // A host that is not connected takes none.
            live.then_some(kill).into_iter().chain([copy]).collect()
        };
        let head = bar(title, Some(what), Some(self.back_symbol(cx)), actions, cx);
        self.screen_of(head, list::page(list, cx).unwrap_or_else(div))
    }

    /// The ways to have hosts.
    fn ways(&self, cx: &Context<Self>) -> Div {
        let way = |id: &'static str,
                   name: &'static str,
                   note: &'static str,
                   icon: IconName,
                   go: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let this = cx.entity();
            marked(id)
                .child(choice(
                    id,
                    name,
                    note,
                    (icon, cx.theme().colors.fg_muted),
                    move |window, cx| this.update(cx, |this, cx| go(this, window, cx)),
                    cx,
                ))
                .into_any_element()
        };
        choices(
            [
                way(
                    "way-pair",
                    "From your computer",
                    "Take the hosts SysWatch has there",
                    IconName::Monitor,
                    Self::pair,
                ),
                way(
                    "way-form",
                    "Type a host",
                    "Its address and a user name",
                    IconName::Server,
                    Self::fill_in,
                ),
                way(
                    "way-key",
                    "This phone's key",
                    "To add to a host by hand",
                    IconName::Key,
                    |this, _, cx| this.show(Over::Key, cx),
                ),
            ],
            cx,
        )
    }

    fn key(&self, cx: &Context<Self>) -> Div {
        let line = format!("restrict {}", self.hosts.read(cx).store().public_key());
        let (this, copied) = (cx.entity(), line.clone());
        div()
            .child(heading("This Phone's Key", cx))
            .child(text(
                "Add this line to ~/.ssh/authorized_keys of the user you sign in as. It only \
                 lets this phone run commands.",
                cx,
            ))
            .child(
                div()
                    .debug_selector(|| "key".into())
                    .p_3()
                    .rounded(cx.theme().radius(ely_core::theme::Radius::Md))
                    .bg(cx.theme().colors.sunken)
                    .text_size(cx.theme().text_size(TextSize::Sm))
                    .child(line),
            )
            .child(button(
                "copy-key",
                "Copy",
                ButtonVariant::Primary,
                move |_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    this.update(cx, |this, cx| {
                        this.over = None;
                        this.tell("Copied".into(), cx);
                    });
                },
                cx,
            ))
    }

    fn content(&self, cx: &Context<Self>) -> Div {
        let under = |title: &'static str, content: Div| {
            let head = bar(title, None, Some(self.back_symbol(cx)), Vec::new(), cx);
            self.screen_of(head, content.pb_6())
        };
        match self.screen() {
            Screen::Hosts => self.all_hosts(cx),
            Screen::Host(name, list) => self.host(name, list, cx),
            Screen::Row(host, list, _) => self.row(host, list, cx),

            Screen::Pair(pair) => under("From Your Computer", div().child(pair.clone())),
            Screen::Form(form) => under("Type a Host", div().child(form.clone())),
        }
    }
}

/// The colour of a signal: those that end something say so.
fn ends(signal: Signal, cx: &App) -> Hsla {
    let colors = &cx.theme().colors;
    match signal {
        Signal::Pause | Signal::Resume | Signal::User1 | Signal::User2 => colors.fg_muted,
        _ => colors.danger,
    }
}

/// What ends with a signal.
fn kill_title(screen: &Screen, cx: &App) -> String {
    let subject = match screen {
        Screen::Row(_, list, _) => list.read(cx).table().subject.clone(),
        _ => None,
    };
    match subject.as_ref().map(|subject| subject.targets.as_slice()) {
        Some([target]) => format!("Kill {}", target.name),
        Some(targets) => format!("Kill {} Processes", targets.len()),
        None => "Kill".into(),
    }
}

fn measured(machine: &Machine, cx: &App) -> bool {
    machine.monitor.read(cx).latest().is_some()
}

/// The way to a host, for people.
fn way(machine: &Machine) -> String {
    let hops: Vec<_> = machine
        .saved
        .route
        .hops
        .iter()
        .map(ToString::to_string)
        .collect();
    let way = hops.join(" → ");
    match &machine.saved.from {
        Some(computer) => format!("{way} · from {computer}"),
        None => way,
    }
}

/// What is known of a host.
fn about(monitor: &Monitor) -> String {
    let standing = match monitor.status() {
        Some(Status::Live(_)) => None,
        Some(Status::Connecting | Status::Installing) => Some("connecting"),
        _ => Some("not connected"),
    };
    let snap = monitor.latest();
    let os = snap.map(|snap| snap.host.os.clone());
    let up = snap.map(|snap| format!("up {}", format::uptime(snap.host.uptime_secs)));
    let known = [standing.map(str::to_owned), os, up];
    let known: Vec<_> = known
        .into_iter()
        .flatten()
        .filter(|text| !text.is_empty())
        .collect();
    known.join(" · ")
}

impl Focusable for Phones {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Phones {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(REM);
        let clear = self.clear(window);
        let question = self.question(window, cx);
        let content = self.content(cx);
        let over = match (&question, self.over.take()) {
            (None, Some(over)) => {
                let shown = self.over(&over, clear, cx);
                self.over = Some(over);
                shown
            }
            (_, over) => {
                self.over = over;
                None
            }
        };
        let code = match (&question, self.screen().clone()) {
            (None, Screen::Pair(pair)) => Pair::code(&pair, cx).map(|body| {
                let this = cx.entity();
                let away = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| {
                        this.back(window, cx);
                    });
                };
                let cancel = button(
                    "code-cancel",
                    "Cancel",
                    ButtonVariant::Secondary,
                    away.clone(),
                    cx,
                );
                sheet("code-sheet", away, (body, Some(cancel)), clear, cx)
            }),
            _ => None,
        };
        let notice = self.notice.as_ref().map(|(text, _)| text.clone());
        let theme = cx.theme();
        div()
            .id("phone")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::on_key))
            .on_key_down(cx.listener(Self::on_raw_key))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .pt(clear.top)
            .pb(clear.bottom)
            .pl(clear.left)
            .pr(clear.right)
            .bg(theme.colors.bg)
            .text_color(theme.colors.fg)
            .font_family(FONT)
            .text_size(theme.text_size(TextSize::Md))
            .child(div().flex_1().min_h_0().child(content))
            .children(code)
            .children(over)
            .children(question)
            .children(notice.map(|text| {
                let (this, theme) = (cx.entity(), cx.theme());
                div()
                    .id("notice")
                    .debug_selector(|| "notice".into())
                    .absolute()
                    .left(GAP)
                    .right(GAP)
                    .bottom(clear.bottom + px(16.))
                    .p_3()
                    .rounded(theme.radius(ely_core::theme::Radius::Md))
                    .border_1()
                    .border_color(theme.colors.border_strong)
                    .bg(theme.colors.tooltip_bg)
                    .text_color(theme.colors.tooltip_fg)
                    .on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            this.notice = None;
                            cx.notify();
                        });
                    })
                    .child(text)
            }))
    }
}

/// What is shown where the app cannot start.
pub struct Broken(pub String);

impl Render for Broken {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .p_4()
            .bg(theme.colors.bg)
            .font_family(FONT)
            .child(problem(self.0.clone(), cx))
    }
}

#[cfg(test)]
mod tests;
