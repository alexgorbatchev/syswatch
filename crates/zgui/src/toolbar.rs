use super::{Host, Model, Monitor, Page};
use zgui::prelude::*;
use zgui::reactive::UnsyncCallback;
use zgui_ui::prelude::{
    DropdownMenuContentProps, DropdownMenuProps, DropdownMenuTriggerProps, MenuItemProps,
    MenuSeparatorProps, TooltipContentProps, TooltipProps, TooltipTriggerProps,
};

fn icon(page: Page) -> &'static str {
    match page {
        Page::Overview => "󰕮",
        Page::Cpu => "",
        Page::Memory => "",
        Page::Network => "󰛳",
        Page::Disk => "󰋊",
        Page::Processes => "",
        Page::Settings => "",
    }
}

pub fn toolbar(model: Model, hosts: Vec<Host>) -> impl IntoView {
    let hosts = StoredValue::new_local(hosts);
    let help = RwSignal::new(false);
    let remote_name = RwSignal::new(String::new());
    let history = Memo::new(move |_| model.monitor.with(Monitor::is_historical));
    let usage = Memo::new(move |_| {
        if remote_name.get().is_empty() {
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
                            let remote=remote_name.get();
                            if remote.is_empty() {model.monitor.with(|m| m.host().map(|s| s.host.hostname.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "This Computer".into()))} else {remote}
                        }}} text {"⌄"}
                    }
                    DropdownMenuContent(class="machine-menu") {
                        MenuItem(on_select=UnsyncCallback::new(move |()| {remote_name.set(String::new());model.switch(None)})) {text(class="machine-option") {"This Computer"}}
                        for host in move || hosts.get_value(), key=|h: &Host| h.name.clone() {
                            {host_item(model, remote_name, host)}
                        }
                        MenuSeparator()
                        MenuItem(on_select=UnsyncCallback::new(move |()| model.page.set(Page::Settings))) {text(class="machine-option") {"Settings…"}}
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
fn host_item(model: Model, remote: RwSignal<String>, host: Host) -> impl IntoView {
    let name = host.name.clone();
    view! {MenuItem(on_select=UnsyncCallback::new(move |()| {remote.set(host.name.clone());model.switch(Some(host.clone()))})) {text(class="machine-option") {{name}}}}
}
