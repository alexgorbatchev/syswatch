use syswatch_core::format;
use syswatch_core::panels::{CoresPanel, CpuPanel, DiskPanel, MemPanel, NetPanel, RowUse};
use syswatch_core::process_tree::RowKey;
use syswatch_core::series::{curve_slope, Series};
use syswatch_core::tone::Tone;
use zgui::canvas::{Brush, ShapeBuilder};
use zgui::elements::kurbo::{BezPath, Circle, Rect, RoundedRect, Shape};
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
            if move || page != Page::Disk && !readings.with(Vec::is_empty) {
                column(class="subsystem-readings") {
                    row {text(class="section-title") {{match page {Page::Cpu=>"Vitals",Page::Memory=>"Pressure",_=>"Traffic"}}} spacer() if move ||page==Page::Memory {text(class="muted") {"time some tasks waited, over 10 s"}}}
                    row(class="readouts") {
                        for item in move || readings.get(), key = |item: &(String, String, Tone)| item.clone() {
                            column(class="reading") { text(class="muted") {{item.0}} text(class=crate::processes::tone(item.2)) {{item.1}} }
                        }
                    }
                }
            }
            if move || page == Page::Cpu { {cores(model)} }
        }
    }
}

fn subsystem_readings(
    page: Page,
    snap: &syswatch_core::collect::Snapshot,
    history: &syswatch_core::history::History,
) -> Vec<(String, String, Tone)> {
    match page {
        Page::Cpu => {
            let panel = CpuPanel::new(snap, history, 0);
            let items = vec![
                ("Peak".into(), format!("{:.1}%", panel.graph.peak)),
                ("Average".into(), format!("{:.1}%", panel.graph.average)),
                ("Load 1 min".into(), format!("{:.2}", panel.load[0])),
                ("Load 5 min".into(), format!("{:.2}", panel.load[1])),
                ("Load 15 min".into(), format!("{:.2}", panel.load[2])),
            ];
            let mut items: Vec<_> = items
                .into_iter()
                .map(|(k, v)| (k, v, Tone::Primary))
                .collect();
            if let Some(temp) = panel.vitals.temperature {
                items.push((
                    "Temperature".into(),
                    format!("{:.0}°C", temp.celsius),
                    if temp.hot {
                        Tone::Critical
                    } else {
                        Tone::Primary
                    },
                ));
            }
            if let Some(rpm) = panel.vitals.fan_rpm {
                items.push(("Fan".into(), format!("{rpm} rpm"), Tone::Primary));
            }
            if let Some(watts) = panel.vitals.power_w {
                items.push(("Power".into(), format!("{watts:.1} W"), Tone::Primary));
            }
            if let Some(pct) = panel.vitals.cpu_pressure {
                items.push(("Pressure".into(), format!("{pct:.1}%"), Tone::pressure(pct)));
            }
            if let Some(limit) = panel.vitals.throttle {
                use syswatch_core::panels::Throttle;
                let (value, tone) = match limit {
                    Throttle::None => ("None".into(), Tone::Primary),
                    Throttle::Capped(p) => (format!("Clocks capped at {p}%"), Tone::Critical),
                };
                items.push(("Throttling".into(), value, tone));
            }
            items
        }
        Page::Memory => {
            let panel = MemPanel::new(snap, history, 0);
            let mut items = Vec::new();
            if let Some(p) = panel.pressure {
                for (key, pct) in [
                    ("CPU", p.cpu_some),
                    ("Memory", p.mem_some),
                    ("I/O", p.io_some),
                ] {
                    items.push((key.into(), format!("{pct:.1}%"), Tone::pressure(pct)));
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
                .into_iter()
                .map(|(k, v)| (k, v, Tone::Primary))
                .collect()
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
                    .map(|m| {
                        (
                            match m.label.as_str() {
                                "used" => "Used".into(),
                                "free" => "Free".into(),
                                "swap" => "Swap".into(),
                                _ => m.label,
                            },
                            format!("{} · {:.0}%", format::bytes(m.bytes), m.share * 100.),
                            m.share,
                        )
                    })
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
        row {text(class="section-title") {{if page==Page::Memory {"Composition"} else {"Volumes"}}} spacer() if move ||page==Page::Disk {text(class="muted") {{move ||meters.with(Vec::len).to_string()}}}}
        column(class:volume-grid=page==Page::Disk) {
        for index in move || meters.with(|m| 0..m.len()), key=|i: &usize| *i {
            column(class="capacity-entry",class:free=page==Page::Memory && index==1) {row(class="chart-caption") {text {{move || meters.with(|m|m.get(index).map(|v|v.0.clone()).unwrap_or_default())}} spacer()
                text {{move || meters.with(|m|m.get(index).map(|v|v.1.clone()).unwrap_or_default())}}}
            {meter(move || meters.with(|m|m.get(index).map(|v|v.2).unwrap_or_default()), if page==Page::Disk {0.85} else if index==1 {f32::INFINITY} else {0.8})}}
        }
        }
    }}
}

pub(super) fn meter(share: impl Fn() -> f32 + 'static, warning: f32) -> impl IntoView {
    zgui::elements::canvas()
        .class("capacity-meter")
        .draw(move |cx| {
            let fraction = share().clamp(0., 1.);
            let bar = Rect::new(
                0.0,
                0.0,
                f64::from(cx.size.width.0 * fraction),
                f64::from(cx.size.height.0),
            );
            cx.scene.push(
                ShapeBuilder::new(bar.to_path(0.1))
                    .fill(if fraction >= warning {
                        let (r, g, b) = if fraction >= 0.95 {
                            (0.90, 0.46, 0.45)
                        } else {
                            (0.90, 0.68, 0.35)
                        };
                        Brush::Solid(zgui_color::Color::srgb(r, g, b, 1.))
                    } else {
                        Brush::Inherited { alpha: 1. }
                    })
                    .build(),
            );
        })
        .into_view()
}

fn rgb(hex: u32) -> (f32, f32, f32) {
    (
        ((hex >> 16) & 255) as f32 / 255.,
        ((hex >> 8) & 255) as f32 / 255.,
        (hex & 255) as f32 / 255.,
    )
}

fn cores(model: Model) -> impl IntoView {
    let panel = Memo::new(move |_| {
        model.monitor.with(|monitor| {
            let (snap, history) = monitor.shown()?;
            Some(CoresPanel::new(snap, history, 60))
        })
    });
    view! {column(class="subsystem-readings") {
        row {text(class="section-title") {"Cores"} spacer() text(class="muted") {{move ||panel.with(|p|format!("last {}",format::span(p.as_ref().and_then(|p|p.span)) ))}}}
        column(class = "readings cores-grid") {
            for index in move || 0..panel.with(|p|p.as_ref().map_or(0,|p|p.cores.len())), key = |index: &usize| *index {
                {core_reading(model, panel, index)}
            }
        }
    }}
}

fn core_reading(model: Model, cores: Memo<Option<CoresPanel>>, index: usize) -> impl IntoView {
    let chart = zgui::elements::canvas()
        .class("core-chart")
        .draw(move |cx| {
            let height = f64::from(cx.size.height.0);
            cores.with(|cores| {
                if let Some(core) = cores.as_ref().and_then(|p| p.cores.get(index)) {
                    trace(
                        cx,
                        &core.graph,
                        model.chart_style.get().bar().map(|_| 1),
                        None,
                        height,
                        Some(rgb(match (core.usage, model.light()) {
                            (v, true) if v >= 95. => 0xba3e38,
                            (v, false) if v >= 95. => 0xe5756e,
                            (v, true) if v >= 80. => 0xa25f12,
                            (v, false) if v >= 80. => 0xe8b45e,
                            (_, true) => 0x5182c1,
                            (_, false) => 0x79a7e2,
                        })),
                        false,
                    );
                }
            });
        });
    view! {
        column(class = "reading core") {
            row(class = "card-head") {
                text {{format!("Core {index}")}}
                spacer()
                text(class="core-value") {{move || cores.with(|p|p.as_ref().and_then(|p|p.cores.get(index)).map(|core|format!("{:.0}%",core.usage)).unwrap_or_default())}}
            }
            {chart.into_view()}
        }
    }
}

pub fn process_history(
    source: Option<(Model, RowKey)>,
    used: Vec<syswatch_core::procs::Used>,
) -> impl View {
    let Some((model, key)) = source else {
        let readings = used
            .into_iter()
            .map(|metric| {
                view! {
                    column(class="history-metric") {
                        row(class="fact") {
                            text(class="muted") {{metric.label}}
                            spacer()
                            text {{metric.value}}
                        }
                    }
                }
            })
            .collect::<Vec<_>>();
        return view! {row(class="process-history") {{readings}}}.into_view();
    };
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

                let height = f64::from(cx.size.height.0) / if second.is_some() { 2.0 } else { 1.0 };
                let bars = model.chart_style.get().bar().map(|_| 1);
                trace(cx, &first, bars, None, height, None, false);
                if let Some(second) = second {
                    centerline(cx, height);
                    trace(cx, &second, bars, None, height, None, true);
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
            let height = f64::from(cx.size.height.0);
            usage.with(|usage| {
                if let Some(usage) = usage {
                    trace(
                        cx,
                        series(usage),
                        model.chart_style.get().bar().map(|_| 1),
                        None,
                        height,
                        Some(if label == "CPU" {
                            (0.49, 0.64, 0.83)
                        } else {
                            (0.68, 0.60, 0.85)
                        }),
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
    note: String,
    axis_label: String,
    facts: Vec<(String, String)>,
    pressure: Option<f32>,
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
            let detail = if model.chart_style.get().bar().is_some() {
                600
            } else if model.page.get() == Page::Overview {
                100
            } else {
                300
            };
            match page {
                Page::Cpu => {
                    let panel = CpuPanel::new(snap, history, detail);
                    Reading {
                        caption: panel.subtitle,
                        note: if model.page.get() == Page::Overview {
                            format!("load {:.2}", panel.load[0])
                        } else {
                            "in use".into()
                        },
                        axis_label: if model.page.get() == Page::Overview {
                            format!("peak {:.0}%", panel.graph.peak)
                        } else {
                            String::new()
                        },
                        shares: vec![],
                        current: format!("{:.1}%", panel.usage),
                        facts: vec![
                            (
                                "Power".into(),
                                panel
                                    .vitals
                                    .power_w
                                    .map_or_else(|| "N/A".into(), |w| format!("{w:.0} W")),
                            ),
                            (
                                "Temp".into(),
                                panel.vitals.temperature.map_or_else(
                                    || "N/A".into(),
                                    |t| format!("{:.0}°C", t.celsius),
                                ),
                            ),
                            (
                                "Pressure".into(),
                                panel
                                    .vitals
                                    .cpu_pressure
                                    .map_or_else(|| "N/A".into(), |p| format!("{p:.1}%")),
                            ),
                        ],
                        pressure: panel.vitals.cpu_pressure,
                        span: format::span(panel.span),
                        primary: panel.graph,
                        secondary: None,
                    }
                }
                Page::Memory => {
                    let panel = MemPanel::new(snap, history, detail);
                    Reading {
                        caption: String::new(),
                        pressure: None,
                        note: format!(
                            "of {}{}",
                            format::bytes(panel.total),
                            if model.page.get() == Page::Memory {
                                " used"
                            } else {
                                ""
                            }
                        ),
                        axis_label: format!(
                            "average {}",
                            format::bytes(panel.resident.average as u64)
                        ),
                        shares: vec![panel.meters[0].share],
                        current: format::bytes(panel.meters[0].bytes),
                        span: format::span(panel.span),
                        facts: vec![
                            (
                                "Used".into(),
                                format!("{:.0}%", panel.meters[0].share * 100.0),
                            ),
                            (
                                format!(
                                    "Free {}   Swap {}",
                                    format::bytes(panel.meters[1].bytes),
                                    format::bytes(panel.meters[2].bytes)
                                ),
                                String::new(),
                            ),
                        ],
                        primary: panel.resident,
                        secondary: None,
                    }
                }
                Page::Network => {
                    let panel = NetPanel::new(snap, history, detail);
                    Reading {
                        caption: panel.interface,
                        pressure: None,
                        note: String::new(),
                        axis_label: String::new(),
                        shares: vec![],
                        current: format!(
                            "↓ {}   ↑ {}",
                            format::rate(panel.down.current),
                            format::rate(panel.up.current)
                        ),
                        span: format::span(panel.span),
                        facts: vec![
                            ("Peak download".into(), format::rate(panel.down.peak)),
                            ("Peak upload".into(), format::rate(panel.up.peak)),
                            ("Links up".into(), panel.interfaces_up.to_string()),
                        ],
                        primary: panel.down,
                        secondary: Some(panel.up),
                    }
                }
                Page::Disk => {
                    let panel = DiskPanel::new(snap, history, detail);
                    Reading {
                        caption: panel.device,
                        pressure: None,
                        note: String::new(),
                        axis_label: if model.page.get() == Page::Disk {
                            format!(
                                "peak {} read, {} write",
                                format::rate(panel.read.peak),
                                format::rate(panel.write.peak)
                            )
                        } else {
                            String::new()
                        },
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
                                (
                                    v.mount.clone(),
                                    format!(
                                        "{} of {}",
                                        format::bytes(v.used),
                                        format::bytes(v.total)
                                    ),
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
    let chart_node = NodeRef::new();
    let fraction = move |x: f32| {
        let bounds = chart_node.bounds()?;
        (bounds.size.width.0 > 0.).then(|| {
            ((x * chart_node.scale() - bounds.origin.x.0) / bounds.size.width.0).clamp(0., 1.)
        })
    };
    let chart = zgui::elements::canvas()
        .class("chart")
        .node_ref(chart_node)
        .on(events::PointerMove, move |e| {
            model.chart_pointer.set(fraction(e.position.x.0))
        })
        .on(events::PointerLeave, move |_| model.chart_pointer.set(None))
        .on(events::Click, move |e| {
            e.stop_propagation();
            if let Some(place) = fraction(e.position.x.0) {
                model.monitor.update(|m| {
                    if let Some(t) = m.shown().and_then(|(_, h)| h.moment(place)) {
                        m.look(t);
                    }
                });
            }
        })
        .draw(move |cx| {
            let width = f64::from(cx.size.width.0);
            let height = f64::from(cx.size.height.0);
            reading.with(|reading| {
                let bar_width = model.chart_style.get().bar();
                let half = if reading.secondary.is_some() {
                    height / 2.0
                } else {
                    height
                };
                let light = model.light();
                let (primary, secondary) = match page {
                    Page::Cpu => (if light { 0x5182c1 } else { 0x79a7e2 }, 0),
                    Page::Memory => (if light { 0x8572bb } else { 0xa998dd }, 0),
                    Page::Network => {
                        if light {
                            (0x009589, 0xaa732b)
                        } else {
                            (0x4eb9ad, 0xcd995c)
                        }
                    }
                    _ => {
                        if light {
                            (0x539156, 0xb66946)
                        } else {
                            (0x7cb57d, 0xd9906f)
                        }
                    }
                };
                let pointer = model.chart_pointer.get();
                if reading.secondary.is_none() {
                    centerline(cx, half * 0.5);
                }
                if let Some(place) = pointer {
                    let x = width * f64::from(place);
                    let guide = Rect::new(x - 0.5, 0., x + 0.5, height);
                    cx.scene.push(
                        ShapeBuilder::new(guide.to_path(0.1))
                            .fill(Brush::Inherited { alpha: 0.65 })
                            .build(),
                    );
                }
                trace(
                    cx,
                    &reading.primary,
                    bar_width,
                    pointer,
                    half,
                    Some(rgb(primary)),
                    false,
                );
                if let Some(series) = &reading.secondary {
                    centerline(cx, half);
                    trace(
                        cx,
                        series,
                        bar_width,
                        pointer,
                        half,
                        Some(rgb(secondary)),
                        true,
                    );
                }
            });
        });
    view! {
        column(class = page.card_class(), on:click=move |_|if model.page.get_untracked()==Page::Overview {model.page.set(page)}) {
            row(class = "card-head") {
                row(class="card-glyph") {{crate::toolbar::icon(page)}}
                control(class = "card-title", tabindex = Focus::Sequential, on:click = move |_| model.page.set(page)) {{page.title()}}
                spacer()
                text(class = "muted ellipsis") {{move || reading.with(|item| item.caption.clone())}}
                if move || page == Page::Disk && model.page.get()==Page::Disk {
                    control(class="button",tabindex=Focus::Sequential,on:click=move |_|model.page.set(Page::Analysis)) {"Analyze space"}
                }
            }
            if move || matches!(page,Page::Disk|Page::Network) {
                row(class="duplex") {
                    for second in move || [false,true], key=|s:&bool|*s {
                        column {text(class=if second {"legend-second"}else{"legend-first"}) {{match (page,second){(Page::Disk,false)=>"▪ Read",(Page::Disk,true)=>"▪ Write",(_,true)=>"▪ Upload",_=>"▪ Download"}}}
                            text(class="value") {{move || reading.with(|r|format::rate(if second {r.secondary.as_ref().map_or(0.,|s|s.current)}else{r.primary.current}))}}
                        }
                    }
                }
            } else {
                row(class="headline") {text(class="value") {{move ||reading.with(|r|r.current.clone())}} text(class="muted") {{move ||reading.with(|r|r.note.clone())}}}
            }
            column(class="chart-frame") {
            row(class="chart-caption muted") {
                text {{move ||reading.with(|r|r.axis_label.clone())}}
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
                text {{move || model.chart_pointer.get().and_then(|p|model.monitor.with(|m|m.shown()?.1.moment(p))).map(format::clock).unwrap_or_else(||"now".into())}}
            }
            }
            if move || model.page.get()==Page::Overview {
                column(class="card-foot") {
                    if move || page == Page::Cpu {
                        row(class="core-summary"){text(class="muted"){"Cores"} {core_bars(model)}}
                        row(class="cpu-vitals") {
                            for index in move || 0..3usize, key=|i:&usize|*i {
                                row(class="chart-caption") {
                                    text(class="muted") {{move ||reading.with(|r|r.facts.get(index).map(|f|f.0.clone()).unwrap_or_default())}}
                                    text(class:critical=move ||index==2 && reading.with(|r|r.pressure.map(Tone::pressure)==Some(Tone::Critical))) {{move ||reading.with(|r|r.facts.get(index).map(|f|f.1.clone()).unwrap_or_default())}}
                                }
                            }
                        }
                    } else {
                        for index in move || reading.with(|item| 0..item.facts.len()), key = |i: &usize| *i {
                            column(class="foot-entry") {
                                row(class="chart-caption") {text(class="muted") {{move || reading.with(|item| item.facts.get(index).map(|f|f.0.clone()).unwrap_or_default())}}
                                    spacer() text {{move ||reading.with(|item|item.facts.get(index).map(|f|f.1.clone()).unwrap_or_default())}}
                                }
                                if move || reading.with(|r| index < r.shares.len()) {
                                    {meter(move || reading.with(|r|r.shares.get(index).copied().unwrap_or_default()),if page==Page::Disk {0.85} else {0.8})}
                                }
                            }
                        }
                    }
                }
            }

        }
    }
}

fn centerline(cx: &mut DrawCx, y: f64) {
    let rect = Rect::new(0., y - 0.5, f64::from(cx.size.width.0), y + 0.5);
    cx.scene.push(
        ShapeBuilder::new(rect.to_path(0.1))
            .fill(Brush::Inherited { alpha: 0.28 })
            .build(),
    );
}

pub(super) fn trace(
    cx: &mut DrawCx,
    series: &Series,
    bar_width: Option<u32>,
    pointer: Option<f32>,
    extent: f64,
    gradient: Option<(f32, f32, f32)>,
    inverted: bool,
) {
    let width = f64::from(cx.size.width.0);
    if width <= 0.0 || extent <= 0.0 {
        return;
    }
    let split = if bar_width.is_some() && extent < f64::from(cx.size.height.0) {
        if extent < 20. {
            1.
        } else {
            2.
        }
    } else {
        0.
    };
    let height = extent - split;
    let baseline = if inverted {
        extent + split
    } else {
        extent - split
    };
    let y = |value: f64| {
        let offset = if series.ceiling > 0. {
            (value / series.ceiling).clamp(0.0, 1.0) * height
        } else {
            0.
        };
        if inverted {
            baseline + offset
        } else {
            baseline - offset
        }
    };
    let brush = |alpha| {
        if let Some((r, g, b)) = gradient.or_else(|| inverted.then_some((0.89, 0.63, 0.34))) {
            Brush::Solid(zgui_color::Color::srgb(r, g, b, alpha))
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
            let pitch = snap(f64::from(bars.spacing) * width).max(bar_width + 1.0 / scale);
            let edge = (width * scale).floor() / scale;
            let pointer_x = pointer.map(|place| f64::from(place) * width);
            for bar in bars.bars {
                let right = edge - f64::from(bar.age) * pitch;
                if right < bar_width
                    || (bar.age as f32) > (1.0_f32.next_up() / bars.spacing).floor()
                {
                    continue;
                }
                let tip_at = |value| {
                    let tall = snap((y(value) - baseline).abs())
                        .max(1.0 / scale)
                        .min(height);
                    if inverted {
                        baseline + tall
                    } else {
                        baseline - tall
                    }
                };
                let value = if bar.age == 0 { bars.latest } else { bar.peak };
                let tip = tip_at(value);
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
                        .fill(brush(if bar.age == 0 { 0.9 } else { 0.6 }))
                        .build(),
                );
                if let Some(x) = pointer_x.filter(|&x| rect.x0 <= x && x < right) {
                    chart_dot(cx, x, tip, 1.5, brush(1.));
                }
                if bar.age == 0 && bars.latest < bar.peak {
                    let peak = tip_at(bar.peak);
                    let held = Rect::new(rect.x0, peak.min(tip), right, peak.max(tip));
                    cx.scene.push(
                        ShapeBuilder::new(held.to_path(0.1))
                            .fill(brush(0.22))
                            .build(),
                    );
                    let end = if inverted {
                        (peak - 2.).max(baseline)
                    } else {
                        (peak + 2.).min(baseline)
                    };
                    let cap = Rect::new(rect.x0, peak.min(end), right, peak.max(end));
                    cx.scene
                        .push(ShapeBuilder::new(cap.to_path(0.1)).fill(brush(1.)).build());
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
                end: (0.0, y(series.peak)).into(),
                stops: vec![
                    (0.0, zgui_color::Color::srgb(r, g, b, 0.04)),
                    (1.0, zgui_color::Color::srgb(r, g, b, 0.32)),
                ],
                repeating: false,
            },
        );
        cx.scene.push(ShapeBuilder::new(body).fill(fill).build());
    }
    cx.scene
        .push(ShapeBuilder::new(line).stroke(brush(0.95), 1.5).build());
    if let Some((place, value)) = pointer.and_then(|place| Some((place, series.at(place)?))) {
        chart_dot(cx, f64::from(place) * width, y(value), 2.5, brush(1.));
    }
}

fn chart_dot(cx: &mut DrawCx, x: f64, y: f64, radius: f64, brush: Brush) {
    cx.scene.push(
        ShapeBuilder::new(Circle::new((x, y), radius).to_path(0.1))
            .fill(brush)
            .build(),
    );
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
    fn pressure_cards_share_warning_tones_and_cpu_vital_order() {
        let mut snapshot = crate::demo::at(20);
        snapshot.pressure.as_mut().unwrap().cpu_some = 11.1;
        let history = syswatch_core::history::History::default();
        let cpu = subsystem_readings(Page::Cpu, &snapshot, &history);
        let memory = subsystem_readings(Page::Memory, &snapshot, &history);
        let pressure = cpu.iter().position(|r| r.0 == "Pressure").unwrap();
        let fan = cpu.iter().position(|r| r.0 == "Fan").unwrap();
        assert!(fan < pressure);
        assert_eq!(cpu[pressure].2, Tone::Critical);
        assert_eq!(memory[0], ("CPU".into(), "11.1%".into(), Tone::Critical));
    }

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
