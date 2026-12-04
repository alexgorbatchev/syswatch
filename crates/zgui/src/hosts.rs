use syswatch_core::remote::{Destination, Field, Host, HostFile};
use zgui::prelude::*;
use zgui_ui::prelude::{DialogContentProps, DialogProps, InputProps};

use crate::Model;
use syswatch_core::config::ThemePreference;

type Hosts = RwSignal<Vec<Host>, LocalStorage>;

fn persist(
    model: Model,
    hosts: Hosts,
    previous: Option<&Host>,
    replacement: Option<Host>,
) -> Result<(), String> {
    let mut next = hosts.get_untracked();
    if let Some(host) = &replacement {
        if let Some((_, why)) = host.problems().into_iter().next() {
            return Err(why);
        }
        if next
            .iter()
            .any(|h| h.name == host.name && Some(h) != previous)
        {
            return Err("A host already uses that name.".into());
        }
    }
    if let Some(previous) = previous {
        let at = next
            .iter()
            .position(|h| h == previous)
            .ok_or("This host has changed.")?;
        if let Some(host) = replacement {
            next[at] = host;
        } else {
            next.remove(at);
        }
    } else if let Some(host) = replacement {
        next.push(host);
    }
    if !model.synthetic {
        let file = HostFile::of_user().ok_or("No configuration directory.")?;
        if file.load().map_err(|e| e.to_string())? != hosts.get_untracked() {
            return Err("Saved hosts changed. Reopen SysWatch to reload them.".into());
        }
        file.save(&next).map_err(|e| e.to_string())?;
    }
    hosts.set(next);
    Ok(())
}

pub fn dialog(model: Model, hosts: Hosts, open: RwSignal<bool, LocalStorage>) -> impl IntoView {
    let editing = RwSignal::new_local(false);
    let previous = RwSignal::new_local(None::<Host>);
    let problem = RwSignal::new_local(String::new());
    let fields = Field::ALL.map(|_| RwSignal::new_local(String::new()));
    let alias = RwSignal::new_local(false);
    let start = move |host: Option<Host>| {
        for field in fields {
            field.set(String::new());
        }
        alias.set(false);
        if let Some(h) = &host {
            fields[0].set(h.name.clone());
            match &h.destination {
                Destination::Alias(a) => {
                    alias.set(true);
                    fields[1].set(a.clone());
                }
                Destination::Custom(c) => {
                    for (field, value) in fields[1..].iter().zip([
                        c.host.clone(),
                        c.user.clone().unwrap_or_default(),
                        c.port.map(|n| n.to_string()).unwrap_or_default(),
                        c.identity.clone().unwrap_or_default(),
                        c.jump.clone().unwrap_or_default(),
                    ]) {
                        field.set(value);
                    }
                }
            }
        }
        previous.set(host);
        problem.set(String::new());
        editing.set(true);
    };
    let save = move || {
        let candidate = if alias.get_untracked() {
            let mut h = Host::alias(fields[1].get_untracked().trim());
            let name = fields[0].get_untracked();
            if !name.trim().is_empty() {
                h.name = name.trim().into();
            }
            Ok(h)
        } else {
            Host::typed(|field| fields[field as usize].get_untracked()).map_err(|errors| {
                errors
                    .into_iter()
                    .map(|(_, why)| why)
                    .collect::<Vec<_>>()
                    .join(". ")
            })
        };
        match candidate
            .and_then(|h| persist(model, hosts, previous.get_untracked().as_ref(), Some(h)))
        {
            Ok(()) => {
                editing.set(false);
                problem.set(String::new());
            }
            Err(why) => problem.set(why),
        }
    };
    view! {
        Dialog(open=open) {DialogContent(class="syswatch-dialog",dismiss_control=false) {
            column(class="settings-panel",class:dark=move || model.settings.with(|s|s.theme==ThemePreference::Dark),class:light=move || model.settings.with(|s|s.theme==ThemePreference::Light)) {
                if move || editing.get() {
                    text(class="title") {{move || if previous.get().is_some() {"Edit host"} else {"Add host"}}}
                    row(class="toolbar") {
                        control(class="button",class:active=move || alias.get(),on:click=move |_|alias.set(true)) {"SSH config"}
                        control(class="button",class:active=move || !alias.get(),on:click=move |_|alias.set(false)) {"Custom"}
                    }
                    for field in move || ["Name","Host","User","Port","Identity file","Jump host"].into_iter().enumerate().take(if alias.get(){2}else{6}), key=|field:&(usize,&str)|field.0 {
                        row(class="form-row") {text {{field.1}} spacer() Input(value=fields[field.0],label=field.1)}
                    }
                    row(class="toolbar") {spacer() control(class="button",on:click=move |_|{editing.set(false);problem.set(String::new());}) {"Cancel"}
                        control(class="button",on:click=move |_|save()) {"Save"}}
                } else {
                    text(class="title") {"Hosts"}
                    if move || hosts.with(|h|h.is_empty()) {text(class="muted") {"No saved hosts"}}
                    for host in move || hosts.get(),key=|h:&Host|h.clone() {
                        {{let selected=StoredValue::new_local(host);view! {
                            row(class="toolbar") {text {{selected.with_value(|h|h.name.clone())}} spacer()
                                control(class="button",on:click=move |_|start(Some(selected.get_value()))) {"Edit"}
                                control(class="button",on:click=move |_|{
                                    if let Err(why)=persist(model,hosts,Some(&selected.get_value()),None){problem.set(why);}
                                }) {"Remove"}
                            }
                        }}}
                    }
                    row(class="toolbar") {control(class="button",on:click=move |_|start(None)) {"Add host"} spacer()
                        control(class="button",on:click=move |_|open.set(false)) {"Done"}}
                }
                if move || !problem.get().is_empty() {text(class="critical") {{move ||problem.get()}}}
            }
        }}
    }
}
