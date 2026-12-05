use std::sync::Arc;

use crate::state::guide_paths;
use syswatch_core::finder;
use syswatch_core::folds::{Folded, Folds, Piece};
use syswatch_core::format;
use syswatch_core::order::Sort;
use syswatch_core::process_tree::RowKey;
use syswatch_core::procs::Span;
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

pub(super) const NAME_ADVANCE: f32 = 7.8;
const TREE_INDENT: f32 = 16.0;

fn shrunk_charts(width: f32, depth: usize, searching: bool) -> [f32; 4] {
    let full = width >= 960.0;
    let natural = if full { 82.0 } else { 116.0 };
    let minimum = [58.0, 72.0, 74.0, 52.0];
    let count = if full { 4 } else { 2 };
    let columns = 78.0
        + 59.0
        + 45.0
        + 81.0
        + 10.0
        + if full { 178.0 } else { 206.0 }
        + natural * count as f32;
    let room = (width - 52.0 - columns - 77.0).max(0.0);
    let wanted = depth as f32 * TREE_INDENT + if searching { 36.0 } else { 12.0 } * NAME_ADVANCE;
    let reserve = minimum[..count]
        .iter()
        .map(|min| natural - min)
        .sum::<f32>();
    let share = ((wanted - room) / reserve).clamp(0.0, 1.0);
    minimum.map(|min| (natural - min) * share)
}

pub(super) fn fitted_label(label: &[Span], marks: &[usize], room: usize) -> Vec<(Span, bool)> {
    let (mut label, marks) = finder::fitted(label, marks, room);
    let length: usize = label.iter().map(|span| span.text.chars().count()).sum();
    if length <= room || label.is_empty() {
        return finder::marked(&label, &marks);
    }

    let cut = length - room.max(1) + 1;
    let mut left = cut;
    label.retain_mut(|span| {
        let count = span.text.chars().count();
        if left >= count {
            left -= count;
            return false;
        }
        if left > 0 {
            span.text = span.text.chars().skip(left).collect::<String>().into();
            left = 0;
        }
        true
    });
    let toned = label.first().map_or(Tone::Idle, |span| span.tone);
    let marks: Vec<_> = marks
        .into_iter()
        .filter_map(|at| at.checked_sub(cut))
        .collect();
    let mut result = finder::marked(&label, &marks);
    result.insert(
        0,
        (
            Span {
                text: "…".into(),
                tone: toned,
            },
            false,
        ),
    );
    result
}

