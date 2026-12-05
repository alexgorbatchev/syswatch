use super::{Host, Model, Monitor, Page};
use zgui::prelude::*;
use zgui::reactive::UnsyncCallback;
use zgui_ui::prelude::{
    Binding, DialogContentProps, DialogProps, DropdownMenuContentProps, DropdownMenuProps,
    DropdownMenuTriggerProps, MenuItemProps, MenuSeparatorProps, SliderProps, TooltipContentProps,
    TooltipProps, TooltipTriggerProps,
};

macro_rules! glyph {
    ($name:literal) => {
        zgui::elements::vector()
            .class("toolbar-icon")
            .document(include_str!(concat!("../assets/icons/", $name, ".svg")))
    };
}

pub(super) use glyph;

pub(super) fn icon(page: Page) -> impl IntoView {
    match page {
        Page::Fleet => glyph!("server"),
        Page::Overview => glyph!("layout-dashboard"),
        Page::Cpu => glyph!("cpu"),
        Page::Memory => glyph!("memory-stick"),
        Page::Network => glyph!("network"),
        Page::Analysis | Page::Disk => glyph!("hard-drive"),
        Page::Processes => glyph!("list"),
    }
}

pub fn toolbar(model: Model) -> impl IntoView {
    let hosts = model.hosts;
    let phone = model.phone;
    let manage = model.manage_hosts;
    let help = model.shortcuts;
    let position = Binding::controlled(
        Signal::derive_local(move || model.monitor.with(Monitor::history_position) * 100.),
        move |v: f64| model.monitor.update(|m| m.seek(v / 100.)),
    );
    let history = Memo::new(move |_| model.monitor.with(Monitor::is_historical));
    let usage = Memo::new(move |_| {
        if model.selected_host.with(Option::is_none) {
            model.monitor.with(|m| m.self_usage(model.synthetic))
        } else {
            None
        }
    });
    view! {
        row(class="navigation") {
            row(class="view-group") {
                if move || !hosts.with(Vec::is_empty) || model.page.get()==Page::Fleet {
                    control(class="view-choice",class:active=move ||model.page.get()==Page::Fleet,tabindex=Focus::Sequential,on:click=move |_|model.page.set(Page::Fleet)) {{icon(Page::Fleet)} text(class="view-label") {"All Hosts"}}
                }
                for page in move || Page::NAVIGATION.to_vec(), key=|page: &Page| *page as u8 {
                    Tooltip { TooltipTrigger {
                    control(class="view-choice", class:active=move || model.page.get()==page || (page==Page::Disk && model.page.get()==Page::Analysis), tabindex=Focus::Sequential,
                        a11y:label=page.title(), on:click=move |_| model.page.set(page)) {
                        {icon(page)} text(class="view-label") {{page.title()}}
                    }
                    } TooltipContent { text(class="header-tip") {{page.title()}} } }
                }
                DropdownMenu {
                    DropdownMenuTrigger(class="machine-choice", variant=zgui_ui::button::ButtonVariant::Ghost) {
                        {move ||if model.selected_host.with(Option::is_some) || model.page.get()==Page::Fleet {glyph!("server")} else {glyph!("monitor")}} text(class="machine-name") {{move || {
                            if model.page.get()==Page::Fleet {return String::from("All Hosts");}
                            let remote=model.selected_host.get().map(|h| h.name).unwrap_or_default();
                            if remote.is_empty() {model.monitor.with(|m| m.host().map(|s| s.host.hostname.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "This Computer".into()))} else {remote}
                        }}} {glyph!("chevron-down")}
                    }
                    DropdownMenuContent(class="machine-menu") {
                        if move ||!hosts.with(Vec::is_empty) {MenuItem(on_select=UnsyncCallback::new(move |()| model.page.set(Page::Fleet))) {text(class="machine-option") {"All Hosts"}}}
                        MenuItem(on_select=UnsyncCallback::new(move |()| model.switch(None))) {text(class="machine-option") {"This Computer"}}
                        for host in move || hosts.get(), key=|h: &Host| h.name.clone() {
                            {host_item(model, host)}
                        }
                        if move || model.selected_host.with(Option::is_some) && model.page.get()!=Page::Fleet {
                            if move || model.remote_status.with(|s|matches!(s,Some(syswatch_core::remote::Status::Ended(_)))) {
                                MenuItem(on_select=UnsyncCallback::new(move |()|model.switch(model.selected_host.get_untracked()))) {text(class="machine-option") {"Connect"}}
                            } else {
                                MenuItem(on_select=UnsyncCallback::new(move |()|model.disconnect())) {text(class="machine-option") {"Disconnect"}}
                            }
                        }
                        if move || model.installable.get() && model.page.get()!=Page::Fleet {
                            MenuItem(on_select=UnsyncCallback::new(move |()|model.confirm_install.set(true))) {text(class="machine-option") {"Install helper"}}
                        }
                        MenuSeparator()
                        MenuItem(on_select=UnsyncCallback::new(move |()| model.open_hosts(true))) {text(class="machine-option") {"Add Host…"}}
                        MenuItem(on_select=UnsyncCallback::new(move |()| model.open_hosts(false))) {text(class="machine-option") {"Manage hosts…"}}
                        MenuItem(on_select=UnsyncCallback::new(move |()|phone.set(true))) {text(class="machine-option") {"Connect a Phone…"}}
                        MenuItem(on_select=UnsyncCallback::new(move |()| model.settings_open.set(true))) {text(class="machine-option") {"Settings…"}}
                    }
                }
            }
            spacer()
            row(class="navigation-status") {
                if move ||model.selected_host.with(Option::is_none) && !model.status.with(String::is_empty) {text(class="muted") {{move || model.status.get()}}}
                {move ||usage.get().map(|usage|view!{row(class="self-use") {
                     row(class="self-reading") {{glyph!("cpu")} text(class=crate::processes::tone(usage.cpu_tone)) {{usage.cpu}}}
                     row(class="self-reading") {{glyph!("memory-stick")} text(class=crate::processes::tone(usage.memory_tone)) {{usage.memory}}}
                 }})}
                if move ||model.page.get()==Page::Fleet {text(class="uptime muted") {{move ||format!("{} of {} connected",model.fleet_count.get(),1+hosts.with(Vec::len))}}} else {text(class="uptime muted") {{move || model.monitor.with(|m| m.host().map(|s| format!("Up {}",syswatch_core::format::uptime(s.host.uptime_secs))).unwrap_or_default())}}}
                if move || model.paused.get() {text(class="warning") {"Paused"}}
                row(class="navigation-actions") {
                    control(class="bar-action",tabindex=Focus::Sequential,a11y:label="Pause or resume",on:click=move |_| model.toggle_pause()) {{move || if model.paused.get() {glyph!("play")} else {glyph!("pause")}}}
                    control(class="bar-action",tabindex=Focus::Sequential,a11y:label="Keyboard shortcuts",on:click=move |_| help.update(|open| *open = !*open)) {{glyph!("keyboard")}}
                }
            }
        }
        Dialog(open=model.confirm_install) {
            DialogContent(class="syswatch-dialog",dismiss_control=false) {column(class="settings-panel",class:dark=move ||model.dark(),class:light=move ||model.light()) {
                text(class="title") {{move ||model.selected_host.with(|h|format!("Install SysWatch on {}?",h.as_ref().map_or("",|h|h.name.as_str())))}}
                text {"This puts one file on the host, ~/.cache/syswatch/syswatch, and keeps it the same as this app. It runs only while you are connected."}
                text {"It adds temperatures, fans and power, and on a Mac the use of each core and where every process works."}
                row {spacer()
                    control(class="button",tabindex=Focus::Sequential,on:click=move |_|model.confirm_install.set(false)) {"Cancel"}
                    control(class="button active",tabindex=Focus::Sequential,on:click=move |_| {
                        if model.confirm_install.get_untracked() && model.installable.get_untracked() {
                            model.connection.with_untracked(|c|if let Some(c)=c {c.install()});
                        }
                        model.confirm_install.set(false);
                    }) {"Install"}
                }
            }}
        }
        {crate::phone::dialog(model,hosts,phone)}
        {crate::hosts::dialog(model, hosts, manage)}
        Dialog(open=help) {DialogContent(class="syswatch-dialog",dismiss_control=false) {column(class="settings-panel shortcuts-panel",class:dark=move ||model.dark(),class:light=move ||model.light()) {
            text(class="title") {"Keyboard shortcuts"}
            column(class="shortcut-groups") {
                {syswatch_core::shortcuts::SHORTCUTS.iter().map(|group| view!{
                    column(class="shortcut-group") {
                        {group.iter().map(|(keys,action)|view!{row(class="shortcut-row") {
                            text(class="muted shortcut-action") {{*action}}
                            row(class="shortcut-options") {
                                {keys.iter().enumerate().map(|(i,key)|view!{row(class="shortcut-combo"){
                                    if move || i>0 {text(class="muted") {"or"}}
                                    {shortcut(key)}
                                }}).collect::<Vec<_>>()}
                            }
                        }}).collect::<Vec<_>>()}
                    }
                }).collect::<Vec<_>>()}
            }
            row {spacer() control(class="button settings-done",on:click=move |_|help.set(false)) {"Done"}}
        }}}
        if move || history.get() || model.paused.get() {
            row(class="history-strip") {
                if move ||history.get() {
                    text {{move ||model.monitor.with(|m|m.shown().map(|(s,_)|format!("Looking back to {}",syswatch_core::format::clock(s.t))).unwrap_or_default())}}
                    text(class="muted") {{move ||model.monitor.with(|m|m.shown().map(|(s,_)|format!("{} ago",syswatch_core::format::age(std::time::SystemTime::now().duration_since(s.t).unwrap_or_default()))).unwrap_or_default())}}
                } else {text {"History"}}
                Slider(value=position,class="history-picker",label="Pick a recorded moment")
                control(class="button",tabindex=Focus::Sequential,on:click=move |_| model.monitor.update(|m| m.step(-1))) {"‹ Earlier"}
                control(class="button",tabindex=Focus::Sequential,on:click=move |_| model.monitor.update(|m| m.step(1))) {"Later ›"}
                control(class="button",tabindex=Focus::Sequential,on:click=move |_| model.monitor.update(Monitor::live)) {"Back to Now"}
            }
        }
    }
}

