use crate::{Model, Page};
use std::path::{Component, Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use syswatch_core::{
    disk_space::{self, Usage},
    format,
    remote::askpass::Prompt,
};
use zgui::prelude::*;
use zgui_ui::prelude::InputProps;
use zgui_ui_icons::{prelude::*, set::chevron::CHEVRON_RIGHT};

enum ScanEvent {
    Progress(disk_space::Update),
    Authenticate(Prompt),
    Finished(std::io::Result<()>),
}

#[derive(Clone, Copy)]
struct Scan {
    scope: RwSignal<String, LocalStorage>,
    current: RwSignal<PathBuf, LocalStorage>,
    usage: RwSignal<Usage, LocalStorage>,
    running: RwSignal<bool>,
    stop: RwSignal<Arc<AtomicBool>>,
    error: RwSignal<String>,
    limit: RwSignal<usize>,
}

impl Scan {
    fn start(self, model: Model, scope: PathBuf) {
        self.stop
            .with_untracked(|stop| stop.store(true, Ordering::Relaxed));
        self.current.set(scope.clone());
        self.scope.set(scope.to_string_lossy().into_owned());
        self.usage.set(Usage::default());
        self.running.set(true);
        self.error.set(String::new());
        self.limit.set(30);
        let stop = Arc::new(AtomicBool::new(false));
        self.stop.set(stop.clone());
        let host = model.selected_host.get_untracked();
        let (send, recv) = async_channel::bounded(2);
        let synthetic = model.synthetic;
        let worker_stop = stop.clone();
        std::thread::spawn(move || {
            let publish = |update| {
                let _ = send.send_blocking(ScanEvent::Progress(update));
            };
            let run = || {
                if synthetic {
                    let directory = tempfile::tempdir()?;
                    crate::demo::disk_usage(directory.path())?;
                    let path = demo_path(directory.path(), &scope)?;
                    disk_space::local(&path, &worker_stop, publish)
                } else if let Some(host) = host {
                    let questions = send.clone();
                    disk_space::ssh(
                        &crate::access::ssh(),
                        &host,
                        &scope,
                        &worker_stop,
                        publish,
                        move |prompt| {
                            let _ = questions.send_blocking(ScanEvent::Authenticate(prompt));
                        },
                    )
                } else {
                    disk_space::local(&scope, &worker_stop, publish)
                }
            };
            let _ = send.send_blocking(ScanEvent::Finished(run()));
        });
        spawn_local(async move {
            while let Ok(event) = recv.recv().await {
                if !self
                    .stop
                    .try_with_untracked(|current| Arc::ptr_eq(current, &stop))
                    .unwrap_or(false)
                {
                    break;
                }
                match event {
                    ScanEvent::Progress(update) => self.usage.update(|u| {
                        u.apply(update);
                        u.rank(self.limit.get_untracked());
                    }),
                    ScanEvent::Authenticate(prompt) => {
                        if !stop.load(Ordering::Relaxed)
                            && model.prompt.with_untracked(Option::is_none)
                        {
                            model.prompt.set(Some(prompt));
                        }
                    }
                    ScanEvent::Finished(finished) => {
                        if let Err(e) = finished {
                            self.error
                                .set(syswatch_core::collect::scrubbed(e.to_string()));
                        }
                        self.running.set(false);
                        break;
                    }
                }
            }
        });
    }
}

fn demo_path(root: &Path, scope: &Path) -> std::io::Result<PathBuf> {
    let relative = scope.strip_prefix("~").unwrap_or(scope);
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(std::io::Error::other("Choose a folder in the demo home."));
    }
    Ok(root.join(relative))
}

