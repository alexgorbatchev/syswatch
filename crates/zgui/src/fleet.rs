use crate::{Model, Page};
use syswatch_core::signal::{
    labels::{words, OFFERED},
    Signal as ProcessSignal,
};
use syswatch_core::{
    fleet::{Machine, State, Table},
    format,
    order::Sort,
    remote::Host,
    tone::Tone,
};
use zgui::prelude::*;
use zgui::reactive::UnsyncCallback;
use zgui_ui::prelude::{
    ContextMenuContentProps, ContextMenuProps, ContextMenuTriggerProps, DialogContentProps,
    DialogProps, MenuItemProps, MenuSeparatorProps, MenuSubContentProps, MenuSubProps,
    MenuSubTriggerProps,
};
use zgui_ui_icons::{
    prelude::*,
    set::{
        arrow::ARROW_DOWN,
        chevron::{CHEVRON_DOWN, CHEVRON_RIGHT},
    },
};

pub(super) type FleetKeys = std::rc::Rc<dyn Fn(&str, Modifiers) -> bool>;
type Sources = StoredValue<Vec<(Option<Host>, Model)>, LocalStorage>;
type FleetTable = Memo<(Table, Vec<(String, String)>)>;

fn with_machines<R>(sources: Sources, read: impl FnOnce(&[Machine<'_>]) -> R) -> R {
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
                    m.held().and_then(|h| h.used.as_deref()),
                ))
            })
            .collect::<Vec<_>>();
        let machines = parts
            .iter()
            .map(|(id, snap, forest, tiers, held)| Machine {
                id,
                name: if id.is_empty() {
                    &snap.host.hostname
                } else {
                    id
                },
                snap,
                forest,
                tiers,
                held: *held,
            })
            .collect::<Vec<_>>();
        read(&machines)
    })
}

