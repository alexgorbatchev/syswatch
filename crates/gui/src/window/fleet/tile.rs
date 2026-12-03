//! One machine among all.

use ely_core::buttons::{Button, ButtonVariant};
use ely_core::primitives::IconName;
use ely_core::theme::{ActiveTheme as _, ControlSize, TextSize};
use gpui::{div, prelude::*, px, AnyElement, App, Div, Entity, Hsla, MouseButton, Pixels};
use syswatch_core::format;
use syswatch_core::panels::HostPanel;
use syswatch_core::remote::Status;
use syswatch_core::tone::Tone;

use super::{Asked, Fleet, Member};
use crate::components::{chart, detail, marked, meter, quiet, swatch, Panel, Trace};
use crate::layout::CARD_DETAIL;
use crate::theme::{tone, Hue};
use crate::window::readings::{rate, FULL_VOLUME, GRID};

const CHART: Pixels = px(28.);

pub(super) fn tile(member: &Member, name: String, fleet: &Entity<Fleet>, cx: &App) -> Panel {
    let colors = &cx.theme().colors;
    let monitor = member.monitor.read(cx);
    let icon = match member.id.is_empty() {
        true => IconName::Monitor,
        false => IconName::Server,
    };
    let live = monitor.is_live();
    let color = if live {
        colors.fg_muted
    } else {
        colors.fg_subtle
    };
    let (shown, show) = (member.id.clone(), fleet.clone());
    let panel = Panel::new(name)
        .icon(icon, color)
        .on_open(move |_, cx| show.update(cx, |_, cx| cx.emit(Asked::Show(shown.clone()))));
    match (monitor.latest(), monitor.status()) {
        (Some(snap), status) if live => {
            let data = HostPanel::new(snap, &monitor.history, detail(CARD_DETAIL, cx));
            let panel = match status.is_some() && monitor.paused() {
                true => panel.note("Paused"),
                false => panel,
            };
            panel.children(readings(&data, cx))
        }
        (_, Some(status)) => panel.child(waiting(&member.id, status, fleet, cx)),
        (_, None) => panel.child(quiet("Taking the first sample…", cx)),
    }
}

/// Why there are no readings, and what can be done about it.
fn waiting(id: &str, status: &Status, fleet: &Entity<Fleet>, cx: &App) -> Div {
    let theme = cx.theme();
    let say = |text: String| {
        div()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .text_size(theme.text_size(TextSize::Xs))
            .text_color(theme.colors.fg_muted)
            .child(text)
    };
    let column = div().flex().flex_col().flex_1().min_h_0().gap_3();
    let reason = match status {
        Status::Connecting => return column.child(say("Connecting…".into())),
        Status::Installing => return column.child(say("Installing SysWatch…".into())),
        Status::Live(_) => return column.child(say("Measuring…".into())),
        Status::Ended(reason) => reason,
    };
    let (asked, ask) = (id.to_owned(), fleet.clone());
    let button = Button::new(
        gpui::SharedString::from(format!("tile-connect-{id}")),
        "Connect",
    )
    .variant(ButtonVariant::Secondary)
    .size(ControlSize::Sm)
    .on_click(move |_, _, cx| {
        ask.update(cx, |_, cx| cx.emit(Asked::Connect(asked.clone())));
    });
    column
        .child(
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .gap_1()
                .child(quiet("Not connected", cx).text_color(theme.colors.warning))
                .child(say(reason.clone())),
        )
        .child(
            marked(format!("tile-connect-{id}"))
                .flex_none()
                .self_start()
                // Not a press on the tile.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(button),
        )
}

/// `used` in the unit `total` is written in, where it is the same.
fn of(used: u64, total: u64) -> String {
    let (used, total) = (format::bytes(used), format::bytes(total));
    let unit = |text: &str| text.rsplit(' ').next().unwrap_or_default().to_owned();
    match used.split_once(' ') {
        Some((number, own)) if own == unit(&total) => format!("{number} of {total}"),
        _ => format!("{used} of {total}"),
    }
}

/// What a machine uses, as lines and bars under each other.
pub fn readings(data: &HostPanel, cx: &App) -> Vec<AnyElement> {
    let colors = &cx.theme().colors;
    let line = |label: &'static str, hue: Hsla, value: String, color: Hsla| {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(swatch(hue))
            .child(quiet(label, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .justify_end()
                    .child(quiet(value, cx).text_color(color)),
            )
    };
    let reading = |lines: Vec<Div>, traces: Vec<Trace>| {
        let grid = colors.border.opacity(GRID);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_0p5()
            .children(lines)
            .child(
                div()
                    .h(CHART)
                    .w_full()
                    .child(chart(traces, Some(grid)).size_full()),
            )
    };
    let cpu = Hue::Cpu.color(colors);
    let memory = Hue::Memory.color(colors);
    let (down, up) = (Hue::Down.color(colors), Hue::Up.color(colors));
    let usage = match Tone::cpu(data.usage) {
        Tone::Good => colors.fg,
        on => tone(on, colors),
    };
    let used = of(data.used, data.total);
    let mut readings = vec![
        reading(
            vec![line("CPU", cpu, format!("{:.0}%", data.usage), usage)],
            vec![Trace::up(data.cpu.clone(), cpu)],
        ),
        reading(
            vec![line("Memory", memory, used, colors.fg)],
            vec![Trace::up(data.memory.clone(), memory)],
        ),
        reading(
            vec![
                line("Download", down, rate(data.down.current), colors.fg),
                line("Upload", up, rate(data.up.current), colors.fg),
            ],
            vec![
                Trace::up(data.down.clone(), down),
                Trace::down(data.up.clone(), up),
            ],
        ),
    ];
    readings.extend(data.fullest.as_ref().map(|volume| {
        meter(
            format!("Disk {}", volume.mount),
            of(volume.used, volume.total),
            volume.usage / 100.,
            Some(FULL_VOLUME),
            Hue::Read.color(colors),
            cx,
        )
    }));
    readings.into_iter().map(Div::into_any_element).collect()
}

#[cfg(test)]
mod tests {
    use super::of;

    #[test]
    fn one_unit_is_written_once() {
        let gib = 1024 * 1024 * 1024;
        assert_eq!(of(35 * gib, 125 * gib), "35.0 of 125.0 GB");
        assert_eq!(of(900 * gib, 2048 * gib), "900.0 GB of 2.0 TB");
    }
}
