//! The app's window: a toolbar over the overview or one view.
//!
//! [`MainWindow`] owns the machine and view shown, keys, dialogs and layout. The
//! charts and the processes render independently and are cached, so scrolling
//! the process list does not repaint the charts.

mod cards;
mod connection;
mod cursor;
mod dashboard;
mod desktop;
mod details;
mod disk_space;
pub mod ending;
mod finder;
mod fleet;
mod head;
mod host_bar;
mod host_form;
mod host_list;
mod look;
mod pages;
mod phone;
mod process_activity;
mod processes;
mod readings;
mod row_menu;
mod section;
mod settings;
mod shortcuts;
mod toolbar;

use ely_core::feedback::{Toast, ToastViewport, Toaster};
use ely_core::forms::{InputEvent, TextInput};
use ely_core::primitives::{lent, Severity};
use ely_core::shell::ResizeBorder;
use ely_core::theme::{ActiveTheme as _, Radius, TextSize};
use gpui::{
    div, prelude::*, AnyElement, App, Context, Decorations, Entity, FocusHandle, Focusable,
    KeyDownEvent, Render, ScrollHandle, StyleRefinement, Window,
};
use syswatch_core::fleet::Subject as AcrossHosts;
use syswatch_core::format;
use syswatch_core::panels::SelfUse;
use syswatch_core::process_tree::Step;
use syswatch_core::remote::{Host, Status};
use syswatch_core::signal::Signal;

use crate::command::{
    command, AddHost, CloseWindow, Command, Finding, ManageHosts, Minimize, Navigate, Show,
    ShowSettings, ShowShortcuts, TogglePause, View, PROCESS_LIST_KEYS,
};
use crate::components::scrolled;
use crate::elevation::Elevation;
use crate::hosts::Hosts;
use crate::layout::{cards_height, processes_height, GAP};
use crate::monitor::{Monitor, NotInstalled, Signalled, Standing};
use crate::preferences::Preferences;
use crate::{theme, FONT};
use dashboard::Dashboard;
pub use details::sessions::{Answer, Guess, Session};
use ending::Ending;
pub use fleet::readings;
use fleet::{Fleet, Member};
use host_form::{HostForm, Saved};
pub use look::Now;
pub use phone::PhoneDialog;
pub use processes::{name_run, Processes};
use row_menu::Asked;

/// Refusals named in one message.
const NAMED_REFUSALS: usize = 3;

pub struct MainWindow {
    /// This machine, then every other one shown so far.
    machines: Vec<Machine>,
    shown: usize,
    hosts: Entity<Hosts>,
    preferences: Entity<Preferences>,
    fleet: Entity<Fleet>,
    /// Which readers of every process of this Mac answer.
    elevation: Entity<Elevation>,
    view: View,
    scroll: ScrollHandle,
    dialog: Option<Dialog>,
    /// Where a password is typed, for the question with this number.
    secret: Option<(usize, u64, Entity<TextInput>)>,
    toaster: Entity<Toaster>,
    /// Whether a dialog was over the window at the last frame.
    covered: bool,
    /// Last displayed self CPU/memory readout from this computer.
    self_use: Option<SelfUse>,
    focus: FocusHandle,
}

/// A machine and its views, which keep their state while another is shown.
struct Machine {
    /// `None` for this machine.
    host: Option<Host>,
    monitor: Entity<Monitor>,
    dashboard: Entity<Dashboard>,
    processes: Entity<Processes>,
    /// Whether it was last connected to without asking anything.
    quiet: bool,
    /// As it was when last told. Reading the monitor instead while drawing would
    /// draw the window again with each of its samples, seen or not.
    standing: Standing,
}

impl Machine {
    fn is(&self, name: &str) -> bool {
        self.host.as_ref().is_some_and(|host| host.name == name)
    }

    /// The host's, empty for this machine.
    fn name(&self) -> &str {
        self.host.as_ref().map_or("", |host| &host.name)
    }
}

/// What fills the window's foreground.
enum Dialog {
    Shortcuts,
    Settings,
    Hosts,
    Form(Entity<HostForm>),
    Phone(Entity<PhoneDialog>),
    /// Install the copy that comes with the app on the host shown.
    Install,
    /// Signal processes; the confirming button holds this focus, so Enter presses it.
    End(Ending, FocusHandle),
}

