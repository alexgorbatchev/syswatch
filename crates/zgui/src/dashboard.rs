use syswatch_core::format;
use syswatch_core::panels::{Core, CoresPanel, CpuPanel, DiskPanel, MemPanel, NetPanel, RowUse};
use syswatch_core::process_tree::RowKey;
use syswatch_core::series::{curve_slope, Series};
use zgui::canvas::{Brush, ShapeBuilder};
use zgui::elements::kurbo::{BezPath, Rect, RoundedRect, Shape};
use zgui::prelude::*;

use crate::{Model, Page};

pub fn dashboard(model: Model) -> impl IntoView {
    view! {
        if move || model.page.get() == Page::Overview {
            column(class = "cards") {
                {card(model, Page::Cpu)}
                {card(model, Page::Memory)}
                {card(model, Page::Network)}
                {card(model, Page::Disk)}
            }
        }
    }
}

pub fn subsystem(model: Model, page: Page) -> impl IntoView {
    let readings = Memo::new(move |_| {
        model.monitor.with(|monitor| {
            monitor
                .shown()
                .map(|(snap, history)| subsystem_readings(page, snap, history))
                .unwrap_or_default()
        })
    });
    view! {
        column(class = "subsystem") {
            {card(model, page)}
            if move || matches!(page, Page::Memory | Page::Disk) { {capacity_panel(model,page)} }
            if move || page != Page::Disk {
                column(class="subsystem-readings") {
                    text(class="section-title") {{match page {Page::Cpu=>"Vitals",Page::Memory=>"Pressure",_=>"Traffic"}}}
                    row(class="readouts") {
                        for item in move || readings.get(), key = |item: &(String, String)| item.clone() {
                            column(class="reading") { text(class="muted") {{item.0}} text {{item.1}} }
                        }
                    }
                }
            }
            if move || page == Page::Cpu { column(class="subsystem-readings") {text(class="section-title") {"Cores"} {cores(model)}} }
        }
    }
}

fn subsystem_readings(
    page: Page,
    snap: &syswatch_core::collect::Snapshot,
    history: &syswatch_core::history::History,
) -> Vec<(String, String)> {
    match page {
        Page::Cpu => {
            let panel = CpuPanel::new(snap, history, 0);
            let mut items = vec![
                ("Peak".into(), format!("{:.0}%", panel.graph.peak)),
                ("Average".into(), format!("{:.0}%", panel.graph.average)),
                ("Load 1 min".into(), format!("{:.2}", panel.load[0])),
                ("Load 5 min".into(), format!("{:.2}", panel.load[1])),
                ("Load 15 min".into(), format!("{:.2}", panel.load[2])),
            ];
            if let Some(temp) = panel.vitals.temperature {
                items.push(("Temperature".into(), format!("{:.0}°C", temp.celsius)));
            }
            if let Some(pressure) = panel.vitals.cpu_pressure {
                items.push(("Pressure".into(), format!("{pressure:.1}%")));
            }
            if let Some(rpm) = panel.vitals.fan_rpm {
                items.push(("Fan".into(), format!("{rpm} rpm")));
            }
            items
        }
        Page::Memory => {
            let panel = MemPanel::new(snap, history, 0);
            let mut items = Vec::new();
            if let Some(p) = panel.pressure {
                for (key, pct) in [
                    ("CPU pressure", p.cpu_some),
                    ("Memory pressure", p.mem_some),
                    ("I/O pressure", p.io_some),
                ] {
                    items.push((key.into(), format!("{pct:.1}%")));
                }
            }
            items
        }
        Page::Network => {
            let panel = NetPanel::new(snap, history, 0);
            let items = vec![
                ("Peak download".into(), format::rate(panel.down.peak)),
                ("Peak upload".into(), format::rate(panel.up.peak)),
                ("Average download".into(), format::rate(panel.down.average)),
                ("Average upload".into(), format::rate(panel.up.average)),
                ("Busiest link".into(), panel.interface),
                ("Links up".into(), panel.interfaces_up.to_string()),
            ];
            items
        }
        _ => Vec::new(),
    }
}

