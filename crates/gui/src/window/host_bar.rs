//! Says over the views that they are another machine's.

use ely_core::buttons::{Button, ButtonVariant};
use ely_core::primitives::{Icon, IconName, Tooltip};
use ely_core::theme::{ActiveTheme as _, ControlSize, IconSize};
use gpui::{div, prelude::*, px, AnyElement, App, Context, Entity, FontWeight};
use syswatch_core::collect::Snapshot;
use syswatch_core::format;
use syswatch_core::remote::{Host, Measure, Status};

use super::connection::INSTALL_ADDS;
use super::MainWindow;
use crate::components::{marked, note};

/// What is known of the machine, beside its name. How it is measured comes last, so
/// that a narrow bar cuts it before the system and uptime.
fn about(host: &Host, status: Option<&Status>, snap: Option<&Snapshot>) -> String {
    let to = host.destination.to_string();
    let measured = match status {
        Some(Status::Live(Measure::Shell { .. })) => Some("measured with system commands"),
        Some(Status::Live(Measure::Helper)) => Some("SysWatch installed"),
        _ => None,
    };
    let parts = [
        matches!(status, Some(Status::Ended(_))).then(|| "not connected".into()),
        (to != host.name).then_some(to),
        snap.map(|snap| snap.host.os.clone()),
        snap.map(|snap| format!("up {}", format::uptime(snap.host.uptime_secs))),
        measured.map(String::from),
    ];
    let parts = parts.into_iter().flatten();
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    parts.join(" · ")
}

pub(super) fn bar(
    host: &Host,
    status: Option<&Status>,
    snap: Option<&Snapshot>,
    main: &Entity<MainWindow>,
    cx: &App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    let button = |id: &'static str,
                  label: &'static str,
                  run: fn(&mut MainWindow, &mut Context<MainWindow>)| {
        let main = main.clone();
        marked(id).flex_none().child(
            Button::new(id, label)
                .variant(ButtonVariant::Secondary)
                .size(ControlSize::Sm)
                .on_click(move |_, _, cx| main.update(cx, run)),
        )
    };
    let connected = !matches!(status, Some(Status::Ended(_)));
    let installable = status == Some(&Status::Live(Measure::Shell { installable: true }));
    let install = installable.then(|| {
        let tip = |_: &mut _, cx: &mut App| {
            div()
                .debug_selector(|| "bar-install-tip".into())
                .font_family(cx.theme().font_family.clone())
                .max_w(px(320.))
                .child(INSTALL_ADDS)
                .into_any_element()
        };
        div()
            .id("bar-install-reason")
            .flex_none()
            .tooltip(Tooltip::rich(tip))
            .child(button("bar-install", "Install SysWatch…", |main, cx| {
                main.offer_install(cx)
            }))
    });
    marked("host-bar")
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .h(px(40.))
        .px_3()
        .bg(colors.surface)
        .border_b_1()
        .border_color(colors.border)
        .child(
            Icon::new(IconName::Server)
                .size(IconSize::Sm)
                .color(colors.focus),
        )
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .child(host.name.clone()),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .child(note(about(host, status, snap), cx)),
        )
        .children(install)
        .children(connected.then(|| {
            button("bar-disconnect", "Disconnect", |main, cx| {
                main.disconnect(cx)
            })
        }))
        .child(button("bar-leave", "Show This Computer", |main, cx| {
            main.show_this_computer(cx);
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_tells_what_is_known() {
        let host = Host::alias("web");
        let mut snap = Snapshot::default();
        snap.host.os = "Ubuntu 24.04".into();
        snap.host.uptime_secs = 3660;
        let live = Status::Live(Measure::Shell { installable: true });
        assert_eq!(
            about(&host, Some(&live), Some(&snap)),
            "Ubuntu 24.04 · up 01:01 · measured with system commands"
        );
        let basic = Status::Live(Measure::Shell { installable: false });
        assert_eq!(
            about(&host, Some(&basic), None),
            "measured with system commands"
        );
        let helped = Status::Live(Measure::Helper);
        assert_eq!(about(&host, Some(&helped), None), "SysWatch installed");
        let lost = Status::Ended("gone".into());
        assert_eq!(about(&host, Some(&lost), None), "not connected");
        assert_eq!(about(&host, Some(&Status::Connecting), None), "");
        let named = Host {
            name: "Build".into(),
            ..Host::alias("build.example.com")
        };
        assert_eq!(about(&named, None, None), "build.example.com");
    }
}
