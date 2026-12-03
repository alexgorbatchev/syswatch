//! One subsystem in full.

use ely_core::theme::ActiveTheme as _;
use gpui::{div, prelude::*, px, App, Div, Hsla, IntoElement, Pixels};
use syswatch_core::format;
use syswatch_core::panels::{
    Core, CoresPanel, CpuPanel, DiskPanel, MemPanel, MeterKind, NetPanel, Throttle,
};
use syswatch_core::tone::Tone;

use super::cards::capacity;
use super::cursor::Cursor;
use super::readings::{
    core_color, degrees, duplex, each_way, framed, level, percent, rate, Frame, FULL_MEMORY,
};
use crate::command::View;
use crate::components::{chart, headline, meter, quiet, stat, Panel, Trace};
use crate::layout::{core_columns, volume_columns, GAP, PAGE_CHART};
use crate::theme::{tone, Hue};

const CORE_CHART: Pixels = px(28.);

/// A page at least as tall as its space. The dashboard scrolls a taller one.
fn page() -> Div {
    div().flex().flex_col().min_h_full().p(GAP).gap(GAP)
}

/// The page's main panel, which takes the height the others leave.
fn main(view: View, hue: Hsla) -> Panel {
    Panel::new(view.title())
        .icon(view.icon(), hue)
        .flex_1()
        .min_h(PAGE_CHART)
}

/// Readings side by side, wrapping where they do not fit.
fn readings(children: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .gap_x_6()
        .gap_y_3()
        .children(children)
}

fn grid<E: IntoElement>(columns: usize, items: impl IntoIterator<Item = E>) -> Div {
    div()
        .grid()
        .grid_cols(columns as u16)
        .gap_x(GAP)
        .gap_y_2()
        .children(items)
}

pub(super) fn cpu(
    data: &CpuPanel,
    cores: &CoresPanel,
    cursor: &Cursor,
    width: Pixels,
    cx: &App,
) -> impl IntoElement {
    let colors = &cx.theme().colors;
    let hue = Hue::Cpu.color(colors);
    let core_note = format!("last {}", format::span(cores.span));
    page()
        .child(
            main(View::Cpu, hue)
                .note(data.subtitle.clone())
                .child(headline(percent(data.usage), "in use", colors.fg, cx))
                .child(framed(
                    vec![Trace::up(data.graph.clone(), hue)],
                    Frame {
                        name: "cpu-chart",
                        label: String::new(),
                        ceiling: "100%".into(),
                        span: data.span,
                        value: |value| percent(value as f32),
                        tight: false,
                    },
                    cursor,
                    cx,
                )),
        )
        .child(
            Panel::new("Vitals")
                .flex_none()
                .child(readings(vitals(data, cx))),
        )
        .child(Panel::new("Cores").flex_none().note(core_note).child(grid(
            core_columns(width),
            cores.cores.iter().map(|data| core(data, cx)),
        )))
}

fn vitals(data: &CpuPanel, cx: &App) -> Vec<Div> {
    let colors = &cx.theme().colors;
    let vitals = &data.vitals;
    let plain = |label: &'static str, value: String| stat(label, value, colors.fg, cx);
    let mut readings = vec![
        plain("Peak", percent(data.graph.peak as f32)),
        plain("Average", percent(data.graph.average as f32)),
        plain("Load 1 min", format!("{:.2}", data.load[0])),
        plain("Load 5 min", format!("{:.2}", data.load[1])),
        plain("Load 15 min", format!("{:.2}", data.load[2])),
    ];
    readings.extend(vitals.temperature.map(|temperature| {
        let on = if temperature.hot {
            Tone::Critical
        } else {
            Tone::Primary
        };
        stat(
            "Temperature",
            degrees(temperature.celsius),
            tone(on, colors),
            cx,
        )
    }));
    readings.extend(vitals.fan_rpm.map(|rpm| plain("Fan", format!("{rpm} rpm"))));
    readings.extend(
        vitals
            .power_w
            .map(|watts| plain("Power", format!("{watts:.1} W"))),
    );
    readings.extend(vitals.cpu_pressure.map(|pct| {
        stat(
            "Pressure",
            percent(pct),
            tone(Tone::pressure(pct), colors),
            cx,
        )
    }));
    readings.extend(vitals.throttle.map(|throttle| match throttle {
        Throttle::None => plain("Throttling", "None".into()),
        Throttle::Capped(limit) => stat(
            "Throttling",
            format!("Clocks capped at {limit}%"),
            colors.danger,
            cx,
        ),
    }));
    readings
}

fn core(data: &Core, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let color = core_color(data.usage, colors);
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .justify_between()
                .child(quiet(format!("Core {}", data.index), cx))
                .child(quiet(format!("{:.0}%", data.usage), cx).text_color(colors.fg)),
        )
        .child(
            div()
                .h(CORE_CHART)
                .child(chart([Trace::up(data.graph.clone(), color).lines()], None)),
        )
        .child(div().h(px(1.)).bg(colors.border))
}

