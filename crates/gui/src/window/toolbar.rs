//! The window's title bar: views, the machine and controls.

use ely_core::buttons::{ButtonVariant, IconButton, SegmentedControl};
use ely_core::data_display::{Badge, Tone as BadgeTone};
use ely_core::menus::{DropdownMenu, Menu, MenuItem};
use ely_core::primitives::IconName;
use ely_core::shell::{drag_region, WindowControls};
use ely_core::theme::ActiveTheme as _;
use gpui::{div, prelude::*, px, App, Context, Decorations, Entity, IntoElement, Pixels, Window};

use super::{MainWindow, Shown};
use crate::command::{Command, View, ADD_HOST_KEYS};
use crate::components::note;
use crate::layout::TOOLBAR;

/// Whether the app draws its own minimize, maximize and close buttons. macOS
/// draws its own over the toolbar; a Linux window manager may draw a title bar.
fn draws_controls(window: &Window) -> bool {
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. })
}

/// Narrower windows leave out the uptime.
const ROOM_FOR_UPTIME: Pixels = px(1000.);
/// How much of a machine's name is shown from each width on.
const NAMES: [(Pixels, usize); 2] = [(ROOM_FOR_UPTIME, 28), (px(760.), 16)];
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
        MenuItem::radio(name.clone(), selected)
            .on_click(move |_, cx| main.update(cx, |main, cx| main.show_host(&name, cx)))
    };
    let mut menu = Menu::new().item(item(
        MenuItem::radio("This Computer", !shown.remote),
        |main, _, cx| main.show_this_computer(cx),
    ));
    if !shown.hosts.is_empty() {
        menu = menu.group("Hosts", shown.hosts.iter().map(host));
    }
    menu = menu.separator();
    if shown.can_install {
        let label = format!("Install SysWatch on {}…", shown.name);
        menu = menu.item(item(
            MenuItem::new(label).icon(IconName::Download),
            |main, _, cx| main.offer_install(cx),
        ));
    }
    if shown.remote {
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
        MenuItem::new("Manage Hosts…").icon(IconName::Settings),
        |main, window, cx| main.run(Command::ManageHosts, window, cx),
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
    let show = main.clone();
    let views = View::ALL
        .into_iter()
        .fold(
            SegmentedControl::new("views", view.title()),
            |views, view| views.segment(view.title(), view.title(), Some(view.icon())),
        )
        .on_change(move |title, window, cx| {
            if let Some(view) = View::from_title(title) {
                show.update(cx, |main, cx| main.run(Command::Show(view), window, cx));
            }
        });
    let width = window.viewport_size().width;
    let name = match NAMES.iter().find(|(room, _)| width >= *room) {
        Some((_, most)) => cut(&shown.name, *most),
        None => cut(&shown.name, SHORTEST_NAME),
    };
    let machine = DropdownMenu::new("machines", name, machines(&shown, main))
        .icon(match shown.remote {
            false => IconName::Monitor,
            true => IconName::Server,
        })
        .variant(ButtonVariant::Ghost);
    // The name matters more.
    let uptime = shown.uptime.filter(|_| width >= ROOM_FOR_UPTIME);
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
        .child(div().min_w_0().flex_shrink_1().occlude().child(views))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .justify_end()
                .children(uptime.map(|uptime| note(uptime, cx))),
        )
        .child(
            div()
                .debug_selector(|| "machines".into())
                .flex_none()
                .occlude()
                .child(machine),
        )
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

fn cut(name: &str, most: usize) -> String {
    match name.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_owned(),
    }
}
