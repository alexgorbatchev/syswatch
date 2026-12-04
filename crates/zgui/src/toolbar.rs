use super::{Host, Model, Monitor, Page};
use zgui::prelude::*;
use zgui::reactive::UnsyncCallback;
use zgui_ui::prelude::{
    Binding, DialogContentProps, DialogProps, DropdownMenuContentProps, DropdownMenuProps,
    DropdownMenuTriggerProps, MenuItemProps, MenuSeparatorProps, SliderProps, TooltipContentProps,
    TooltipProps, TooltipTriggerProps,
};

fn icon(page: Page) -> &'static str {
    match page {
        Page::Fleet => "󰒋",
        Page::Overview => "󰕮",
        Page::Cpu => "",
        Page::Memory => "",
        Page::Network => "󰛳",
        Page::Analysis | Page::Disk => "󰋊",
        Page::Processes => "",
    }
}

pub fn toolbar(model: Model) -> impl IntoView {
    let hosts = model.hosts;
    let phone = RwSignal::new_local(false);
    let manage = RwSignal::new_local(false);
    let help = model.shortcuts;
    let position = Binding::controlled(
        Signal::derive_local(move || model.monitor.with(Monitor::history_position) * 100.),
        move |v: f64| model.monitor.update(|m| m.seek(v / 100.)),
    );
    let history = Memo::new(move |_| model.monitor.with(Monitor::is_historical));
    let usage = Memo::new(move |_| {
        if model.selected_host.with(Option::is_none) {
            model.monitor.with(|m| {
                m.self_usage(model.synthetic)
                    .map(|usage| format!(" {}    {}", usage.cpu, usage.memory))
            })
        } else {
            None
        }
    });
    view! {
        row(class="navigation") {
            row(class="view-group") {
                control(class="view-choice",class:active=move ||model.page.get()==Page::Fleet,tabindex=Focus::Sequential,on:click=move |_|model.page.set(Page::Fleet)) {text {{icon(Page::Fleet)}} text(class="view-label") {"All Hosts"}}
                for page in move || Page::NAVIGATION.to_vec(), key=|page: &Page| *page as u8 {
                    Tooltip { TooltipTrigger {
                    control(class="view-choice", class:active=move || model.page.get()==page, tabindex=Focus::Sequential,
                        a11y:label=page.title(), on:click=move |_| model.page.set(page)) {
                        text {{icon(page)}} text(class="view-label") {{page.title()}}
                    }
                    } TooltipContent { text(class="header-tip") {{page.title()}} } }
                }
                DropdownMenu {
                    DropdownMenuTrigger(class="machine-choice") {
                        text {"󰍹"} text(class="machine-name") {{move || {
                            if model.page.get()==Page::Fleet {return String::from("All Hosts");}
                            let remote=model.selected_host.get().map(|h| h.name).unwrap_or_default();
                            if remote.is_empty() {model.monitor.with(|m| m.host().map(|s| s.host.hostname.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "This Computer".into()))} else {remote}
                        }}} text {"⌄"}
                    }
                    DropdownMenuContent(class="machine-menu") {
                        MenuItem(on_select=UnsyncCallback::new(move |()| model.switch(None))) {text(class="machine-option") {"This Computer"}}
                        for host in move || hosts.get(), key=|h: &Host| h.name.clone() {
                            {host_item(model, host)}
                        }
                        if move || model.installable.get() {
                            MenuItem(on_select=UnsyncCallback::new(move |()|model.connection.with_untracked(|c|if let Some(c)=c {c.install()}))) {text(class="machine-option") {"Install helper"}}
                        }
                        MenuSeparator()
                        MenuItem(on_select=UnsyncCallback::new(move |()| manage.set(true))) {text(class="machine-option") {"Manage hosts…"}}
                        MenuItem(on_select=UnsyncCallback::new(move |()|phone.set(true))) {text(class="machine-option") {"Connect a Phone…"}}
                        MenuItem(on_select=UnsyncCallback::new(move |()| model.settings_open.set(true))) {text(class="machine-option") {"Settings…"}}
                    }
                }
            }
            spacer()
            text(class="muted") {{move || model.status.get()}}
            text(class="self-use muted") {{move || usage.get().unwrap_or_default()}}
            if move ||model.page.get()==Page::Fleet {text(class="muted") {{move ||format!("{} of {} connected",model.fleet_count.get(),1+hosts.with(Vec::len))}}} else {text(class="uptime muted") {{move || model.monitor.with(|m| m.host().map(|s| format!("Up {}",syswatch_core::format::uptime(s.host.uptime_secs))).unwrap_or_default())}}}
            if move || model.paused.get() {text(class="warning") {"Paused"}}
            control(class="bar-action",tabindex=Focus::Sequential,a11y:label="Pause or resume",on:click=move |_| model.toggle_pause()) {{move || if model.paused.get() {""} else {""}}}
            control(class="bar-action",tabindex=Focus::Sequential,a11y:label="Keyboard shortcuts",on:click=move |_| help.update(|open| *open = !*open)) {""}
        }
        {crate::phone::dialog(model,hosts,phone)}
        {crate::hosts::dialog(model, hosts, manage)}
        Dialog(open=help) {DialogContent(dismiss_control=false) {column(class="settings-panel",class:dark=move ||model.settings.with(|s|s.theme==syswatch_core::config::ThemePreference::Dark)) {
            text(class="title") {"Keyboard shortcuts"}
            for entry in move || [
                ("Show host view","1 – 6"),("Show all hosts","0"),("Back to now, hide details, or go to Overview","Esc"),
                ("Look at an earlier or later moment","[   ]"),("Pause or resume","P"),("Find processes","/"),
                ("Select a process","↑ ↓ or K J"),("Extend selection","Shift ↑ ↓"),("First or last row","Home / End"),("Expand or collapse","Enter"),("Expand / collapse branch","→ ← or L H"),("Reveal search result","Enter"),("Show these shortcuts","?")
            ],key=|e:&(&str,&str)|e.0 {
                row {text(class="muted") {{entry.0}} spacer() text(class="shortcut-key") {{entry.1}}}
            }
            row {spacer() control(class="button active",on:click=move |_|help.set(false)) {"Done"}}
        }}}
        if move || history.get() || model.paused.get() {
            row(class="history-strip") {
                text {"History"}
                Slider(value=position,class="history-picker",label="Pick a recorded moment")
                control(class="button",tabindex=Focus::Sequential,on:click=move |_| model.monitor.update(|m| m.step(-1))) {"‹ Earlier"}
                control(class="button",tabindex=Focus::Sequential,on:click=move |_| model.monitor.update(|m| m.step(1))) {"Later ›"}
                control(class="button",tabindex=Focus::Sequential,on:click=move |_| model.monitor.update(Monitor::live)) {"Live"}
            }
        }
    }
}
fn host_item(model: Model, host: Host) -> impl IntoView {
    let name = host.name.clone();
    view! {MenuItem(on_select=UnsyncCallback::new(move |()| model.switch(Some(host.clone())))) {text(class="machine-option") {{name}}}}
}
