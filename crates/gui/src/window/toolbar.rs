//! The window's title bar: views, the machine and controls.

use ely_core::buttons::{IconButton, ToggleButton, ToggleItem};
use ely_core::data_display::{Badge, Tone as BadgeTone};
use ely_core::menus::{DropdownMenu, Menu, MenuItem};
use ely_core::primitives::{Icon, IconName, Tooltip};
use ely_core::shell::{drag_region, WindowControls};
use ely_core::theme::{ActiveTheme as _, ControlSize, IconSize, Radius, TextSize};
use gpui::{
    container_query, div, prelude::*, px, rems, App, Context, Decorations, Entity, IntoElement,
    Pixels, Window,
};
use syswatch_core::panels::SelfUse;
use syswatch_core::tone::Tone;

use super::{MainWindow, Shown};
use crate::command::{Command, View, ADD_HOST_KEYS, SETTINGS_KEYS};
use crate::components::note;
use crate::layout::TOOLBAR;
use crate::theme::tone;

/// Whether the app draws its own minimize, maximize and close buttons. macOS
/// draws its own over the toolbar; a Linux window manager may draw a title bar.
fn draws_controls(window: &Window) -> bool {
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. })
}

/// Narrower windows leave out the uptime.
const ROOM_FOR_UPTIME: Pixels = px(1120.);
/// Very narrow windows leave out SysWatch's own resource readout.
const ROOM_FOR_SELF: Pixels = px(760.);
/// How much of a machine's name is shown from each width on.
const NAMES: [(Pixels, usize); 2] = [(ROOM_FOR_UPTIME, 28), (ROOM_FOR_SELF, 16)];
const SHORTEST_NAME: usize = 9;

/// The machines that can be shown.
fn machines(shown: &Shown, main: &Entity<MainWindow>) -> Menu {
    let item = |item: MenuItem, run: fn(&mut MainWindow, &mut Window, &mut Context<MainWindow>)| {
        let main = main.clone();
        item.on_click(move |window, cx| main.update(cx, |main, cx| run(main, window, cx)))
    };
    let host = |host: &(String, bool)| {
        let (name, selected) = host.clone();
        let main = main.clone();
        MenuItem::radio(name.clone(), selected && shown.all.is_none())
            .on_click(move |_, cx| main.update(cx, |main, cx| main.show_host(&name, cx)))
    };
    let all = shown.all.is_some();
    let mut menu = Menu::new();
    if !shown.hosts.is_empty() {
        menu = menu.item(item(
            MenuItem::radio(View::AllHosts.title(), all),
            |main, window, cx| main.run(Command::Show(View::AllHosts), window, cx),
        ));
    }
    menu = menu.item(item(
        MenuItem::radio("This Computer", !shown.remote && !all),
        |main, _, cx| main.show_this_computer(cx),
    ));
    if !shown.hosts.is_empty() {
        menu = menu.group("Hosts", shown.hosts.iter().map(host));
    }
    menu = menu.separator();
    if shown.can_install && !all {
        let label = format!("Install SysWatch on {}…", shown.name);
        menu = menu.item(item(
            MenuItem::new(label).icon(IconName::Download),
            |main, _, cx| main.offer_install(cx),
        ));
    }
    if shown.remote && !all {
        menu = menu.item(match shown.connected {
            true => item(MenuItem::new("Disconnect"), |main, _, cx| {
                main.disconnect(cx)
            }),
            false => item(MenuItem::new("Connect"), |main, _, cx| main.reconnect(cx)),
        });
    }
    menu.item(item(
        MenuItem::new("Add Host…")
            .icon(IconName::Plus)
            .keys(ADD_HOST_KEYS),
        |main, window, cx| main.run(Command::AddHost, window, cx),
    ))
    .item(item(
        MenuItem::new("Manage Hosts…").icon(IconName::Server),
        |main, window, cx| main.run(Command::ManageHosts, window, cx),
    ))
    .separator()
    .item(item(
        MenuItem::new("Settings…")
            .icon(IconName::Settings)
            .keys(SETTINGS_KEYS),
        |main, window, cx| main.run(Command::Settings, window, cx),
    ))
}