pub fn view(model: Model) -> impl IntoView {
    let scan = Scan {
        scope: RwSignal::new_local("~".into()),
        current: RwSignal::new_local(PathBuf::from("~")),
        usage: RwSignal::new_local(Usage::default()),
        running: RwSignal::new(false),
        stop: RwSignal::new(Arc::new(AtomicBool::new(false))),
        error: RwSignal::new(String::new()),
        limit: RwSignal::new(30),
    };
    let cancel = move || {
        scan.stop
            .with_untracked(|stop| stop.store(true, Ordering::Relaxed))
    };
    zgui::reactive::on_cleanup_local(cancel);
    let names = Memo::new(move |_| {
        scan.usage.with(|u| {
            u.ranked()
                .iter()
                .map(|&i| {
                    let e = &u.entries[i];
                    (
                        e.component.clone(),
                        e.name.clone(),
                        e.directory,
                        e.bytes,
                        e.modified,
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    let map = NodeRef::new();
    let size = map.observe_content_size();
    let scale = use_window().scale();
    let width = Memo::new(move |_| size.get().width.0 / scale.get());
    let tiles = Memo::new(move |_| {
        scan.usage.with(|usage| {
            usage
                .tiles((width.get() / 240.).max(0.01))
                .into_iter()
                .map(|tile| {
                    let entry = tile.entry.map(|index| &usage.entries[index]);
                    (
                        tile.bounds.map(f32::to_bits),
                        entry.map(|e| e.name.clone()),
                        tile.bytes,
                        entry.filter(|e| e.directory).map(|e| e.component.clone()),
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    view! {column(class="subsystem disk-analysis") {
        column(class="subsystem-readings scan-heading") {
            row(class="toolbar") {text(class="title") {"Disk space"} spacer()
                control(class="button",on:click=move |_|model.page.set(Page::Disk)) {"Disk activity"}}
            row(class="toolbar scan-controls") {
                if move || scan.current.with(|p|p.parent().is_some_and(|p|!p.as_os_str().is_empty())) {
                    control(class="button",on:click=move |_| {if let Some(p)=scan.current.get_untracked().parent(){scan.start(model,p.to_owned());}}) {"Up"}
                }
                Input(value=scan.scope,label="Folder to scan")
                control(class="button",on:click=move |_| {if scan.running.get_untracked(){cancel()}else{let scope=scan.scope.get_untracked();scan.start(model,if scope.is_empty(){"~".into()}else{scope.into()});}}) {{move || if scan.running.get() {"Cancel"} else {"Scan"}}}
            }
            if move ||!scan.error.with(String::is_empty) {text(class="critical") {{move ||scan.error.get()}}}
        }
        if move || !names.with(Vec::is_empty) {
            column(class="subsystem-readings") {
                row(class="reading-head") {text(class="title") {"Allocated space"} spacer() text(class="muted") {{move ||scan.usage.with(|u|format::bytes(u.bytes))}}}
                box(class="disk-map",node_ref=map) {
                    for tile in move ||tiles.get(),key=|t:&MapTile|t.clone() {
                        {map_tile(scan, model, tile, width)}
                    }
                }
            }
            column(class="subsystem-readings") {
                row(class="reading-head") {text(class="title") {"Contents"} spacer() text(class="muted") {{move ||scan.usage.with(|u|u.entries.len().to_string())}}}
                column(class="disk-entries") {
                    row(class="disk-entry disk-entry-header muted") {text {"Name"} spacer() text(class="disk-modified") {"Last modified"} text(class="disk-size") {"Size"}}
                    for entry in move ||names.get(),key=|e:&(std::ffi::OsString,String,bool,u64,i64)|e.clone() {
                        control(class="disk-entry",class:folder=entry.2,on:click=move |_|{if entry.2 {scan.start(model,scan.current.get_untracked().join(&entry.0));}}) {
                            row(class="disk-entry-name") {
                                box(class="disk-entry-icon") {if move ||entry.2 {Icon(icon=CHEVRON_RIGHT,class="tiny")}}
                                text(class="ellipsis") {{if entry.2 {format!("{}/",entry.1)} else {entry.1}}}
                            }
                            text(class="disk-modified muted") {{format::date_utc(entry.4).unwrap_or_else(||"—".into())}}
                            text(class="disk-size muted") {{format::bytes(entry.3)}}
                        }
                    }
                }
            }
        }
        if move || scan.usage.with(|u|u.entries.len()>scan.limit.get()) {
            control(class="button",on:click=move |_|{scan.limit.update(|n|*n+=30);scan.usage.update(|u|u.rank(scan.limit.get_untracked()));}) {"Show more"}
        }
    }}
}

type MapTile = ([u32; 4], Option<String>, u64, Option<std::ffi::OsString>);

fn map_tile(scan: Scan, model: Model, tile: MapTile, map_width: Memo<f32>) -> impl IntoView {
    let (bounds, name, bytes, directory) = tile;
    let other = name.is_none();
    let name = name.unwrap_or_else(|| "Other usage".into());
    let [x, y, width, height] = bounds.map(f32::from_bits);
    let percent = |share: f32| Some(format!("{}%", share * 100.));
    view! {
        control(class="map-tile",class:other=other,style:left=percent(x),style:top=percent(y),
            style:width=percent(width),style:height=percent(height),
            on:click=move |_| if let Some(folder)=&directory {scan.start(model,scan.current.get_untracked().join(folder));}) {
            if move ||width * map_width.get() >= 68. && height * 240. >= 28. {text {{name.clone()}} if move ||height * 240. >= 49. {text(class="muted") {{format::bytes(bytes)}}}}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn demo_scans_stay_inside_fixture() {
        let root = Path::new("/fixture");
        assert_eq!(
            demo_path(root, Path::new("~/Projects")).unwrap(),
            root.join("Projects")
        );
        for path in ["/etc", "~/../elsewhere", "../elsewhere"] {
            assert!(demo_path(root, Path::new(path)).is_err());
        }
    }
}
