use syswatch_core::remote::{Alias, Destination, Field, Host, HostFile};
use zgui::prelude::*;
use zgui_ui::prelude::{DialogContentProps, DialogProps, InputProps};

use crate::Model;

type Hosts = RwSignal<Vec<Host>, LocalStorage>;

fn persist(
    model: Model,
    hosts: Hosts,
    previous: Option<&Host>,
    replacement: Option<Host>,
) -> Result<(), String> {
    let mut next = hosts.get_untracked();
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
    write_hosts(model, hosts, next)
}

fn write_hosts(model: Model, hosts: Hosts, next: Vec<Host>) -> Result<(), String> {
    let mut names = std::collections::HashSet::new();
    for host in &next {
        if let Some((_, why)) = host.problems().into_iter().next() {
            return Err(why);
        }
        if !names.insert(&host.name) {
            return Err(format!("A host named {} already exists.", host.name));
        }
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
    view! {Dialog(open=open) {DialogContent(class="syswatch-dialog",dismiss_control=false) {
        if move ||open.get() {{content(model,hosts,open)}}
    }}}
}

fn ssh_aliases(demo: bool) -> std::io::Result<Vec<Alias>> {
    if demo {
        let home = tempfile::tempdir()?;
        let config = home.path().join("config");
        std::fs::write(&config, crate::demo::SSH_CONFIG)?;
        return syswatch_core::remote::aliases(&config, home.path());
    }
    let home = std::env::home_dir()
        .ok_or_else(|| std::io::Error::other("This user has no home directory"))?;
    syswatch_core::remote::aliases(&home.join(".ssh/config"), &home)
}

fn content(model: Model, hosts: Hosts, open: RwSignal<bool, LocalStorage>) -> impl IntoView {
    let choices = RwSignal::new_local(Vec::<Alias>::new());
    let picked = RwSignal::new_local(std::collections::BTreeSet::<String>::new());
    let filter = RwSignal::new_local(String::new());
    let editing = RwSignal::new_local(false);
    let previous = RwSignal::new_local(None::<Host>);
    let problem = RwSignal::new_local(String::new());
    let fields = Field::ALL.map(|_| RwSignal::new_local(String::new()));
    let alias = RwSignal::new_local(false);
    let start = move |host: Option<Host>| {
        for field in fields {
            field.set(String::new());
        }
        alias.set(host.is_none());
        problem.set(String::new());
        filter.set(String::new());
        picked.update(|p| p.clear());
        if host.is_none() {
            match ssh_aliases(model.synthetic) {
                Ok(list) => choices.set(list),
                Err(why) => problem.set(why.to_string()),
            }
        }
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
        editing.set(true);
    };
    let finish = move || {
        editing.set(false);
        problem.set(String::new());
        if model.add_host.get_untracked() {
            open.set(false);
        }
    };
    if model.add_host.get_untracked() {
        start(None);
    }
    let available = Memo::new(move |_| {
        if alias.get() && previous.with(Option::is_none) {
            return picked.with(|p| !p.is_empty());
        }
        if alias.get() {
            return !fields[1].get().trim().is_empty();
        }
        Host::typed(|f| fields[f as usize].get()).is_ok()
    });
    let save = move || {
        if !available.get_untracked() {
            return;
        }
        if alias.get_untracked() && previous.with_untracked(Option::is_none) {
            let mut next = hosts.get_untracked();
            next.extend(picked.get_untracked().into_iter().map(Host::alias));
            match write_hosts(model, hosts, next) {
                Ok(()) => finish(),
                Err(why) => problem.set(why),
            }
            return;
        }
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
                finish();
            }
            Err(why) => problem.set(why),
        }
    };
    view! {
            column(class="settings-panel host-dialog",class:custom=move ||editing.get() && !alias.get(),class:dark=move ||model.dark(),class:light=move ||model.light()) {
                if move || editing.get() {
                    text(class="title") {{move || if previous.get().is_some() {"Edit host"} else {"Add host"}}}
                    row {row(class="segments") {
                        control(class="button",class:active=move || alias.get(),on:click=move |_|alias.set(true)) {"SSH config"}
                        control(class="button",class:active=move || !alias.get(),on:click=move |_|alias.set(false)) {"Custom"}
                    }}
                    if move ||alias.get() && previous.with(Option::is_none) {
                        if move ||choices.with(|list|list.len()>8) {Input(value=filter,label="Filter SSH hosts",placeholder="Filter")}
                        column(class="alias-list") {
                            for choice in move ||choices.with(|c|c.iter().filter(|a|a.name.to_lowercase().contains(&filter.get().to_lowercase())).cloned().collect::<Vec<_>>()),key=|a:&Alias|a.name.clone() {
                                {{let name=StoredValue::new_local(choice.name);let added=Memo::new(move |_|hosts.with(|hosts|hosts.iter().any(|h|name.with_value(|n|h.name==*n))));
                                view!{control(class="alias-choice",tabindex=Focus::Sequential,on:click=move |_|if !added.get_untracked(){picked.update(|p|{let n=name.get_value();if !p.remove(&n){p.insert(n);}})}) {
                                    text {{move ||if added.get() || picked.with(|p|name.with_value(|n|p.contains(n))) {"☑"}else{"☐"}}}
                                    text {{name.get_value()}} spacer() text(class="muted") {{move ||if added.get() {"Added".into()}else{choice.leads_to.clone().unwrap_or_default()}}}
                                }}}}
                            }
                        }
                    }else{
                        column(class="host-fields") {
                            row(class="host-fields-row") {
                                {field(fields[1],"Host","server.example.com","host-field")}
                                if move ||!alias.get() {{field(fields[3],"Port","22","port-field")}}
                            }
                            row(class="host-fields-row") {
                                if move ||!alias.get() {{field(fields[2],"User","From SSH config","host-field")}}
                                {field(fields[0],"Name","Same as the host","host-field")}
                            }
                            if move ||!alias.get() {
                                {field(fields[4],"Private key","From SSH config or the agent","host-field")}
                                {field(fields[5],"Connect through","user@bastion.example.com","host-field")}
                            }
                        }
                    }
                    row(class="toolbar") {spacer() control(class="button",on:click=move |_|finish()) {"Cancel"}
                        control(class="button",class:unavailable=move ||!available.get(),a11y:disabled=move ||!available.get(),on:click=move |_|save()) {{move ||if previous.with(Option::is_some) {"Save".to_owned()}else if alias.get() && picked.with(|p|p.len()>1){format!("Add {} Hosts",picked.with(|p|p.len()))}else{"Add Host".to_owned()}}}}
                } else {
                    text(class="title") {"Hosts"}
                    if move || hosts.with(|h|h.is_empty()) {text(class="muted") {"No saved hosts"}}
                    for host in move || hosts.get(),key=|h:&Host|h.clone() {
                        {{let selected=StoredValue::new_local(host);view! {
                            row(class="host-entry") {{crate::toolbar::glyph!("server")} control(class="host-field",on:click=move |_|{open.set(false);model.switch(Some(selected.get_value()));}) {column {text {{selected.with_value(|h|h.name.clone())}} text(class="muted") {{selected.with_value(|h|if matches!(h.destination,Destination::Alias(_)) {"From your SSH config"}else{"Custom"})}}}} spacer()
                                if move || selected.with_value(|h| matches!(h.destination, Destination::Custom(_))) {control(class="button",a11y:label="Edit host",on:click=move |_|start(Some(selected.get_value()))) {""}}
                                control(class="button",a11y:label="Remove host",on:click=move |_|{
                                    if let Err(why)=persist(model,hosts,Some(&selected.get_value()),None){problem.set(why);}
                                }) {""}
                            }
                        }}}
                    }
                    row(class="toolbar") {spacer() control(class="button",on:click=move |_|{open.set(false);model.phone.set(true);}) {{crate::toolbar::glyph!("smartphone")} text {"Connect a Phone…"}} control(class="button",on:click=move |_|start(None)) {"Add Host…"}
                        control(class="button settings-done",on:click=move |_|open.set(false)) {"Done"}}
                }
                if move || !problem.get().is_empty() {text(class="critical") {{move ||problem.get()}}}
            }
    }
}

fn field(
    value: RwSignal<String, LocalStorage>,
    name: &'static str,
    placeholder: &'static str,
    class: &'static str,
) -> impl IntoView {
    let input = NodeRef::new();
    if name == "Host" {
        let watch = zgui::reactive::RenderEffect::new(move |_| {
            if input.get().is_some() {
                input.focus()
            }
        });
        StoredValue::new_local(watch);
    }
    view! {column(class=class){text {{name}} Input(node_ref=input,value=value,label=name,placeholder=placeholder)}}
}