fn reveal(sources: Sources, state: RwSignal<State, LocalStorage>, key: syswatch_core::fleet::Key) {
    with_machines(sources, |machines| {
        state.update(|s| {
            s.reveal(machines, &key);
            s.choose(key);
        })
    });
}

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
        with_machines(sources, |machines| {
            if model.fleet_count.get_untracked() != machines.len() {
                model.fleet_count.set(machines.len());
            }
            let query = model
                .query
                .with(|text| syswatch_core::finder::Query::new(text));
            state.track();
            let table = state
                .try_update_untracked(|s| Table::new(machines, query.as_ref(), s))
                .unwrap();
            let names = machines
                .iter()
                .map(|m| (m.id.to_owned(), m.name.to_owned()))
                .collect::<Vec<_>>();
            (table, names)
        })
    });
    let session_query = Memo::new(move |_| {
        table.with(|(t, _)| {
            if t.details.machine.as_deref() != Some("") || !model.details.get() {
                return None;
            }
            sources.with_value(|items| {
                let (_, source) = items.iter().find(|(host, _)| host.is_none())?;
                source.monitor.with(|m| {
                    if m.is_historical() {
                        return None;
                    }
                    syswatch_core::sessions::Query::selected(&t.details, &m.host()?.procs)
                })
            })
        })
    });
    let subject = RwSignal::new_local(None::<syswatch_core::fleet::Subject>);
    let menu_open = RwSignal::new(false);
    let over = RwSignal::new(false);
    crate::processes::hold_rows(
        over,
        menu_open,
        move || model.settings.with(|s| s.all_hosts_sort.by),
        move |sort| {
            if let Some(items) = sources.try_get_value() {
                for (_, source) in items {
                    source.monitor.try_update(|m| m.hold(sort));
                }
            }
        },
    );
    let pending = RwSignal::new_local(None::<(ProcessSignal, Vec<syswatch_core::fleet::On>)>);
    let confirmation = Memo::new(move |_| {
        pending.with(|p| {
            subject.with(|s| {
                let (signal, groups) = p.as_ref()?;
                let s = s.as_ref()?;
                Some(syswatch_core::signal::labels::question(
                    *signal,
                    &s.label,
                    s.rows,
                    groups
                        .iter()
                        .map(|g| (g.name.as_str(), g.targets.as_slice())),
                ))
            })
        })
    });
    let clipboard = StoredValue::new_local(use_clipboard());
    let send = move |signal, groups: Vec<syswatch_core::fleet::On>| {
        sources.with_value(|items| {
            for group in groups {
                if let Some((_, source)) = items.iter().find(|(host, _)| {
                    host.as_ref().map(|h| h.name.as_str()).unwrap_or("") == group.id
                }) {
                    source.send_signal(signal, group.targets);
                }
            }
        })
    };
    let request = move |signal| {
        if let Some(groups) = subject.with_untracked(|s| s.as_ref().map(|s| s.on.clone())) {
            if signal == ProcessSignal::Terminate {
                send(signal, groups);
            } else {
                pending.set(Some((signal, groups)));
            }
        }
    };
    let pane = NodeRef::new();
    let list = NodeRef::new();
    let list_rows = model.tree_scroll;
    let first_g = RwSignal::new_local(None::<std::time::Instant>);
    model
        .fleet_keys
        .set_value(Some(std::rc::Rc::new(move |key, mods| {
            use syswatch_core::process_tree::Step;
            if pending.with_untracked(Option::is_some) || menu_open.get_untracked() {
                return false;
            }
            let finding = model.finder.get_untracked();
            if finding && !matches!(key, "Enter" | "ArrowUp" | "ArrowDown") {
                return false;
            }
            let page = list_rows.bounds().map_or(1, |b| {
                (b.size.height.0 / list_rows.scale() / 27.).floor().max(1.) as usize
            });
            table.with_untracked(|(t, _)| {
                let Some(row) = t.selected.and_then(|at| t.rows.get(at)) else {
                    return false;
                };
                if finding && key == "Enter" {
                    let key = row.key.clone();
                    model.finder.set(false);
                    model.query.set(String::new());
                    reveal(sources, state, key);
                    return true;
                }
                if mods == Modifiers::ALT && matches!(key, "ArrowLeft" | "ArrowRight") {
                    with_machines(sources, |machines| {
                        state.update(|s| s.expand_branch(machines, &row.key, key == "ArrowRight"))
                    });
                    return true;
                }
                let step = if mods == Modifiers::CONTROL && matches!(key, "u" | "d") {
                    if key == "u" {
                        Step::Previous((page / 2).max(1))
                    } else {
                        Step::Next((page / 2).max(1))
                    }
                } else if mods.is_empty() || mods == Modifiers::SHIFT {
                    if key != "g" {
                        first_g.set(None);
                    }
                    match key {
                        "k" | "ArrowUp" => Step::Previous(1),
                        "j" | "ArrowDown" => Step::Next(1),
                        "PageUp" => Step::Previous(page),
                        "PageDown" => Step::Next(page),
                        "Home" => Step::First,
                        "G" | "End" => Step::Last,
                        "g" => {
                            if !first_g
                                .get_untracked()
                                .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(1))
                            {
                                first_g.set(Some(std::time::Instant::now()));
                                return true;
                            }
                            first_g.set(None);
                            Step::First
                        }
                        "Enter" => Step::Toggle,
                        "h" | "ArrowLeft" | "l" | "ArrowRight" => {
                            if row.expandable {
                                state.update(|s| {
                                    s.set_expanded(&row.key, matches!(key, "l" | "ArrowRight"))
                                });
                            }
                            return true;
                        }
                        _ => return false,
                    }
                } else {
                    return false;
                };
                state.update(|s| s.step(t, step, mods == Modifiers::SHIFT && step != Step::Toggle));
                true
            })
        })));
    zgui::reactive::on_cleanup_local(move || model.fleet_keys.set_value(None));
    let list_size = list.observe_content_size();
    let tiles = NodeRef::new();
    let available = tiles.observe_content_size();
    let scale = use_window().scale();
    let list_scroll = list_rows.observe_scroll();
    let header_width = Memo::new(move |_| {
        let width = list_scroll.get().scrollport.width.0 / scale.get();
        (width > 0.0).then(|| format!("{width}px"))
    });
    let name_heading = NodeRef::new();
    let name_size = name_heading.observe_border_size();
    let name_width = Memo::new(move |_| {
        name_size
            .get()
            .map_or(0.0, |size| size.width.0 / scale.get())
    });
    let columns = move || {
        let width = available.get().width.0 / scale.get();
        let per_row = ((width + 8.) / 218.).floor().max(1.) as usize;
        let count = sources.with_value(Vec::len);
        let across = count.div_ceil(count.div_ceil(per_row).max(1)).max(1);
        Some(format!("repeat({across}, minmax(0px, 1fr))"))
    };
    let sections = crate::processes::HoverSections::new(Memo::new(move |_| {
        table.with(|(t, _)| {
            crate::processes::section_starts(t.rows.iter().map(|r| r.section.is_some()))
        })
    }));
    let paths = Memo::new(move |_| {
        table.with(|(t, _)| crate::state::guide_paths(t.rows.iter().map(|r| r.depth)))
    });
    let endings = Memo::new(move |_| {
        use syswatch_core::signal::termination::Termination;
        sources.with_value(|sources| {
            let tracked = sources
                .iter()
                .filter_map(|(host, source)| {
                    let monitor = source.monitor.read();
                    if monitor.is_historical() || monitor.terminations.is_empty() {
                        return None;
                    }
                    Some((
                        host.as_ref().map(|h| h.name.as_str()).unwrap_or(""),
                        monitor,
                    ))
                })
                .collect::<std::collections::HashMap<_, _>>();
            let mut endings = std::collections::HashMap::new();
            if !tracked.is_empty() {
                table.with(|(table, names)| {
                    for (index, row) in table.rows.iter().enumerate().filter(|(_, r)| !r.expanded) {
                        let status = row
                            .own
                            .iter()
                            .zip(names)
                            .filter_map(|(own, (host, _))| {
                                tracked.get(host.as_str())?.terminations.get(own.as_ref()?)
                            })
                            .max_by_key(|status| matches!(status, Termination::Failed { .. }));
                        if let Some(status) = status {
                            endings.insert(index, status.clone());
                        }
                    }
                });
            }
            endings
        })
    });
    let ordered_sources = Memo::new(move |_| {
        table.with(|(_, names)| {
            sources.with_value(|sources| {
                names
                    .iter()
                    .map(|(id, _)| {
                        sources
                            .iter()
                            .find(|(host, _)| host.as_ref().map_or("", |h| h.name.as_str()) == id)
                            .map(|(_, m)| m.monitor)
                    })
                    .collect::<Vec<_>>()
            })
        })
    });
    let room = Memo::new(move |_| {
        table.with(|(_, hosts)| {
            let columns: usize = hosts.iter().map(|(_, name)| host_width(name)).sum();
            let spare = list_size.get().width.0 / scale.get()
                - (columns + 420 + 7 * (hosts.len() + 2)) as f32;
            (spare < 0., spare >= (88 * (hosts.len() + 1)) as f32)
        })
    });
    let compact = Memo::new(move |_| room.get().0);
    let charted = Memo::new(move |_| room.get().1);
    let widths = Memo::new(move |_| {
        table.with(|(_, hosts)| {
            hosts
                .iter()
                .map(|(_, name)| {
                    format!(
                        "{}px",
                        host_width(name) + if charted.get() { 88 } else { 0 }
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    view! {column(class="subsystem") {
        row(class="fleet-tiles",node_ref=tiles,style:grid-template-columns=columns) {
            for index in move ||sources.with_value(|s|0..s.len()),key=|i:&usize|*i {
                {tile(model,sources.with_value(|s|s[index].clone()))}
            }
        }
        row(class="work-area") {
            column(class="process-panel fleet-panel",style:--busiest-width=move ||table.with(|(_,names)|Some(format!("{}px",names.iter().map(|(_,n)|host_width(n)+53).max().unwrap_or(115).max(115)))),class:fleet_charts=move ||charted.get(),node_ref=list) {
                row(class="toolbar") {{crate::toolbar::icon(Page::Processes)} text(class="title") {"Processes"} spacer() text(class="muted") {{move ||table.with(|(t,_)|t.of.map(|n|format!("{} matches of {n}",t.rows.len())).unwrap_or_else(||format!("{} groups · {} processes · CPU per computer",t.work,t.pids)))}}
                    control(class="bar-action",a11y:label="Find processes",on:click=move |_|{model.finder.update(|v|*v = !*v);model.query.set(String::new());}) {{crate::toolbar::glyph!("search")}}
                    if move || model.finder.get() {{crate::processes::finder_field(model)}}
                    control(class="bar-action",a11y:label="Toggle details",on:click=move |_|model.details.update(|v|*v = !*v)) {row(class="side-details-icon") {{crate::toolbar::glyph!("panel-right")}} row(class="bottom-details-icon") {{crate::toolbar::glyph!("panel-bottom")}}}
                }
                    row(class="fleet-row headings-fleet",style:width=move ||header_width.get()) {
                        {heading(model,state,"Name".into(),Sort::Tiers,None,"Restore the grouped process order.",name_heading)}
                        row(class="count header-cell") { text {"# procs"} {crate::processes::info("Number of processes across these machines.")} }
                        {heading(model,state,"Age".into(),Sort::Age,None,"Time since the oldest process in this row started.",NodeRef::new())}
                        if move ||compact.get() {{heading(model,state,"Busiest CPU".into(),Sort::Cpu,None,"CPU share on the machine where this row uses the most CPU.",NodeRef::new())}} else {
                        for host in move ||table.with(|(_,names)|names.clone()),key=|h:&(String,String)|h.0.clone() {
                            {heading(model,state,host.1,Sort::Cpu,Some((host.0,charted)),"Share of this machine’s total CPU capacity.",NodeRef::new())}
                        }
                        }
                        {heading(model,state,"Memory".into(),Sort::Memory,None,"Combined resident memory across these machines.",NodeRef::new())}
                    }
                column(class="tree-scroll",node_ref=list_rows,on:pointer_enter=move |_|over.set(true),on:pointer_leave=move |_|over.set(false)) {
                    ContextMenu(on_open_change=UnsyncCallback::new(move |open:bool| {menu_open.set(open); if open {subject.set(table.with_untracked(|(t,_)|t.subject.clone()));}})) {
                        ContextMenuTrigger(class="process-menu-trigger") {
                    for index in move ||table.with(|(t,_)|0..t.rows.len()),key=|index:&usize| *index {
                        {fleet_row(model,index,table,state,widths,compact,FleetDecorations {sections,charted,ordered_sources,name_width,path:Memo::new(move |_|paths.with(|p|p.get(index).cloned().unwrap_or_default())),ending:Memo::new(move |_|endings.with(|e|e.get(&index).cloned()))})}
                    }
                        }
                        ContextMenuContent(class="row-menu",placement=zgui_ui_primitives::Placement::new(zgui_ui_primitives::Side::Right,zgui_ui_primitives::Align::Start)) {
                            MenuSub {MenuSubTrigger {{crate::toolbar::glyph!("zap")} {move ||subject.with(|s|s.as_ref().map(|s|{let mut targets=s.on.iter().flat_map(|o|&o.targets);match (targets.clone().count(),targets.next()) {(1,Some(t))=>format!("Kill {}",t.name),(n,_)=>format!("Kill {n} Processes")}}).unwrap_or_default())}} MenuSubContent {
                                for group in move ||OFFERED,key=|g:&&[ProcessSignal]|g[0].name() {
                                    for signal in move ||group.iter().copied(),key=|s:&ProcessSignal|s.name() {
                                        MenuItem(on_select=UnsyncCallback::new(move |()|request(signal))) {{words(signal).label}}
                                    }
                                    MenuSeparator()
                                }
                            }}
                            {move ||subject.with(|subject|subject.as_ref().map(|subject|{
                                let key=StoredValue::new_local(subject.row.key.clone());
                                let open=subject.row.expanded;
                                let expandable=subject.row.expandable && subject.rows==1;
                                let single=subject.rows==1;
                                let host=StoredValue::new_local(match subject.on.as_slice(){[on]=>Some((on.id.clone(),on.name.clone())),_=>None});
                                let copies=table.with_untracked(|(t,_)|with_machines(sources,|machines|{
                                    let chosen=||t.chosen.iter().map(|&at|&t.rows[at]);
                                    let mut offer=host.with_value(|host|host.as_ref().and_then(|(id,_)|machines.iter().enumerate().find(|(_,m)|m.id==id))).map(|(at,m)|{
                                        let keys=chosen().filter_map(|r|r.own[at].clone()).collect::<Vec<_>>();
                                        syswatch_core::procs::offer(m.snap,m.forest,&keys)
                                    }).unwrap_or_default();
                                    let name=match (single,&subject.path) {(true,Some(path))=>("Copy Path",path.clone()),(true,None)=>("Copy Name",subject.label.clone()),_=>("Copy Names",chosen().map(|r|r.text()).collect::<Vec<_>>().join("\n"))};
                                    offer.copies.splice(..offer.copies.len().min(1),[name]);
                                    offer.copies
                                }));
                                let name=StoredValue::new_local(subject.label.clone());
                                view! {
                                    if move ||expandable {
                                        MenuSeparator()
                                        MenuItem(shortcut=if open {"left"}else{"right"},on_select=UnsyncCallback::new(move |()|state.update(|s|s.set_expanded(&key.get_value(),!open)))) {{if open {"Collapse"}else{"Expand"}}}
                                        for unfold in move ||[true,false],key=|b:&bool|*b {
                                            MenuItem(shortcut=if unfold {"alt-right"}else{"alt-left"},on_select=UnsyncCallback::new(move |()|with_machines(sources,|machines|state.update(|s|s.expand_branch(machines,&key.get_value(),unfold))))) {{if unfold {"Expand All"}else{"Collapse All"}}}
                                        }
                                    }
                                    MenuSeparator()
                                    if move ||host.with_value(Option::is_some) {
                                        MenuItem(on_select=UnsyncCallback::new(move |()|if let Some((id,_))=host.get_value(){sources.with_value(|items|if let Some((target,_))=items.iter().find(|(h,_)|h.as_ref().map_or("",|h|&h.name)==id){model.switch(target.clone());model.page.set(Page::Overview);});})) {{crate::toolbar::glyph!("server")} {host.with_value(|h|h.as_ref().map(|(_,name)|format!("Show {name}")).unwrap_or_default())}}
                                        MenuSeparator()
                                    }
                                    for copy in move ||copies.clone(),key=|c:&(&str,String)|c.0 {
                                        MenuItem(on_select=UnsyncCallback::new(move |()|clipboard.get_value().set_text(ClipboardKind::Standard,copy.1.clone()))) {{crate::toolbar::glyph!("copy")} text {{copy.0}}}
                                    }
                                    if move ||single {
                                        MenuSeparator()
                                        MenuItem(on_select=UnsyncCallback::new(move |()|{model.finder.set(true);model.query.set(name.get_value());})) {{crate::toolbar::glyph!("search")} text {"Find by This Name"}}
                                    }
                                }
                            }))}
                        }
                    }
                    if move ||pending.with(Option::is_some) {
                        Dialog(default_open=true,on_open_change=UnsyncCallback::new(move |open:bool|if !open {pending.set(None)})) {
                            DialogContent(class="syswatch-dialog",dismiss_control=false) {column(class="settings-panel signal-confirmation",class:dark=move ||model.dark(),class:light=move ||model.light()) {
                                text(class="title") {{move ||confirmation.with(|q|q.as_ref().map(|q|q.0.clone()).unwrap_or_default())}}
                                box(class="signal-question") {
                                    text(class="signal-targets") {{move ||confirmation.with(|q|q.as_ref().map(|q|q.1.clone()).unwrap_or_default())}}
                                    text {{move ||confirmation.with(|q|q.as_ref().map(|q|format!(" {}",q.2)).unwrap_or_default())}}
                                }
                                row(class="signal-actions") {spacer() control(class="button signal-cancel",tabindex=Focus::Sequential,on:click=move |_|pending.set(None)) {"Cancel"}
                                    control(class="button signal-send",class:destructive=move ||pending.with(|p|p.as_ref().is_some_and(|(sig,_)|*sig!=ProcessSignal::Resume)),tabindex=Focus::Sequential,on:click=move |_|if let Some((signal,groups))=pending.try_update(Option::take).flatten(){send(signal,groups)}) {{move ||pending.with(|p|p.as_ref().map(|(sig,_)|{let words=words(*sig);words.asking.strip_suffix(" to").unwrap_or(words.label)}).unwrap_or_default())}}
                                }
                            }}
                        }
                    }
                }
            }
            if move ||model.details.get() {
                {crate::processes::splitter(model,pane)}
                column(class="details-panel fleet-details",class:with_tree=move ||table.with(|(t,_)|!t.details.tree.is_empty()),node_ref=pane,style:width=move ||Some(format!("{}px",model.details_width.get()))) {
                    {move ||table.with(|(t,_)| {
                        let d=&t.details;
                        let machine=d.machine.clone();
                        let source=sources.with_value(|sources|sources.iter().find(|(host,_)|host.as_ref().map(|h|h.name.as_str()).unwrap_or("")==machine.as_deref().unwrap_or("")).map(|(_,m)|*m));
                        let tree=StoredValue::new_local(d.tree.clone());
                        let machine=StoredValue::new_local(machine);
                        let kind=d.kind;
                        let clipboard=use_clipboard();
                        let parts=d.machines.clone();
                        view! {column(class="details-content") {
                            row(class="kind") {{d.icon.map(|icon|view!{text(class="detail-icon") {{icon.to_string()}}})} text(class="title ellipsis") {{d.title.clone()}} spacer() text(class="muted") {{kind.name()}} {crate::processes::info(kind.meaning())}}
                            {crate::dashboard::process_history(source.zip(d.key.clone()), d.used.clone())}
                            {d.command().map(|command|crate::processes::copy_line("Command",command.to_owned(),clipboard.clone()).into_view())}
                            for part in move ||parts.clone(),key=|p:&syswatch_core::procs::Part|p.id.clone() {
                                row(class="machine-share") {text {{part.name}} spacer() text {{part.row.cpu.text.to_string()}} text {{part.row.memory.text.to_string()}}}
                            }
                            if move || tree.with_value(|rows|!rows.is_empty()) {
                                {crate::processes::detail_tree(tree,folds,source,move |key|{model.query.set(String::new());model.finder.set(false);reveal(sources,state,syswatch_core::fleet::Key::Row(machine.get_value().unwrap_or_default(),key));})}
                            }
                            {(d.tree.is_empty() && d.machines.is_empty()).then(||crate::processes::detail_facts(d,clipboard).into_view())}
                        }}
                    })}
                    {crate::sessions::view(session_query,model.synthetic)}
                }
            }
        }
    }}
}

fn host_width(label: &str) -> usize {
    let heading = (label.chars().count() * 66).div_ceil(10);
    (heading + 32).max(64) + 7
}

fn heading(
    model: Model,
    state: RwSignal<State, LocalStorage>,
    label: String,
    by: Sort,
    host: Option<(String, Memo<bool>)>,
    tip: &'static str,
    node: NodeRef,
) -> impl IntoView {
    let class = match by {
        Sort::Tiers => "name",
        Sort::Cpu if host.is_none() => "metric busiest",
        _ => "metric",
    };
    let width = host
        .as_ref()
        .map(|(_, charted)| (host_width(&label), *charted));
    let host = host.map(|(id, _)| id);
    let order = StoredValue::new_local(syswatch_core::order::HostSort { by, host });
    let active = move || by != Sort::Tiers && state.with(|s| order.with_value(|o| s.sort == *o));
    view! {row(class=class,class="header-cell",node_ref=node,style:flex-basis=move ||width.map(|(width,charted)| format!("{}px", width + if charted.get(){88}else{0}))) {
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

fn capacity(used: u64, total: u64) -> String {
    let (used, total) = (format::bytes(used), format::bytes(total));
    let used = used
        .rsplit_once(' ')
        .filter(|(_, unit)| {
            total
                .rsplit_once(' ')
                .is_some_and(|(_, other)| unit == &other)
        })
        .map_or(used.as_str(), |(number, _)| number);
    format!("{used} of {total}")
}

fn tile(model: Model, (host, source): (Option<Host>, Model)) -> impl IntoView {
    let reconnect = StoredValue::new_local(host.clone());
    let is_remote = host.is_some();
    let name = host.as_ref().map(|h| h.name.clone());
    let data = Memo::new(move |_| {
        source.monitor.with(|monitor| {
            monitor.shown().map(|(snap, history)| {
                syswatch_core::panels::HostPanel::new(
                    snap,
                    history,
                    if model.chart_style.get().bar().is_some() {
                        600
                    } else {
                        100
                    },
                )
            })
        })
    });
    let caption = move |label, value: fn(&syswatch_core::panels::HostPanel) -> String| {
        let severity = Memo::new(move |_| {
            data.with(|p| {
                p.as_ref()
                    .filter(|_| label == "CPU")
                    .map(|p| syswatch_core::tone::Tone::cpu(p.usage))
            })
        });
        view! {row(class="tile-caption") {box(class="legend-square",class=match label { "CPU"=>"tile-cpu","Memory"=>"tile-memory","Download"=>"tile-network","Upload"=>"tile-upload",_=>"hidden" }) text(class="muted") { {label} } spacer() text(class:critical=move ||severity.get()==Some(syswatch_core::tone::Tone::Critical),class:warning=move ||severity.get()==Some(syswatch_core::tone::Tone::Warn)) {{move ||data.with(|p|p.as_ref().map(value).unwrap_or_default())}}}}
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
                let height = f64::from(cx.size.height.0);
                let bar = model.chart_style.get().bar();
                data.with(|panel| {
                    let Some(p) = panel else { return };
                    let series = match page {
                        Page::Cpu => &p.cpu,
                        Page::Memory => &p.memory,
                        _ => &p.down,
                    };
                    let extent = if page == Page::Network {
                        height / 2.
                    } else {
                        height
                    };
                    let light = model.light();
                    let (primary, secondary) = crate::dashboard::chart_hues(page, light);
                    crate::dashboard::chart_grid(cx, light, 0.6);
                    crate::dashboard::trace(
                        cx,
                        series,
                        bar,
                        None,
                        extent,
                        Some(crate::dashboard::rgb(primary)),
                        false,
                    );
                    if page == Page::Network {
                        crate::dashboard::trace(
                            cx,
                            &p.up,
                            bar,
                            None,
                            extent,
                            Some(crate::dashboard::rgb(secondary)),
                            true,
                        );
                    }
                });
            })
            .into_view()
    };
    view! {control(class="fleet-tile",on:click=move |_|{model.switch(host.clone());model.page.set(Page::Overview);}) {
        row(class="tile-title") {{if is_remote {crate::toolbar::glyph!("server")}else{crate::toolbar::glyph!("monitor")}} text(class="section-title") {{move ||name.clone().unwrap_or_else(||source.monitor.with(|m|m.host().map(|s|s.host.hostname.clone()).unwrap_or_else(||"This Computer".into())))}}}
        if move ||data.with(Option::is_some) {
            column(class="tile-reading"){ {caption("CPU",|p|format!("{:.0}%",p.usage))}
            {chart(Page::Cpu)} }
            column(class="tile-reading"){ {caption("Memory",|p|capacity(p.used,p.total))}
            {chart(Page::Memory)} }
            column(class="tile-reading"){ {caption("Download",|p|format::rate(p.down.current))}
            {caption("Upload",|p|format::rate(p.up.current))}
            {chart(Page::Network)} }
            if move ||data.with(|p|p.as_ref().is_some_and(|p|p.fullest.is_some())) {
                column(class="tile-reading tile-capacity") {
                    row(class="tile-caption") {
                        text {{move ||data.with(|p|p.as_ref()?.fullest.as_ref().map(|v|format!("Disk {}",v.mount))).unwrap_or_default()}}
                        spacer()
                        text(class="muted") {{move ||data.with(|p|p.as_ref()?.fullest.as_ref().map(|v|capacity(v.used,v.total))).unwrap_or_default()}}
                    }
                    {crate::dashboard::meter(move ||data.with(|p|p.as_ref().and_then(|p|p.fullest.as_ref()).map_or(0.,|v|v.usage/100.)),0.85)}
                }
            }
        } else {
            if move ||source.status.with(|s|!s.is_empty()&&!s.ends_with('…')) {
                text(class="warning") {"Not connected"} text(class="muted") {{move ||source.status.get()}}
                control(class="button",on:click=move |e|{e.stop_propagation();model.switch(reconnect.get_value());model.page.set(Page::Overview);}) {"Connect"}
            } else {text(class="muted") {{move ||source.status.get()}}}
        }
    }}
}

type OrderedSources = Memo<Vec<Option<RwSignal<crate::state::Monitor, LocalStorage>>>>;

struct FleetDecorations {
    ordered_sources: OrderedSources,
    charted: Memo<bool>,
    name_width: Memo<f32>,
    path: Memo<Vec<bool>>,
    ending: Memo<Option<syswatch_core::signal::termination::Termination>>,
    sections: crate::processes::HoverSections,
}

fn fleet_row(
    model: Model,
    index: usize,
    table: FleetTable,
    state: RwSignal<State, LocalStorage>,
    widths: Memo<Vec<String>>,
    compact: Memo<bool>,
    decorations: FleetDecorations,
) -> impl IntoView {
    let FleetDecorations {
        path,
        ending,
        sections,
        ordered_sources,
        charted,
        name_width,
    } = decorations;
    let group = Memo::new(move |_| sections.at(index));
    let item = Memo::new(move |_| table.with(|(t, _)| t.rows.get(index).cloned()));
    let node = NodeRef::new();
    let menu = zgui_ui::context_menu::ContextMenuPlace::current();
    let primary = Memo::new(move |_| table.with(|(t, _)| t.selected == Some(index)));
    crate::processes::track_selection(model, node, menu, primary, move || index < 2);
    let selected = move || table.with(|(t, _)| t.chosen.contains(&index));
    let choose = move |modifiers: Modifiers| {
        table.with_untracked(|(t, _)| {
            if let Some(row) = t.rows.get(index) {
                state.update(|s| {
                    if modifiers.contains(Modifiers::SHIFT) {
                        s.extend(t, index);
                    } else if modifiers.contains(Modifiers::META)
                        || modifiers.contains(Modifiers::CONTROL)
                    {
                        s.flip(row.key.clone());
                    } else {
                        s.choose(row.key.clone());
                    }
                });
            }
        });
    };
    view! {
        if move ||item.with(|r|r.as_ref().is_some_and(|r|r.section.is_some())) {
            row(class="fleet-row fleet-section section",on:pointer_enter=move |_|sections.over.set(group.get_untracked()),on:pointer_leave=move |_|sections.over.set(None)) {
                row(class="name section-name",class:within=move ||item.with(|v|v.as_ref().and_then(|r|r.section.as_ref()).is_some_and(|s|s.within))) {box(class="section-rule") text {{move ||item.with(|r|r.as_ref().and_then(|r|r.section.as_ref()).map(|s|s.title.clone()).unwrap_or_default())}} box(class="section-tail")}
                spacer(class="count") spacer(class="metric")
                if move ||compact.get() {spacer(class="metric busiest")} else {
                    for index in move ||widths.with(|w|0..w.len()),key=|i:&usize|*i {spacer(class="metric",style:flex-basis=move ||widths.with(|w|w.get(index).cloned()))}
                }
                spacer(class="metric")
            }
        }
        control(class="fleet-row process-fleet",node_ref=node,class:section_lit=move ||sections.lit(group),on:pointer_enter=move |_|sections.over.set(group.get_untracked()),on:pointer_leave=move |_|sections.over.set(None),class:selected=selected,on:pointer_down=move |e|if e.button==Some(zgui::vocab::PointerButton::Secondary) && !table.with_untracked(|(t,_)|t.chosen.contains(&index)){choose(Modifiers::default())},on:click=move |e|choose(e.modifiers)) {
            row(class="name branch-name",class:has_branch=move ||item.with(|r|r.as_ref().is_some_and(|r|r.expandable))) {
                {move ||crate::processes::guides(path.get())}
                if move || item.with(|r|r.as_ref().is_some_and(|r|r.expandable)) {
                    control(class="disclosure",tabindex=Focus::Sequential,a11y:label="Expand or collapse",on:click=move |e| {
                        e.stop_propagation();
                        item.with_untracked(|row| if let Some(r)=row {state.update(|s|s.set_expanded(&r.key,!r.expanded));});
                    }) {
                        if move ||item.with(|r|r.as_ref().is_some_and(|r|r.expanded)) {spacer(class="branch-stem")}
                        Icon(icon=Signal::derive_local(move ||item.with(|r|if r.as_ref().is_some_and(|r|r.expanded){CHEVRON_DOWN}else{CHEVRON_RIGHT})),class="tiny")
                    }
                } else {
                    spacer(class="disclosure")
                }
                text(
                    class="icon",
                    class:muted=move ||item.with(|r|r.as_ref().is_some_and(|r|r.tone()==Tone::Idle)),
                    class:critical=move ||item.with(|r|r.as_ref().is_some_and(|r|r.tone()==Tone::Critical))
                ) {{move || item.with(|r|r.as_ref().map(|r|r.icon.to_string()).unwrap_or_default())}}
                row(class="fleet-label") {
                    {move || item.with(|r|r.as_ref().map(|r| {
                        // Reserve room for the row inset, disclosure, icon and tree guides.
                        let available = name_width.get() - 55.0 - 18.0 * r.depth as f32;
                        let room = (available / crate::processes::NAME_ADVANCE).max(1.0) as usize;
                        crate::processes::fitted_label(&r.label, &r.marks, room)
                            .into_iter()
                            .map(|span| crate::processes::label_span(span).into_view())
                            .collect::<Vec<_>>()
                    }))}
                }
                {crate::processes::termination_mark(ending)}
            }
            text(class="count muted") {{move ||item.with(|r|r.as_ref().map(|r|r.count.to_string()).unwrap_or_default())}}
            text(class="metric muted") {{move ||item.with(|r|r.as_ref().and_then(|r|r.age).map(format::short_age).unwrap_or_default())}}
            if move || compact.get() {text(class="metric busiest") {{move ||item.with(|r|r.as_ref().and_then(|r|r.busiest()).and_then(|(i,v)|table.with(|(_,hosts)|Some(if v.cpu.is_some_and(|v|v<0.5){v.text.clone()}else{format!("{} {}",hosts.get(i)?.1,v.text)}))).unwrap_or_default())}}
            } else {for index in move ||item.with(|r|0..r.as_ref().map_or(0,|r|r.cpu.len())),key=|i:&usize|*i {
                {{
                    let load = Memo::new(move |_| {
                        item.with(|row| {
                            let share = row.as_ref()?.cpu.get(index)?.as_ref()?;
                            Some(match share.tone {
                                Tone::Good => Tone::label(share.cpu),
                                tone => tone,
                            })
                        })
                    });
                    view! {
                        row(class="metric fleet-reading",style:flex-basis=move ||widths.with(|w|w.get(index).cloned())) {
                            text(class:critical=move ||load.get()==Some(Tone::Critical),
                                class:warning=move ||load.get()==Some(Tone::Warn),
                                class:idle_label=move ||load.get()==Some(Tone::Idle),
                                class:muted=move ||load.get()==Some(Tone::Muted)) {{move ||item.with(|r|r.as_ref().and_then(|r|r.cpu.get(index)?.as_ref()).map(|v|v.text.clone()).unwrap_or_default())}}
                            if move ||charted.get() {{fleet_chart(model,item,ordered_sources,Some(index))}}
                        }
                    }
                }}
            }
            }
            row(class="metric fleet-reading") {
                text(class:memory_value=move ||item.with(|r|r.as_ref().is_some_and(|r|r.memory.tone==Tone::Memory)),
                    class:muted=move ||item.with(|r|r.as_ref().is_some_and(|r|r.memory.tone==Tone::Muted))) {{move ||item.with(|r|r.as_ref().map(|r|r.memory.text.to_string()).unwrap_or_default())}}
                if move ||charted.get() {{fleet_chart(model,item,ordered_sources,None)}}
            }
        }
    }
}

fn fleet_chart(
    model: Model,
    row: Memo<Option<syswatch_core::fleet::Row>>,
    sources: OrderedSources,
    cpu: Option<usize>,
) -> impl IntoView {
    use syswatch_core::panels::RowUse;
    zgui::elements::canvas()
        .class("row-spark")
        .class(if cpu.is_some() {
            "cpu-spark"
        } else {
            "memory-spark"
        })
        .draw(move |cx| {
            let series = row.with(|row| {
                sources.with(|sources| {
                    let row = row.as_ref()?;
                    if let Some(index) = cpu {
                        let monitor = sources.get(index)?.as_ref()?.read();
                        return Some(RowUse::cpu(
                            monitor.shown()?.1,
                            row.own.get(index)?.as_ref()?,
                        ));
                    }
                    let monitors = sources
                        .iter()
                        .zip(&row.own)
                        .filter_map(|(source, key)| Some((source.as_ref()?.read(), key.as_ref()?)))
                        .collect::<Vec<_>>();
                    let parts = monitors
                        .iter()
                        .filter_map(|(m, key)| {
                            let (snapshot, history) = m.shown()?;
                            Some((history, *key, snapshot.mem.total_bytes))
                        })
                        .collect::<Vec<_>>();
                    Some(RowUse::memory_together(&parts))
                })
            });
            if let Some(series) = series {
                crate::dashboard::trace(
                    cx,
                    &series,
                    model.chart_style.get().bar().map(|_| 1),
                    None,
                    f64::from(cx.size.height.0),
                    None,
                    false,
                );
            }
        })
        .into_view()
}
