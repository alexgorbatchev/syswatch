use crate::{Model, Page};
use syswatch_core::{
    fleet::{Machine, State, Table},
    format,
    order::Sort,
    remote::Host,
};
use zgui::prelude::*;
use zgui_ui::prelude::InputProps;
use zgui_ui_icons::{
    prelude::*,
    set::{
        arrow::ARROW_DOWN,
        chevron::{CHEVRON_DOWN, CHEVRON_RIGHT},
    },
};

pub fn view(model: Model) -> impl IntoView {
    // The selected computer already has a sampler. Only the other machines
    // need connections of their own while the fleet is visible.
    let selected = model.selected_host.get_untracked();
    let mut sources = Vec::new();
    let mut hosts = vec![None];
    hosts.extend(model.hosts.get_untracked().into_iter().map(Some));
    for host in hosts {
        let source = if host == selected {
            model
        } else {
            let source = Model::new(model.settings.get_untracked(), model.synthetic);
            source.connect(host.clone(), false);
            zgui::reactive::on_cleanup_local(move || {
                for task in source.tasks.get_untracked() {
                    task.cancel();
                }
                source.connection.set(None);
                source.collector.set(None);
            });
            source
        };
        sources.push((host, source));
    }
    let sources = StoredValue::new_local(sources);
    let state = RwSignal::new_local(State::sorted(
        model.settings.with_untracked(|s| s.all_hosts_sort.clone()),
    ));
    let folds = RwSignal::new_local(syswatch_core::folds::Folds::default());
    let table = Memo::new(move |_| {
        sources.with_value(|sources| {
            let monitors = sources
                .iter()
                .map(|(_, m)| m.monitor.read())
                .collect::<Vec<_>>();
            let parts = monitors
                .iter()
                .zip(sources)
                .filter_map(|(m, (host, _))| {
                    let (snap, forest, tiers) = m.machine()?;
                    Some((
                        host.as_ref().map(|h| h.name.as_str()).unwrap_or(""),
                        snap,
                        forest,
                        tiers,
                    ))
                })
                .collect::<Vec<_>>();
            let machines = parts
                .iter()
                .map(|(id, snap, forest, tiers)| Machine {
                    id,
                    name: if id.is_empty() {
                        &snap.host.hostname
                    } else {
                        id
                    },
                    snap,
                    forest,
                    tiers,
                    held: None,
                })
                .collect::<Vec<_>>();
            if model.fleet_count.get_untracked() != machines.len() {
                model.fleet_count.set(machines.len());
            }
            let query = model
                .query
                .with(|text| syswatch_core::finder::Query::new(text));
            state.track();
            let table = state
                .try_update_untracked(|s| Table::new(&machines, query.as_ref(), s))
                .unwrap();
            let names = machines
                .iter()
                .map(|m| (m.id.to_owned(), m.name.to_owned()))
                .collect::<Vec<_>>();
            (table, names)
        })
    });
    let pane = NodeRef::new();
    let list = NodeRef::new();
    let list_size = list.observe_content_size();
    let tiles = NodeRef::new();
    let available = tiles.observe_content_size();
    let scale = use_window().scale();
    let columns = move || {
        let width = available.get().width.0 / scale.get();
        let per_row = ((width + 8.) / 218.).floor().max(1.) as usize;
        let count = sources.with_value(Vec::len);
        let across = count.div_ceil(count.div_ceil(per_row).max(1)).max(1);
        Some(format!("repeat({across}, minmax(0px, 1fr))"))
    };
    let paths = Memo::new(move |_| {
        table.with(|(t, _)| crate::state::guide_paths(t.rows.iter().map(|r| r.depth)))
    });
    let widths = Memo::new(move |_| {
        table.with(|(_, hosts)| {
            hosts
                .iter()
                .map(|(_, name)| host_width(name))
                .collect::<Vec<_>>()
        })
    });
    let compact = Memo::new(move |_| {
        let needed = table.with(|(_, hosts)| {
            hosts
                .iter()
                .map(|(_, name)| (name.chars().count() * 8 + 33).max(56))
                .sum::<usize>()
        }) + 420;
        list_size.get().width.0 / scale.get() < needed as f32
    });
    view! {column(class="subsystem") {
        row(class="fleet-tiles",node_ref=tiles,style:grid-template-columns=columns) {
            for index in move ||sources.with_value(|s|0..s.len()),key=|i:&usize|*i {
                {tile(model,sources.with_value(|s|s[index].clone()))}
            }
        }
        row(class="work-area") {
            column(class="process-panel",node_ref=list) {
                row(class="toolbar") {text(class="title") {"☷ Processes"} spacer() text(class="muted") {{move ||table.with(|(t,_)|t.of.map(|n|format!("{} matches of {n}",t.rows.len())).unwrap_or_else(||format!("{} groups · {} processes · CPU per computer",t.work,t.pids)))}}
                    control(class="bar-action",a11y:label="Find processes",on:click=move |_|{model.finder.update(|v|*v = !*v);model.query.set(String::new());}) {""}
                    if move || model.finder.get() {Input(value=model.query,label="Find processes",placeholder="Find process or PID")}
                    control(class="bar-action",a11y:label="Toggle details",on:click=move |_|model.details.update(|v|*v = !*v)) {""}
                }
                column(class="tree-scroll") {
                    row(class="fleet-row headings-fleet") {
                        {heading(model,state,"Name".into(),"name",Sort::Tiers,None,"Restore the grouped process order.")}
                        row(class="count header-cell") { text {"# procs"} {crate::processes::info("Number of processes across these machines.")} }
                        {heading(model,state,"Age".into(),"metric",Sort::Age,None,"Time since the oldest process in this row started.")}
                        if move ||compact.get() {{heading(model,state,"Busiest CPU".into(),"metric busiest",Sort::Cpu,None,"CPU share on the machine where this row uses the most CPU.")}} else {
                        for host in move ||table.with(|(_,names)|names.clone()),key=|h:&(String,String)|h.0.clone() {
                            {heading(model,state,host.1,"metric",Sort::Cpu,Some(host.0),"Share of this machine’s total CPU capacity.")}
                        }
                        }
                        {heading(model,state,"Memory".into(),"metric",Sort::Memory,None,"Combined resident memory across these machines.")}
                    }
                    for index in move ||table.with(|(t,_)|0..t.rows.len()),key=|index:&usize| *index {
                        {fleet_row(Memo::new(move |_| table.with(|(t,_)|t.rows.get(index).cloned())),state,widths,compact,Memo::new(move |_|paths.with(|p|p.get(index).cloned().unwrap_or_default())))}
                    }
                }
            }
            if move ||model.details.get() {
                {crate::processes::splitter(model,pane)}
                column(class="details-panel",node_ref=pane,style:width=move ||Some(format!("{}px",model.details_width.get()))) {
                    {move ||table.with(|(t,_)| {
                        let d=&t.details;
                        let machine=d.machine.clone();
                        let source=sources.with_value(|sources|sources.iter().find(|(host,_)|host.as_ref().map(|h|h.name.as_str()).unwrap_or("")==machine.as_deref().unwrap_or("")).map(|(_,m)|*m));
                        let tree=StoredValue::new_local(d.tree.clone());
                        let machine=StoredValue::new_local(machine);
                        let kind=d.kind;
                        let facts=d.facts.clone();
                        let parts=d.machines.clone();
                        view! {column(class="details-content") {
                            row(class="kind") {text(class="title") {{d.title.clone()}} spacer() text(class="muted") {{kind.name()}} {crate::processes::info(kind.meaning())}}
                            {source.zip(d.key.clone()).map(|(source,key)|crate::dashboard::process_history(source,key,d.used.clone()))}
                            for part in move ||parts.clone(),key=|p:&syswatch_core::procs::Part|p.id.clone() {
                                row(class="machine-share") {text {{part.name}} spacer() text {{part.row.cpu.text.to_string()}} text {{part.row.memory.text.to_string()}}}
                            }
                            if move || tree.with_value(|rows|!rows.is_empty()) {
                                {crate::processes::detail_tree(tree,folds,move |key|state.update(|s|s.choose(syswatch_core::fleet::Key::Row(machine.get_value().unwrap_or_default(),key))))}
                            }
                            for fact in move ||facts.clone(),key=|f:&syswatch_core::procs::Fact|f.label {
                                row {text(class="muted") {{fact.label}} spacer() text {{fact.value}}}
                            }
                        }}
                    })}

                }
            }
        }
    }}
}

