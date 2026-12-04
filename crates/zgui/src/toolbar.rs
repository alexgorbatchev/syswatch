use super::{Host, Model, Monitor, Page};
use zgui::prelude::*;
use zgui::reactive::UnsyncCallback;
use zgui_ui::prelude::{
    DropdownMenuContentProps, DropdownMenuProps, DropdownMenuTriggerProps, MenuItemProps,
    MenuSeparatorProps, TooltipContentProps, TooltipProps, TooltipTriggerProps,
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
    let help = RwSignal::new(false);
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
            text(class="uptime muted") {{move || model.monitor.with(|m| m.host().map(|s| format!("Up {}",syswatch_core::format::uptime(s.host.uptime_secs))).unwrap_or_default())}}
            if move || model.paused.get() {text(class="warning") {"Paused"}}
            control(class="bar-action",tabindex=Focus::Sequential,a11y:label="Pause or resume",on:click=move |_| model.toggle_pause()) {{move || if model.paused.get() {""} else {""}}}
            control(class="bar-action",tabindex=Focus::Sequential,a11y:label="Keyboard shortcuts",on:click=move |_| help.update(|open| *open = !*open)) {""}
        }
        {crate::phone::dialog(model,hosts,phone)}
        {crate::hosts::dialog(model, hosts, manage)}
        if move || help.get() {
            row(class="history-strip") { text {"Enter   Reveal search result"} text {"Esc   Clear search or hide details"} }
        }
        if move || history.get() || model.paused.get() {
            row(class="history-strip") {
                text {"History"}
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
