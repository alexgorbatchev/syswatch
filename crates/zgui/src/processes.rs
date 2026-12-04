use std::sync::Arc;

use syswatch_core::finder;
use syswatch_core::format;
use syswatch_core::order::Sort;
use syswatch_core::process_tree::RowKey;
use syswatch_core::procs::ProcessRow;
use syswatch_core::tone::Tone;
use zgui::prelude::*;
use zgui_ui::prelude::InputProps;

use crate::dashboard::{row_chart, Metric};
use crate::state::{Monitor, Rows};
use crate::{Model, Page};

type TableSignal = Memo<Option<Arc<Rows>>>;

pub fn processes(model: Model) -> impl IntoView {
    let name_heading = NodeRef::new();
    let name_size = name_heading.observe_content_size();
    let scale = use_window().scale();
    let name_room = Memo::new(move |_| {
        // Maple Mono advances just under eight CSS pixels at the list's font size.
        ((name_size.get().width.0 / scale.get() - 44.0) / 8.0).max(8.0) as usize
    });
    let table = Memo::new(move |_| {
        model.monitor.track();
        let query = model.query.get();
        model
            .monitor
            .try_update_untracked(|monitor| monitor.table(&query).map(Arc::new))
            .flatten()
    });
    let keys = Memo::new(move |_| {
        table.with(|rows| {
            rows.as_ref()
                .map(|rows| {
                    rows.table
                        .rows
                        .iter()
                        .map(|row| row.key.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let clipboard = StoredValue::new_local(use_clipboard());

    view! {
        column(class = "processes") {
            row(class = "toolbar", on:key_down = move |event| {
                if event.key == Key::Named(NamedKey::Enter) && !model.query.get_untracked().trim().is_empty() {
                    let key = table.with_untracked(|rows| {
                        let table = &rows.as_ref()?.table;
                        Some(table.rows.get(table.selected?)?.key.clone())
                    });
                    if let Some(key) = key {
                        event.prevent_default();
                        model.monitor.update(|monitor| monitor.reveal(key));
                        model.query.set(String::new());
                    }
                }
            }) {
                text(class = "title") {"Processes"}
                text(class = "muted") {{move || table.with(|rows| rows.as_ref().map(|rows|
                        if rows.table.of.is_some() { format!("{} matches", rows.table.rows.len()) }
                        else { format!("{} groups · {} processes", rows.table.groups, rows.table.pids) }).unwrap_or_default())}}
                spacer()
                Input(value = model.query, label = "Find processes", placeholder = "Find process or PID")
                control(class = "button", tabindex = Focus::Sequential,
                    on:click = move |_| {
                        model.hide_system.update(|hidden| *hidden = !*hidden);
                        model.monitor.update(|monitor| monitor.hide_system(model.hide_system.get_untracked()));
                    }) {{move || if model.hide_system.get() { "Show system" } else { "Hide system" }}}
                control(class = "button", tabindex = Focus::Sequential,
                    on:click = move |_| model.details.update(|shown| *shown = !*shown)) {"Details"}
            }
            row(class = "work-area") {
                column(class = "process-panel") {
                    column(class = "tree-scroll") {
                        row(class = "headings") {
                            control(class = "name", node_ref = name_heading, tabindex = Focus::Sequential,
                                on:click = move |_| model.monitor.update(|monitor| monitor.sort(Sort::Tiers))) {"Name"}
                            text(class = "metric count") {"# procs"}
                            {heading(model, "Age", "metric", Sort::Age)}
                            {heading(model, "CPU", "metric", Sort::Cpu)}
                            {heading(model, "Memory", "metric", Sort::Memory)}
                            {heading(model, "Network", "metric wide", Sort::Network)}
                            {heading(model, "Disk", "metric wide", Sort::Disk)}
                            if move || !model.query.get().trim().is_empty() {
                                spacer(class = "disclosure")
                            }
                        }
                        for key in move || keys.get(), key = |key: &RowKey| key.clone() {
                            {process_row(model, table, name_room, key)}
                        }
                    }
                }
                if move || model.details.get() {
                    column(class = "details-panel") {
                        {move || table.with(|rows| rows.as_ref().map(|rows| {
                            let details = &rows.table.details;
                            let title = details.title.clone();
                            let kind = details.kind.name();
                            let facts = details.facts.clone();
                            let used = details.used.clone();
                            let key = details.key.clone();
                            let tree = details.tree.clone();
                            let has_tree = !tree.is_empty();
                            let clipboard = clipboard.get_value();
                            view! {
                                column(class = "details-content") {
                                    if move || !model.synthetic && !model.monitor.with(Monitor::is_historical) {
                                        control(class = "button critical", tabindex = Focus::Sequential,
                                            on:click = move |_| {
                                                let targets = table.with_untracked(|rows| rows.as_ref()
                                                    .and_then(|rows| rows.table.subject.as_ref())
                                                    .map(|subject| subject.targets.clone()).unwrap_or_default());
                                                model.terminate(targets);
                                            }) {"Terminate selected"}
                                    }
                                    text(class = "muted") {{move || model.signal_status.get()}}
                                    label(class = "title ellipsis") {{title}}
                                    text(class = "muted") {{kind}}
                                    for item in move || used.clone(), key = |item: &syswatch_core::procs::Used| item.label {
                                        row(class = "fact") {
                                            text(class = "muted") {{item.label}}
                                            spacer()
                                            text {{item.value}}
                                        }
                                    }
                                    {key.map(|key| crate::dashboard::process_history(model, key))}
                                    if move || has_tree {
                                        row(class = "detail-head muted") {
                                            text(class = "detail-name") {"Inside"}
                                            text(class = "detail-age") {"Age"}
                                            text(class = "detail-cpu") {"CPU"}
                                            text(class = "detail-memory") {"Memory"}
                                        }
                                    }
                                    for row in move || tree.clone(), key = |row: &ProcessRow| row.key.clone() {
                                        {details_row(model, row)}
                                    }
                                    for fact in move || facts.clone(), key = |fact: &syswatch_core::procs::Fact| fact.label {
                                        {copyable_fact(fact, clipboard.clone())}
                                    }
                                }
                            }
                        }))}
                    }
                }
            }
        }
    }
}

fn heading(model: Model, title: &'static str, class: &'static str, sort: Sort) -> impl IntoView {
    view! {
        control(class = class, tabindex = Focus::Sequential,
            on:click = move |_| model.monitor.update(|monitor| monitor.sort(sort))) {{title}}
    }
}

fn process_row(
    model: Model,
    table: TableSignal,
    name_room: Memo<usize>,
    key: RowKey,
) -> impl IntoView {
    let charts = [Metric::Cpu, Metric::Memory, Metric::Network, Metric::Disk]
        .map(|metric| row_chart(model, key.clone(), metric));
    let [cpu_chart, memory_chart, network_chart, disk_chart] = charts;
    let select = key.clone();
    let expand = key.clone();
    let reveal = key.clone();
    let row = Memo::new(move |_| {
        table.with(|rows| {
            let rows = rows.as_ref()?;
            let &index = rows.indices.get(&key)?;
            Some((
                rows.table.rows[index].clone(),
                rows.table.chosen.contains(&index),
            ))
        })
    });
    view! {
        if move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.section.is_some())) {
            row(class = "section section-grid") { text {{move || row.with(|value| value.as_ref()
                .and_then(|(row, _)| row.section.as_ref()).map(|section| section.title.clone()).unwrap_or_default())}}
                spacer(class = "count")
                spacer(class = "section-divider")
                spacer(class = "section-divider")
                spacer(class = "section-divider")
                spacer(class = "section-divider wide")
                spacer(class = "section-divider wide")
                if move || !model.query.get().trim().is_empty() { spacer(class = "disclosure") }
            }
        }
        row(class = "process-row",
            class:selected = move || row.with(|value| value.as_ref().is_some_and(|(_, chosen)| *chosen)),
            on:click = move |event| {
                let searching = !model.query.get_untracked().trim().is_empty();
                let shift = event.modifiers.contains(Modifiers::SHIFT);
                let toggle = event.modifiers.contains(Modifiers::CONTROL) || event.modifiers.contains(Modifiers::META);
                model.monitor.update(|monitor| monitor.choose(select.clone(), searching, shift && !searching, toggle));
            }
        ) {
            row(class = "name", style:padding-left = move || row.with(|value| value.as_ref()
                    .map(|(row, _)| format!("{}px", 8 + row.depth * 15)))) {
                if move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.expandable)) {
                    control(class = "disclosure", tabindex = Focus::Sequential, a11y:label = "Expand or collapse",
                        on:click = {
                            let expand = expand.clone();
                            move |event| {
                                event.stop_propagation();
                                model.monitor.update(|monitor| monitor.expand(expand.clone()));
                            }
                        }) {
                        {move || row.with(|value| if value.as_ref().is_some_and(|(row, _)| row.expanded) { "▾" } else { "▸" })}
                    }
                } else {
                    spacer(class = "disclosure")
                }
                text(class = "icon") {{move || row.with(|value| value.as_ref().map(|(row, _)| row.icon).unwrap_or(' ').to_string())}}
                row(class = "row-label") {
                    {move || row.with(|value| value.as_ref().map(|(row, _)| {
                        let (label, marks) = finder::fitted(&row.label, &row.marks, name_room.get());
                        let spans = finder::marked(&label, &marks);
                        AnyView::new(view! {
                            for item in move || spans.iter().cloned().enumerate().collect::<Vec<_>>(),
                                key = |item: &(usize, (syswatch_core::procs::Span, bool))| item.0 {
                                {label_span(item.1)}
                            }
                        })
                    }))}
                }
            }
            text(class = "metric count") {{move || row.with(|value| value.as_ref().map(|(row, _)| row.count.to_string()).unwrap_or_default())}}
            text(class = "metric") {{move || row.with(|value| value.as_ref().and_then(|(row, _)| row.age)
                .map(format::short_age).unwrap_or_default())}}
            row(class = "metric charted") {
            text(
                class:critical = move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.cpu.tone == Tone::Critical)),
                class:warning = move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.cpu.tone == Tone::Warn))) {
                {move || row.with(|value| value.as_ref().map(|(row, _)| row.cpu.text.to_string()).unwrap_or_default())}
            }
            {cpu_chart} }
            row(class = "metric charted") {
            text(class:muted = move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.memory.tone == Tone::Muted))) {
                {move || row.with(|value| value.as_ref().map(|(row, _)| row.memory.text.to_string()).unwrap_or_default())}
            }
            {memory_chart} }
            row(class = "metric charted wide") { text {{move || row.with(|value| value.as_ref().map(|(row, _)| row.network.text.to_string()).unwrap_or_default())}}
            {network_chart} }
            row(class = "metric charted wide") { text {{move || row.with(|value| value.as_ref().map(|(row, _)| row.disk.text.to_string()).unwrap_or_default())}}
            {disk_chart} }
            if move || !model.query.get().trim().is_empty() {
                control(class = "disclosure", tabindex = Focus::Sequential, a11y:label = "Reveal in tree",
                    on:click = {
                        let reveal = reveal.clone();
                        move |event| {
                            event.stop_propagation();
                            model.monitor.update(|monitor| monitor.reveal(reveal.clone()));
                            model.query.set(String::new());
                        }
                    }) {"↵"}
            }
        }
    }
}