fn shortcut(keys: &str) -> impl IntoView + use<> {
    let steps: Vec<_> = keys
        .split_whitespace()
        .map(|step| step.split('-').map(keycap).collect::<Vec<_>>())
        .collect();
    view! {row(class="shortcut-sequence") {
        {steps.into_iter().map(|caps|view!{row(class="shortcut-chord") {
            {caps.into_iter().enumerate().map(|(at,cap)|view!{
                if move || at > 0 && !cfg!(target_os="macos") {text(class="muted") {"+"}}
                text(class="shortcut-key") {{cap}}
            }).collect::<Vec<_>>()}
        }}).collect::<Vec<_>>()}
    }}
}

fn keycap(part: &str) -> String {
    match part {
        "secondary" if cfg!(target_os = "macos") => "⌘",
        "ctrl" if cfg!(target_os = "macos") => "⌃",
        "shift" if cfg!(target_os = "macos") => "⇧",
        "alt" if cfg!(target_os = "macos") => "⌥",
        "secondary" | "ctrl" => "Ctrl",
        "shift" => "Shift",
        "alt" => "Alt",
        "escape" => "Esc",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        "home" => "Home",
        "end" => "End",
        "enter" => "Enter",
        _ => return part.to_uppercase(),
    }
    .into()
}

fn host_item(model: Model, host: Host) -> impl IntoView {
    let name = host.name.clone();
    view! {MenuItem(on_select=UnsyncCallback::new(move |()| model.switch(Some(host.clone())))) {text(class="machine-option") {{name}}}}
}
