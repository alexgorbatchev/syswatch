use crate::Model;
use syswatch_core::remote::{authorize, Host, Route, SignIn, Ssh};
use syswatch_pairing::{own_address, told, Announcement, Event, Listener, Offer, Phone};
use zgui::prelude::*;
use zgui_ui::prelude::{DialogContentProps, DialogProps};
use zgui_ui_icons::{prelude::*, set::status::INFO};

pub fn dialog(
    model: Model,
    hosts: RwSignal<Vec<Host>, LocalStorage>,
    open: RwSignal<bool, LocalStorage>,
) -> impl IntoView {
    view! {
        Dialog(open=open) { DialogContent(class="syswatch-dialog",dismiss_control=false) {
            if move || open.get() { {content(model,hosts.get_untracked(),open)} }
        }}
    }
}

fn content(model: Model, hosts: Vec<Host>, open: RwSignal<bool, LocalStorage>) -> impl IntoView {
    let code = RwSignal::new(String::new());
    let status = RwSignal::new("Finding out how hosts are reached…".to_string());
    let note = RwSignal::new(String::new());
    let omitted = RwSignal::new(String::new());
    let paired = RwSignal::new_local(None::<Phone>);
    let asked = RwSignal::new(false);
    let eligible = RwSignal::new_local(Vec::<Host>::new());
    let computer = model.monitor.with_untracked(|m| {
        m.host()
            .map(|s| s.host.hostname.clone())
            .unwrap_or_default()
    });
    let task = spawn_local(async move {
        if model.synthetic {
            status.set("Open SysWatch on an Android phone in the same network, choose this computer and type the code.".into());
            code.set("123 456".into());
            note.set(format!(
                "It is {computer} at 192.0.2.1. It listens only while this is open."
            ));
            omitted.set("pi is left out. It is reached through a proxy command.".into());
            return;
        }
        let (offer, kept) = blocking(move || {
            let mut offer = Offer {
                computer,
                ..Default::default()
            };
            let mut kept = Vec::new();
            for host in hosts {
                match Route::to(std::path::Path::new("ssh"), &host) {
                    Ok(route) => {
                        offer.routes.push(route);
                        kept.push(host);
                    }
                    Err(why) => offer.left_out.push((host.name, why)),
                }
            }
            (offer, kept)
        })
        .await;
        if open.try_get_untracked() != Some(true) {
            return;
        }
        eligible.set(kept);
        omitted.set(
            offer
                .left_out
                .iter()
                .map(|(name, why)| format!("{name} is left out. {why}."))
                .collect::<Vec<_>>()
                .join(" "),
        );
        let computer = offer.computer.clone();
        let listener = match Listener::open(offer) {
            Ok(listener) => listener,
            Err(error) => {
                status.set(format!("This computer cannot listen: {error}"));
                return;
            }
        };
        let _announcement = Announcement::new(&computer, listener.port());
        let address = own_address()
            .map(|ip| told((ip, listener.port()).into()))
            .unwrap_or_default();
        let place = if address.is_empty() {
            computer
        } else {
            format!("{computer} at {address}")
        };
        note.set(format!(
            "It is {place}. It listens only while this is open."
        ));
        let events = listener.events();
        while let Ok(event) = events.recv().await {
            match event {
                Event::Code(value) => {
                    status.set("Open SysWatch on an Android phone in the same network, choose this computer and type the code.".into());
                    code.set(
                        value
                            .split_at_checked(3)
                            .map(|(a, b)| format!("{a} {b}"))
                            .unwrap_or(value),
                    );
                }
                Event::WrongCode => status.set("A phone tried another code.".into()),
                Event::Taken(phone) => {
                    status.set(format!(
                        "{} received {} hosts.",
                        phone.name,
                        eligible.with_untracked(Vec::len)
                    ));
                    code.set(String::new());
                    note.set(String::new());
                    omitted.set(String::new());
                    paired.set(Some(phone));
                    break;
                }
            }
        }
    });
    zgui::reactive::on_cleanup_local(move || task.cancel());
    let allow = move || {
        if asked.get_untracked() {
            return;
        }
        let Some(phone) = paired.get_untracked() else {
            return;
        };
        let Some(sign) = SignIn::new(&phone.key, &phone.name) else {
            status.set("The phone has no key that hosts know.".into());
            return;
        };
        asked.set(true);
        let hosts = eligible.get_untracked();
        let (sender, updates) = async_channel::unbounded();
        std::thread::spawn(move || {
            let ssh = Ssh {
                program: "ssh".into(),
                askpass: None,
                helpers: Default::default(),
                tick_ms: 1000,
            };
            authorize(&ssh, &hosts, &sign, |h, result| {
                sender
                    .try_send(format!(
                        "{}: {}",
                        h.name,
                        result
                            .map(|_| "Authorized".to_string())
                            .unwrap_or_else(|why| why)
                    ))
                    .is_ok()
            });
        });
        let task = spawn_local(async move {
            while let Ok(line) = updates.recv().await {
                if note
                    .try_update(|n| {
                        n.push_str(&line);
                        n.push('\n');
                    })
                    .is_none()
                {
                    break;
                }
            }
        });
        zgui::reactive::on_cleanup_local(move || task.cancel());
    };
    view! {column(class="settings-panel phone-panel",class:dark=move ||model.dark(),class:light=move ||model.light()) {
        text(class="title") {"Connect a Phone"}
        text(class="phone-status") {{move ||status.get()}}
        text(class="pair-code") {{move ||code.get()}}
        text(class="muted phone-note") {{move ||note.get()}}
        if move ||!omitted.get().is_empty() {row(class="phone-notice") {Icon(icon=INFO,class="tiny") text {{move ||omitted.get()}}}}
        row(class="toolbar") {spacer()
            if move ||paired.with(Option::is_some)&&!asked.get(){control(class="button",on:click=move |_|allow()) {"Let phone sign in"}}
            control(class="button",class:settings_done=move ||paired.with(Option::is_some),class:phone_cancel=move ||paired.with(Option::is_none),on:click=move |_|open.set(false)) {{move ||if paired.with(Option::is_some) {"Close"}else{"Cancel"}}}
        }
    }}
}
