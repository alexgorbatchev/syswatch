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
    view! {
        column(class = "subsystem") {
            {card(model, page)}
            if move || page == Page::Cpu {
                {cores(model)}
            } else {
            {move || model.monitor.with(|monitor| {
                let items = monitor.shown().map(|(snap, history)| match page {
                    Page::Memory => MemPanel::new(snap, history, 0).meters.into_iter()
                        .map(|meter| format!("{}   {}", meter.label, format::bytes(meter.bytes))).collect(),
                    Page::Disk => DiskPanel::new(snap, history, 0).volumes.into_iter()
                        .map(|volume| format!("{}   {} / {}   {:.0}%", volume.mount, format::bytes(volume.used),
                            format::bytes(volume.total), volume.usage)).collect(),
                    Page::Network => snap.net.iter().map(|nic| format!("{}   {}",
                        nic.name, if nic.is_up { "Up" } else { "Down" })).collect(),
                    _ => Vec::new(),
                }).unwrap_or_default();
                view! {
                    column(class = "readings") {
                        for item in move || items.clone(), key = |item: &String| item.clone() {
                            label(class = "reading") {{item}}
                        }
                    }
                }
            })}
            }
        }
    }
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
        column(class = "readings") {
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
                        height,
                        false,
                    );
                }
            });
        });
    view! {
        column(class = "reading core", class:warning = move || (80.0..95.0).contains(&usage()),
            class:critical = move || usage() >= 95.0) {
            row(class = "card-head") {
                text {{format!("Thread {index:02}")}}
                spacer()
                text {{move || format!("{:.0}%", usage())}}
            }
            {chart.into_view()}
        }
    }
}

pub fn process_history(model: Model, key: RowKey) -> impl View {
    let usage = Memo::new(move |_| {
        model.monitor.with(|monitor| {
            let (snapshot, history) = monitor.shown()?;
            Some(RowUse::new(history, &key, snapshot.mem.total_bytes))
        })
    });
    view! {
        row(class = "process-history") {
            {process_chart(model, usage, "CPU history", "cpu-history", |usage| &usage.cpu)}
            {process_chart(model, usage, "Memory history", "memory-history", |usage| &usage.memory)}
        }
    }
    .into_view()
}

fn process_chart(
    model: Model,
    usage: Memo<Option<RowUse>>,
    label: &'static str,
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
                        height,
                        false,
                    );
                }
            });
        });
    view! {
        column(class = "history-metric", class = class) {
            text(class = "muted") {{label}}
            {chart.into_view()}
        }
    }
}

#[derive(Default, PartialEq)]
struct Reading {
    caption: String,
    current: String,
    span: String,
    primary: Series,
    secondary: Option<Series>,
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
                        current: format!("{:.0}%", panel.usage),
                        span: format::span(panel.span),
                        primary: panel.graph,
                        secondary: None,
                    }
                }
                Page::Memory => {
                    let panel = MemPanel::new(snap, history, DETAIL);
                    Reading {
                        caption: format!("{} total", format::bytes(panel.total)),
                        current: format::bytes(panel.meters[0].bytes),
                        span: format::span(panel.span),
                        primary: panel.resident,
                        secondary: None,
                    }
                }
                Page::Network => {
                    let panel = NetPanel::new(snap, history, DETAIL);
                    Reading {
                        caption: panel.interface,
                        current: format!(
                            "↓ {}   ↑ {}",
                            format::rate(panel.down.current),
                            format::rate(panel.up.current)
                        ),
                        span: format::span(panel.span),
                        primary: panel.down,
                        secondary: Some(panel.up),
                    }
                }
                Page::Disk => {
                    let panel = DiskPanel::new(snap, history, DETAIL);
                    Reading {
                        caption: panel.device,
                        current: format!(
                            "R {}   W {}",
                            format::rate(panel.read.current),
                            format::rate(panel.write.current)
                        ),
                        span: format::span(panel.span),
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
            trace(cx, &reading.primary, bar_width, width, half, half, false);
            if let Some(series) = &reading.secondary {
                trace(cx, series, bar_width, width, half, half, true);
            }
        });
    });
    view! {
        column(class = page.card_class()) {
            row(class = "card-head") {
                control(class = "card-title", tabindex = Focus::Sequential, on:click = move |_| model.page.set(page)) {{page.title()}}
                spacer()
                text(class = "value") {{move || reading.with(|item| item.current.clone())}}
            }
            text(class = "muted ellipsis") {{move || reading.with(|item| item.caption.clone())}}
            {chart.into_view()}
            row(class = "chart-caption muted") {
                text {{move || reading.with(|item| item.span.clone())}}
                spacer()
                text {{match page { Page::Network => "↓ Download · ↑ Upload", Page::Disk => "Read · Write", _ => "" }}}
            }
        }
    }
}

fn trace(
    cx: &mut DrawCx,
    series: &Series,
    bar_width: Option<u32>,
    width: f64,
    height: f64,
    baseline: f64,
    inverted: bool,
) {
    if series.ceiling <= 0.0 || width <= 0.0 {
        return;
    }
    let y = |value: f64| {
        let offset = (value / series.ceiling).clamp(0.0, 1.0) * height;
        if inverted {
            baseline + offset
        } else {
            baseline - offset
        }
    };
    let alpha = if inverted { 0.55 } else { 0.95 };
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
                        .fill(Brush::Inherited { alpha })
                        .build(),
                );
                if bar.age == 0 && bars.latest < bar.peak {
                    let cap = y(bar.peak);
                    let cap = Rect::new(rect.x0, cap - 0.5, right, cap + 0.5);
                    cx.scene.push(
                        ShapeBuilder::new(cap.to_path(0.1))
                            .fill(Brush::Inherited { alpha: 0.5 })
                            .build(),
                    );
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
    cx.scene.push(
        ShapeBuilder::new(line)
            .stroke(Brush::Inherited { alpha }, 1.5)
            .build(),
    );
}
