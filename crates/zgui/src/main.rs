use std::sync::Arc;

use syswatch_core::collect::{CollectorHandle, Probes};
use syswatch_core::config::HistorySettings;
use syswatch_core::config::{ChartStyle, Settings, SettingsFile, ThemePreference};
use syswatch_core::remote::{Connection, Event, Host, HostFile, Request, Status};
use syswatch_core::signal::{self, Refusal, Signal as ProcessSignal, Target};
use zgui::prelude::*;
use zgui_ui::prelude::{DialogContentProps, DialogProps};
use zgui_ui_tokens::prelude::{ColorScheme, ThemeProviderProps};

mod access;
mod analysis;
mod dashboard;
#[path = "../../gui/examples/screenshots/demo_sessions.rs"]
mod demo_sessions;
mod fleet;
mod hosts;
mod phone;
mod processes;
mod sessions;
mod state;
mod toolbar;

#[path = "../../gui/examples/screenshots/demo.rs"]
#[allow(dead_code)]
mod demo;

use state::Monitor;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Processes,
    Cpu,
    Memory,
    Network,
    Disk,
    Analysis,
    Fleet,
}

impl Page {
    const NAVIGATION: [Self; 6] = [
        Self::Overview,
        Self::Cpu,
        Self::Memory,
        Self::Network,
        Self::Disk,
        Self::Processes,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Processes => "Processes",
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Network => "Network",
            Self::Disk => "Disk",
            Self::Analysis => "Disk space",
            Self::Fleet => "All Hosts",
        }
    }

    fn card_class(self) -> &'static str {
        match self {
            Self::Cpu => "card cpu-card",
            Self::Memory => "card memory-card",
            Self::Network => "card network-card",
            Self::Disk => "card disk-card",
            _ => "card",
        }
    }
}

#[derive(Clone, Copy)]
struct Model {
    row_menu: StoredValue<Option<(zgui_ui::context_menu::ContextMenuPlace, NodeRef)>, LocalStorage>,
    fleet_keys: StoredValue<Option<fleet::FleetKeys>, LocalStorage>,
    monitor: RwSignal<Monitor, LocalStorage>,
    page: RwSignal<Page>,
    query: RwSignal<String, LocalStorage>,
    prompt: RwSignal<Option<syswatch_core::remote::askpass::Prompt>, LocalStorage>,
    confirm_install: RwSignal<bool, LocalStorage>,
    installable: RwSignal<bool>,
    hosts: RwSignal<Vec<Host>, LocalStorage>,
    selected_host: RwSignal<Option<Host>, LocalStorage>,
    chart_pointer: RwSignal<Option<f32>>,
    fleet_count: RwSignal<usize>,
    details_width: RwSignal<u32>,
    settings_open: RwSignal<bool, LocalStorage>,
    shortcuts: RwSignal<bool, LocalStorage>,
    add_host: RwSignal<bool>,
    manage_hosts: RwSignal<bool, LocalStorage>,
    phone: RwSignal<bool, LocalStorage>,
    tree_scroll: NodeRef,
    finder: RwSignal<bool>,
    details: RwSignal<bool>,
    hide_system: RwSignal<bool>,
    chart_style: RwSignal<ChartStyle>,
    paused: RwSignal<bool>,
    collector: RwSignal<Option<CollectorHandle>, LocalStorage>,
    connection: RwSignal<Option<Connection>, LocalStorage>,
    tasks: RwSignal<Vec<Task>, LocalStorage>,
    generation: RwSignal<u64>,
    remote_status: RwSignal<Option<Status>>,
    status: RwSignal<String>,
    signal_status: RwSignal<String>,
    settings: RwSignal<Settings, LocalStorage>,
    synthetic: bool,
}