pub(super) fn memory(data: &MemPanel, cursor: &Cursor, cx: &App) -> impl IntoElement {
    let colors = &cx.theme().colors;
    let hue = Hue::Memory.color(colors);
    let used = data.meters[0].bytes;
    let mut panel = main(View::Memory, hue);
    if let Some((label, on)) = data.level.map(level) {
        panel = panel.trailing(quiet(label, cx).text_color(tone(on, colors)));
    }
    page()
        .child(
            panel
                .child(headline(
                    format::bytes(used),
                    format!("of {} used", format::bytes(data.total)),
                    colors.fg,
                    cx,
                ))
                .child(framed(
                    vec![Trace::up(data.resident.clone(), hue)],
                    Frame {
                        name: "memory-chart",
                        label: format!("average {}", format::bytes(data.resident.average as u64)),
                        ceiling: format::bytes(data.total),
                        span: data.span,
                        value: |value| format::bytes(value as u64),
                        tight: false,
                    },
                    cursor,
                    cx,
                )),
        )
        .child(
            Panel::new("Composition")
                .flex_none()
                .children(data.meters.iter().map(|data| {
                    // Plenty of free memory is no alarm.
                    let (limits, color) = match data.kind {
                        MeterKind::Load => (Some(FULL_MEMORY), hue),
                        MeterKind::Headroom => (None, colors.fg_subtle),
                    };
                    let detail =
                        format!("{} · {:.0}%", format::bytes(data.bytes), data.share * 100.);
                    meter(title(&data.label), detail, data.share, limits, color, cx)
                })),
        )
        .children(data.pressure.as_ref().map(|pressure| {
            let reading = |label: &'static str, pct: f32| {
                stat(label, percent(pct), tone(Tone::pressure(pct), colors), cx)
            };
            Panel::new("Pressure")
                .flex_none()
                .note("time some tasks waited, over 10 s")
                .child(readings([
                    reading("CPU", pressure.cpu_some),
                    reading("Memory", pressure.mem_some),
                    reading("I/O", pressure.io_some),
                ]))
        }))
}

/// A label as a title.
fn title(label: &str) -> String {
    let mut letters = label.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

pub(super) fn network(data: &NetPanel, cursor: &Cursor, cx: &App) -> impl IntoElement {
    let colors = &cx.theme().colors;
    let (down, up) = (Hue::Down.color(colors), Hue::Up.color(colors));
    page()
        .child(
            main(View::Network, down)
                .note(data.interface.clone())
                .child(duplex(
                    [("Download", &data.down, down), ("Upload", &data.up, up)],
                    cx,
                ))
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
                        tight: false,
                    },
                    cursor,
                    cx,
                )),
        )
        .child(Panel::new("Traffic").flex_none().child(readings([
            stat("Peak download", rate(data.down.peak), colors.fg, cx),
            stat("Peak upload", rate(data.up.peak), colors.fg, cx),
            stat("Average download", rate(data.down.average), colors.fg, cx),
            stat("Average upload", rate(data.up.average), colors.fg, cx),
            stat("Busiest link", data.interface.clone(), colors.fg, cx),
            stat("Links up", data.interfaces_up.to_string(), colors.fg, cx),
        ])))
}

pub(super) fn disk(
    data: &DiskPanel,
    cursor: &Cursor,
    width: Pixels,
    analyze: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    let colors = &cx.theme().colors;
    let (read, write) = (Hue::Read.color(colors), Hue::Write.color(colors));
    page()
        .child(
            main(View::Disk, read)
                .note(data.device.clone())
                .trailing(analyze)
                .child(duplex(
                    [("Read", &data.read, read), ("Write", &data.write, write)],
                    cx,
                ))
                .child(framed(
                    vec![
                        Trace::up(data.read.clone(), read),
                        Trace::down(data.write.clone(), write),
                    ],
                    Frame {
                        name: "disk-chart",
                        label: format!(
                            "peak {} read, {} write",
                            rate(data.read.peak),
                            rate(data.write.peak)
                        ),
                        ceiling: each_way(data.read.ceiling),
                        span: data.span,
                        value: rate,
                        tight: false,
                    },
                    cursor,
                    cx,
                )),
        )
        .child(
            Panel::new("Volumes")
                .flex_none()
                .note(data.volumes.len().to_string())
                .child(grid(
                    volume_columns(width),
                    data.volumes.iter().map(|volume| capacity(volume, cx)),
                )),
        )
}

#[cfg(test)]
mod tests {
    use super::title;

    #[test]
    fn labels_become_titles() {
        assert_eq!(title("used"), "Used");
        assert_eq!(title(""), "");
    }
}
