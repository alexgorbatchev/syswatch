use std::sync::Arc;

use syswatch_core::collect::{CollectorHandle, Probes};
use syswatch_core::config::HistorySettings;
use syswatch_core::config::{ChartStyle, Settings, SettingsFile, ThemePreference};
use syswatch_core::remote::{Connection, Event, Host, HostFile, Request, Status};
use syswatch_core::signal::{self, Refusal, Signal as ProcessSignal, Target};
use zgui::prelude::*;
use zgui_ui::prelude::{DialogContentProps, DialogProps};

mod access;
mod analysis;
mod dashboard;
mod fleet;
mod hosts;
mod phone;
mod processes;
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
    monitor: RwSignal<Monitor, LocalStorage>,
    page: RwSignal<Page>,
    query: RwSignal<String, LocalStorage>,
    prompt: RwSignal<Option<syswatch_core::remote::askpass::Prompt>, LocalStorage>,
    installable: RwSignal<bool>,
    hosts: RwSignal<Vec<Host>, LocalStorage>,
    selected_host: RwSignal<Option<Host>, LocalStorage>,
    settings_open: RwSignal<bool, LocalStorage>,
    finder: RwSignal<bool>,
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
            prompt: RwSignal::new_local(None),
            installable: RwSignal::new(false),
            hosts: RwSignal::new_local(Vec::new()),
            selected_host: RwSignal::new_local(None),
            settings_open: RwSignal::new_local(false),
            finder: RwSignal::new(false),
            details: RwSignal::new(true),
            hide_system: RwSignal::new(true),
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
        self.connect(host, true);
    }

    fn connect(self, host: Option<Host>, interactive: bool) {
        self.prompt.set(None);
        self.installable.set(false);
        self.selected_host.set(host.clone());
        if self.page.get_untracked() == Page::Analysis {
            self.page.set(Page::Disk);
        }
        for task in self.tasks.get_untracked() {
            task.cancel();
        }
        self.collector.set(None);
        self.connection.set(None);
        self.monitor
            .set(Monitor::new(&self.settings.get_untracked()));
        self.query.set(String::new());
        self.hide_system.set(true);
        self.paused.set(false);
        self.signal_status.set(String::new());
        if self.synthetic {
            let mut monitor = Monitor::new(&self.settings.get_untracked());
            for second in 0..478 {
                let mut sample = demo::at(second);
                if let Some(host) = &host {
                    sample.host.hostname.clone_from(&host.name);
                    sample.cpu.usage_pct = 17. + (second as f32 / 4.).sin() * 6.;
                    sample.mem.total_bytes = 32 << 30;
                    sample.mem.used_bytes = 8 << 30;
                    sample.procs.retain(|p| p.ppid <= 2 || p.pid % 2 == 0);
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
                                asked, refusals, ..
                            } => self.signal_result(asked, refusals),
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
        vec![Host::alias("web")]
    } else {
        HostFile::of_user()
            .and_then(|file| file.load().ok())
            .unwrap_or_default()
    };
    model.hosts.set(hosts);
    model.switch(None);

    view! {
        column(class = "window",
            tabindex = Focus::Sequential,
            on:key_down = move |event| {
                if event.key == Key::Named(NamedKey::Escape) {
                    if model.settings_open.get_untracked() { return; }
                    if model.finder.get_untracked() {
                        model.query.set(String::new());
                        model.finder.set(false);
                    } else {
                        model.details.set(false);
                    }
                }
            },
            class:light = move || model.settings.with(|settings| settings.theme == ThemePreference::Light),
            class:dark = move || model.settings.with(|settings| settings.theme == ThemePreference::Dark)) {
            {toolbar::toolbar(model)}
            {dashboard::dashboard(model)}
            if move || matches!(model.page.get(), Page::Overview | Page::Processes) {
                {processes::processes(model)}
            } else { if move || model.page.get()==Page::Analysis {
                {analysis::view(model)}
            } else {
                {move || if model.page.get()==Page::Fleet {AnyView::new(fleet::view(model))} else {AnyView::new(dashboard::subsystem(model, model.page.get()))}}
            }
            }
            {settings_view(model)}
            {access::prompt(model)}
        }
    }
}

fn settings_view(model: Model) -> impl IntoView {
    view! {
        Dialog(open=model.settings_open) { DialogContent(dismiss_control=false) { column(class="settings-panel", class:light=move || model.settings.with(|s| s.theme == ThemePreference::Light), class:dark=move || model.settings.with(|s| s.theme == ThemePreference::Dark)) {
            text(class = "title") {"Settings"}
            row(class = "toolbar") {
                text {"Theme"} spacer() {}
                {theme_button(model, "System", ThemePreference::System)}
                {theme_button(model, "Light", ThemePreference::Light)}
                {theme_button(model, "Dark", ThemePreference::Dark)}
            }
            row(class = "toolbar") {
                text {"Charts"} spacer() {}
                {chart_button(model, "Lines", ChartStyle::Lines)}
                {chart_button(model, "3 px bars", ChartStyle::Bars3)}
                {chart_button(model, "5 px bars", ChartStyle::Bars5)}
            }
            text(class="title") {"History for looking back"}
            row(class="toolbar") {text {"Keep"} spacer()
                for value in move || HistorySettings::KEEP, key=|value: &u64| *value {
                    {history_button(model,value,true)}
                }
            }
            if move || model.settings.with(|s| s.history.keep_secs > 0) {
                row(class="toolbar") {text {"Record every"} spacer()
                    for value in move || HistorySettings::EVERY, key=|value: &u64| *value {
                        {history_button(model,value,false)}
                    }
                }
            }
            text(class="muted") {{move || model.monitor.with(Monitor::history_estimate)}}
            row {spacer() control(class="button",tabindex=Focus::Sequential,on:click=move |_|model.settings_open.set(false)) {"Done"}}
        }}}
    }
}

fn history_button(model: Model, value: u64, keep: bool) -> impl IntoView {
    let label = match (keep, value) {
        (false, _) => format!("{value} s"),
        (true, 0) => "Off".into(),
        (true, n) if n % 3600 == 0 => format!("{} h", n / 3600),
        _ => format!("{}m", value / 60),
    };
    view! {
        control(class="button",tabindex=Focus::Sequential,
            class:active=move || model.settings.with(|s| (if keep {s.history.keep_secs} else {s.history.every_secs}) == value),
            on:click=move |_| {
                model.settings.update(|s| if keep {s.history.keep_secs=value} else {s.history.every_secs=value});
                model.monitor.update(|m| m.set_history(model.settings.with_untracked(|s| s.history)));
            }) {{label}}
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
