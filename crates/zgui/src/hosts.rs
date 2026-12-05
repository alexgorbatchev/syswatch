use syswatch_core::remote::{Alias, Destination, Field, Host, HostFile};
use zgui::prelude::*;
use zgui_ui::checkbox::Checked;
use zgui_ui::prelude::{
    Binding, CheckboxProps, DialogContentProps, DialogProps, InputProps, LabelProps,
};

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
                Ok(list) => {
                    alias.set(!list.is_empty());
                    choices.set(list);
                }
                Err(why) => {
                    choices.set(Vec::new());
                    problem.set(why.to_string());
                }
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
                    if move || previous.with(Option::is_none) {
                        row {row(class="segments") {
                            control(class="button",class:active=move || alias.get(),on:click=move |_|alias.set(true)) {"SSH config"}
                            control(class="button",class:active=move || !alias.get(),on:click=move |_|alias.set(false)) {"Custom"}
                        }}
                    }
                    if move ||alias.get() && previous.with(Option::is_none) {
                        {alias_picker(choices, picked, filter, hosts, problem)}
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
                    row(class="toolbar") {spacer() control(class="button cancel-host",on:click=move |_|finish()) {"Cancel"}
                        control(class="button host-save",class:unavailable=move ||!available.get(),a11y:disabled=move ||!available.get(),on:click=move |_|save()) {{move ||if previous.with(Option::is_some) {"Save".to_owned()}else if alias.get() && picked.with(|p|p.len()>1){format!("Add {} Hosts",picked.with(|p|p.len()))}else{"Add Host".to_owned()}}}}
                } else {
                    text(class="title") {"Hosts"}
                    if move || hosts.with(Vec::is_empty) {
                        column(class="empty-hosts") {
                            {crate::toolbar::glyph!("server")}
                            text {"No hosts yet"}
                            text(class="muted") {"Add a computer you reach over SSH to watch it here."}
                        }
                    } else {
                        column(class="host-list") {
                            for host in move || hosts.get(),key=|h:&Host|h.clone() {
                                {{
                                    let description = match &host.destination {
                                        Destination::Alias(_) => "From your SSH config".to_owned(),
                                        Destination::Custom(custom) if custom.to_string() == host.name => "Custom".to_owned(),
                                        Destination::Custom(custom) => custom.to_string(),
                                    };
                                    let selected = StoredValue::new_local(host);
                                    view! {
                                        row(class="host-entry") {
                                            control(class="saved-host",tabindex=Focus::Sequential,on:click=move |_|{open.set(false);model.switch(Some(selected.get_value()));}) {
                                                {crate::toolbar::glyph!("server")}
                                                column {
                                                    text(class="ellipsis") {{selected.with_value(|h|h.name.clone())}}
                                                    text(class="muted ellipsis host-description") {{description.clone()}}
                                                }
                                            }
                                            if move || selected.with_value(|h| matches!(h.destination, Destination::Custom(_))) {
                                                control(class="host-action",tabindex=Focus::Sequential,a11y:label="Edit host",on:click=move |_|start(Some(selected.get_value()))) {{crate::toolbar::glyph!("pencil")}}
                                            }
                                            control(class="host-action",tabindex=Focus::Sequential,a11y:label="Remove host",on:click=move |_|{
                                                if let Err(why)=persist(model,hosts,Some(&selected.get_value()),None){problem.set(why);}
                                            }) {{crate::toolbar::glyph!("trash-2")}}
                                        }
                                    }
                                }}
                            }
                        }
                    }
                    row(class="toolbar") {spacer()
                        if move || !hosts.with(Vec::is_empty) {
                            control(class="button",tabindex=Focus::Sequential,on:click=move |_|{open.set(false);model.phone.set(true);}) {{crate::toolbar::glyph!("smartphone")} text {"Connect a Phone…"}}
                        }
                        control(class="button",tabindex=Focus::Sequential,on:click=move |_|start(None)) {"Add Host…"}
                        control(class="button settings-done",tabindex=Focus::Sequential,on:click=move |_|open.set(false)) {"Done"}
                    }
                }
                if move || !problem.get().is_empty() {text(class="critical") {{move ||problem.get()}}}
            }
    }
}