fn capacity_panel(model: Model, page: Page) -> impl IntoView {
    let meters = Memo::new(move |_| {
        model.monitor.with(|monitor| {
            let Some((snap, history)) = monitor.shown() else {
                return Vec::new();
            };
            if page == Page::Memory {
                MemPanel::new(snap, history, 0)
                    .meters
                    .into_iter()
                    .map(|m| (m.label, format::bytes(m.bytes), m.share))
                    .collect()
            } else {
                DiskPanel::new(snap, history, 0)
                    .volumes
                    .into_iter()
                    .map(|v| {
                        (
                            v.mount,
                            format!("{} of {}", format::bytes(v.used), format::bytes(v.total)),
                            v.usage / 100.0,
                        )
                    })
                    .collect()
            }
        })
    });
    view! {column(class="subsystem-readings",class:memory=page==Page::Memory) {
        text(class="section-title") {{if page==Page::Memory {"Composition"} else {"Volumes"}}}
        for index in move || meters.with(|m| 0..m.len()), key=|i: &usize| *i {
            row(class="chart-caption") {text {{move || meters.with(|m|m.get(index).map(|v|v.0.clone()).unwrap_or_default())}} spacer()
                text {{move || meters.with(|m|m.get(index).map(|v|v.1.clone()).unwrap_or_default())}}}
            {meter(move || meters.with(|m|m.get(index).map(|v|v.2).unwrap_or_default()))}
        }
    }}
}

pub(super) fn meter(share: impl Fn() -> f32 + 'static) -> impl IntoView {
    zgui::elements::canvas()
        .class("capacity-meter")
        .draw(move |cx| {
            let bar = Rect::new(
                0.0,
                0.0,
                f64::from(cx.size.width.0 * share().clamp(0.0, 1.0)),
                f64::from(cx.size.height.0),
            );
            cx.scene.push(
                ShapeBuilder::new(bar.to_path(0.1))
                    .fill(Brush::Inherited { alpha: 1.0 })
                    .build(),
            );
        })
        .into_view()
}

fn cores(model: Model) -> impl IntoView {
    let cores = Memo::new(move |_| {
        model.monitor.with(|monitor| {
            monitor
                .shown()
                .map(|(snap, history)| CoresPanel::new(snap, history, 60).cores)
                .unwrap_or_default()
        })
    });
    view! {
        column(class = "readings cores-grid") {
            for index in move || 0..cores.with(Vec::len), key = |index: &usize| *index {
                {core_reading(model, cores, index)}
            }
        }
    }
}

fn core_reading(model: Model, cores: Memo<Vec<Core>>, index: usize) -> impl IntoView {
    let usage = move || cores.with(|cores| cores.get(index).map_or(0.0, |core| core.usage));
    let chart = zgui::elements::canvas()
        .class("core-chart")
        .draw(move |cx| {
            let width = f64::from(cx.size.width.0);
            let height = f64::from(cx.size.height.0);
            cores.with(|cores| {
                if let Some(core) = cores.get(index) {
                    trace(
                        cx,
                        &core.graph,
                        model.chart_style.get().bar().map(|_| 1),
                        width,
                        height,
                        None,
                        false,
                    );
                }
            });
        });
    view! {
        column(class = "reading core", class:warning = move || (80.0..95.0).contains(&usage()),
            class:critical = move || usage() >= 95.0) {
            row(class = "card-head") {
                text {{format!("Core {index}")}}
                spacer()
                text {{move || format!("{:.0}%", usage())}}
            }
            {chart.into_view()}
        }
    }
}