fn host_width(label: &str) -> String {
    format!("{}px", (label.chars().count() * 8 + 33).max(56))
}

fn heading(
    model: Model,
    state: RwSignal<State, LocalStorage>,
    label: String,
    class: &'static str,
    by: Sort,
    host: Option<String>,
    tip: &'static str,
) -> impl IntoView {
    let width = host.as_ref().map(|_| host_width(&label));
    let order = StoredValue::new_local(syswatch_core::order::HostSort { by, host });
    let active = move || by != Sort::Tiers && state.with(|s| order.with_value(|o| s.sort == *o));
    view! {row(class=class,class="header-cell",style:flex-basis=width) {
        control(class="sort-title",tabindex=Focus::Sequential,on:click=move |_| {
            let next = if active() { Default::default() } else {order.get_value()};
            state.update(|s|s.sort=next.clone());
            model.change_settings(|s|s.all_hosts_sort=next);
        }) {
            Show(when=active) {Icon(icon=ARROW_DOWN,class="tiny",label="Sorted descending")}
            text {{label}}
        }
        {crate::processes::info(tip)}
    }}
}

fn tile(model: Model, (host, source): (Option<Host>, Model)) -> impl IntoView {
    let reconnect = StoredValue::new_local(host.clone());
    let is_remote = host.is_some();
    let name = host.as_ref().map(|h| h.name.clone());
    let data = Memo::new(move |_| {
        source.monitor.with(|monitor| {
            monitor
                .shown()
                .map(|(snap, history)| syswatch_core::panels::HostPanel::new(snap, history, 90))
        })
    });
    let caption = move |label, value: fn(&syswatch_core::panels::HostPanel) -> String| {
        view! {row(class="tile-caption") {text(class=match label { "CPU"=>"tile-cpu","Memory"=>"tile-memory","Download"=>"tile-network","Upload"=>"tile-upload",_=>"hidden" }) {"▪"} text { {label} } spacer() text {{move ||data.with(|p|p.as_ref().map(value).unwrap_or_default())}}}}
    };
    let chart = move |page| {
        zgui::elements::canvas()
            .class("tile-chart")
            .class(match page {
                Page::Cpu => "tile-cpu",
                Page::Memory => "tile-memory",
                _ => "tile-network",
            })
            .draw(move |cx| {
                let width = f64::from(cx.size.width.0);
                let height = f64::from(cx.size.height.0);
                let bar = model.chart_style.get().bar();
                data.with(|panel| {
                    let Some(p) = panel else { return };
                    let (series, rgb) = match page {
                        Page::Cpu => (&p.cpu, (0.49, 0.64, 0.83)),
                        Page::Memory => (&p.memory, (0.68, 0.60, 0.85)),
                        _ => (&p.down, (0.29, 0.71, 0.66)),
                    };
                    let extent = if page == Page::Network {
                        height / 2.
                    } else {
                        height
                    };
                    crate::dashboard::trace(cx, series, bar, width, extent, Some(rgb), false);
                    if page == Page::Network {
                        crate::dashboard::trace(
                            cx,
                            &p.up,
                            bar,
                            width,
                            extent,
                            Some((0.89, 0.63, 0.34)),
                            true,
                        );
                    }
                });
            })
            .into_view()
    };
    view! {control(class="fleet-tile",on:click=move |_|{model.switch(host.clone());model.page.set(Page::Overview);}) {
        row {text {{if is_remote {"▤"}else{"󰍹"}}} text(class="title") {{move ||name.clone().unwrap_or_else(||source.monitor.with(|m|m.host().map(|s|s.host.hostname.clone()).unwrap_or_else(||"This Computer".into())))}}}
        if move ||data.with(Option::is_some) {
            {caption("CPU",|p|format!("{:.0}%",p.usage))}
            {chart(Page::Cpu)}
            {caption("Memory",|p|format!("{} of {}",format::bytes(p.used),format::bytes(p.total)))}
            {chart(Page::Memory)}
            {caption("Download",|p|format::rate(p.down.current))}
            {caption("Upload",|p|format::rate(p.up.current))}
            {chart(Page::Network)}
            {caption("Disk",|p|p.fullest.as_ref().map(|v|format!("{}   {} of {}",v.mount,format::bytes(v.used),format::bytes(v.total))).unwrap_or_default())}
            {crate::dashboard::meter(move ||data.with(|p|p.as_ref().and_then(|p|p.fullest.as_ref()).map_or(0.,|v|v.usage/100.)))}
        } else {
            if move ||source.status.with(|s|!s.is_empty()&&!s.ends_with('…')) {
                text(class="warning") {"Not connected"} text(class="muted") {{move ||source.status.get()}}
                control(class="button",on:click=move |e|{e.stop_propagation();model.switch(reconnect.get_value());model.page.set(Page::Overview);}) {"Connect"}
            } else {text(class="muted") {{move ||source.status.get()}}}
        }
    }}
}

