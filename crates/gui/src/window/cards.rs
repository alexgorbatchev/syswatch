//! The overview's cards.

use ely_core::{primitives::Tooltip, theme::ActiveTheme as _};
use gpui::{div, prelude::*, px, AnyElement, App, Div, Hsla, Pixels};
use syswatch_core::format;
use syswatch_core::panels::{
    CoresPanel, CpuPanel, DiskPanel, MemPanel, NetPanel, Throttle, Volume,
};
use syswatch_core::tone::Tone;

use super::cursor::Cursor;
use super::dashboard::OnShow;
use super::readings::{
    core_color, degrees, duplex, each_way, framed, level, percent, rate, Frame, FULL_MEMORY,
    FULL_VOLUME,
};
use crate::command::View;
use crate::components::{bars, headline, meter, pair, quiet, Panel, Trace};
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

fn cpu_tip(reading: Div, id: &'static str, message: &'static str) -> impl IntoElement {
    reading.id(id).tooltip(Tooltip::rich(move |_, cx| {
        div()
            .debug_selector(move || format!("{id}-tip"))
            .font_family(cx.theme().font_family.clone())
            .child(message)
            .into_any_element()
    }))
}

/// Both parts of an unavailable reading share its tooltip.
fn cpu_vital(
    id: &'static str,
    label: &'static str,
    reading: Option<(String, Hsla)>,
    why_missing: &'static str,
    cx: &App,
) -> AnyElement {
    let missing = reading.is_none();
    let (value, color) = reading.unwrap_or_else(|| ("N/A".into(), cx.theme().colors.fg_subtle));
    let metric = pair(label, value, color, cx).debug_selector(move || id.into());
    if missing {
        cpu_tip(metric, id, why_missing).into_any_element()
    } else {
        metric.into_any_element()
    }
}

pub(super) fn cpu(
    data: &CpuPanel,
    cores: &CoresPanel,
    cursor: &Cursor,
    on_show: OnShow,
    cx: &App,
) -> Panel {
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
        (degrees(temperature.celsius), tone(on, colors))
    });
    let power = vitals
        .power_w
        .map(|watts| (format!("{watts:.0} W"), colors.fg));
    let pressure = vitals
        .cpu_pressure
        .map(|pct| (percent(pct), tone(Tone::pressure(pct), colors)));
    let throttle = vitals.throttle.and_then(|throttle| match throttle {
        Throttle::None => None,
        Throttle::Capped(limit) => Some(
            pair("Throttled to", format!("{limit}%"), colors.danger, cx)
                .debug_selector(|| "overview-cpu-throttle".into()),
        ),
    });
    card(View::Cpu, hue, on_show)
        .note(data.subtitle.clone())
        .child(head(
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(
                    headline(
                        cpu_tip(
                            div().child(format!("{:.1}%", data.usage)),
                            "overview-cpu-percent",
                            "CPU time spent busy across all threads since the last sample.",
                        ),
                        cpu_tip(
                            div().child(format!("load {:.2}", data.load[0])),
                            "overview-cpu-load",
                            "1-minute average of ready or running tasks. Linux also counts uninterruptible waits.",
                        ),
                        colors.fg,
                        cx,
                    )
                    .debug_selector(|| "overview-cpu-usage".into())
                    .max_w_full()
                    .overflow_hidden(),
                )
                .children(throttle),
        ))
        .child(framed(
            vec![Trace::up(data.graph.clone(), hue)],
            Frame {
                name: "cpu-chart",
                label: format!("peak {:.0}%", data.graph.peak),
                ceiling: "100%".into(),
                span: data.span,
                value: |value| percent(value as f32),
                tight: true,
            },
            cursor,
            cx,
        ))
        .child(
            foot()
                .gap_1()
                .child(
                    div()
                        .debug_selector(|| "overview-cpu-cores".into())
                        .flex()
                        .flex_1()
                        .items_end()
                        .gap_2()
                        .max_h(px(36.))
                        .child(quiet("Cores", cx))
                        .child(div().flex_1().h_full().child(bars(readings, colors.sunken))),
                )
                .child(
                    line()
                        .flex_wrap()
                        .justify_between()
                        .gap_0()
                        .gap_x_2()
                        .child(cpu_vital(
                            "overview-cpu-power",
                            "Power",
                            power,
                            "No system wattage was reported. SysWatch reads macOS power counters or Linux battery data.",
                            cx,
                        ))
                        .child(cpu_vital(
                            "overview-cpu-temp",
                            "Temp",
                            temperature,
                            "Temperature requires a readable Linux thermal sensor.",
                            cx,
                        ))
                        .child(cpu_vital(
                            "overview-cpu-pressure",
                            "Pressure",
                            pressure,
                            "CPU pressure requires Linux PSI (Pressure Stall Information).",
                            cx,
                        )),
                ),
        )
}

pub(super) fn memory(data: &MemPanel, cursor: &Cursor, on_show: OnShow, cx: &App) -> Panel {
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
            vec![Trace::up(data.resident.clone(), hue)],
            Frame {
                name: "memory-chart",
                label: format!("average {}", format::bytes(data.resident.average as u64)),
                ceiling: format::bytes(data.total),
                span: data.span,
                value: |value| format::bytes(value as u64),
                tight: true,
            },
            cursor,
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

pub(super) fn network(data: &NetPanel, cursor: &Cursor, on_show: OnShow, cx: &App) -> Panel {
    let colors = &cx.theme().colors;
    let (down, up) = (Hue::Down.color(colors), Hue::Up.color(colors));
    card(View::Network, down, on_show)
        .note(data.interface.clone())
        .child(head(duplex(
            [("Download", &data.down, down), ("Upload", &data.up, up)],
            cx,
        )))
        .child(framed(
            vec![
                Trace::up(data.down.clone(), down),
                Trace::down(data.up.clone(), up),
            ],
            Frame {
                name: "network-chart",
                label: String::new(),
                ceiling: each_way(data.down.ceiling),
                span: data.span,
                value: rate,
                tight: true,
            },
            cursor,
            cx,
        ))
        .child(
            foot()
                .child(entry("Peak download", rate(data.down.peak), cx))
                .child(entry("Peak upload", rate(data.up.peak), cx))
                .child(entry("Links up", data.interfaces_up.to_string(), cx)),
        )
}

pub(super) fn disk(data: &DiskPanel, cursor: &Cursor, on_show: OnShow, cx: &App) -> Panel {
    let colors = &cx.theme().colors;
    let (read, write) = (Hue::Read.color(colors), Hue::Write.color(colors));
    card(View::Disk, read, on_show)
        .note(data.device.clone())
        .child(head(duplex(
            [("Read", &data.read, read), ("Write", &data.write, write)],
            cx,
        )))
        .child(framed(
            vec![
                Trace::up(data.read.clone(), read),
                Trace::down(data.write.clone(), write),
            ],
            Frame {
                name: "disk-chart",
                label: String::new(),
                ceiling: each_way(data.read.ceiling),
                span: data.span,
                value: rate,
                tight: true,
            },
            cursor,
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
