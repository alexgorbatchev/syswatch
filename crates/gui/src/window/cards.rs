//! The overview's cards.

use ely_core::theme::ActiveTheme as _;
use gpui::{div, prelude::*, px, App, Div, Hsla, Pixels};
use syswatch_core::format;
use syswatch_core::panels::{
    CoresPanel, CpuPanel, DiskPanel, MemPanel, NetPanel, Throttle, Volume,
};
use syswatch_core::tone::Tone;

use super::dashboard::OnShow;
use super::readings::{
    core_color, duplex, each_way, framed, level, percent, rate, Frame, FULL_MEMORY, FULL_VOLUME,
};
use crate::command::View;
use crate::components::{bars, headline, meter, pair, quiet, Panel, Trace};
use crate::layout::CARD_SAMPLES;
use crate::theme::{tone, Hue};

/// Volumes an overview card has room for.
const VOLUMES: usize = 2;
const HEAD: Pixels = px(40.);
const FOOT: Pixels = px(64.);

fn card(view: View, hue: Hsla, on_show: OnShow) -> Panel {
    Panel::new(view.title())
        .icon(view.icon(), hue)
        .on_open(move |_, cx| on_show(cx))
}

/// The main reading. Every card's is as tall, and so is every card's foot, which
/// keeps their charts in line.
fn head(reading: Div) -> Div {
    reading.h(HEAD)
}

fn foot() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .justify_between()
        .h(FOOT)
        .overflow_hidden()
}

/// One line of readings. What does not fit is cut.
fn line() -> Div {
    div().flex().flex_none().gap_4().overflow_hidden()
}

/// A reading at the end of its line.
fn entry(label: &'static str, value: String, cx: &App) -> Div {
    let color = cx.theme().colors.fg;
    pair(label, value, color, cx).justify_between()
}

pub(super) fn cpu(data: &CpuPanel, cores: &CoresPanel, on_show: OnShow, cx: &App) -> Panel {
    let colors = &cx.theme().colors;
    let hue = Hue::Cpu.color(colors);
    let vitals = &data.vitals;
    let readings = cores
        .cores
        .iter()
        .map(|core| (core.usage / 100., core_color(core.usage, colors)))
        .collect();
    let temperature = vitals.temperature.map(|temperature| {
        let on = if temperature.hot {
            Tone::Critical
        } else {
            Tone::Primary
        };
        pair(
            "Temp",
            format!("{:.0}°C", temperature.celsius),
            tone(on, colors),
            cx,
        )
    });
    let power = vitals
        .power_w
        .map(|watts| pair("Power", format!("{watts:.0} W"), colors.fg, cx));
    let throttle = vitals.throttle.and_then(|throttle| match throttle {
        Throttle::None => None,
        Throttle::Capped(limit) => {
            Some(pair("Throttled to", format!("{limit}%"), colors.danger, cx))
        }
    });
    card(View::Cpu, hue, on_show)
        .note(data.subtitle.clone())
        .child(head(headline(
            format!("{:.1}%", data.usage),
            format!("load {:.2}", data.load[0]),
            colors.fg,
            cx,
        )))
        .child(framed(
            [Trace::up(data.graph.clone(), hue)],
            CARD_SAMPLES,
            Frame {
                label: format!("peak {:.0}%", data.graph.peak),
                ceiling: "100%".into(),
                span: data.span,
            },
            cx,
        ))
        .child(
            foot()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_end()
                        .gap_2()
                        .h(px(36.))
                        .child(quiet("Cores", cx))
                        .child(div().flex_1().h_full().child(bars(readings, colors.sunken))),
                )
                .child(
                    line()
                        .children(throttle)
                        .children(temperature)
                        .children(power)
                        .children(vitals.cpu_pressure.map(|pct| {
                            pair(
                                "Pressure",
                                percent(pct),
                                tone(Tone::pressure(pct), colors),
                                cx,
                            )
                        })),
                ),
        )
}

pub(super) fn memory(data: &MemPanel, on_show: OnShow, cx: &App) -> Panel {
    let colors = &cx.theme().colors;
    let hue = Hue::Memory.color(colors);
    let [used, free, swap] = &data.meters;
    let panel = card(View::Memory, hue, on_show)
        .child(head(headline(
            format::bytes(used.bytes),
            format!("of {}", format::bytes(data.total)),
            colors.fg,
            cx,
        )))
        .child(framed(
            [Trace::up(data.resident.clone(), hue)],
            CARD_SAMPLES,
            Frame {
                label: format!("average {}", format::bytes(data.resident.average as u64)),
                ceiling: format::bytes(data.total),
                span: data.span,
            },
            cx,
        ))
        .child(
            foot()
                .child(meter(
                    "Used",
                    format!("{:.0}%", used.share * 100.),
                    used.share,
                    Some(FULL_MEMORY),
                    hue,
                    cx,
                ))
                .child(
                    line()
                        .child(pair("Free", format::bytes(free.bytes), colors.fg, cx))
                        .child(pair("Swap", format::bytes(swap.bytes), colors.fg, cx)),
                ),
        );
    match data.level.map(level) {
        Some((label, on)) if on != Tone::Good => {
            panel.trailing(pair("", label, tone(on, colors), cx))
        }
        Some((label, _)) => panel.note(label),
        None => panel,
    }
}

pub(super) fn network(data: &NetPanel, on_show: OnShow, cx: &App) -> Panel {
    let colors = &cx.theme().colors;
    let (down, up) = (Hue::Down.color(colors), Hue::Up.color(colors));
    card(View::Network, down, on_show)
        .note(data.interface.clone())
        .child(head(duplex(
            [("Download", &data.down, down), ("Upload", &data.up, up)],
            cx,
        )))
        .child(framed(
            [
                Trace::up(data.down.clone(), down),
                Trace::down(data.up.clone(), up),
            ],
            CARD_SAMPLES,
            Frame {
                label: String::new(),
                ceiling: each_way(data.down.ceiling),
                span: data.span,
            },
            cx,
        ))
        .child(
            foot()
                .child(entry("Peak download", rate(data.down.peak), cx))
                .child(entry("Peak upload", rate(data.up.peak), cx))
                .child(entry("Links up", data.interfaces_up.to_string(), cx)),
        )
}

pub(super) fn disk(data: &DiskPanel, on_show: OnShow, cx: &App) -> Panel {
    let colors = &cx.theme().colors;
    let (read, write) = (Hue::Read.color(colors), Hue::Write.color(colors));
    card(View::Disk, read, on_show)
        .note(data.device.clone())
        .child(head(duplex(
            [("Read", &data.read, read), ("Write", &data.write, write)],
            cx,
        )))
        .child(framed(
            [
                Trace::up(data.read.clone(), read),
                Trace::down(data.write.clone(), write),
            ],
            CARD_SAMPLES,
            Frame {
                label: String::new(),
                ceiling: each_way(data.read.ceiling),
                span: data.span,
            },
            cx,
        ))
        .child(
            foot().children(
                data.volumes
                    .iter()
                    .take(VOLUMES)
                    .map(|volume| capacity(volume, cx)),
            ),
        )
}

/// How full a volume is, by its mount point.
pub(super) fn capacity(volume: &Volume, cx: &App) -> Div {
    meter(
        volume.mount.clone(),
        format!(
            "{} of {}",
            format::bytes(volume.used),
            format::bytes(volume.total)
        ),
        volume.usage / 100.,
        Some(FULL_VOLUME),
        Hue::Read.color(&cx.theme().colors),
        cx,
    )
}
