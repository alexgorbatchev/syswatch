use std::sync::Arc;

use syswatch_core::collect::{CollectorHandle, Probes};
use syswatch_core::config::{ChartStyle, Settings, SettingsFile, ThemePreference};
use syswatch_core::remote::{Connection, Event, Host, HostFile, Request, Ssh, Status};
use syswatch_core::signal::{self, Refusal, Signal as ProcessSignal, Target};
use zgui::prelude::*;

mod dashboard;
mod processes;
mod state;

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
    Settings,
}

impl Page {
    const NAVIGATION: [Self; 7] = [
        Self::Overview,
        Self::Processes,
        Self::Cpu,
        Self::Memory,
        Self::Network,
        Self::Disk,
        Self::Settings,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Processes => "Processes",
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Network => "Network",
            Self::Disk => "Disk",
            Self::Settings => "Settings",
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
    monitor: RwSignal<Monitor, LocalStorage>,
    page: RwSignal<Page>,
    query: RwSignal<String, LocalStorage>,
    details: RwSignal<bool>,
    hide_system: RwSignal<bool>,
    chart_style: RwSignal<ChartStyle>,
    paused: RwSignal<bool>,
    collector: RwSignal<Option<CollectorHandle>, LocalStorage>,
    connection: RwSignal<Option<Connection>, LocalStorage>,
    tasks: RwSignal<Vec<Task>, LocalStorage>,
    status: RwSignal<String>,
    signal_status: RwSignal<String>,
    settings: RwSignal<Settings, LocalStorage>,
    synthetic: bool,
}

impl Model {
    fn new(settings: Settings, synthetic: bool) -> Self {
        Self {
            monitor: RwSignal::new_local(Monitor::new(&settings)),
            page: RwSignal::new(Page::Overview),
            query: RwSignal::new_local(String::new()),
            details: RwSignal::new(true),
            hide_system: RwSignal::new(false),
            chart_style: RwSignal::new(settings.charts),
            paused: RwSignal::new(false),
            collector: RwSignal::new_local(None),
            connection: RwSignal::new_local(None),
            tasks: RwSignal::new_local(Vec::new()),
            status: RwSignal::new(String::new()),
            signal_status: RwSignal::new(String::new()),
            settings: RwSignal::new_local(settings),
            synthetic,
        }
    }