pub fn processes(model: Model) -> impl IntoView {
    let name_heading = NodeRef::new();
    let name_size = name_heading.observe_content_size();
    let scale = use_window().scale();
    let panel = NodeRef::new();
    let panel_size = panel.observe_content_size();
    let list_width = Memo::new(move |_| panel_size.get().width.0 / scale.get() + 58.0);
    let name_width = Memo::new(move |_| name_size.get().width.0 / scale.get());
    let table = Memo::new(move |_| {
        model.monitor.track();
        let query = model.query.get();
        model
            .monitor
            .try_update_untracked(|monitor| monitor.table(&query).map(Arc::new))
            .flatten()
    });
    let chart_shrink = Memo::new(move |_| {
        let (depth, searching) = table.with(|rows| {
            rows.as_ref().map_or((0, false), |rows| {
                (
                    rows.guides.iter().map(Vec::len).max().unwrap_or(0),
                    rows.table.of.is_some(),
                )
            })
        });
        shrunk_charts(list_width.get(), depth, searching)
    });
    let shrink = move |column: usize| move || Some(format!("{}px", chart_shrink.get()[column]));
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
    let session_query = Memo::new(move |_| {
        if !model.details.get() || model.selected_host.with(Option::is_some) {
            return None;
        }
        table.with(|rows| {
            model.monitor.with(|m| {
                if m.is_historical() {
                    return None;
                }
                syswatch_core::sessions::Query::selected(
                    &rows.as_ref()?.table.details,
                    &m.host()?.procs,
                )
            })
        })
    });
    let sections = HoverSections::new(Memo::new(move |_| {
        table.with(|rows| {
            rows.as_ref()
                .map(|rows| section_starts(rows.table.rows.iter().map(|r| r.section.is_some())))
                .unwrap_or_default()
        })
    }));
    let collapsed = RwSignal::new_local(Folds::default());
    let clipboard = StoredValue::new_local(use_clipboard());

    let menu =
        RwSignal::new_local(None::<(syswatch_core::procs::Subject, syswatch_core::procs::Offer)>);
    let over = RwSignal::new(false);
    let open_menu = RwSignal::new(false);
    hold_rows(
        over,
        open_menu,
        move || model.settings.with(|s| s.sort),
        move |sort| {
            model.monitor.try_update(|m| m.hold(sort));
        },
    );
    let menu_changed = move |open| {
        open_menu.set(open);
        menu.set(if open {
            table.with_untracked(|rows| {
                let rows = &rows.as_ref()?.table;
                let keys = rows
                    .chosen
                    .iter()
                    .filter_map(|i| rows.rows.get(*i).map(|r| r.key.clone()))
                    .collect::<Vec<_>>();
                let offer = model.monitor.with_untracked(|m| {
                    m.machine()
                        .map(|(snap, forest, _)| syswatch_core::procs::offer(snap, &forest, &keys))
                })?;
                Some((rows.subject.clone()?, offer))
            })
        } else {
            None
        })
    };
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
                column(class="process-panel",node_ref=panel,class:compact=move ||list_width.get()<720.,class:readouts_only=move ||list_width.get()<828.,class:short_io=move ||list_width.get()<960.,
                    style:--cpu-shrink=shrink(0),style:--memory-shrink=shrink(1),style:--network-shrink=shrink(2),style:--disk-shrink=shrink(3)) {
                    row(class = "toolbar", on:key_down = move |event| {
                        if model.finder.get_untracked() && !model.query.get_untracked().trim().is_empty() && matches!(event.key, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)) {
                            let down = event.key == Key::Named(NamedKey::ArrowDown);
                            let key = table.with_untracked(|rows| {
                                let t = &rows.as_ref()?.table;
                                let index = t.selected.unwrap_or(0);
                                let index = if down {index.saturating_add(1).min(t.rows.len().saturating_sub(1))} else {index.saturating_sub(1)};
                                Some(t.rows.get(index)?.key.clone())
                            });
                            if let Some(key) = key {
                                model.monitor.update(|m|m.choose(key,true,false,false));
                                event.prevent_default();
                                event.stop_propagation();
                            }
                        }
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
                        {crate::toolbar::icon(crate::Page::Processes)} text(class = "title") {"Processes"}
                        spacer()
                        text(class = "muted") {{move || table.with(|rows| rows.as_ref().map(|rows|
                                if rows.table.of.is_some() { format!("{} matches", rows.table.rows.len()) }
                                else { format!("{} groups · {} processes", rows.table.groups, rows.table.pids) }).unwrap_or_default())}}

                        control(class="bar-action", tabindex=Focus::Sequential, a11y:label="Find processes",
                            on:click=move |_| {model.finder.update(|open| *open = !*open);model.query.set(String::new());}) {{crate::toolbar::glyph!("search")}}
                        if move || model.finder.get() {{finder_field(model)}}
                        control(class = "bar-action", tabindex = Focus::Sequential,
                            a11y:label="Toggle system processes", class:active=move || model.hide_system.get(), on:click = move |_| {
                                model.hide_system.update(|hidden| *hidden = !*hidden);
                                model.monitor.update(|monitor| monitor.hide_system(model.hide_system.get_untracked()));
                            }) {{crate::toolbar::glyph!("filter")}}
                        control(class = "bar-action", a11y:label="Toggle details", tabindex = Focus::Sequential,
                            on:click = move |_| model.details.update(|shown| *shown = !*shown)) {row(class="side-details-icon") {{crate::toolbar::glyph!("panel-right")}} row(class="bottom-details-icon") {{crate::toolbar::glyph!("panel-bottom")}}}
                    }
                    column(class = "tree-scroll",node_ref=model.tree_scroll,on:pointer_enter=move |_|over.set(true),on:pointer_leave=move |_|over.set(false)) {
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
                        ContextMenu(on_open_change=UnsyncCallback::new(menu_changed)) {ContextMenuTrigger(class="process-menu-trigger") {
                        for key in move || keys.get(), key = |key: &RowKey| key.clone() {
                            {process_row(model, table, name_width, sections, key)}
                        }
                        } ContextMenuContent(class="row-menu",placement=zgui_ui_primitives::Placement::new(zgui_ui_primitives::Side::Right,zgui_ui_primitives::Align::Start)) {
                            MenuSub {MenuSubTrigger {"Kill"} MenuSubContent {
                                for group in move ||OFFERED,key=|g:&&[ProcessSignal]|g[0].name() {
                                    for signal in move ||group.iter().copied(),key=|s:&ProcessSignal|s.name() {
                                        MenuItem(disabled=Signal::derive_local(move ||model.monitor.with(Monitor::is_historical)),on_select=UnsyncCallback::new(move |()|request(signal))) {{words(signal).label}}
                                    }
                                    MenuSeparator()
                                }
                            }}
                            MenuSeparator() {}
                            {move ||menu.with(|data|data.as_ref().map(|(subject,offer)|{
                                let branch=StoredValue::new_local(subject.key.clone());
                                let copies=offer.copies.clone();
                                let parent=StoredValue::new_local(offer.parent.clone());
                                let name=StoredValue::new_local(subject.label.clone());
                                let single=subject.rows==1;
                                let open=subject.open.filter(|_|single);
                                view! {
                                    if move || open.is_some() {
                                        for action in move ||[(if open==Some(true) {"Collapse"}else{"Expand"},open!=Some(true),false),("Expand All",true,true),("Collapse All",false,true)],key=|a:&(&str,bool,bool)|a.0 {
                                            MenuItem(on_select=UnsyncCallback::new(move |()|model.monitor.update(|m|m.set_branch(branch.get_value(),action.1,action.2)))) {{action.0}}
                                        }
                                        MenuSeparator()
                                    }
                                    for item in move || copies.clone(),key=|i:&(&str,String)|i.0 {
                                        {{let value=StoredValue::new_local(item.1);view!{MenuItem(on_select=UnsyncCallback::new(move |()|clipboard.get_value().set_text(ClipboardKind::Standard,value.get_value()))) {{item.0}}}}}
                                    }
                                    if move ||single {
                                        MenuSeparator()
                                        MenuItem(on_select=UnsyncCallback::new(move |()|{model.finder.set(true);model.query.set(name.get_value());})) {"Find by This Name"}
                                        if move ||parent.with_value(Option::is_some) {
                                            MenuItem(on_select=UnsyncCallback::new(move |()|if let Some(key)=parent.get_value(){model.query.set(String::new());model.finder.set(false);model.monitor.update(|m|m.reveal(key));})) {"Show Parent"}
                                        }
                                    }
                                }
                            }))}

                        }}
                        if move ||pending.with(Option::is_some) {
                            Dialog(default_open=true,on_open_change=UnsyncCallback::new(move |open:bool|if !open {pending.set(None)})) {
                                DialogContent(class="syswatch-dialog",dismiss_control=false) {column(class="settings-panel",class:dark=move ||model.dark(),class:light=move ||model.light()) {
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
                    column(class = "details-panel single-details",node_ref=pane,style:width=move ||Some(format!("{}px",model.details_width.get()))) {
                        column(class="details-summary") {
                        {move || table.with(|rows| rows.as_ref().map(|rows| {
                            let details = &rows.table.details;
                            let title = details.title.clone();
                            let kind = details.kind;
                            let used = details.used.clone();
                            let key = details.key.clone();
                            view! {
                                column(class = "details-content") {
                                    if move || !model.signal_status.get().is_empty() {text(class = "muted") {{move || model.signal_status.get()}}}
                                    row(class="kind") {{details.icon.map(|c|view!{text(class="detail-icon") {{c.to_string()}}})} label(class = "title ellipsis") {{title}} spacer() text(class="muted") {{kind.name()}} {info(kind.meaning())}}
                                    {crate::dashboard::process_history(key.map(|key|(model,key)), used)}
                                    {details.command().map(|value|copy_line("Command",value.to_owned(),clipboard.get_value()).into_view())}
                                }
                            }
                        }))}
                        {crate::sessions::view(session_query,model.synthetic)}
                        }
                        {move || table.with(|rows| rows.as_ref().map(|rows| {
                            let details = &rows.table.details;
                            let tree = StoredValue::new_local(details.tree.clone());
                            if tree.with_value(|rows|rows.is_empty()) {
                                AnyView::new(detail_facts(details, clipboard.get_value()))
                            } else {
                                AnyView::new(detail_tree(tree,collapsed,Some(model),move |key| {
                                    model.monitor.update(|monitor|monitor.reveal(key));
                                    model.query.set(String::new());
                                    if model.page.get_untracked()!=Page::Overview {model.page.set(Page::Processes);}
                                }))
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
                control(class="sort-title", tabindex=Focus::Sequential, on:click=move |_| {if let Some(next)=model.monitor.try_update(|monitor| {monitor.sort(sort.unwrap_or_default());monitor.order()}) {model.change_settings(|settings|settings.sort=next);}}) {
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
                if move || Some(guide.0)==last {spacer(class="arm",class:ends=!guide.1)}
            }
        }
    }
}

fn process_row(
    model: Model,
    table: TableSignal,
    name_width: Memo<f32>,
    sections: HoverSections,
    key: RowKey,
) -> impl IntoView {
    let chart_key = key.clone();
    let hover_key = key.clone();
    let group = Memo::new(move |_| {
        table.with(|rows| {
            let index = *rows.as_ref()?.indices.get(&hover_key)?;
            sections.at(index)
        })
    });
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
    let node = NodeRef::new();
    let menu = zgui_ui::context_menu::ContextMenuPlace::current();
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
    let within = move || {
        row.with(|value| {
            value
                .as_ref()
                .and_then(|(row, _)| row.section.as_ref())
                .is_some_and(|section| section.within)
        })
    };
    let tones = Memo::new(move |_| {
        row.with(|entry| {
            entry
                .as_ref()
                .map_or((Tone::Idle, Tone::Muted, false), |(row, chosen)| {
                    (row.tone(), row.memory.tone, *chosen)
                })
        })
    });
    let [cpu_chart, memory_chart, network_chart, disk_chart] =
        [Metric::Cpu, Metric::Memory, Metric::Network, Metric::Disk]
            .map(|metric| row_chart(model, chart_key.clone(), metric, tones));
    let ending = Memo::new(move |_| {
        row.with(|entry| {
            let (entry, _) = entry.as_ref()?;
            if entry.expanded {
                return None;
            }
            model.monitor.with(|m| {
                if m.is_historical() {
                    None
                } else {
                    m.terminations.get(&entry.key).cloned()
                }
            })
        })
    });
    let primary = Memo::new(move |_| {
        row.with(|r| {
            r.as_ref().is_some_and(|(entry, chosen)| {
                *chosen
                    && table.with(|rows| {
                        rows.as_ref().is_some_and(|r| {
                            r.table
                                .selected
                                .and_then(|i| r.table.rows.get(i))
                                .is_some_and(|r| r.key == entry.key)
                        })
                    })
            })
        })
    });
    track_selection(model, node, menu, primary, move || {
        table.with_untracked(|rows| {
            rows.as_ref()
                .and_then(|r| r.table.selected)
                .is_some_and(|i| i < 2)
        })
    });
    view! {
        if move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.section.is_some())) {
            row(class = "section section-grid",class:within=within,on:pointer_enter=move |_|sections.over.set(group.get_untracked()),on:pointer_leave=move |_|sections.over.set(None)) { row(class="section-name",class:within=within) {box(class="section-rule") text {{move || row.with(|value| value.as_ref()
                .and_then(|(row, _)| row.section.as_ref()).map(|section| section.title.clone()).unwrap_or_default())}} box(class="section-tail")}
                column(class = "section-divider count") {box(class="section-stroke")}
                column(class = "section-divider") {box(class="section-stroke")}
                column(class = "section-divider") {box(class="section-stroke")}
                column(class = "section-divider") {box(class="section-stroke")}
                column(class = "section-divider wide") {box(class="section-stroke")}
                column(class = "section-divider wide") {box(class="section-stroke")}
                if move || !model.query.get().trim().is_empty() { spacer(class = "disclosure") }
            }
        }
        row(class = "process-row",node_ref=node,class:section_lit=move ||sections.lit(group),on:pointer_enter=move |_|sections.over.set(group.get_untracked()),on:pointer_leave=move |_|sections.over.set(None),
            on:pointer_down=move |event| {
                if event.button==Some(zgui::vocab::PointerButton::Secondary) && !row.with_untracked(|r|r.as_ref().is_some_and(|(_,chosen)|*chosen)) {
                    model.monitor.update(|m|m.choose(context_key.clone(),!model.query.get_untracked().is_empty(),false,false));
                }
            },
            class:selected = move ||row.with(|value|value.as_ref().is_some_and(|(_,chosen)|*chosen)),
            on:click = move |event| {
                let searching = !model.query.get_untracked().trim().is_empty();
                let shift = event.modifiers.contains(Modifiers::SHIFT);
                let toggle = event.modifiers.contains(Modifiers::CONTROL) || event.modifiers.contains(Modifiers::META);
                model.monitor.update(|monitor| monitor.choose(select.clone(), searching, shift && !searching, toggle));
            }
        ) {
            row(class = "name branch-name", class:has_branch=move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.expandable))) {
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
                        if move || row.with(|v|v.as_ref().is_some_and(|(row,_)|row.expanded)) {spacer(class="branch-stem")}
                        Icon(icon=Signal::derive_local(move || row.with(|v| if v.as_ref().is_some_and(|(row,_)| row.expanded) {CHEVRON_DOWN} else {CHEVRON_RIGHT})),class="tiny")
                    }
                } else {
                    spacer(class = "disclosure")
                }
                text(class = "icon",
                    class:muted=move ||row.with(|v|v.as_ref().is_some_and(|(r,_)|r.tone()==Tone::Idle)),
                    class:critical=move ||row.with(|v|v.as_ref().is_some_and(|(r,_)|r.tone()==Tone::Critical))) {{move || row.with(|value| value.as_ref().map(|(row, _)| row.icon).unwrap_or(' ').to_string())}}
                row(class = "row-label") {
                    {move || row.with(|value| value.as_ref().map(|(row, _)| {
                        let room = ((name_width.get() - 49.0 - TREE_INDENT * row.depth as f32) / NAME_ADVANCE).max(1.0) as usize;
                        let spans = fitted_label(&row.label, &row.marks, room);
                        AnyView::new(view! {
                            for item in move || spans.iter().cloned().enumerate().collect::<Vec<_>>(),
                                key = |item: &(usize, (syswatch_core::procs::Span, bool))| item.0 {
                                {label_span(item.1)}
                            }
                        })
                    }))}
                }
                {termination_mark(ending)}
            }
            text(class = "metric count muted") {{move || row.with(|value| value.as_ref().map(|(row, _)| row.count.to_string()).unwrap_or_default())}}
            text(class = "metric muted") {{move || row.with(|value| value.as_ref().and_then(|(row, _)| row.age)
                .map(format::short_age).unwrap_or_default())}}
            row(class = "metric charted") {
            text(
                class:muted = move || row.with(|value| value.as_ref().is_some_and(|(row, _)| cpu_readout_tone(row) == Tone::Muted)),
                class:critical = move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.cpu.tone == Tone::Critical)),
                class:warning = move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.cpu.tone == Tone::Warn))) {
                {move || row.with(|value| value.as_ref().map(|(row, _)| row.cpu.text.to_string()).unwrap_or_default())}
            }
            {cpu_chart} }
            row(class = "metric charted") {
            text(class:memory_value = move || row.with(|value|value.as_ref().is_some_and(|(row,_)|row.memory.tone==Tone::Memory)),class:muted = move || row.with(|value| value.as_ref().is_some_and(|(row, _)| row.memory.tone == Tone::Muted))) {
                {move || row.with(|value| value.as_ref().map(|(row, _)| row.memory.text.to_string()).unwrap_or_default())}
            }
            {memory_chart} }
            row(class = "metric charted wide") { text(class:muted=move || row.with(|value|value.as_ref().is_some_and(|(row,_)|row.network.tone==Tone::Muted))) {{move || row.with(|value| value.as_ref().map(|(row, _)| row.network.text.to_string()).unwrap_or_default())}}
            {network_chart} }
            row(class = "metric charted wide") { text(class:muted=move || row.with(|value|value.as_ref().is_some_and(|(row,_)|row.disk.tone==Tone::Muted))) {{move || row.with(|value| value.as_ref().map(|(row, _)| row.disk.text.to_string()).unwrap_or_default())}}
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

pub(super) fn termination_mark(
    ending: Memo<Option<syswatch_core::signal::termination::Termination>>,
) -> impl IntoView {
    use syswatch_core::signal::termination::Termination;
    view! {{move ||ending.get().map(|status|match status {
        Termination::Failed {process,reason} => AnyView::new(view! {Tooltip {
            TooltipTrigger {control(class="critical",a11y:label="Termination failed") {Icon(icon=INFO,class="tiny")}}
            TooltipContent {text {{format!("Could not terminate {process}: {reason}")}}}
        }}),
        _ => AnyView::new(view! {text(class="warning") {"Terminating…"}}),
    })}}
}

pub(super) fn section_starts(headers: impl Iterator<Item = bool>) -> Vec<Option<usize>> {
    let mut start = None;
    headers
        .enumerate()
        .map(|(i, header)| {
            if header {
                start = Some(i);
            }
            start
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(super) struct HoverSections {
    starts: Memo<Vec<Option<usize>>>,
    pub over: RwSignal<Option<usize>>,
}

impl HoverSections {
    pub fn new(starts: Memo<Vec<Option<usize>>>) -> Self {
        Self {
            starts,
            over: RwSignal::new(None),
        }
    }

    pub fn at(&self, index: usize) -> Option<usize> {
        self.starts
            .with(|starts| starts.get(index).copied().flatten())
    }

    pub fn lit(&self, group: Memo<Option<usize>>) -> bool {
        self.over
            .get()
            .is_some_and(|over| group.get() == Some(over))
    }
}

pub(super) fn hold_rows(
    over: RwSignal<bool>,
    menu: RwSignal<bool>,
    sort: impl Fn() -> Sort + Send + Sync + 'static,
    apply: impl Fn(Option<Sort>) + Copy + 'static,
) {
    let held = Memo::new(move |_| (over.get() || menu.get()).then(&sort));
    let watch = zgui::reactive::RenderEffect::new(move |_| apply(held.get()));
    zgui::reactive::on_cleanup_local(move || {
        drop(watch);
        apply(None);
    });
}

pub(super) fn track_selection(
    model: Model,
    node: NodeRef,
    menu: Option<zgui_ui::context_menu::ContextMenuPlace>,
    primary: Memo<bool>,
    at_top: impl Fn() -> bool + 'static,
) {
    let watch = zgui::reactive::RenderEffect::new(move |_| {
        if primary.get() && node.get().is_some() {
            model.row_menu.set_value(menu.map(|place| (place, node)));
            if at_top() {
                model.tree_scroll.scroll_to(
                    zgui::view::ScrollTarget::Offset(Default::default()),
                    zgui::view::ScrollBehavior::Instant,
                );
                return;
            }
            if let Some((row, list)) = node.window_bounds().zip(model.tree_scroll.window_bounds()) {
                let top = row.origin.y.0;
                let bottom = top + row.size.height.0;
                if row.size.height.0 > 0.
                    && top >= list.origin.y.0 + 26. * node.scale()
                    && bottom <= list.origin.y.0 + list.size.height.0
                {
                    return;
                }
            }
            node.scroll_to(
                zgui::view::ScrollTarget::IntoView,
                zgui::view::ScrollBehavior::Instant,
            );
        }
    });
    StoredValue::new_local(watch);
}

pub(super) fn finder_field(model: Model) -> impl IntoView {
    let field = NodeRef::new();
    let watch = zgui::reactive::RenderEffect::new(move |_| {
        if field.get().is_some() {
            field.focus();
        }
    });
    StoredValue::new_local(watch);
    view! {Input(node_ref=field,value=model.query,label="Find processes",placeholder="Find process or PID")}
}

pub(super) fn tone(tone: Tone) -> &'static str {
    match tone {
        Tone::Critical => "critical",
        Tone::Muted => "muted",
        Tone::Warn => "warning",
        Tone::Idle => "idle-label",
        Tone::Memory => "memory-value",
        Tone::Primary | Tone::Good => "normal",
    }
}

fn cpu_readout_tone(row: &syswatch_core::procs::ProcessRow) -> Tone {
    match row.cpu.tone {
        Tone::Good if row.tone() == Tone::Idle => Tone::Muted,
        Tone::Good => row.tone(),
        on => on,
    }
}

pub(super) fn copy_line(
    label: &'static str,
    value: String,
    clipboard: Clipboards,
) -> impl IntoView {
    let copy = value.clone();
    view! {column(class="command-block") {
        row(class="command-heading") {
            text {{label}}
            spacer()
            control(class="bar-action",a11y:label="Copy command",tabindex=Focus::Sequential,on:click=move |_|clipboard.set_text(ClipboardKind::Standard,copy.clone())) {{crate::toolbar::glyph!("copy")}}
        }
        row(class="command-field") {text(class="ellipsis") {{value}}}
    }}
}

pub(super) fn detail_facts(
    details: &syswatch_core::procs::Details,
    clipboard: Clipboards,
) -> impl IntoView {
    use syswatch_core::procs::{Fact, Items};
    let (wide, compact): (Vec<_>, Vec<_>) = details
        .facts
        .iter()
        .cloned()
        .partition(|fact| fact.label.len() + fact.value.chars().count() > 22);
    let middle = compact.len().div_ceil(2);
    let fact = |fact: Fact| {
        view! {row(class="fact") {
            text(class="muted") {{fact.label}}
            text(class="fact-value ellipsis") {{fact.value}}
        }}
    };
    let lists = details.clone().without_command().lists;
    view! {column(class="details-content detail-facts") {
        {(!compact.is_empty()).then(|| view! {row(class="fact-columns") {
                column { {compact[..middle].iter().cloned().map(fact).collect::<Vec<_>>()} }
                column { {compact[middle..].iter().cloned().map(fact).collect::<Vec<_>>()} }
        }})}
        {wide.into_iter().map(fact).collect::<Vec<_>>()}
        for list in move ||lists.clone(),key=|l:&syswatch_core::procs::List|l.label {
            column(class="details-content") {
                text(class="muted") {{list.label}}
                {list.items.into_iter().map(|value|if list.of==Items::Paths {
                    let copy=value.clone();
                    let clipboard=clipboard.clone();
                    AnyView::new(view!{row(class="fact"){text(class="ellipsis") {{value}} spacer()
                        control(class="button",tabindex=Focus::Sequential,on:click=move |_|clipboard.set_text(ClipboardKind::Standard,copy.clone())) {"Copy"}
                    }})
                } else {AnyView::new(view!{text(class="ellipsis") {{value}}})}).collect::<Vec<_>>()}
                {(list.more>0).then(||view!{text(class="muted") {{format!("+{} more",list.more)}}})}
            }
        }
    }}
}

pub(super) fn detail_tree(
    tree: StoredValue<Vec<syswatch_core::procs::ProcessRow>, LocalStorage>,
    collapsed: RwSignal<Folds, LocalStorage>,
    source: Option<Model>,
    reveal: impl Fn(RowKey) + Copy + 'static,
) -> impl IntoView {
    view! {                                        column(class = "detail-tree") {
        row(class = "detail-head muted") {
            text(class="detail-name") {"Inside"}
            text(class="detail-age") {"Age"}
            text(class="detail-cpu") {"CPU"}
            text(class="detail-memory") {"Memory"}
        }
        column(class="detail-rows") { {move || {
            let tree = tree.get_value();
            let visible = collapsed.with(|folds| folds.rows(&tree));
            let guides = guide_paths(visible.iter().map(|row| row.depth));
            let entries = visible.into_iter().zip(guides).collect::<Vec<_>>();
            view! {for entry in move || entries.clone(), key = |e: &(Folded,Vec<bool>)| e.0.row.key.clone() {
                {details_row(source,reveal,entry.0,entry.1,collapsed)}
            }}
        }} }
    }}
}

fn details_row(
    source: Option<Model>,
    reveal: impl Fn(RowKey) + Copy + 'static,
    folded: Folded,
    path: Vec<bool>,
    collapsed: RwSignal<Folds, LocalStorage>,
) -> impl IntoView {
    let whole = folded.whole();
    let age = whole.age.map(format::short_age).unwrap_or_default();
    let cpu = whole.cpu.clone();
    let cpu_tone = cpu_readout_tone(whole);
    let memory = whole.memory.clone();
    let fold_key = StoredValue::new_local(folded.whole().key.clone());
    let can_unfold = folded.unfolded || !folded.through.is_empty();
    let unfolded = folded.unfolded;
    let row = folded.row.clone();
    let branch = row.expandable;
    let closed = !row.expanded;
    let toggle = StoredValue::new_local(row.key.clone());
    let label = NodeRef::new();
    let size = label.observe_content_size();
    let scale = use_window().scale();
    let room = Memo::new(move |_| (size.get().width.0 / scale.get() / 7.2) as usize);
    let folded = StoredValue::new_local(folded);
    let tip = RwSignal::new_local(String::new());
    let pieces = Memo::new(move |_| {
        let room = room.get();
        let mut pieces = folded.with_value(|f| f.label(room));
        let with_button = can_unfold && !syswatch_core::folds::left_out(&pieces);
        fit_detail_label(
            &mut pieces,
            room.saturating_sub(if with_button { 2 } else { 0 }),
        );
        pieces
    });
    let show_fold = move || {
        can_unfold
            && !pieces.with(|p| {
                p.iter()
                    .any(|v| matches!(v, syswatch_core::folds::Piece::LeftOut(_)))
            })
    };
    let icon_tone = row.tone();
    let key = row.key;
    view! {
        control(class = "detail-row", tabindex = Focus::Sequential,
            on:double_click = move |_| {
                reveal(key.clone());
            }) {
            row(class="detail-name branch-name",class:has_branch=branch) {
                {guides(path)}
                if move || branch {
                    control(class="disclosure",tabindex=Focus::Sequential,a11y:label="Expand or collapse",on:click=move |event| {
                        event.stop_propagation();
                        collapsed.update(|folds| folds.toggle(toggle.get_value()));
                    }) {
                        if move || !closed {spacer(class="branch-stem")}
                        Icon(icon=if closed {CHEVRON_RIGHT} else {CHEVRON_DOWN},class="tiny")
                    }
                } else {
                    spacer(class="disclosure")
                }
                text(class="icon",class=if icon_tone==Tone::Idle {"muted"}else{tone(icon_tone)}) {{row.icon.to_string()}}
                Tooltip(on_open_change=UnsyncCallback::new(move |open:bool| if open {tip.set(folded.with_value(|f|detail_tip(f,source)));})) {
                TooltipTrigger(class="detail-tip-trigger") {row(class="fold-label",node_ref=label) {
                    {move ||pieces.get().into_iter().map(|piece|match piece {
                        syswatch_core::folds::Piece::LeftOut(n) => AnyView::new(view! {control(class="fold-button",tabindex=Focus::Sequential,a11y:label="Show folded programs",on:click=move |e|{e.stop_propagation();collapsed.update(|f|f.unfold(fold_key.get_value()));}) {{format!("+{n}")}}}),
                        syswatch_core::folds::Piece::Names(spans) => AnyView::new(view! {row(class="fold-names"){ {spans.into_iter().map(|span|label_span((span,false)).into_view()).collect::<Vec<_>>()} }}),
                    }).collect::<Vec<_>>()}
                    Show(when=show_fold) {control(class="fold-button",tabindex=Focus::Sequential,a11y:label="Fold or unfold programs",on:click=move |e|{e.stop_propagation();collapsed.update(|f|f.unfold(fold_key.get_value()));}) {{if unfolded {"↙"}else{"↗"}}}}
                }
                }
                TooltipContent(class="column-help") {column(class="detail-tip",class:dark=move ||source.is_some_and(|m|m.dark()),class:light=move ||source.is_some_and(|m|m.light())){ {move || tip.with(|s| s.lines().map(|line|view!{text {{line.to_owned()}}}).collect::<Vec<_>>())} }}
                }
            }
            text(class = "detail-age muted") {{age}}
            text(class = "detail-cpu", class = tone(cpu_tone)) {{cpu.text.into_owned()}}
            text(class = "detail-memory", class = tone(memory.tone)) {{memory.text.into_owned()}}
        }
    }
}

fn detail_tip(folded: &Folded, source: Option<Model>) -> String {
    if folded.through.is_empty() {
        return source
            .and_then(|model| {
                model.monitor.with_untracked(|m| {
                    let (snap, forest, _) = m.machine()?;
                    syswatch_core::procs::about(snap, &forest, &folded.row.key)
                })
            })
            .map_or_else(
                || "It has ended.".into(),
                |details| details.without_command().text(),
            );
    }
    let mut lines = vec![
        folded.text(),
        "Each started the next. What each uses itself:".into(),
    ];
    for link in &folded.through {
        let own = &link.own;
        let pid = own.pid.map(|pid| pid.to_string()).unwrap_or_default();
        lines.push(format!(
            "{}   {}   {}   {}",
            link.group.text(),
            pid,
            own.cpu.text,
            own.memory.text
        ));
    }
    let last = &folded.row;
    lines.push(format!(
        "{}   ×{}   {}   {}",
        last.text(),
        last.count,
        last.cpu.text,
        last.memory.text
    ));
    lines.join("\n")
}

/// Keep folded controls and suffixes visible when a path exceeds its cell.
fn fit_detail_label(pieces: &mut [Piece], room: usize) {
    let width = syswatch_core::folds::width(pieces);
    if width <= room || pieces.is_empty() {
        return;
    }
    let cut = if matches!(pieces[0], Piece::LeftOut(_)) {
        pieces.len() - 1
    } else {
        0
    };
    let Piece::Names(spans) = &mut pieces[cut] else {
        return;
    };
    let mut skip = width - room + 1;
    for span in spans.iter_mut() {
        let count = span.text.chars().count();
        if skip < count {
            span.text = format!("…{}", span.text.chars().skip(skip).collect::<String>()).into();
            return;
        }
        skip -= count;
        span.text = "".into();
    }
    if let Some(span) = spans.last_mut() {
        span.text = "…".into();
    }
}

pub(super) fn label_span((span, marked): (syswatch_core::procs::Span, bool)) -> impl IntoView {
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

#[cfg(test)]
mod tests {
    use super::*;
    use syswatch_core::procs::Span;

    #[test]
    fn short_process_label_keeps_the_basename_and_its_match() {
        let path = [
            Span {
                text: "places/".into(),
                tone: Tone::Muted,
            },
            Span {
                text: "démo".into(),
                tone: Tone::Primary,
            },
        ];
        let shown = fitted_label(&path, &[0, 8], 5);
        let words: Vec<_> = shown
            .iter()
            .map(|(span, marked)| (span.text.as_ref(), span.tone, *marked))
            .collect();
        assert_eq!(
            words,
            [
                ("…", Tone::Primary, false),
                ("d", Tone::Primary, false),
                ("é", Tone::Primary, true),
                ("mo", Tone::Primary, false)
            ]
        );
    }

    #[test]
    fn folded_tooltip_lists_each_program_and_its_own_usage() {
        let mut monitor = crate::Monitor::new(&Default::default());
        monitor.push(crate::demo::at(477));
        let table = monitor.table("").unwrap();
        let repository = table
            .table
            .rows
            .iter()
            .find(|r| r.text().contains("acme/storefront"))
            .unwrap();
        monitor.choose(repository.key.clone(), false, false, false);
        let table = monitor.table("").unwrap();
        let shown = Folds::default().rows(&table.table.details.tree);
        let chain = shown.iter().find(|row| row.through.len() > 1).unwrap();
        let tip = detail_tip(chain, None);
        for link in &chain.through {
            let pid = link.own.pid.unwrap().to_string();
            assert!(tip.lines().any(|line| line.contains(&pid)
                && line.contains(&link.group.text())
                && line.contains(link.own.memory.text.as_ref())));
        }
        assert!(tip.contains(&format!("×{}", chain.row.count)));
    }

    #[test]
    fn narrow_folded_label_preserves_count_and_end_of_path() {
        let mut pieces = [
            Piece::LeftOut(4),
            Piece::Names(vec![Span {
                text: "checkout/storefront".into(),
                tone: Tone::Idle,
            }]),
        ];
        let room = syswatch_core::folds::width(&pieces[..1]) + 11;
        fit_detail_label(&mut pieces, room);
        assert_eq!(pieces[0], Piece::LeftOut(4));
        let Piece::Names(spans) = &pieces[1] else {
            panic!()
        };
        assert_eq!(spans[0].text, "…storefront");
        assert_eq!(spans[0].tone, Tone::Idle);
    }
}