/// What the toolbar says about the machines.
struct Shown {
    name: String,
    uptime: Option<String>,
    /// Whether it is another machine.
    remote: bool,
    connected: bool,
    /// Whether a copy can be installed for full detail.
    can_install: bool,
    /// The saved hosts, and whether each is shown.
    hosts: Vec<(String, bool)>,
    /// Every machine is shown: how many there are and how many are measured.
    all: Option<(usize, usize)>,
    /// What this SysWatch process itself uses on this computer.
    self_use: Option<SelfUse>,
}

impl MainWindow {
    pub fn new(
        monitor: Entity<Monitor>,
        hosts: Entity<Hosts>,
        preferences: Entity<Preferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        theme::set_preference(preferences.read(cx).theme(), cx);
        crate::components::set_style(preferences.read(cx).charts(), cx);
        cx.observe_window_appearance(window, |this, window, cx| {
            theme::appearance_changed(this.preferences.read(cx).theme(), window.appearance(), cx);
        })
        .detach();
        cx.observe(&hosts, |this, _, cx| {
            this.forget_removed(cx);
            this.show_fleet(cx);
        })
        .detach();
        let fleet = {
            let preferences = preferences.clone();
            cx.new(|cx| Fleet::new(preferences, cx))
        };
        cx.subscribe(&fleet, |this, _, asked: &fleet::Asked, cx| match asked {
            fleet::Asked::Show(id) if id.is_empty() => this.show_this_computer(cx),
            fleet::Asked::Show(id) => this.show_host(id, cx),
            fleet::Asked::Connect(id) => {
                if let Some(at) = this.machines.iter().position(|machine| machine.is(id)) {
                    this.connect(at, true, cx);
                }
            }
            fleet::Asked::End { signal, subject } => this.end_on(*signal, subject, cx),
        })
        .detach();
        cx.observe(&preferences, |this, _, cx| {
            let history = this.preferences.read(cx).history();
            for machine in &this.machines {
                machine
                    .monitor
                    .update(cx, |monitor, cx| monitor.keep(history, cx));
            }
            cx.notify();
        })
        .detach();
        // A process that ends without dropping this would leave sockets behind.
        cx.on_app_quit(|this, cx| {
            this.preferences
                .update(cx, |preferences, _| preferences.settle());
            for machine in this
                .machines
                .iter()
                .filter(|machine| machine.host.is_some())
            {
                machine
                    .monitor
                    .update(cx, |monitor, cx| monitor.disconnect(cx));
            }
            std::future::ready(())
        })
        .detach();
        let elevation = cx.new(|_| Elevation::default());
        cx.observe(&elevation, |_, _, cx| cx.notify()).detach();
        let toaster = cx.new(|_| Toaster::default());
        cx.observe(&toaster, |_, _, cx| cx.notify()).detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let here = Self::machine(None, monitor, &preferences, &hosts, cx);
        let self_use = here.monitor.read(cx).self_use().cloned();
        Self {
            machines: vec![here],
            shown: 0,
            hosts,
            preferences,
            fleet,
            elevation,
            view: View::default(),
            scroll: ScrollHandle::new(),
            dialog: None,
            secret: None,
            toaster,
            covered: false,
            self_use,
            focus,
        }
    }

    fn machine(
        host: Option<Host>,
        monitor: Entity<Monitor>,
        preferences: &Entity<Preferences>,
        hosts: &Entity<Hosts>,
        cx: &mut Context<Self>,
    ) -> Machine {
        let history = preferences.read(cx).history();
        monitor.update(cx, |monitor, cx| monitor.keep(history, cx));
        let ssh = hosts.read(cx).ssh().clone();
        let dashboard = cx.new(|cx| Dashboard::new(monitor.clone(), host.clone(), ssh, cx));
        let processes = {
            let preferences = preferences.clone();
            cx.new(|cx| Processes::new(monitor.clone(), preferences, cx))
        };
        cx.subscribe(&dashboard, |this, _, &Show(view), cx| this.show(view, cx))
            .detach();
        let on = monitor.clone();
        cx.subscribe(&processes, move |this, _, asked: &Asked, cx| {
            this.asked(asked.clone(), &on, cx);
        })
        .detach();
        cx.subscribe(&monitor, |this, _, signalled: &Signalled, cx| {
            this.report(signalled, cx);
        })
        .detach();
        cx.subscribe(&monitor, |this, monitor, _: &NotInstalled, cx| {
            let machine = this.machines.iter().find(|m| m.monitor == monitor);
            let name = machine.map_or("", Machine::name);
            let toast = Toast::new(format!("SysWatch does not run on {name}"))
                .body("It is measured without it, as before.")
                .severity(Severity::Danger);
            this.toast(toast, cx);
        })
        .detach();
        cx.observe(&monitor, |this, monitor, cx| this.changed(&monitor, cx))
            .detach();
        Machine {
            standing: monitor.read(cx).standing(),
            host,
            monitor,
            dashboard,
            processes,
            quiet: false,
        }
    }