impl Model {
    fn new(settings: Settings, synthetic: bool) -> Self {
        Self {
            row_menu: StoredValue::new_local(None),
            fleet_keys: StoredValue::new_local(None),
            monitor: RwSignal::new_local(Monitor::new(&settings)),
            page: RwSignal::new(Page::Overview),
            query: RwSignal::new_local(String::new()),
            prompt: RwSignal::new_local(None),
            confirm_install: RwSignal::new_local(false),
            installable: RwSignal::new(false),
            hosts: RwSignal::new_local(Vec::new()),
            selected_host: RwSignal::new_local(None),
            chart_pointer: RwSignal::new(None),
            fleet_count: RwSignal::new(0),
            details_width: RwSignal::new(settings.details_width.unwrap_or(360)),
            settings_open: RwSignal::new_local(false),
            shortcuts: RwSignal::new_local(false),
            add_host: RwSignal::new(false),
            manage_hosts: RwSignal::new_local(false),
            phone: RwSignal::new_local(false),
            tree_scroll: NodeRef::new(),
            finder: RwSignal::new(false),
            details: RwSignal::new(true),
            hide_system: RwSignal::new(true),
            chart_style: RwSignal::new(settings.charts),
            paused: RwSignal::new(false),
            collector: RwSignal::new_local(None),
            connection: RwSignal::new_local(None),
            tasks: RwSignal::new_local(Vec::new()),
            generation: RwSignal::new(0),
            remote_status: RwSignal::new(None),
            status: RwSignal::new(String::new()),
            signal_status: RwSignal::new(String::new()),
            settings: RwSignal::new_local(settings),
            synthetic,
        }
    }

    fn change_settings(self, change: impl FnOnce(&mut Settings)) {
        self.settings.update(change);
        if !self.synthetic {
            if let Some(file) = SettingsFile::of_user() {
                if let Err(error) = self.settings.with_untracked(|s| file.save(s)) {
                    self.status.set(format!("Could not save settings: {error}"));
                }
            }
        }
    }

    fn open_hosts(self, add: bool) {
        self.add_host.set(add);
        self.manage_hosts.set(true);
    }

    fn dark(self) -> bool {
        self.settings.with(|s| {
            s.theme == ThemePreference::Dark
                || (self.synthetic && s.theme == ThemePreference::System)
        })
    }

    fn light(self) -> bool {
        self.settings.with(|s| s.theme == ThemePreference::Light)
    }

    fn switch(self, host: Option<Host>) {
        if self.page.get_untracked() == Page::Fleet {
            self.page.set(Page::Overview);
        }
        self.connect(host, true);
    }

    fn disconnect(self) {
        if self.selected_host.with_untracked(Option::is_none) {
            return;
        }
        for task in self.tasks.get_untracked() {
            task.cancel();
        }
        self.tasks.set(Vec::new());
        self.prompt.set(None);
        self.confirm_install.set(false);
        self.installable.set(false);
        self.connection.set(None);
        self.remote_status
            .set(Some(Status::Ended("Disconnected".into())));
        self.monitor.update(|m| {
            m.remote_attempts.clear();
            m.terminations = Default::default()
        });
        self.status.set("Disconnected".into());
    }