pub fn process_history(
    model: Model,
    key: RowKey,
    used: Vec<syswatch_core::procs::Used>,
) -> impl View {
    let usage = Memo::new(move |_| {
        model.monitor.with(|monitor| {
            let (snapshot, history) = monitor.shown()?;
            Some(RowUse::new(history, &key, snapshot.mem.total_bytes))
        })
    });
    let value = |label| {
        used.iter()
            .find(|item| item.label == label)
            .map(|item| item.value.clone())
            .unwrap_or_default()
    };
    view! {
        row(class = "process-history") {
            {process_chart(model, usage, "CPU", value("CPU"), "cpu-history", |usage| &usage.cpu)}
            {process_chart(model, usage, "Memory", value("Memory"), "memory-history", |usage| &usage.memory)}
        }
    }
    .into_view()
}

#[derive(Clone, Copy)]
pub enum Metric {
    Cpu,
    Memory,
    Network,
    Disk,
}

pub fn row_chart(model: Model, key: RowKey, metric: Metric) -> impl IntoView {
    let class = match metric {
        Metric::Cpu => "cpu-spark",
        Metric::Memory => "memory-spark",
        Metric::Network => "network-spark",
        Metric::Disk => "disk-spark",
    };
    zgui::elements::canvas()
        .class("row-spark")
        .class(class)
        .draw(move |cx| {
            model.monitor.with(|monitor| {
                let Some((snap, history)) = monitor.shown() else {
                    return;
                };
                let (first, second) = match metric {
                    Metric::Cpu => (RowUse::cpu(history, &key), None),
                    Metric::Memory => (RowUse::memory(history, &key, snap.mem.total_bytes), None),
                    Metric::Network => {
                        let (a, b) = RowUse::network(history, &key);
                        (a, Some(b))
                    }
                    Metric::Disk => {
                        let (a, b) = RowUse::disk(history, &key);
                        (a, Some(b))
                    }
                };
                let width = f64::from(cx.size.width.0);
                let height = f64::from(cx.size.height.0) / if second.is_some() { 2.0 } else { 1.0 };
                let bars = model.chart_style.get().bar().map(|_| 1);
                trace(cx, &first, bars, width, height, None, false);
                if let Some(second) = second {
                    trace(cx, &second, bars, width, height, None, true);
                }
            });
        })
        .into_view()
}

fn process_chart(
    model: Model,
    usage: Memo<Option<RowUse>>,
    label: &'static str,
    value: String,
    class: &'static str,
    series: fn(&RowUse) -> &Series,
) -> impl IntoView {
    let chart = zgui::elements::canvas()
        .class("process-chart")
        .draw(move |cx| {
            let width = f64::from(cx.size.width.0);
            let height = f64::from(cx.size.height.0);
            usage.with(|usage| {
                if let Some(usage) = usage {
                    trace(
                        cx,
                        series(usage),
                        model.chart_style.get().bar().map(|_| 1),
                        width,
                        height,
                        None,
                        false,
                    );
                }
            });
        });
    view! {
        column(class = "history-metric", class = class) {
            row(class="fact") {text(class = "muted") {{label}} spacer() text {{value}}}
            {chart.into_view()}
        }
    }
}

#[derive(Default, PartialEq)]
struct Reading {
    caption: String,
    facts: Vec<String>,
    shares: Vec<f32>,
    current: String,
    span: String,
    primary: Series,
    secondary: Option<Series>,
}

fn core_bars(model: Model) -> impl IntoView {
    zgui::elements::canvas()
        .class("core-bars")
        .draw(move |cx| {
            model.monitor.with(|monitor| {
                let Some((snap, _)) = monitor.shown() else {
                    return;
                };
                let cores = &snap.cpu.per_core;
                let pitch = f64::from(cx.size.width.0) / cores.len().max(1) as f64;
                let height = f64::from(cx.size.height.0);
                for (index, usage) in cores.iter().enumerate() {
                    let left = index as f64 * pitch;
                    let top = height * (1.0 - f64::from(usage.clamp(0.0, 100.0)) / 100.0);
                    let (r, g, b) = if *usage >= 95.0 {
                        (0.91, 0.43, 0.43)
                    } else if *usage >= 80.0 {
                        (0.91, 0.70, 0.36)
                    } else {
                        (0.49, 0.64, 0.83)
                    };
                    let rect = Rect::new(left, top, left + pitch * 0.85, height);
                    cx.scene.push(
                        ShapeBuilder::new(rect.to_path(0.1))
                            .fill(Brush::Solid(zgui_color::Color::srgb(r, g, b, 1.0)))
                            .build(),
                    );
                }
            });
        })
        .into_view()
}