    /// The toolbar names the machine once it is known, and shows a pause. Readings
    /// of one that is not shown change nothing, except this app's own readout.
    fn changed(&mut self, monitor: &Entity<Monitor>, cx: &mut Context<Self>) {
        let Some(at) = self.machines.iter().position(|m| m.monitor == *monitor) else {
            return;
        };
        let standing = monitor.read(cx).standing();
        let self_changed = at == 0 && {
            let now = monitor.read(cx).self_use();
            let changed = now != self.self_use.as_ref();
            if changed {
                self.self_use = now.cloned();
            }
            changed
        };
        if at == self.shown || standing != self.machines[at].standing || self_changed {
            self.machines[at].standing = standing;
            cx.notify();
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn shortcuts_shown(&self) -> bool {
        matches!(self.dialog, Some(Dialog::Shortcuts))
    }

    pub fn processes(&self) -> &Entity<Processes> {
        &self.machines[self.shown].processes
    }

    /// The machine shown.
    pub fn monitor(&self) -> &Entity<Monitor> {
        &self.machines[self.shown].monitor
    }

    fn show(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        for machine in &self.machines {
            machine
                .dashboard
                .update(cx, |dashboard, cx| dashboard.show(view, cx));
        }
        self.show_fleet(cx);
        cx.notify();
    }

    /// Have every machine on screen, or none of them.
    fn show_fleet(&mut self, cx: &mut Context<Self>) {
        let members = (self.view == View::AllHosts).then(|| self.members(cx));
        self.fleet.update(cx, |fleet, cx| fleet.show(members, cx));
    }

    /// This machine and every saved host, connected to where it was not before.
    fn members(&mut self, cx: &mut Context<Self>) -> Vec<Member> {
        for host in self.hosts.read(cx).saved().to_vec() {
            if !self.machines.iter().any(|machine| machine.is(&host.name)) {
                let at = self.add_machine(host, cx);
                // What there is to ask is asked when people want to.
                self.connect(at, false, cx);
            }
        }
        let hosts = self.hosts.read(cx).saved().iter();
        std::iter::once("")
            .chain(hosts.map(|host| host.name.as_str()))
            .filter_map(|id| {
                let machine = self.machines.iter().find(|machine| machine.name() == id)?;
                Some(Member {
                    id: id.to_owned(),
                    monitor: machine.monitor.clone(),
                })
            })
            .collect()
    }

    fn add_machine(&mut self, host: Host, cx: &mut Context<Self>) -> usize {
        let monitor = cx.new(|_| Monitor::default());
        let machine = Self::machine(Some(host), monitor, &self.preferences, &self.hosts, cx);
        let view = self.view;
        machine
            .dashboard
            .update(cx, |dashboard, cx| dashboard.show(view, cx));
        self.machines.push(machine);
        self.machines.len() - 1
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(command) = command(&event.keystroke) else {
            return;
        };
        // A dialog or a menu has the keys, and what is typed there is not for the
        // window.
        let closes = self.shortcuts_shown() && command == Command::Shortcuts;
        if (self.covered || lent(window, cx)) && !closes {
            return;
        }
        // What is looked for is typed.
        if self.finding(window, cx)
            || (self.view == View::Disk
                && self.machines[self.shown]
                    .dashboard
                    .read(cx)
                    .editing_space(window, cx))
        {
            return;
        }
        cx.stop_propagation();
        self.run(command, window, cx);
    }

    pub fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Show(view) => self.show(view, cx),
            Command::Back if self.dialog.is_some() => self.close_dialog(cx),
            Command::Back if self.found(cx) => self.run(Command::Unfind, window, cx),
            Command::Move(Step::Toggle) if self.found(cx) => {
                self.run(Command::Reveal, window, cx);
            }
            Command::Find | Command::Reveal | Command::Unfind => self.find(command, window, cx),
            Command::Back
                if self.view != View::AllHosts && self.monitor().read(cx).look().is_some() =>
            {
                self.look_at_now(cx);
            }
            Command::Back
                if matches!(self.view, View::Overview | View::Processes | View::AllHosts)
                    && self.preferences.read(cx).details_visible() =>
            {
                self.preferences.update(cx, |preferences, cx| {
                    preferences.set_details_visible(false, cx);
                });
            }
            Command::Back => self.show(View::Overview, cx),
            // Every machine is shown as it is now.
            Command::Earlier | Command::Later if self.view == View::AllHosts => {}
            Command::Earlier => self.step(-1, cx),
            Command::Later => self.step(1, cx),
            Command::Pause => self.toggle_pause(cx),
            Command::Shortcuts if self.shortcuts_shown() => self.close_dialog(cx),
            Command::Shortcuts => self.open(Dialog::Shortcuts, cx),
            Command::ManageHosts => self.open(Dialog::Hosts, cx),
            Command::Settings => {
                self.elevation
                    .update(cx, |elevation, cx| elevation.refresh(cx));
                self.open(Dialog::Settings, cx);
            }
            Command::AddHost => {
                let hosts = self.hosts.clone();
                let form = cx.new(|cx| HostForm::add(&hosts, window, cx));
                self.open_form(form, cx);
            }
            Command::Move(_)
            | Command::Extend(_)
            | Command::Page(_)
            | Command::Expand
            | Command::Collapse
            | Command::ExpandBranch(_)
            | Command::Menu
                if self.view == View::AllHosts =>
            {
                self.fleet.update(cx, |fleet, cx| fleet.run(command, cx));
            }
            Command::Move(_)
            | Command::Extend(_)
            | Command::Page(_)
            | Command::Expand
            | Command::Collapse
            | Command::ExpandBranch(_)
            | Command::Menu => self
                .processes()
                .clone()
                .update(cx, |processes, cx| processes.run(command, cx)),
        }
    }