fn alias_picker(
    choices: RwSignal<Vec<Alias>, LocalStorage>,
    picked: RwSignal<std::collections::BTreeSet<String>, LocalStorage>,
    filter: RwSignal<String, LocalStorage>,
    hosts: Hosts,
    problem: RwSignal<String, LocalStorage>,
) -> impl IntoView {
    let visible = Memo::new(move |_| {
        let query = filter.with(|value| value.trim().to_lowercase());
        choices.with(|aliases| {
            aliases
                .iter()
                .filter(|alias| {
                    alias.name.to_lowercase().contains(&query)
                        || alias
                            .leads_to
                            .as_deref()
                            .unwrap_or_default()
                            .to_lowercase()
                            .contains(&query)
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let input = NodeRef::new();
    let focus = zgui::reactive::RenderEffect::new(move |_| {
        if input.get().is_some() {
            input.focus();
        }
    });
    StoredValue::new_local(focus);

    view! {
        column(class="alias-body") {
            if move || choices.with(|aliases| aliases.len() > 8) {
                row(class="alias-search") {
                    {crate::toolbar::glyph!("search")}
                    Input(node_ref=input,value=filter,label="Filter hosts",placeholder="Filter")
                    if move || !filter.with(String::is_empty) {
                        control(class="clear-alias-filter",tabindex=Focus::Sequential,
                            a11y:label="Clear filter",on:click=move |_| {filter.set(String::new());input.focus();}) {"×"}
                    }
                }
            }
            if move || choices.with(Vec::is_empty) && problem.with(String::is_empty) {
                column(class="empty-hosts") {
                    {crate::toolbar::glyph!("server")}
                    text {"No hosts in your SSH config"}
                    text(class="muted") {"Hosts named in ~/.ssh/config and the files it includes are listed here."}
                }
            } else {
                column(class="alias-list") {
                    if move || visible.with(Vec::is_empty) && !choices.with(Vec::is_empty) {
                        text(class="muted no-alias-matches") {"No matching hosts"}
                    }
                    for choice in move || visible.get(),key=|a:&Alias| a.name.clone() {
                        {{
                            let check = NodeRef::new();
                            let label = NodeRef::new();
                            let name = StoredValue::new_local(choice.name);
                            let added = Memo::new(move |_| hosts.with(|hosts| {
                                name.with_value(|name| hosts.iter().any(|host| host.name == *name))
                            }));
                            let selected = Signal::derive_local(move || {
                                Checked::from(added.get() || picked.with(|p| name.with_value(|n| p.contains(n))))
                            });
                            let choose = move |checked: Checked| {
                                if !added.get_untracked() {
                                    picked.update(|p| {
                                        if checked.is_checked() {
                                            p.insert(name.get_value());
                                        } else {
                                            name.with_value(|n| p.remove(n));
                                        }
                                    });
                                }
                            };
                            view! {
                                row(class="alias-choice",class:added=move || added.get()) {
                                    Checkbox(node_ref=check,labelled_by=label,disabled=Signal::derive_local(move || added.get()),
                                        checked=Binding::controlled(selected, choose))
                                    Label(node_ref=label,control=check,class="alias-name ellipsis",
                                        on:click=move |_| choose(Checked::from(!selected.get_untracked().is_checked()))) {
                                        {name.get_value()}
                                    }
                                    text(class="muted ellipsis alias-target") {{
                                        move || if added.get() {"Added".to_owned()} else {choice.leads_to.clone().unwrap_or_default()}
                                    }}
                                }
                            }
                        }}
                    }
                }
            }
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