fn card(model: Model, page: Page) -> impl IntoView {
    let reading = Memo::new(move |_| {
        model.monitor.with(|monitor| {
            let Some((snap, history)) = monitor.shown() else {
                return Reading::default();
            };
            const DETAIL: usize = 180;
            match page {
                Page::Cpu => {
                    let panel = CpuPanel::new(snap, history, DETAIL);
                    Reading {
                        caption: panel.subtitle,
                        shares: vec![],
                        current: format!("{:.1}%", panel.usage),
                        facts: vec![
                            format!("Load {:.2}   Peak {:.0}%", panel.load[0], panel.graph.peak),
                            format!(
                                "Power {}   Temp {}   Pressure {}",
                                panel
                                    .vitals
                                    .power_w
                                    .map_or_else(|| "N/A".into(), |w| format!("{w:.1} W")),
                                panel.vitals.temperature.map_or_else(
                                    || "N/A".into(),
                                    |t| format!("{:.0}°C", t.celsius)
                                ),
                                panel
                                    .vitals
                                    .cpu_pressure
                                    .map_or_else(|| "N/A".into(), |pct| format!("{pct:.1}%"))
                            ),
                        ],
                        span: format::span(panel.span),
                        primary: panel.graph,
                        secondary: None,
                    }
                }
                Page::Memory => {
                    let panel = MemPanel::new(snap, history, DETAIL);
                    Reading {
                        caption: format!("{} total", format::bytes(panel.total)),
                        shares: vec![panel.meters[0].share],
                        current: format::bytes(panel.meters[0].bytes),
                        span: format::span(panel.span),
                        facts: vec![
                            format!(
                                "Used {:.0}%   Average {}",
                                panel.meters[0].share * 100.0,
                                format::bytes(panel.resident.average as u64)
                            ),
                            format!(
                                "Free {}   Swap {}",
                                format::bytes(panel.meters[1].bytes),
                                format::bytes(panel.meters[2].bytes)
                            ),
                        ],
                        primary: panel.resident,
                        secondary: None,
                    }
                }
                Page::Network => {
                    let panel = NetPanel::new(snap, history, DETAIL);
                    Reading {
                        caption: panel.interface,
                        shares: vec![],
                        current: format!(
                            "↓ {}   ↑ {}",
                            format::rate(panel.down.current),
                            format::rate(panel.up.current)
                        ),
                        span: format::span(panel.span),
                        facts: vec![
                            format!(
                                "Peak ↓ {}   ↑ {}",
                                format::rate(panel.down.peak),
                                format::rate(panel.up.peak)
                            ),
                            format!("Links up {}", panel.interfaces_up),
                        ],
                        primary: panel.down,
                        secondary: Some(panel.up),
                    }
                }
                Page::Disk => {
                    let panel = DiskPanel::new(snap, history, DETAIL);
                    Reading {
                        caption: panel.device,
                        shares: panel
                            .volumes
                            .iter()
                            .take(2)
                            .map(|v| v.usage / 100.0)
                            .collect(),
                        current: format!(
                            "R {}   W {}",
                            format::rate(panel.read.current),
                            format::rate(panel.write.current)
                        ),
                        span: format::span(panel.span),
                        facts: panel
                            .volumes
                            .iter()
                            .take(2)
                            .map(|v| {
                                format!(
                                    "{}   {} of {}",
                                    v.mount,
                                    format::bytes(v.used),
                                    format::bytes(v.total)
                                )
                            })
                            .collect(),
                        primary: panel.read,
                        secondary: Some(panel.write),
                    }
                }
                _ => Reading::default(),
            }
        })
    });
    let chart = zgui::elements::canvas().class("chart").draw(move |cx| {
        let width = f64::from(cx.size.width.0);
        let height = f64::from(cx.size.height.0);
        reading.with(|reading| {
            let bar_width = model.chart_style.get().bar();
            let half = if reading.secondary.is_some() {
                height / 2.0
            } else {
                height
            };
            let rgb = match page {
                Page::Cpu => (0.49, 0.64, 0.83),
                Page::Memory => (0.68, 0.60, 0.85),
                Page::Network => (0.29, 0.71, 0.66),
                _ => (0.49, 0.71, 0.49),
            };
            trace(
                cx,
                &reading.primary,
                bar_width,
                width,
                half,
                Some(rgb),
                false,
            );
            if let Some(series) = &reading.secondary {
                trace(
                    cx,
                    series,
                    bar_width,
                    width,
                    half,
                    Some((0.89, 0.63, 0.34)),
                    true,
                );
            }
        });
    });
    view! {
        column(class = page.card_class()) {
            row(class = "card-head") {
                control(class = "card-title", tabindex = Focus::Sequential, on:click = move |_| model.page.set(page)) {{page.title()}}
                spacer()
                text(class = "muted ellipsis") {{move || reading.with(|item| item.caption.clone())}}
                if move || page == Page::Disk && model.page.get()==Page::Disk {
                    control(class="button",tabindex=Focus::Sequential,on:click=move |_|model.page.set(Page::Analysis)) {"Analyze space"}
                }
            }
            text(class = "value") {{move || reading.with(|item| item.current.clone())}}
            row(class = "chart-caption muted") {
                if move || matches!(page, Page::Network | Page::Disk) {
                    text(class = "legend-first") {{if page == Page::Network { "Download" } else { "Read" }}}
                    text(class = "legend-second") {{if page == Page::Network { "Upload" } else { "Write" }}}
                }
                spacer()
                text {{move || reading.with(|item| match page {
                    Page::Cpu => format!("{:.0}%",item.primary.ceiling),
                    Page::Memory => format::bytes(item.primary.ceiling as u64),
                    _ => format!("{} each way", format::rate(item.primary.ceiling))
                })}}
            }
            {chart.into_view()}
            row(class = "chart-caption muted") {
                text {{move || reading.with(|item| format!("{} ago", item.span))}}
                spacer()
                text {"now"}
            }
            if move || page == Page::Cpu && model.page.get()==Page::Overview { {core_bars(model)} }
            for index in move || reading.with(|item| 0..if model.page.get()==Page::Overview {item.facts.len()} else {0}), key = |i: &usize| *i {
                text(class = "chart-caption") {{move || reading.with(|item| item.facts.get(index).cloned().unwrap_or_default())}}
                if move || reading.with(|r| index < r.shares.len()) {
                    {meter(move || reading.with(|r|r.shares.get(index).copied().unwrap_or_default()))}
                }
            }

        }
    }
}

