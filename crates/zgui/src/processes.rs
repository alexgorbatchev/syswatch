use std::sync::Arc;

use crate::state::guide_paths;
use syswatch_core::finder;
use syswatch_core::folds::{Folded, Folds};
use syswatch_core::format;
use syswatch_core::order::Sort;
use syswatch_core::process_tree::RowKey;
use syswatch_core::signal::{
    labels::{words, OFFERED},
    Signal as ProcessSignal, Target,
};
use syswatch_core::tone::Tone;
use zgui::prelude::*;
use zgui::reactive::UnsyncCallback;
use zgui_ui::prelude::{
    ContextMenuContentProps, ContextMenuProps, ContextMenuTriggerProps, DialogContentProps,
    DialogProps, InputProps, MenuItemProps, MenuSeparatorProps, MenuSubContentProps, MenuSubProps,
    MenuSubTriggerProps, TooltipContentProps, TooltipProps, TooltipTriggerProps,
};
use zgui_ui_icons::prelude::*;
use zgui_ui_icons::set::{
    arrow::ARROW_DOWN,
    chevron::{CHEVRON_DOWN, CHEVRON_RIGHT},
    status::INFO,
};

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
    let collapsed = RwSignal::new_local(Folds::default());
    let clipboard = StoredValue::new_local(use_clipboard());

    let pending = RwSignal::new_local(
        None::<(
            ProcessSignal,
            Vec<Target>,
            Option<syswatch_core::remote::Host>,
        )>,
    );
    let request = move |signal| {
        if model.monitor.with_untracked(Monitor::is_historical) {
            return;
        }
        let targets = table.with_untracked(|rows| {
            rows.as_ref()
                .and_then(|r| r.table.subject.as_ref())
                .map(|s| s.targets.clone())
                .unwrap_or_default()
        });
        if targets.is_empty() {
            return;
        }
        if signal == ProcessSignal::Terminate {
            model.send_signal(signal, targets);
        } else {
            pending.set(Some((signal, targets, model.selected_host.get_untracked())));
        }
    };
    let pane = NodeRef::new();
    view! {
        column(class = "processes") {
            row(class = "work-area") {
                column(class = "process-panel") {
                    row(class = "toolbar", on:key_down = move |event| {
                        if event.key == Key::Named(NamedKey::Enter) && !model.query.get_untracked().trim().is_empty() {
                            let key = table.with_untracked(|rows| {
                                let table = &rows.as_ref()?.table;
                                Some(table.rows.get(table.selected?)?.key.clone())
                            });
                            if let Some(key) = key {
                                event.prevent_default();
                                model.monitor.update(|monitor| monitor.reveal(key));
                                model.finder.set(false);
                                model.query.set(String::new());
                            }
                        }
                    }) {
                        text(class = "title") {"Processes"}
                        spacer()
                        text(class = "muted") {{move || table.with(|rows| rows.as_ref().map(|rows|
                                if rows.table.of.is_some() { format!("{} matches", rows.table.rows.len()) }
                                else { format!("{} groups · {} processes", rows.table.groups, rows.table.pids) }).unwrap_or_default())}}

                        control(class="bar-action", tabindex=Focus::Sequential, a11y:label="Find processes",
                            on:click=move |_| {model.finder.update(|open| *open = !*open);model.query.set(String::new());}) {""}
                        if move || model.finder.get() {Input(value = model.query, label = "Find processes", placeholder = "Find process or PID")}
                        control(class = "bar-action", tabindex = Focus::Sequential,
                            a11y:label="Toggle system processes", class:active=move || model.hide_system.get(), on:click = move |_| {
                                model.hide_system.update(|hidden| *hidden = !*hidden);
                                model.monitor.update(|monitor| monitor.hide_system(model.hide_system.get_untracked()));
                            }) {""}
                        control(class = "bar-action", a11y:label="Toggle details", tabindex = Focus::Sequential,
                            on:click = move |_| model.details.update(|shown| *shown = !*shown)) {""}
                    }
                    column(class = "tree-scroll") {
                        row(class = "headings") {
                            {heading(model, "Name", "name", Some(Sort::Tiers), "Process or group name. Select to restore the default order.", name_heading)}
                            {heading(model, "# procs", "metric count", None, "Number of processes, including those in collapsed branches.", NodeRef::new())}
                            {heading(model, "Age", "metric", Some(Sort::Age), "Time since the oldest process in this row started.", NodeRef::new())}
                            {heading(model, "CPU", "metric", Some(Sort::Cpu), "Share of this machine’s total CPU capacity.", NodeRef::new())}
                            {heading(model, "Memory", "metric", Some(Sort::Memory), "Combined resident memory of the processes in this row.", NodeRef::new())}
                            {heading(model, "Network", "metric wide", Some(Sort::Network), "Combined download and upload rate.", NodeRef::new())}
                            {heading(model, "Disk", "metric wide", Some(Sort::Disk), "Combined disk read and write rate.", NodeRef::new())}
                            if move || !model.query.get().trim().is_empty() {
                                spacer(class = "disclosure")
                            }
                        }
                        ContextMenu {ContextMenuTrigger(class="process-menu-trigger") {
                        for key in move || keys.get(), key = |key: &RowKey| key.clone() {
                            {process_row(model, table, name_room, key)}
                        }
                        } ContextMenuContent {
                            MenuSub {MenuSubTrigger {"Kill"} MenuSubContent {
                                for group in move ||OFFERED,key=|g:&&[ProcessSignal]|g[0].name() {
                                    for signal in move ||group.iter().copied(),key=|s:&ProcessSignal|s.name() {
                                        MenuItem(disabled=Signal::derive_local(move ||model.monitor.with(Monitor::is_historical)),on_select=UnsyncCallback::new(move |()|request(signal))) {{words(signal).label}}
                                    }
                                    MenuSeparator()
                                }
                            }}
                            MenuItem(on_select=UnsyncCallback::new(move |()|model.details.set(true))) {"Show details"}
                        }}
                        if move ||pending.with(Option::is_some) {
                            Dialog(default_open=true,on_open_change=UnsyncCallback::new(move |open:bool|if !open {pending.set(None)})) {
                                DialogContent(dismiss_control=false) {column(class="settings-panel",class:dark=move ||model.settings.with(|s|s.theme==syswatch_core::config::ThemePreference::Dark)) {
                                    text(class="title") {{move ||pending.with(|p|p.as_ref().map(|(sig,_,_)|words(*sig).label).unwrap_or_default())}}
                                    text {{move ||pending.with(|p|p.as_ref().map(|(sig,targets,host)|format!("{} processes on {} {}",targets.len(),host.as_ref().map(|h|h.name.as_str()).unwrap_or("this computer"),words(*sig).effect)).unwrap_or_default())}}
                                    row {spacer() control(class="button",on:click=move |_|pending.set(None)) {"Cancel"}
                                        control(class="button critical",on:click=move |_|{
                                            if let Some((signal,targets,host))=pending.try_update(Option::take).flatten() {
                                                if host==model.selected_host.get_untracked(){model.send_signal(signal,targets);}
                                            }
                                        }) {{move ||pending.with(|p|p.as_ref().map(|(sig,_,_)|words(*sig).label).unwrap_or_default())}}
                                    }
                                }}
                            }
                        }
                    }
                }
                if move || model.details.get() {
                    {splitter(model,pane)}
                    column(class = "details-panel",node_ref=pane,style:width=move ||Some(format!("{}px",model.details_width.get()))) {
                        {move || table.with(|rows| rows.as_ref().map(|rows| {
                            let details = &rows.table.details;
                            let title = details.title.clone();
                            let kind = details.kind;
                            let facts = details.facts.clone();
                            let used = details.used.clone();
                            let key = details.key.clone();
                            let tree = StoredValue::new_local(details.tree.clone());
                            let has_tree = tree.with_value(|rows| !rows.is_empty());
                            let clipboard = clipboard.get_value();
                            view! {
                                column(class = "details-content") {
                                    if move || !model.signal_status.get().is_empty() {text(class = "muted") {{move || model.signal_status.get()}}}
                                    row(class="kind") {label(class = "title ellipsis") {{title}} spacer() text(class="muted") {{kind.name()}} {info(kind.meaning())}}
                                    {key.map(|key| crate::dashboard::process_history(model, key, used))}
                                    if move || has_tree {
                                        {detail_tree(tree,collapsed,move |key| {
                                            model.monitor.update(|monitor|monitor.reveal(key));
                                            model.query.set(String::new());
                                            if model.page.get_untracked()!=Page::Overview {model.page.set(Page::Processes);}
                                        })}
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

pub(super) fn info(tip: &'static str) -> impl IntoView {
    view! {
        Tooltip {
            TooltipTrigger {control(class="info", tabindex=Focus::Sequential, a11y:label=tip) {Icon(icon=INFO, class="tiny")}}
            TooltipContent(class="column-help") {text(class="header-tip") {{tip}}}
        }
    }
}

fn detail_heading(title: &'static str, class: &'static str, tip: &'static str) -> impl IntoView {
    view! {row(class=class, class="header-cell") {text {{title}} {info(tip)}}}
}

fn heading(
    model: Model,
    title: &'static str,
    class: &'static str,
    sort: Option<Sort>,
    tip: &'static str,
    node: NodeRef,
) -> impl IntoView {
    view! {
        row(class=class, class="header-cell", node_ref=node) {
            if move || sort.is_some() {
                control(class="sort-title", tabindex=Focus::Sequential, on:click=move |_| model.monitor.update(|monitor| monitor.sort(sort.unwrap_or_default()))) {
                    if move || sort != Some(Sort::Tiers) && model.query.get().trim().is_empty() && Some(model.monitor.with(Monitor::order)) == sort {
                        Icon(icon=ARROW_DOWN,class="tiny",label="Sorted descending")
                    }
                    text {{title}}
                }
            } else {text {{title}}}
            {info(tip)}
        }
    }
}

pub(super) fn guides(path: Vec<bool>) -> impl IntoView {
    let last = path.len().checked_sub(1);
    view! {
        for guide in move || path.iter().copied().enumerate().collect::<Vec<_>>(), key = |item: &(usize,bool)| item.0 {
            row(class="guide") {
                if move || guide.1 || Some(guide.0)==last {
                    spacer(class="stem",class:ends=!guide.1)
                }
                if move || Some(guide.0)==last {spacer(class="arm")}
            }
        }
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
    let guide_key = key.clone();
    let path = Memo::new(move |_| {
        table.with(|rows| {
            rows.as_ref()
                .and_then(|rows| {
                    rows.indices
                        .get(&guide_key)
                        .map(|&i| rows.guides[i].clone())
                })
                .unwrap_or_default()
        })
    });
    let select = key.clone();
    let context_key = key.clone();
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
            on:pointer_down=move |event| {
                if event.button==Some(zgui::vocab::PointerButton::Secondary) && !row.with_untracked(|r|r.as_ref().is_some_and(|(_,chosen)|*chosen)) {
                    model.monitor.update(|m|m.choose(context_key.clone(),!model.query.get_untracked().is_empty(),false,false));
                }
            },
            class:selected = move || row.with(|value| value.as_ref().is_some_and(|(_, chosen)| *chosen)),
            on:click = move |event| {
                let searching = !model.query.get_untracked().trim().is_empty();
                let shift = event.modifiers.contains(Modifiers::SHIFT);
                let toggle = event.modifiers.contains(Modifiers::CONTROL) || event.modifiers.contains(Modifiers::META);
                model.monitor.update(|monitor| monitor.choose(select.clone(), searching, shift && !searching, toggle));
            }
        ) {
            row(class = "name branch-name") {
                {move || guides(path.get())}
                if move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.expandable)) {
                    control(class = "disclosure", tabindex = Focus::Sequential, a11y:label = "Expand or collapse",
                        on:click = {
                            let expand = expand.clone();
                            move |event| {
                                event.stop_propagation();
                                model.monitor.update(|monitor| monitor.expand(expand.clone()));
                            }
                        }) {
                        Icon(icon=Signal::derive_local(move || row.with(|v| if v.as_ref().is_some_and(|(row,_)| row.expanded) {CHEVRON_DOWN} else {CHEVRON_RIGHT})),class="tiny")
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

pub(super) fn tone(tone: Tone) -> &'static str {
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

pub(super) fn detail_tree(
    tree: StoredValue<Vec<syswatch_core::procs::ProcessRow>, LocalStorage>,
    collapsed: RwSignal<Folds, LocalStorage>,
    reveal: impl Fn(RowKey) + Copy + 'static,
) -> impl IntoView {
    let scale = use_window().scale();
    let detail_name = NodeRef::new();
    let detail_size = detail_name.observe_content_size();
    let detail_width = Memo::new(move |_| detail_size.get().width.0 / scale.get());
    view! {                                        column(class = "detail-tree") {
        row(class = "detail-head muted") {
            row(class="detail-name header-cell",node_ref=detail_name) {text {"Inside"} {info("Processes and groups inside the selection.")}}
            {detail_heading("Age","detail-age","Time since the oldest process in this row started.")}
            {detail_heading("CPU","detail-cpu","Share of this machine’s total CPU capacity.")}
            {detail_heading("Memory","detail-memory","Combined resident memory of the processes in this row.")}
        }
        {move || {
            let tree = tree.get_value();
            let visible = collapsed.with(|folds| folds.rows(&tree));
            let guides = guide_paths(visible.iter().map(|row| row.depth+1));
            let entries = visible.into_iter().zip(guides).collect::<Vec<_>>();
            view! {for entry in move || entries.clone(), key = |e: &(Folded,Vec<bool>)| e.0.row.key.clone() {
                {details_row(reveal,entry.0,entry.1,collapsed,detail_width)}
            }}
        }}
    }}
}

fn details_row(
    reveal: impl Fn(RowKey) + Copy + 'static,
    folded: Folded,
    path: Vec<bool>,
    collapsed: RwSignal<Folds, LocalStorage>,
    detail_width: Memo<f32>,
) -> impl IntoView {
    let full = folded.text();
    let fold_key = StoredValue::new_local(folded.whole().key.clone());
    let can_unfold = folded.unfolded || !folded.through.is_empty();
    let row = folded.row;
    let branch = row.expandable;
    let closed = !row.expanded;
    let toggle = StoredValue::new_local(row.key.clone());
    let inset = 20 + path.len() * 12 + usize::from(branch) * 18;
    let key = row.key;
    let age = row.age.map(format::short_age).unwrap_or_default();
    view! {
        control(class = "detail-row", tabindex = Focus::Sequential,
            on:double_click = move |_| {
                reveal(key.clone());
            }) {
            row(class="detail-name branch-name") {
                {guides(path)}
                if move || branch {
                    control(class="disclosure",tabindex=Focus::Sequential,a11y:label="Expand or collapse",on:click=move |event| {
                        event.stop_propagation();
                        collapsed.update(|folds| folds.toggle(toggle.get_value()));
                    }) {Icon(icon=if closed {CHEVRON_RIGHT} else {CHEVRON_DOWN},class="tiny")}
                }
                text(class="icon") {{row.icon.to_string()}}
                if move || can_unfold {control(class="disclosure",tabindex=Focus::Sequential,a11y:label="Fold or unfold programs",on:click=move |event| {event.stop_propagation();collapsed.update(|folds| folds.unfold(fold_key.get_value()));}) {"…"}}
                row(class="detail-clip") {text {{move || {
                    let room = ((detail_width.get() - inset as f32).max(0.0) / 8.0) as usize;
                    let length = full.chars().count();
                    if length <= room { full.clone() } else {
                        format!("…{}",full.chars().skip(length.saturating_sub(room.saturating_sub(1))).collect::<String>())
                    }
                }}}}
            }
            text(class = "detail-age muted") {{age}}
            text(class = "detail-cpu", class = tone(row.cpu.tone)) {{row.cpu.text.into_owned()}}
            text(class = "detail-memory", class = tone(row.memory.tone)) {{row.memory.text.into_owned()}}
        }
    }
}

fn label_span((span, marked): (syswatch_core::procs::Span, bool)) -> impl IntoView {
    view! { text(class = tone(span.tone), class:matched = marked) {{span.text.into_owned()}} }
}

pub(super) fn splitter(model: Model, pane: NodeRef) -> impl IntoView {
    let drag = RwSignal::new_local(None::<(f32, f32)>);
    view! {control(class="pane-divider",tabindex=Focus::Sequential,a11y:label="Resize details",
        on:pointer_down=move |e| {
            if let Some(bounds)=pane.bounds() {
                drag.set(Some((e.position.x.0,bounds.size.width.0/pane.scale())));
                e.capture_pointer();
            }
        },
        on:pointer_move=move |e| {
            if let Some((start,width))=drag.get_untracked() {
                model.details_width.set((width+start-e.position.x.0).max(275.) as u32);
            }
        },
        on:pointer_up=move |e| {
            if drag.get_untracked().is_some() {
                model.change_settings(|s|s.details_width=Some(model.details_width.get_untracked()));
                drag.set(None);e.release_pointer();
            }
        },
        on:pointer_cancel=move |e| {drag.set(None);e.release_pointer();}
    ) {}}
}
