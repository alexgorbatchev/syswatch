use crate::{Model, Page};
use syswatch_core::{
    fleet::{Machine, State, Table},
    format,
    order::Sort,
    remote::Host,
};
use zgui::prelude::*;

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
            state.track();
            let table = state
                .try_update_untracked(|s| Table::new(&machines, None, s))
                .unwrap();
            let names = machines
                .iter()
                .map(|m| (m.id.to_owned(), m.name.to_owned()))
                .collect::<Vec<_>>();
            (table, names)
        })
    });
    let sort = move |by, host: Option<String>| {
        state.update(|s| {
            if s.sort.by == by && s.sort.host == host {
                s.sort = Default::default()
            } else {
                s.sort.by = by;
                s.sort.host = host;
            }
        })
    };
    view! {column(class="subsystem") {
        text(class="title") {"Machines"}
        row(class="fleet-tiles") {
            for index in move ||sources.with_value(|s|0..s.len()),key=|i:&usize|*i {
                {tile(model,sources.with_value(|s|s[index].clone()))}
            }
        }
        row(class="work-area") {
            column(class="process-panel") {
                row(class="toolbar") {text(class="title") {"Processes"} spacer() text(class="muted") {{move ||table.with(|(t,_)|format!("{} groups · {} processes",t.work,t.pids))}}}
                column(class="tree-scroll") {
                    row(class="fleet-row headings-fleet") {
                        control(class="name",on:click=move |_|sort(Sort::Tiers,None)) {"Name"}
                        text(class="count") {"# procs"}
                        control(class="metric",on:click=move |_|sort(Sort::Age,None)) {"Age"}
                        for host in move ||table.with(|(_,names)|names.clone()),key=|h:&(String,String)|h.0.clone() {
                            control(class="metric",on:click=move |_|sort(Sort::Cpu,Some(host.0.clone()))) {{host.1}}
                        }
                        control(class="metric",on:click=move |_|sort(Sort::Memory,None)) {"Memory"}
                    }
                    for index in move ||table.with(|(t,_)|0..t.rows.len()),key=|index:&usize| *index {
                        {fleet_row(Memo::new(move |_| table.with(|(t,_)|t.rows.get(index).cloned())),state)}
                    }
                }
            }
            if move ||model.details.get() {
                column(class="details-panel") {
                    text(class="title") {{move ||table.with(|(t,_)|t.details.title.clone())}}
                    text(class="muted") {{move ||table.with(|(t,_)|t.details.kind.name())}}
                    for item in move ||table.with(|(t,_)|t.details.used.clone()),key=|v:&syswatch_core::procs::Used|v.label {
                        row {text {{item.label}} spacer() text {{item.value}}}
                    }
                    for fact in move ||table.with(|(t,_)|t.details.facts.clone()),key=|f:&syswatch_core::procs::Fact|f.label {
                        row {text(class="muted") {{fact.label}} spacer() text {{fact.value}}}
                    }
                }
            }
        }
    }}
}

fn tile(model: Model, (host, source): (Option<Host>, Model)) -> impl IntoView {
    let name = host.as_ref().map(|h| h.name.clone());
    let data = Memo::new(move |_| {
        source.monitor.with(|monitor| {
            monitor
                .shown()
                .map(|(snap, history)| syswatch_core::panels::HostPanel::new(snap, history, 90))
        })
    });
    let caption = move |label, value: fn(&syswatch_core::panels::HostPanel) -> String| {
        view! {row(class="tile-caption") {text { {label} } spacer() text {{move ||data.with(|p|p.as_ref().map(value).unwrap_or_default())}}}}
    };
    let chart = move |page| {
        zgui::elements::canvas()
            .class("tile-chart")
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
        text(class="title") {{move ||name.clone().unwrap_or_else(||source.monitor.with(|m|m.host().map(|s|s.host.hostname.clone()).unwrap_or_else(||"This Computer".into())))}}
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
        } else {text(class="muted") {{move ||source.status.get()}}}
    }}
}

fn fleet_row(
    item: Memo<Option<syswatch_core::fleet::Row>>,
    state: RwSignal<State, LocalStorage>,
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
        control(class="fleet-row process-fleet",class:selected=selected,on:click=move |_|choose()) {
            row(class="name") {
                for _i in move ||item.with(|r|0..r.as_ref().map_or(0,|r|r.depth)),key=|i:&usize|*i {spacer(class="guide")}
                if move || item.with(|r|r.as_ref().is_some_and(|r|r.expandable)) {
                    control(class="disclosure",on:click=move |e| {
                        e.stop_propagation();
                        item.with_untracked(|row| if let Some(r)=row {state.update(|s|s.set_expanded(&r.key,!r.expanded));});
                    }) {{move ||item.with(|r| if r.as_ref().is_some_and(|r|r.expanded) {"⌄"}else{"›"})}}
                }
                text {{move ||item.with(|r|r.as_ref().map(|r|format!("{} {}",r.icon,r.text())).unwrap_or_default())}}
            }
            text(class="count") {{move ||item.with(|r|r.as_ref().map(|r|r.count.to_string()).unwrap_or_default())}}
            text(class="metric") {{move ||item.with(|r|r.as_ref().and_then(|r|r.age).map(format::short_age).unwrap_or_default())}}
            for index in move ||item.with(|r|0..r.as_ref().map_or(0,|r|r.cpu.len())),key=|i:&usize|*i {
                text(class="metric") {{move ||item.with(|r|r.as_ref().and_then(|r|r.cpu.get(index)?.as_ref()).map(|v|v.text.clone()).unwrap_or_default())}}
            }
            text(class="metric") {{move ||item.with(|r|r.as_ref().map(|r|r.memory.text.to_string()).unwrap_or_default())}}
        }
    }
}