pub(super) fn toolbar(
    view: View,
    paused: bool,
    shown: Shown,
    main: &Entity<MainWindow>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let controls = draws_controls(window).then(|| WindowControls::new("window-controls"));
    let under_lights = cfg!(target_os = "macos") && !window.is_fullscreen();
    let bar = drag_region("toolbar", window, cx);
    let rem = window.rem_size();
    let theme = cx.theme();
    let run = |command: Command| {
        let main = main.clone();
        move |window: &mut Window, cx: &mut App| {
            main.update(cx, |main, cx| main.run(command, window, cx));
        }
    };
    let several = shown.all.is_some() || !shown.hosts.is_empty();
    let views = view_buttons(view, several, main.clone(), cx);
    let width = window.viewport_size().width;
    let shown_name = match shown.all {
        Some(_) => View::AllHosts.title().to_owned(),
        None => shown.name.clone(),
    };
    let name = match NAMES.iter().find(|(room, _)| width >= *room) {
        Some((_, most)) => cut(&shown_name, *most),
        None => cut(&shown_name, SHORTEST_NAME),
    };
    let machine = DropdownMenu::new("machines", name, machines(&shown, main)).icon(
        match shown.remote || shown.all.is_some() {
            false => IconName::Monitor,
            true => IconName::Server,
        },
    );
    // The name matters more.
    let said = match shown.all {
        Some((machines, live)) => Some(format!("{live} of {machines} connected")),
        None => shown.uptime,
    };
    let uptime = said.filter(|_| width >= ROOM_FOR_UPTIME);
    let self_use = shown.self_use.filter(|_| width >= ROOM_FOR_SELF);
    let (both, either) = (
        self_use.is_some() && uptime.is_some(),
        self_use.is_some() || uptime.is_some(),
    );
    let (icon, tip) = if paused {
        (IconName::Play, "Resume (P)")
    } else {
        (IconName::Pause, "Pause (P)")
    };
    let (pause, shortcuts) = (run(Command::Pause), run(Command::Shortcuts));
    bar.flex()
        .flex_none()
        .items_center()
        .gap_3()
        .w_full()
        .h(TOOLBAR)
        .map(|bar| match under_lights {
            // Clear of the lights, as far as the toolbar is from its other edge.
            true => bar.pl(theme.traffic_light_inset().to_pixels(rem) + px(8.)),
            false => bar.pl_3(),
        })
        .pr_2()
        .border_b_1()
        .border_color(theme.colors.border)
        .child(
            div()
                .debug_selector(|| "toolbar-navigation".into())
                .flex()
                .min_w_0()
                .items_center()
                .rounded(theme.radius(Radius::Lg))
                .bg(theme.colors.sunken)
                .border_1()
                .border_color(theme.colors.border)
                .p_0p5()
                .occlude()
                .child(views)
                .child(
                    div()
                        .debug_selector(|| "machines".into())
                        .flex_none()
                        .child(machine),
                ),
        )
        .child(div().flex_1().min_w_0())
        .children(self_use.map(|usage| self_usage(usage, cx)))
        .children(both.then(|| divider("divider-self", cx)))
        .children(uptime.map(|uptime| {
            div()
                .debug_selector(|| "toolbar-said".into())
                .flex_none()
                .child(note(uptime, cx))
        }))
        .children(either.then(|| divider("divider-said", cx)))
        .when(paused, |bar| {
            bar.child(Badge::new("Paused").tone(BadgeTone::Warning))
        })
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .occlude()
                .child(
                    IconButton::new("pause", icon)
                        .tooltip(tip)
                        .on_click(move |_, window, cx| pause(window, cx)),
                )
                .child(
                    IconButton::new("shortcuts", IconName::Keyboard)
                        .tooltip("Keyboard shortcuts (?)")
                        .on_click(move |_, window, cx| shortcuts(window, cx)),
                ),
        )
        .children(controls)
}

/// Choose labels from the space left by the host and status controls.
fn view_buttons(
    active: View,
    several: bool,
    main: Entity<MainWindow>,
    cx: &App,
) -> impl IntoElement {
    let labeled_width = rems(if several { 43. } else { 36.5 });
    container_query(move |size, window, _| {
        let labels = size.width >= labeled_width.to_pixels(window.rem_size());
        let buttons = several
            .then_some(View::AllHosts)
            .into_iter()
            .chain(View::ALL)
            .map(|view| {
                let main = main.clone();
                let title = view.title();
                let item = ToggleItem::new(title).icon(view.icon());
                let item = if labels {
                    item.label(title)
                } else {
                    item.tooltip(title)
                };
                let button = ToggleButton::new(title, item, view == active).on_toggle(
                    move |on, window, cx| {
                        if on {
                            main.update(cx, |main, cx| main.run(Command::Show(view), window, cx));
                        }
                    },
                );
                div().flex().flex_col().flex_auto().child(button)
            });
        div()
            .when(labels, |row| row.debug_selector(|| "labeled-views".into()))
            .size_full()
            .flex()
            .items_center()
            .children(buttons)
    })
    .w(labeled_width)
    .min_w_0()
    .h(cx.theme().control_height(ControlSize::default()))
}

/// A line between groups of the toolbar.
fn divider(name: &'static str, cx: &App) -> impl IntoElement {
    div()
        .debug_selector(move || name.into())
        .flex_none()
        .w(px(1.))
        .h(px(24.))
        .bg(cx.theme().colors.border)
}

fn self_usage(usage: SelfUse, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let subtle = theme.colors.fg_subtle;
    let color = |on: Tone| match on {
        Tone::Muted => subtle,
        on => tone(on, &theme.colors),
    };
    let tip = usage.tip;
    div()
        .id("self-usage")
        .debug_selector(|| "self-usage".into())
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .h(px(24.))
        .px_1()
        .whitespace_nowrap()
        .text_size(theme.text_size(TextSize::Xs))
        .occlude()
        .tooltip(Tooltip::rich(move |_, cx| {
            div()
                .debug_selector(|| "self-usage-tip".into())
                .font_family(cx.theme().font_family.clone())
                .flex()
                .flex_col()
                .children(tip.lines().map(|line| div().child(line.to_owned())))
                .into_any_element()
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_color(color(usage.cpu_tone))
                .child(Icon::new(IconName::Cpu).size(IconSize::Xs).color(subtle))
                .child(usage.cpu),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_color(color(usage.memory_tone))
                .child(
                    Icon::new(IconName::MemoryStick)
                        .size(IconSize::Xs)
                        .color(subtle),
                )
                .child(usage.memory),
        )
}

fn cut(name: &str, most: usize) -> String {
    match name.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_owned(),
    }
}