    /// Look for rows of the list, or no longer.
    fn find(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_list() {
            self.show(View::Processes, cx);
        }
        match self.view {
            View::AllHosts => self
                .fleet
                .update(cx, |fleet, cx| fleet.find(command, window, cx)),
            _ => self.processes().clone().update(cx, |processes, cx| {
                processes.find(command, window, cx);
            }),
        }
    }

    /// Whether the view has a list.
    fn has_list(&self) -> bool {
        matches!(self.view, View::Overview | View::Processes | View::AllHosts)
    }

    /// Whether shortcuts are for the process tree.
    fn has_list_keys(&self, window: &Window) -> bool {
        self.has_list() && self.focus.is_focused(window) && !self.covered
    }

    /// Whether the list shown is of rows that were looked for.
    fn found(&self, cx: &App) -> bool {
        match self.view {
            View::AllHosts => self.fleet.read(cx).finds(),
            _ => self.has_list() && self.processes().read(cx).finds(),
        }
    }

    /// Whether the keys are for a field that rows are looked for with.
    fn finding(&self, window: &Window, cx: &App) -> bool {
        let mut lists = self.machines.iter().map(|machine| &machine.processes);
        self.fleet.read(cx).has_keys(window, cx)
            || lists.any(|list| list.read(cx).has_keys(window, cx))
    }

    /// Whether that field is shown.
    fn finding_here(&self, window: &Window, cx: &App) -> bool {
        match self.view {
            View::AllHosts => self.fleet.read(cx).has_keys(window, cx),
            _ => self.has_list() && self.processes().read(cx).has_keys(window, cx),
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        self.monitor()
            .clone()
            .update(cx, |monitor, cx| monitor.step(by, cx));
    }

    /// Leave the past.
    pub(crate) fn look_at_now(&mut self, cx: &mut Context<Self>) {
        self.monitor()
            .clone()
            .update(cx, |monitor, cx| monitor.look_at_now(cx));
    }

    fn open(&mut self, dialog: Dialog, cx: &mut Context<Self>) {
        self.dialog = Some(dialog);
        cx.notify();
    }

    fn open_form(&mut self, form: Entity<HostForm>, cx: &mut Context<Self>) {
        cx.subscribe(&form, |this, _, Saved(hosts), cx| {
            this.close_dialog(cx);
            // One new host is shown; several are there to choose from.
            if let [host] = hosts.as_slice() {
                this.show_host(&host.name, cx);
            }
        })
        .detach();
        self.open(Dialog::Form(form), cx);
    }

    /// Hand the hosts to a phone.
    pub fn connect_phone(&mut self, cx: &mut Context<Self>) {
        let computer = self.name_of(&self.machines[0], cx);
        let hosts = self.hosts.read(cx);
        let (saved, ssh) = (hosts.saved().to_vec(), hosts.ssh().clone());
        let dialog = cx.new(|cx| PhoneDialog::new(computer, saved, ssh, cx));
        cx.subscribe(&dialog, |this, _, _: &phone::Close, cx| {
            this.close_dialog(cx)
        })
        .detach();
        self.open(Dialog::Phone(dialog), cx);
    }

    /// The dialog that does, while it is open.
    pub fn phone(&self) -> Option<&Entity<PhoneDialog>> {
        match &self.dialog {
            Some(Dialog::Phone(dialog)) => Some(dialog),
            _ => None,
        }
    }

    /// Which readers of every process of this Mac answer.
    pub fn elevation(&self) -> &Entity<Elevation> {
        &self.elevation
    }

    pub(crate) fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        cx.notify();
    }