    fn connect(self, host: Option<Host>, interactive: bool) {
        self.generation.update(|n| *n = n.wrapping_add(1));
        self.remote_status
            .set(host.as_ref().map(|_| Status::Connecting));
        self.prompt.set(None);
        self.confirm_install.set(false);
        self.installable.set(false);
        let reconnecting = host.is_some() && self.selected_host.get_untracked() == host;
        self.selected_host.set(host.clone());
        if self.page.get_untracked() == Page::Analysis {
            self.page.set(Page::Disk);
        }
        for task in self.tasks.get_untracked() {
            task.cancel();
        }
        self.collector.set(None);
        self.connection.set(None);
        if reconnecting {
            self.monitor.update(|m| {
                m.remote_attempts.clear();
                m.terminations = Default::default()
            });
        }
        if !reconnecting {
            self.monitor
                .set(Monitor::new(&self.settings.get_untracked()));
        }
        self.query.set(String::new());
        self.hide_system.set(true);
        self.paused.set(false);
        self.signal_status.set(String::new());
        if self.synthetic {
            let mut monitor = Monitor::new(&self.settings.get_untracked());
            self.status.set(String::new());
            let remote = host.as_ref().map(|h| h.name.as_str());
            match remote {
                Some("gpu") => {
                    self.status.set("Connecting…".into());
                    return;
                }
                Some("ci-runner-long-name") => {
                    self.remote_status.set(Some(Status::Ended(
                        "deploy@10.0.0.4: Permission denied (publickey,password).".into(),
                    )));
                    self.status
                        .set("deploy@10.0.0.4: Permission denied (publickey,password).".into());
                    return;
                }
                _ => {}
            }
            if remote.is_some() {
                let measure = if remote == Some("web") {
                    syswatch_core::remote::Measure::Shell { installable: true }
                } else {
                    syswatch_core::remote::Measure::Helper
                };
                self.installable.set(matches!(
                    measure,
                    syswatch_core::remote::Measure::Shell { installable: true }
                ));
                self.remote_status.set(Some(Status::Live(measure)));
            }
            let number = match remote {
                Some("db") => 2,
                Some("build-mac") => 3,
                Some("a-longer-host-name") => 5,
                _ => 1,
            };
            let seconds = if remote.is_some() { 358..418 } else { 0..478 };
            let start = seconds.start;
            for second in seconds {
                let mut sample = demo::at(second);
                if let Some(name) = remote {
                    demo::remote_sample(&mut sample, name, number, (second - start) as usize);
                }

                monitor.push(sample);
            }
            self.monitor.set(monitor);
            return;
        }
        if let Some(host) = host {
            let ssh = access::ssh();
            let connection = Connection::open(&ssh, &host);
            let snapshots = connection.snapshots();
            let events = connection.events();
            self.connection.set(Some(connection));
            self.status.set("Connecting…".into());
            self.tasks.set(vec![
                spawn_local(async move {
                    while let Ok(snap) = snapshots.recv().await {
                        self.monitor.update(|monitor| monitor.push(snap));
                    }
                }),
                spawn_local(async move {
                    while let Ok(event) = events.recv().await {
                        match event {
                            Event::Status(status) => {
                                self.remote_status.set(Some(status.clone()));
                                self.installable.set(matches!(
                                    status,
                                    Status::Live(syswatch_core::remote::Measure::Shell {
                                        installable: true
                                    })
                                ));
                                self.status.set(match status {
                                    Status::Connecting => "Connecting…".into(),
                                    Status::Installing => "Installing…".into(),
                                    Status::Live(_) => String::new(),
                                    Status::Ended(reason) => reason,
                                });
                            }
                            Event::Prompt(prompt) if interactive => self.prompt.set(Some(prompt)),
                            Event::Prompt(_) => {}
                            Event::Signalled {
                                signal,
                                asked,
                                refusals,
                            } => {
                                if signal == ProcessSignal::Terminate {
                                    self.monitor.update(|m| {
                                        if let Some(attempt) = m.remote_attempts.pop_front() {
                                            m.terminations.finish(
                                                attempt,
                                                &refusals,
                                                std::time::Instant::now(),
                                            );
                                        }
                                    });
                                }
                                self.signal_result(signal, asked, refusals);
                            }
                            Event::NotInstalled => self
                                .status
                                .set("Could not install the helper on this host.".into()),
                        }
                    }
                }),
            ]);
        } else {
            self.status.set("Sampling…".into());
            let collector = CollectorHandle::spawn(
                1000,
                Probes {
                    process_network: true,
                    ..Probes::PROCESSES
                },
            );
            let snapshots = collector.snapshots();
            self.collector.set(Some(collector));
            self.tasks.set(vec![spawn_local(async move {
                while let Ok(snap) = snapshots.recv().await {
                    self.monitor.update(|monitor| monitor.push(snap));
                    self.status.set(String::new());
                }
            })]);
        }
    }