pub(super) fn trace(
    cx: &mut DrawCx,
    series: &Series,
    bar_width: Option<u32>,
    width: f64,
    extent: f64,
    gradient: Option<(f32, f32, f32)>,
    inverted: bool,
) {
    if series.ceiling <= 0.0 || width <= 0.0 {
        return;
    }
    let height = extent;
    let baseline = extent;
    let y = |value: f64| {
        let offset = (value / series.ceiling).clamp(0.0, 1.0) * height;
        if inverted {
            baseline + offset
        } else {
            baseline - offset
        }
    };
    let brush = |alpha| {
        if inverted {
            Brush::Solid(zgui_color::Color::srgb(0.89, 0.63, 0.34, alpha))
        } else {
            Brush::Inherited { alpha }
        }
    };
    if let Some(bar_width) = bar_width {
        let bars = if bar_width == 1 {
            series.compact_bars(width as f32, cx.scale)
        } else {
            series.bars((f64::from(bar_width + 1) / width) as f32)
        };
        if let Some(bars) = bars {
            let scale = f64::from(cx.scale);
            let snap = |value: f64| (value * scale).round() / scale;
            let bar_width = snap(f64::from(bar_width)).max(1.0 / scale);
            let pitch = snap(f64::from(bars.spacing) * width).max(bar_width);
            let edge = (width * scale).floor() / scale;
            for bar in bars.bars {
                let right = edge - f64::from(bar.age) * pitch;
                let value = if bar.age == 0 { bars.latest } else { bar.peak };
                let tip = y(value);
                let rect = Rect::new(
                    right - bar_width,
                    tip.min(baseline),
                    right,
                    tip.max(baseline),
                );
                let radius = 1.0_f64.min(bar_width / 2.0).min(rect.height());
                let radii = if inverted {
                    (0.0, 0.0, radius, radius)
                } else {
                    (radius, radius, 0.0, 0.0)
                };
                cx.scene.push(
                    ShapeBuilder::new(RoundedRect::from_rect(rect, radii).to_path(0.1))
                        .fill(brush(0.95))
                        .build(),
                );
                if bar.age == 0 && bars.latest < bar.peak {
                    let cap = y(bar.peak);
                    let cap = Rect::new(rect.x0, cap - 0.5, right, cap + 0.5);
                    cx.scene
                        .push(ShapeBuilder::new(cap.to_path(0.1)).fill(brush(0.5)).build());
                }
            }
        }
        return;
    }
    let points: Vec<_> = series
        .places
        .iter()
        .zip(&series.values)
        .map(|(&place, &value)| (f64::from(place) * width, y(value)))
        .collect();
    let Some(&first) = points.first() else { return };
    let slope = |index: usize| {
        let between = |a: usize, b: usize| {
            let (x, y) = points[a];
            let (next_x, next_y) = points[b];
            (next_x > x).then(|| (next_y - y) / (next_x - x))
        };
        curve_slope(
            index
                .checked_sub(1)
                .and_then(|before| between(before, index)),
            (index + 1 < points.len())
                .then(|| index + 1)
                .and_then(|after| between(index, after)),
        )
    };
    let mut line = BezPath::new();
    line.move_to(first);
    for (index, pair) in points.windows(2).enumerate() {
        let [(x, y), (next_x, next_y)] = pair else {
            continue;
        };
        let step = (next_x - x) / 3.0;
        line.curve_to(
            (x + step, y + step * slope(index)),
            (next_x - step, next_y - step * slope(index + 1)),
            (*next_x, *next_y),
        );
    }
    if let Some(&(last_x, _)) = points.last().filter(|_| points.len() > 1) {
        let body = area_under(&line, first.0, last_x, baseline);
        let fill = gradient.map_or_else(
            || brush(0.20),
            |(r, g, b)| Brush::Linear {
                start: (0.0, baseline).into(),
                end: (
                    0.0,
                    if inverted {
                        baseline + height
                    } else {
                        baseline - height
                    },
                )
                    .into(),
                stops: vec![
                    (0.0, zgui_color::Color::srgb(r, g, b, 0.02)),
                    (1.0, zgui_color::Color::srgb(r, g, b, 0.48)),
                ],
                repeating: false,
            },
        );
        cx.scene.push(ShapeBuilder::new(body).fill(fill).build());
    }
    cx.scene
        .push(ShapeBuilder::new(line).stroke(brush(0.95), 1.5).build());
}

fn area_under(line: &BezPath, first_x: f64, last_x: f64, baseline: f64) -> BezPath {
    let mut body = line.clone();
    body.line_to((last_x, baseline));
    body.line_to((first_x, baseline));
    body.close_path();
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_bodies_close_to_their_own_baseline() {
        for tip in [10.0, 30.0] {
            let mut line = BezPath::new();
            line.move_to((3.0, tip));
            line.line_to((7.0, tip));
            let body = area_under(&line, 3.0, 7.0, 20.0);
            assert_eq!(body.area().abs(), 40.0);
            assert_eq!(body.bounding_box().width(), 4.0);
            assert_eq!(line.elements().len(), 2);
        }
    }
}