fn tone(tone: Tone) -> &'static str {
    match tone {
        Tone::Critical => "critical",
        Tone::Muted => "muted",
        Tone::Warn => "warning",
        _ => "normal",
    }
}

fn copyable_fact(fact: syswatch_core::procs::Fact, clipboard: Clipboards) -> impl IntoView {
    let value = fact.value;
    let copy = value.clone();
    view! {
        row(class = "fact") {
            text(class = "muted") {{fact.label}}
            text(class = "fact-value ellipsis") {{value}}
            control(class = "button", tabindex = Focus::Sequential,
                on:click = move |_| clipboard.set_text(ClipboardKind::Standard, copy.clone())) {"Copy"}
        }
    }
}

fn details_row(model: Model, row: ProcessRow) -> impl IntoView {
    let indent = row.depth * 9;
    let full = row
        .label
        .iter()
        .map(|span| span.as_str())
        .collect::<String>();
    let key = row.key;
    let age = row.age.map(format::short_age).unwrap_or_default();
    view! {
        control(class = "detail-row", tabindex = Focus::Sequential,
            on:double_click = move |_| {
                model.monitor.update(|monitor| monitor.reveal(key.clone()));
                model.query.set(String::new());
                if model.page.get_untracked() != Page::Overview {
                    model.page.set(Page::Processes);
                }
            }) {
            row(class = "detail-name detail-clip", style:margin-left = Some(format!("{}px", indent))) { text {{full}} }
            text(class = "detail-age muted") {{age}}
            text(class = "detail-cpu", class = tone(row.cpu.tone)) {{row.cpu.text.into_owned()}}
            text(class = "detail-memory", class = tone(row.memory.tone)) {{row.memory.text.into_owned()}}
        }
    }
}

fn label_span((span, marked): (syswatch_core::procs::Span, bool)) -> impl IntoView {
    view! { text(class = tone(span.tone), class:matched = marked) {{span.text.into_owned()}} }
}