    fn switch(self, host: Option<Host>) {
        if self.synthetic {
            return;
        }
        for task in self.tasks.get_untracked() {
            task.cancel();
        }
        self.collector.set(None);
        self.connection.set(None);
        self.monitor
            .set(Monitor::new(&self.settings.get_untracked()));
        self.query.set(String::new());
        self.hide_system.set(false);
        self.paused.set(false);
        self.signal_status.set(String::new());
        if let Some(host) = host {
            let ssh = Ssh {
                program: "ssh".into(),
                askpass: None,
                helpers: Default::default(),
                tick_ms: 1000,
            };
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
                            Event::Status(status) => self.status.set(match status {
                                Status::Connecting => "Connecting…".into(),
                                Status::Installing => "Installing…".into(),
                                Status::Live(_) => String::new(),
                                Status::Ended(reason) => reason,
                            }),
                            Event::Signalled {
                                asked, refusals, ..
                            } => self.signal_result(asked, refusals),
                            _ => {}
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

    fn signal_result(self, asked: usize, refusals: Vec<Refusal>) {
        self.signal_status.set(if refusals.is_empty() {
            format!("Terminate requested for {asked} processes")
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

    fn terminate(self, targets: Vec<Target>) {
        if self.synthetic
            || targets.is_empty()
            || self.monitor.with_untracked(Monitor::is_historical)
        {
            return;
        }
        let remote = self.connection.with_untracked(|connection| {
            if let Some(connection) = connection {
                connection.send(Request::Signal {
                    signal: ProcessSignal::Terminate,
                    targets: targets.clone(),
                });
            }
            connection.is_some()
        });
        if !remote {
            spawn_local(async move {
                let asked = targets.len();
                let refusals =
                    blocking(move || signal::send(ProcessSignal::Terminate, &targets)).await;
                self.signal_result(asked, refusals);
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
    let hosts = if synthetic {
        Vec::new()
    } else {
        HostFile::of_user()
            .and_then(|file| file.load().ok())
            .unwrap_or_default()
    };
    if synthetic {
        model.monitor.update(|monitor| {
            for second in 0..478 {
                monitor.push(demo::at(second));
            }
        });
    } else {
        model.switch(None);
    }

    view! {
        column(class = "window",
            tabindex = Focus::Sequential,
            on:key_down = move |event| {
                if event.key == Key::Named(NamedKey::Escape) {
                    if model.query.get_untracked().is_empty() {
                        model.details.set(false);
                    } else {
                        model.query.set(String::new());
                    }
                }
            },
            class:light = move || model.settings.with(|settings| settings.theme == ThemePreference::Light),
            class:dark = move || model.settings.with(|settings| settings.theme == ThemePreference::Dark)) {
            row(class = "navigation") {
                for page in move || Page::NAVIGATION, key = |page: &Page| *page as u8 {
                    control(class = "button", class:active = move || model.page.get() == page,
                        tabindex = Focus::Sequential, on:click = move |_| model.page.set(page)) {{page.title()}}
                }
                control(class = "button", tabindex = Focus::Sequential, on:click = move |_| model.switch(None)) {"This computer"}
                for host in move || hosts.clone(), key = |host: &Host| host.name.clone() {
                    {host_button(model, host)}
                }
                spacer()
                text(class = "muted") {{move || model.status.get()}}
                text(class = "muted") {{move || model.monitor.with(|monitor| if monitor.is_historical() { "History" } else { "" })}}
                control(class = "button", tabindex = Focus::Sequential, on:click = move |_| model.toggle_pause()) {
                    {move || if model.paused.get() { "Resume" } else { "Pause" }}
                }
                control(class = "button", tabindex = Focus::Sequential, on:click = move |_| model.monitor.update(|monitor| monitor.step(-1))) {"‹ Earlier"}
                control(class = "button", tabindex = Focus::Sequential, on:click = move |_| model.monitor.update(|monitor| monitor.step(1))) {"Later ›"}
                control(class = "button", tabindex = Focus::Sequential, on:click = move |_| model.monitor.update(Monitor::live)) {"Live"}
            }
            {dashboard::dashboard(model)}
            if move || matches!(model.page.get(), Page::Overview | Page::Processes) {
                {processes::processes(model)}
            } else {
                {move || {
                    let page = model.page.get();
                    if page == Page::Settings { AnyView::new(settings_view(model)) }
                    else { AnyView::new(dashboard::subsystem(model, page)) }
                }}
            }
        }
    }
}

fn host_button(model: Model, host: Host) -> impl IntoView {
    let label = host.name.clone();
    view! {
        control(class = "button", tabindex = Focus::Sequential, on:click = move |_| model.switch(Some(host.clone()))) {{label}}
    }
}

fn settings_view(model: Model) -> impl IntoView {
    view! {
        column(class = "subsystem") {
            text(class = "title") {"Appearance"}
            row(class = "toolbar") {
                {theme_button(model, "System", ThemePreference::System)}
                {theme_button(model, "Light", ThemePreference::Light)}
                {theme_button(model, "Dark", ThemePreference::Dark)}
            }
            text(class = "title") {"Charts"}
            row(class = "toolbar") {
                {chart_button(model, "Lines", ChartStyle::Lines)}
                {chart_button(model, "3 px bars", ChartStyle::Bars3)}
                {chart_button(model, "5 px bars", ChartStyle::Bars5)}
            }
        }
    }
}

fn theme_button(model: Model, name: &'static str, theme: ThemePreference) -> impl IntoView {
    view! {
        control(class = "button", class:active = move || model.settings.with(|settings| settings.theme == theme),
            tabindex = Focus::Sequential,
            on:click = move |_| model.settings.update(|settings| settings.theme = theme)) {{name}}
    }
}

fn chart_button(model: Model, name: &'static str, style: ChartStyle) -> impl IntoView {
    view! {
        control(class = "button", class:active = move || model.chart_style.get() == style,
            tabindex = Focus::Sequential, on:click = move |_| model.chart_style.set(style)) {{name}}
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let synthetic = std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--demo");
    let settings = if synthetic {
        Settings {
            theme: ThemePreference::Dark,
            ..Settings::default()
        }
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