    pub fn show_this_computer(&mut self, cx: &mut Context<Self>) {
        self.shown = 0;
        self.leave_fleet(cx);
        cx.notify();
    }

    /// Show one machine.
    fn leave_fleet(&mut self, cx: &mut Context<Self>) {
        if self.view == View::AllHosts {
            self.show(View::Overview, cx);
        }
    }

    /// Pause every machine on screen, or resume them.
    fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        let paused = self.paused(cx);
        let machines = match self.view {
            View::AllHosts => &self.machines[..],
            _ => std::slice::from_ref(&self.machines[self.shown]),
        };
        for machine in machines {
            machine.monitor.update(cx, |monitor, cx| {
                if monitor.paused() == paused {
                    monitor.toggle_pause(cx);
                }
            });
        }
    }

    /// Whether every machine on screen is paused.
    fn paused(&self, cx: &App) -> bool {
        match self.view {
            View::AllHosts => {
                let mut monitors = self.machines.iter().map(|machine| &machine.monitor);
                monitors.all(|monitor| monitor.read(cx).paused())
            }
            _ => self.monitor().read(cx).paused(),
        }
    }

    /// Show a saved host, connecting to it the first time.
    pub fn show_host(&mut self, name: &str, cx: &mut Context<Self>) {
        self.dialog = None;
        match self.machines.iter().position(|machine| machine.is(name)) {
            Some(at) => {
                self.shown = at;
                let machine = &self.machines[at];
                let ended = matches!(machine.monitor.read(cx).status(), Some(Status::Ended(_)));
                // It may only have had something to ask.
                if machine.quiet && ended {
                    self.reconnect(cx);
                }
            }
            None => {
                let Some(host) = self.hosts.read(cx).get(name).cloned() else {
                    return;
                };
                self.shown = self.add_machine(host, cx);
                self.reconnect(cx);
            }
        }
        self.leave_fleet(cx);
        cx.notify();
    }

    /// Connect to the host shown.
    pub(crate) fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.connect(self.shown, true, cx);
    }

    /// Connect to a host, asking what there is to ask or not at all.
    fn connect(&mut self, at: usize, ask: bool, cx: &mut Context<Self>) {
        let machine = &mut self.machines[at];
        let Some(host) = &machine.host else {
            return;
        };
        machine.quiet = !ask;
        let connection = self.hosts.read(cx).connect(host, ask);
        machine
            .monitor
            .update(cx, |monitor, cx| monitor.connect(connection, cx));
    }

    pub(crate) fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.monitor()
            .clone()
            .update(cx, |monitor, cx| monitor.disconnect(cx));
    }

    pub fn offer_install(&mut self, cx: &mut Context<Self>) {
        self.open(Dialog::Install, cx);
    }

    pub(crate) fn install(&mut self, cx: &mut Context<Self>) {
        self.monitor().read(cx).install();
    }

    pub(crate) fn change_host(&mut self, host: &Host, window: &mut Window, cx: &mut Context<Self>) {
        let hosts = self.hosts.clone();
        let form = cx.new(|cx| HostForm::change(&hosts, host, window, cx));
        self.open_form(form, cx);
    }

    /// Change the host shown.
    pub(crate) fn change_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(host) = self.machines[self.shown].host.clone() {
            self.change_host(&host, window, cx);
        }
    }

    /// Remove a saved host, with a way back.
    pub(crate) fn remove_host(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(host) = self.hosts.read(cx).get(name).cloned() else {
            return;
        };
        let removed = self.hosts.update(cx, |hosts, cx| hosts.remove(name, cx));
        let main = cx.entity();
        let toast = match removed {
            Ok(()) => Toast::new(format!("Removed {name}")).undo(move |_, cx| {
                main.update(cx, |main, cx| main.restore_host(host.clone(), cx));
            }),
            Err(error) => Toast::new(error).severity(Severity::Danger),
        };
        self.toast(toast, cx);
    }

    fn restore_host(&mut self, host: Host, cx: &mut Context<Self>) {
        let restored = self.hosts.update(cx, |hosts, cx| hosts.add(vec![host], cx));
        if let Err(error) = restored {
            self.toast(Toast::new(error).severity(Severity::Danger), cx);
        }
    }

    /// Leave machines that are no longer saved, and the ones whose details
    /// changed, which connect anew when they are next shown.
    fn forget_removed(&mut self, cx: &mut Context<Self>) {
        let hosts = self.hosts.read(cx);
        let shown = self.machines[self.shown].host.clone();
        self.machines.retain(|machine| {
            let host = machine.host.as_ref();
            host.is_none_or(|host| hosts.get(&host.name) == Some(host))
        });
        self.shown = self
            .machines
            .iter()
            .position(|machine| machine.host == shown)
            .unwrap_or(0);
        cx.notify();
    }

    fn asked(&mut self, asked: Asked, on: &Entity<Monitor>, cx: &mut Context<Self>) {
        match asked {
            Asked::End { signal, subject } => {
                let on = ending::On {
                    name: self.name(cx),
                    monitor: on.clone(),
                    targets: subject.targets,
                };
                let ending = Ending {
                    signal,
                    label: subject.label,
                    rows: subject.rows,
                    on: vec![on],
                };
                self.end(ending, cx);
            }
            Asked::Open(path) => desktop::open(&path, cx),
            Asked::Reveal(path) => desktop::reveal(&path, cx),
        }
    }

    /// Signal processes of several machines.
    fn end_on(&mut self, signal: Signal, subject: &AcrossHosts, cx: &mut Context<Self>) {
        let on = subject.on.iter().filter_map(|on| {
            let machine = self
                .machines
                .iter()
                .find(|machine| machine.name() == on.id)?;
            Some(ending::On {
                name: on.name.clone(),
                monitor: machine.monitor.clone(),
                targets: on.targets.clone(),
            })
        });
        let ending = Ending {
            signal,
            label: subject.label.clone(),
            rows: subject.rows,
            on: on.collect(),
        };
        self.end(ending, cx);
    }

    fn end(&mut self, ending: Ending, cx: &mut Context<Self>) {
        if ending.on.is_empty() {
            return;
        }
        if ending.signal == Signal::Terminate {
            ending.send(cx);
        } else {
            self.open(Dialog::End(ending, cx.focus_handle()), cx);
        }
    }

    /// Say what became of processes that were signalled.
    fn report(&mut self, signalled: &Signalled, cx: &mut Context<Self>) {
        let Signalled {
            signal,
            asked,
            refusals,
        } = signalled;
        let toast = if refusals.is_empty() {
            Toast::new(ending::sent(*signal, *asked))
        } else {
            let named: Vec<_> = refusals
                .iter()
                .take(NAMED_REFUSALS)
                .map(|refusal| {
                    let target = &refusal.target;
                    format!("{} ({}): {}", target.name, target.pid, refusal.reason)
                })
                .collect();
            let more = match refusals.len() - named.len() {
                0 => String::new(),
                more => format!(" · {more} more"),
            };
            Toast::new(ending::not_sent(refusals.len(), *asked))
                .body(named.join(" · ") + &more)
                .severity(Severity::Danger)
                .stay(None)
        };
        self.toast(toast, cx);
    }

    fn toast(&self, toast: Toast, cx: &mut Context<Self>) {
        self.toaster.update(cx, |toaster, cx| {
            toaster.push(toast, cx);
        });
    }

    /// The machine `ssh` asks something about, shown or not.
    fn asking(&self) -> Option<(usize, u64)> {
        let mut order = std::iter::once(self.shown).chain(0..self.machines.len());
        order.find_map(|at| Some((at, self.machines[at].standing.question?)))
    }

    /// Answer what `ssh` asks, or decline to.
    pub(crate) fn answer(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        if let Some((at, _)) = self.asking() {
            self.machines[at]
                .monitor
                .clone()
                .update(cx, |monitor, cx| monitor.answer(text, cx));
        }
        self.secret = None;
        cx.notify();
    }

    /// Answer with what was typed, or agree.
    pub(crate) fn accept(&mut self, cx: &mut Context<Self>) {
        let Some((at, _)) = self.asking() else {
            return;
        };
        let monitor = self.machines[at].monitor.read(cx);
        let confirm = monitor
            .question()
            .is_some_and(|(_, question)| question.confirm);
        let text = match (&self.secret, confirm) {
            (_, true) => "yes".to_owned(),
            (Some((.., field)), false) => field.read(cx).text().to_owned(),
            (None, false) => return,
        };
        self.answer(Some(text), cx);
    }

    fn prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some((at, number)) = self.asking() else {
            self.secret = None;
            return None;
        };
        let field = match &self.secret {
            Some((asked, seen, field)) if (*asked, *seen) == (at, number) => field.clone(),
            _ => {
                let field = cx.new(|cx| TextInput::new(window, cx).masked().label("Answer"));
                cx.subscribe(&field, |this, _, event: &InputEvent, cx| {
                    if *event == InputEvent::Submit {
                        this.accept(cx);
                    }
                })
                .detach();
                self.secret = Some((at, number, field.clone()));
                field
            }
        };
        let machine = &self.machines[at];
        let (_, question) = machine.monitor.read(cx).question()?;
        Some(connection::prompt(
            machine.name(),
            question,
            &field,
            &cx.entity(),
            cx,
        ))
    }

    fn dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // A connection waits on its question.
        if let Some(prompt) = self.prompt(window, cx) {
            return Some(prompt);
        }
        let main = cx.entity();
        Some(match self.dialog.as_ref()? {
            Dialog::Shortcuts => shortcuts::dialog(&main, cx).into_any_element(),
            Dialog::Settings => {
                let history = self.preferences.read(cx).history();
                let machines: Vec<_> = self
                    .machines
                    .iter()
                    .map(|machine| {
                        let recording = &machine.monitor.read(cx).recording;
                        (self.name_of(machine, cx), recording.estimate(history))
                    })
                    .collect();
                settings::dialog(&main, &self.preferences, &self.elevation, &machines, cx)
                    .into_any_element()
            }
            Dialog::Hosts => host_list::dialog(&main, self.hosts.read(cx), cx).into_any_element(),
            Dialog::Form(form) => form.clone().into_any_element(),
            Dialog::Phone(dialog) => dialog.clone().into_any_element(),
            Dialog::Install => {
                let name = self.machines[self.shown].name();
                connection::install(name, &main, cx)
            }
            Dialog::End(ending, confirm) => ending::dialog(ending, confirm, &main, cx),
        })
    }

    /// What the machine shown is called.
    fn name(&self, cx: &App) -> String {
        self.name_of(&self.machines[self.shown], cx)
    }

    fn name_of(&self, machine: &Machine, cx: &App) -> String {
        if machine.host.is_some() {
            return machine.name().to_owned();
        }
        let snap = machine.monitor.read(cx).shown();
        snap.map_or_else(
            || "This Computer".to_owned(),
            |snap| snap.host.hostname.clone(),
        )
    }

    fn shown(&self, cx: &App) -> Shown {
        let machine = &self.machines[self.shown];
        let monitor = machine.monitor.read(cx);
        Shown {
            name: self.name(cx),
            uptime: monitor
                .shown()
                .filter(|_| machine.host.is_none())
                .map(|snap| format!("up {}", format::uptime(snap.host.uptime_secs))),
            remote: machine.host.is_some(),
            can_install: monitor.can_install(),
            connected: !matches!(monitor.status(), Some(Status::Ended(_))),
            all: (self.view == View::AllHosts).then(|| {
                let monitors = self.machines.iter().map(|machine| machine.monitor.read(cx));
                let live = monitors.filter(|monitor| monitor.is_live());
                (self.machines.len(), live.count())
            }),
            hosts: self
                .hosts
                .read(cx)
                .saved()
                .iter()
                .map(|host| (host.name.clone(), machine.is(&host.name)))
                .collect(),
            self_use: self.self_use.clone(),
        }
    }

    /// The views, or what stands in for them until samples arrive.
    fn content(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.view == View::AllHosts {
            let fill = StyleRefinement::default().size_full();
            let content = div().flex_1().min_h_0();
            return content
                .child(self.fleet.clone().cached(fill))
                .into_any_element();
        }
        let machine = &self.machines[self.shown];
        let monitor = machine.monitor.read(cx);
        let content = div().flex_1().min_h_0();
        let name = machine.name();
        let status = monitor.status();
        let waiting = match status {
            None => false,
            Some(_) => monitor.shown().is_none(),
        };
        if let (Some(status), Some(host), true) = (status, &machine.host, waiting) {
            let page = connection::page(host, status, &cx.entity(), cx);
            return content.child(page).into_any_element();
        }
        let bar = machine.host.as_ref().map(|host| {
            let snap = monitor.shown().map(|snap| &**snap);
            host_bar::bar(host, status, snap, &cx.entity(), cx)
        });
        let past = monitor
            .look()
            .map(|look| look::strip(look.at, &cx.entity(), cx));
        let banner = status.and_then(|status| connection::banner(name, status, &cx.entity(), cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(bar)
            .children(banner)
            .children(past)
            .child(self.views(machine, window))
            .into_any_element()
    }

    fn views(&self, machine: &Machine, window: &Window) -> AnyElement {
        let (dashboard, processes) = (machine.dashboard.clone(), machine.processes.clone());
        let width = window.viewport_size().width;
        let (cards, least) = (cards_height(width), processes_height(width));
        let fill = || StyleRefinement::default().size_full();
        let content = div().flex_1().min_h_0();
        match self.view {
            View::Overview => content
                .child(scrolled(
                    "overview",
                    &self.scroll,
                    div()
                        .flex()
                        .flex_col()
                        .h_full()
                        .min_h(cards + least + GAP * 3.)
                        .p(GAP)
                        .gap(GAP)
                        .child(
                            dashboard
                                .cached(StyleRefinement::default().flex_none().w_full().h(cards)),
                        )
                        .child(
                            processes
                                .cached(StyleRefinement::default().flex_1().w_full().min_h(least)),
                        ),
                ))
                .into_any_element(),
            View::Processes => content
                .p(GAP)
                .child(processes.cached(fill()))
                .into_any_element(),
            _ => content.child(dashboard.cached(fill())).into_any_element(),
        }
    }
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let main = cx.entity();
        let paused = self.paused(cx);
        let toolbar = {
            let shown = self.shown(cx);
            toolbar::toolbar(self.view, paused, shown, &main, window, cx).into_any_element()
        };
        let content = self.content(window, cx);
        let dialog = self.dialog(window, cx);
        // However a dialog went, the keys are the window's again.
        if std::mem::replace(&mut self.covered, dialog.is_some()) && dialog.is_none() {
            window.focus(&self.focus, cx);
        }
        // So they are once another view is shown. Looking at the lists for that draws
        // the window anew whenever they change, so not while it has the keys itself.
        let away = window.focused(cx).is_some_and(|keys| keys != self.focus);
        if away && self.finding(window, cx) && !self.finding_here(window, cx) {
            window.focus(&self.focus, cx);
        }
        let floating = matches!(
            window.window_decorations(),
            Decorations::Client { tiling } if !tiling.is_tiled()
        );
        let theme = cx.theme();
        ResizeBorder::new().child(
            div()
                .id("main")
                .track_focus(&self.focus)
                .when(self.has_list_keys(window), |main| {
                    main.key_context(PROCESS_LIST_KEYS)
                })
                .on_action(cx.listener(|this, &Navigate(command), window, cx| {
                    if this.has_list_keys(window) {
                        this.run(command, window, cx);
                    }
                }))
                .on_key_down(cx.listener(Self::on_key))
                .on_action(cx.listener(|this, &Show(view), _, cx| this.show(view, cx)))
                .on_action(cx.listener(|this, &Finding(command), window, cx| {
                    // A dialog or a menu is over the list.
                    if !this.covered && !lent(window, cx) {
                        this.run(command, window, cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &TogglePause, window, cx| {
                    this.run(Command::Pause, window, cx)
                }))
                .on_action(cx.listener(|this, _: &ShowShortcuts, window, cx| {
                    this.run(Command::Shortcuts, window, cx)
                }))
                .on_action(cx.listener(|this, _: &AddHost, window, cx| {
                    this.run(Command::AddHost, window, cx);
                }))
                .on_action(cx.listener(|this, _: &ManageHosts, window, cx| {
                    this.run(Command::ManageHosts, window, cx);
                }))
                .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                    this.run(Command::Settings, window, cx);
                }))
                .on_action(|_: &CloseWindow, window, _| window.remove_window())
                .on_action(|_: &Minimize, window, _| window.minimize_window())
                .flex()
                .flex_col()
                .size_full()
                .bg(theme.colors.bg)
                // Children of a rounded frame are not cut to its corners.
                .when(floating, |main| main.rounded(theme.radius(Radius::Lg)))
                .text_color(theme.colors.fg)
                .font_family(FONT)
                .text_size(theme.text_size(TextSize::Base))
                // No line height: GPUI lays out dialogs with it, but paints them
                // with its own, which sets labels of buttons and fields low.
                .child(toolbar)
                .child(content)
                .children(dialog)
                .child(ToastViewport::new("toasts", &self.toaster)),
        )
    }
}

#[cfg(test)]
mod tests;