fn fleet_row(
    item: Memo<Option<syswatch_core::fleet::Row>>,
    state: RwSignal<State, LocalStorage>,
    widths: Memo<Vec<String>>,
    compact: Memo<bool>,
    path: Memo<Vec<bool>>,
) -> impl IntoView {
    let selected = move || {
        item.with(|row| {
            row.as_ref()
                .is_some_and(|r| state.with(|s| s.selected.as_ref() == Some(&r.key)))
        })
    };
    let choose = move || {
        item.with_untracked(|row| {
            if let Some(row) = row {
                state.update(|s| s.choose(row.key.clone()));
            }
        })
    };
    view! {
        if move ||item.with(|r|r.as_ref().is_some_and(|r|r.section.is_some())) {
            row(class="fleet-row fleet-section section") {
                text(class="name") {{move ||item.with(|r|r.as_ref().and_then(|r|r.section.as_ref()).map(|s|s.title.clone()).unwrap_or_default())}}
                spacer(class="count") spacer(class="metric")
                if move ||compact.get() {spacer(class="metric busiest")} else {
                    for index in move ||widths.with(|w|0..w.len()),key=|i:&usize|*i {spacer(class="metric",style:flex-basis=move ||widths.with(|w|w.get(index).cloned()))}
                }
                spacer(class="metric")
            }
        }
        control(class="fleet-row process-fleet",class:selected=selected,on:click=move |_|choose()) {
            row(class="name branch-name") {
                {move ||crate::processes::guides(path.get())}
                if move || item.with(|r|r.as_ref().is_some_and(|r|r.expandable)) {
                    control(class="disclosure",on:click=move |e| {
                        e.stop_propagation();
                        item.with_untracked(|row| if let Some(r)=row {state.update(|s|s.set_expanded(&r.key,!r.expanded));});
                    }) {if move ||item.with(|r|r.as_ref().is_some_and(|r|r.expanded)) {Icon(icon=CHEVRON_DOWN,class="tiny")} else {Icon(icon=CHEVRON_RIGHT,class="tiny")}}
                }
                {move ||item.with(|r|r.as_ref().map(|r|view!{text(class=crate::processes::tone(r.tone())) {{format!("{} {}",r.icon,r.text())}}}))}
            }
            text(class="count") {{move ||item.with(|r|r.as_ref().map(|r|r.count.to_string()).unwrap_or_default())}}
            text(class="metric") {{move ||item.with(|r|r.as_ref().and_then(|r|r.age).map(format::short_age).unwrap_or_default())}}
            if move || compact.get() {text(class="metric busiest") {{move ||item.with(|r|r.as_ref().and_then(|r|r.busiest()).map(|(_,v)|v.text.clone()).unwrap_or_default())}}
            } else {for index in move ||item.with(|r|0..r.as_ref().map_or(0,|r|r.cpu.len())),key=|i:&usize|*i {
                text(class="metric",style:flex-basis=move ||widths.with(|w|w.get(index).cloned())) {{move ||item.with(|r|r.as_ref().and_then(|r|r.cpu.get(index)?.as_ref()).map(|v|v.text.clone()).unwrap_or_default())}}
            }
            }
            text(class="metric") {{move ||item.with(|r|r.as_ref().map(|r|r.memory.text.to_string()).unwrap_or_default())}}
        }
    }
}