    fn signal_result(self, signal: ProcessSignal, asked: usize, refusals: Vec<Refusal>) {
        self.signal_status.set(if refusals.is_empty() {
            format!("{} requested for {asked} processes", signal.name())
        } else {
            refusals
                .into_iter()
                .map(|refusal| {
                    format!(
                        "{} ({}): {}",
                        refusal.target.name, refusal.target.pid, refusal.reason
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        });
    }

    fn send_signal(self, signal: ProcessSignal, targets: Vec<Target>) {
        if self.synthetic
            || targets.is_empty()
            || self.monitor.with_untracked(Monitor::is_historical)
        {
            return;
        }
        let remote = self.connection.with_untracked(|connection| {
            if let Some(connection) = connection {
                if signal == ProcessSignal::Terminate {
                    self.monitor.update(|m| {
                        let attempt = m.mark_termination(&targets);
                        m.remote_attempts.push_back(attempt);
                    });
                }
                connection.send(Request::Signal {
                    signal,
                    targets: targets.clone(),
                });
            }
            connection.is_some()
        });
        if !remote && self.selected_host.get_untracked().is_none() {
            let attempt = (signal == ProcessSignal::Terminate)
                .then(|| self.monitor.try_update(|m| m.mark_termination(&targets)))
                .flatten();
            let generation = self.generation.get_untracked();
            spawn_local(async move {
                let asked = targets.len();
                let refusals = blocking(move || signal::send(signal, &targets)).await;
                if self.generation.try_get_untracked() != Some(generation) {
                    return;
                }
                if let Some(attempt) = attempt {
                    self.monitor.update(|m| {
                        m.terminations
                            .finish(attempt, &refusals, std::time::Instant::now())
                    });
                }
                self.signal_result(signal, asked, refusals);
            });
        }
    }

    fn toggle_pause(self) {
        self.paused.update(|paused| *paused = !*paused);
        let paused = self.paused.get_untracked();
        self.collector.with_untracked(|handle| {
            if let Some(collector) = handle {
                collector.set_paused(paused);
            }
        });
        self.connection.with_untracked(|handle| {
            if let Some(connection) = handle {
                connection.send(Request::Pause(paused));
            }
        });
    }
}

fn window(settings: Settings, synthetic: bool) -> impl IntoView {
    let model = Model::new(settings, synthetic);
    let hosts = if synthetic && std::env::args_os().skip(2).any(|arg| arg == "hosts") {
        use syswatch_core::remote::Field;
        vec![
            Host::alias("web"),
            Host::typed(|field| match field {
                Field::Host => "build.example.com".into(),
                Field::User => "deploy".into(),
                Field::Port => "2222".into(),
                _ => String::new(),
            })
            .expect("valid sample host"),
        ]
    } else if synthetic {
        [
            "web",
            "db",
            "build-mac",
            "ci-runner-long-name",
            "gpu",
            "a-longer-host-name",
        ]
        .map(Host::alias)
        .to_vec()
    } else {
        HostFile::of_user()
            .and_then(|file| file.load().ok())
            .unwrap_or_default()
    };
    model.hosts.set(hosts);
    model.switch(None);
    let scheme = Signal::derive_local(move || {
        model.settings.with(|s| match s.theme {
            ThemePreference::Light => ColorScheme::Light,
            ThemePreference::Dark => ColorScheme::Dark,
            ThemePreference::System if synthetic => ColorScheme::Dark,
            ThemePreference::System => ColorScheme::System,
        })
    });
    let window = use_window();
    let first_g = RwSignal::new_local(None::<std::time::Instant>);
    let mut light = zgui_ui_tokens::Theme::light();
    let mut dark = zgui_ui_tokens::Theme::dark();
    for theme in [&mut light, &mut dark] {
        theme.typography.family_sans = r#""Maple Mono Normal NF", monospace"#.into();
    }
    dark.color.popover = "#323232".into();
    light.color.scrim = "#18161352".into();
    view! {ThemeProvider(scheme=scheme, light=Signal::stored_local(light),dark=Signal::stored_local(dark)) {
        column(class = "window",
            tabindex = Focus::Sequential,
            on:key_down = move |event| {
                if model.confirm_install.get_untracked() || model.phone.get_untracked() || model.manage_hosts.get_untracked() || model.settings_open.get_untracked() || model.shortcuts.get_untracked() || model.prompt.with_untracked(Option::is_some) {return;}
                if event.key.as_str()==Some("F10") && event.modifiers==Modifiers::SHIFT && matches!(model.page.get_untracked(),Page::Fleet|Page::Overview|Page::Processes) {
                    if let Some((menu,node))=model.row_menu.get_value() {
                        if let Some(bounds)=node.window_bounds() {
                            use zgui::geom::{CssPx,Point};
                            let scale=node.scale();
                            menu.open_at(Point::new(CssPx(bounds.origin.x.0/scale+22.),CssPx((bounds.origin.y.0+bounds.size.height.0)/scale)));
                            event.prevent_default();event.stop_propagation();return;
                        }
                    }
                }
                if model.page.get_untracked()==Page::Fleet && event.key.as_str().is_some_and(|key|model.fleet_keys.with_value(|handler|handler.as_ref().is_some_and(|run|run(key,event.modifiers)))) {
                    event.prevent_default();event.stop_propagation();return;
                }
                if model.finder.get_untracked() {
                    if event.key==Key::Named(NamedKey::Escape) {model.query.set(String::new());model.finder.set(false);}
                    return;
                }
                let secondary=if cfg!(target_os="macos"){Modifiers::META}else{Modifiers::CONTROL};
                let list=matches!(model.page.get_untracked(),Page::Processes|Page::Overview);
                let rows=model.tree_scroll.bounds().map_or(1,|b|(b.size.height.0/model.tree_scroll.scale()/27.).floor().max(1.) as usize);
                if list && event.modifiers==Modifiers::CONTROL && matches!(event.key.as_str(),Some("u"|"d")) {
                    model.monitor.update(|m|m.page_rows(event.key.as_str()==Some("d"),(rows/2).max(1)));
                    event.prevent_default();event.stop_propagation();return;
                }
                if event.modifiers==secondary {
                    match event.key.as_str() {
                        Some(",")=>model.settings_open.set(true),
                        Some("n")=>model.open_hosts(true),
                        Some("f")=>{if !list && model.page.get_untracked()!=Page::Fleet {model.page.set(Page::Processes);}model.finder.set(true);},
                        Some("w"|"q")=>window.close(),
                        Some("m")=>window.minimize(),
                        Some("0")=>model.page.set(Page::Fleet),
                        Some(key @ ("1"|"2"|"3"|"4"|"5"|"6"))=>model.page.set(Page::NAVIGATION[(key.as_bytes()[0]-b'1') as usize]),
                        _=>return,
                    }
                    event.prevent_default();event.stop_propagation();return;
                }
                if list && event.modifiers==Modifiers::ALT && matches!(event.key.as_str(),Some("ArrowLeft"|"ArrowRight")) {
                    model.monitor.update(|m|m.branch_selected(event.key.as_str()==Some("ArrowRight")));
                    event.prevent_default();event.stop_propagation();return;
                }
                if event.key.as_str()!=Some("g") {first_g.set(None);}
                if model.page.get_untracked()==Page::Analysis || !event.modifiers.is_empty() && !event.modifiers.eq(&Modifiers::SHIFT) {return;}
                match event.key.as_str() {
                    Some("Escape") if model.monitor.with_untracked(Monitor::is_historical) => model.monitor.update(Monitor::live),
                    Some("Escape") if model.details.get_untracked() && matches!(model.page.get_untracked(),Page::Fleet|Page::Overview|Page::Processes) => model.details.set(false),
                    Some("Escape") => model.page.set(Page::Overview),
                    Some("0") => model.page.set(Page::Fleet),
                    Some(key @ ("1"|"2"|"3"|"4"|"5"|"6")) => model.page.set(Page::NAVIGATION[(key.as_bytes()[0]-b'1') as usize]),
                    Some("g") if list => {
                        if first_g.get_untracked().is_some_and(|t|t.elapsed()<std::time::Duration::from_secs(1)) {
                            model.monitor.update(|m|{m.navigate("Home",false);});first_g.set(None);
                        }else{first_g.set(Some(std::time::Instant::now()));}
                    }
                    Some(key @ ("PageUp"|"PageDown")) if list=>model.monitor.update(|m|m.page_rows(key=="PageDown",rows)),
                    Some("p") => model.toggle_pause(),
                    Some("[") => model.monitor.update(|m|m.step(-1)),
                    Some("]") => model.monitor.update(|m|m.step(1)),
                    Some("?") => model.shortcuts.set(true),
                    Some("/") => {if !list && model.page.get_untracked()!=Page::Fleet {model.page.set(Page::Processes);} model.finder.set(true);}
                    Some(key @ ("k"|"j"|"ArrowUp"|"ArrowDown"|"Home"|"End"|"G"|"Enter"|"h"|"l"|"ArrowLeft"|"ArrowRight")) if matches!(model.page.get_untracked(),Page::Processes|Page::Overview) => {
                        model.monitor.update(|m|{m.navigate(key,event.modifiers.contains(Modifiers::SHIFT));});
                    }
                    _ => return,
                }
                event.stop_propagation();
            },
            class:light = move || model.settings.with(|settings| settings.theme == ThemePreference::Light),
            class:dark = move || model.settings.with(|settings| settings.theme == ThemePreference::Dark || (model.synthetic && settings.theme == ThemePreference::System))) {
            {toolbar::toolbar(model)}
            {access::connection_panel(model)}
            if move || model.page.get()==Page::Fleet || model.selected_host.with(Option::is_none) || model.monitor.with(|m| m.host().is_some()) {
            {dashboard::dashboard(model)}
            if move || matches!(model.page.get(), Page::Overview | Page::Processes) {
                {processes::processes(model)}
            } else { if move || model.page.get()==Page::Analysis {
                {analysis::view(model)}
            } else {
                for page in move || [model.page.get()],key=|p:&Page|*p as u8 {
                    {if page==Page::Fleet {AnyView::new(fleet::view(model))} else {AnyView::new(dashboard::subsystem(model,page))}}
                }
            }
            }
            }
            {settings_view(model)}
            {access::prompt(model)}
        }}
    }
}

fn settings_view(model: Model) -> impl IntoView {
    view! {
        Dialog(open=model.settings_open) { DialogContent(class="syswatch-dialog",dismiss_control=false) { column(class="settings-panel preferences-panel",class:dark=move ||model.dark(),class:light=move ||model.light()) {
            text(class = "title") {"Settings"}
            text(class="muted settings-path") {{if model.synthetic {"~/.config/syswatch/settings.json".into()}else{SettingsFile::of_user().map(|f|f.path().display().to_string()).unwrap_or_default()}}}
            row(class = "toolbar") {
                text {"Theme"} spacer() {}
                row(class="segments") {{theme_button(model, "System", ThemePreference::System)}
                {theme_button(model, "Light", ThemePreference::Light)}
                {theme_button(model, "Dark", ThemePreference::Dark)}}
            }
            row(class = "toolbar") {
                text {"Charts"} spacer() {}
                row(class="segments") {{chart_button(model, "Lines", ChartStyle::Lines)}
                {chart_button(model, "3 px bars", ChartStyle::Bars3)}
                {chart_button(model, "5 px bars", ChartStyle::Bars5)}}
            }
            column(class="history-settings") {
            text(class="section-title") {"History for looking back"}
            row(class="toolbar") {text {"Keep"} spacer()
                row(class="segments history-options") {for value in move || HistorySettings::KEEP, key=|value: &u64| *value {
                    {history_button(model,value,true)}}
                }
            }
            if move || model.settings.with(|s| s.history.keep_secs > 0) {
                row(class="toolbar") {text {"Record every"} spacer()
                    row(class="segments history-options") {for value in move || HistorySettings::EVERY, key=|value: &u64| *value {
                        {history_button(model,value,false)}}
                    }
                }
            }
            text(class="muted") {{move || model.monitor.with(Monitor::history_estimate)}}
            }

            row {spacer() control(class="button settings-done",tabindex=Focus::Sequential,on:click=move |_|model.settings_open.set(false)) {"Done"}}
        }}}
    }
}

fn history_button(model: Model, value: u64, keep: bool) -> impl IntoView {
    let label = match (keep, value) {
        (false, _) => format!("{value} s"),
        (true, 0) => "Off".into(),

        _ => format!("{}m", value / 60),
    };
    view! {
        control(class="button",tabindex=Focus::Sequential,
            class:active=move || model.settings.with(|s| (if keep {s.history.keep_secs} else {s.history.every_secs}) == value),
            on:click=move |_| {
                model.change_settings(|s| if keep {s.history.keep_secs=value} else {s.history.every_secs=value});
                model.monitor.update(|m| m.set_history(model.settings.with_untracked(|s| s.history)));
            }) {{label}}
    }
}

fn theme_button(model: Model, name: &'static str, theme: ThemePreference) -> impl IntoView {
    view! {
        control(class = "button", class:active = move || model.settings.with(|settings| settings.theme == theme),
            tabindex = Focus::Sequential,
            on:click = move |_| model.change_settings(|settings| settings.theme = theme)) {{name}}
    }
}

fn chart_button(model: Model, name: &'static str, style: ChartStyle) -> impl IntoView {
    view! {
        control(class = "button", class:active = move || model.chart_style.get() == style,
            tabindex = Focus::Sequential, on:click = move |_| {model.chart_style.set(style);model.change_settings(|s|s.charts=style);}) {{name}}
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(success) = access::answer_ssh() {
        if success? {
            return Ok(());
        }
        std::process::exit(1);
    }
    let synthetic = std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--demo");
    let settings = if synthetic {
        let mut settings = Settings::default();
        for option in std::env::args().skip(2) {
            match option.as_str() {
                "light" => settings.theme = ThemePreference::Light,
                "bars3" => settings.charts = ChartStyle::Bars3,
                "bars5" => settings.charts = ChartStyle::Bars5,
                _ => {}
            }
        }
        settings
    } else {
        SettingsFile::of_user()
            .and_then(|file| file.load().ok())
            .unwrap_or_default()
    };
    let fonts = Fonts::system();
    fonts.register(
        Arc::new(include_bytes!("../../gui/assets/fonts/MapleMonoNormal-NF-Regular.ttf").to_vec()),
        Some("Maple Mono Normal NF"),
    )?;
    fonts.register(
        Arc::new(include_bytes!("../../gui/assets/fonts/MapleMonoNormal-NF-Bold.ttf").to_vec()),
        Some("Maple Mono Normal NF"),
    )?;
    app()
        .with_title("SysWatch")
        .with_application_id("com.syswatch.zgui")
        .with_size(1400.0, 940.0)
        .with_min_size(480.0, 480.0)
        .with_style_threads(1)
        .with_layout_threads(1)
        .with_fonts(fonts)
        .with_stylesheet(include_str!("style.css"))
        .run(move || window(settings.clone(), synthetic))?;
    Ok(())
}
