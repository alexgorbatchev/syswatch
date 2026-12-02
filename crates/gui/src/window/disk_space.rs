//! Live, read-only inspection of the selected machine's files.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ely_core::buttons::{Button, ButtonVariant};
use ely_core::forms::{Input, InputEvent, TextInput};
use ely_core::theme::{ActiveTheme as _, ControlSize};
use gpui::{
    div, prelude::*, px, relative, AnyElement, App, Context, Entity, EventEmitter, Render,
    ScrollHandle, Task, Window,
};
use syswatch_core::collect::scrubbed;
use syswatch_core::disk_space::{self, Usage};
use syswatch_core::format;
use syswatch_core::remote::askpass::Prompt;
use syswatch_core::remote::{Host, Ssh};

use crate::components::{marked, quiet, scrolled, Panel};
use crate::layout::GAP;
use crate::monitor::Monitor;
use crate::theme::Hue;

const PAGE: usize = 30;
const MAP_HEIGHT: f32 = 240.;

pub(super) struct Back;

pub(super) struct Analysis {
    host: Option<Host>,
    ssh: Ssh,
    monitor: Entity<Monitor>,
    input: Entity<TextInput>,
    pending: Option<Pending>,
    error: Option<String>,
    usage: Option<(String, Usage)>,
    folder: usize,
    page: usize,
    scroll: ScrollHandle,
}

struct Pending {
    stop: Arc<AtomicBool>,
    prompts: Vec<u64>,
    _task: Task<()>,
}

enum ScanEvent {
    Ask(Prompt),
    Done(String, std::io::Result<Usage>),
}

impl EventEmitter<Back> for Analysis {}

impl Analysis {
    pub fn editing(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus().is_focused(window)
    }

    pub fn new(
        host: Option<Host>,
        ssh: Ssh,
        monitor: Entity<Monitor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut input = TextInput::new(window, cx)
                .placeholder("~")
                .label("Folder to scan");
            input.set_text("~", cx);
            input
        });
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Submit) {
                this.scan(cx);
            }
        })
        .detach();
        cx.on_app_quit(|this, _| {
            this.cancel();
            std::future::ready(())
        })
        .detach();
        Self {
            host,
            ssh,
            monitor,
            input,
            pending: None,
            error: None,
            usage: None,
            folder: 0,
            page: 0,
            scroll: ScrollHandle::new(),
        }
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        let input = self.input.read(cx).text();
        let scope = if input.is_empty() {
            "~".into()
        } else {
            input.to_string()
        };
        let host = self.host.clone();
        let ssh = self.ssh.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);
        let (send, events) = async_channel::unbounded();
        std::thread::spawn(move || {
            let result = match host {
                Some(host) => {
                    let ask = send.clone();
                    disk_space::ssh(&ssh, &host, &scope, &stop_worker, move |prompt| {
                        let _ = ask.try_send(ScanEvent::Ask(prompt));
                    })
                }
                None => disk_space::local(&scope, &stop_worker),
            };
            let _ = send.try_send(ScanEvent::Done(scope, result));
        });
        let task = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let updated = this.update(cx, |this, cx| match event {
                    ScanEvent::Ask(prompt) => {
                        let Some(pending) = &mut this.pending else {
                            return;
                        };
                        if !pending.stop.load(Ordering::Relaxed) {
                            let id = this
                                .monitor
                                .update(cx, |monitor, cx| monitor.queue_prompt(prompt, cx));
                            pending.prompts.push(id);
                        }
                    }
                    ScanEvent::Done(scope, result) => this.finished(scope, result, cx),
                });
                if updated.is_err() {
                    break;
                }
            }
        });
        self.error = None;
        self.pending = Some(Pending {
            stop,
            prompts: Vec::new(),
            _task: task,
        });
        cx.notify();
    }

    fn finished(&mut self, scope: String, result: std::io::Result<Usage>, cx: &mut Context<Self>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        self.monitor.update(cx, |monitor, cx| {
            monitor.clear_prompts(&pending.prompts, cx)
        });
        if !pending.stop.load(Ordering::Relaxed) {
            match result {
                Ok(usage) => {
                    self.usage = Some((scrubbed(scope), usage));
                    self.drill(0, cx);
                }
                Err(error) => self.error = Some(scrubbed(error.to_string())),
            }
        }
        cx.notify();
    }

    fn cancel(&mut self) {
        if let Some(pending) = &self.pending {
            pending.stop.store(true, Ordering::Relaxed);
        }
    }

    fn drill(&mut self, at: usize, cx: &mut Context<Self>) {
        self.folder = at;
        self.page = 0;
        self.scroll = ScrollHandle::new();
        cx.notify();
    }

    fn results(
        &self,
        scope: &str,
        usage: &Usage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let folder = &usage.entries[self.folder];
        let colors = &cx.theme().colors;
        let aspect = f32::from(window.viewport_size().width - GAP * 4.) / MAP_HEIGHT;
        let tiles = usage.tiles(self.folder, aspect);
        let mut map = div()
            .relative()
            .w_full()
            .h(px(MAP_HEIGHT))
            .overflow_hidden()
            .rounded_md();
        for (index, tile) in tiles.into_iter().enumerate() {
            let entry = tile.entry.map(|at| &usage.entries[at]);
            let target = tile.entry.filter(|&at| usage.entries[at].directory);
            let tint = if entry.is_none() {
                colors.fg_subtle
            } else {
                [Hue::Read, Hue::Write, Hue::Down, Hue::Up][index % 4].color(colors)
            };
            let [x, y, width, height] = tile.bounds;
            let mut cell = div()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .w(relative(width))
                .h(relative(height))
                .border_1()
                .border_color(colors.surface)
                .bg(tint.opacity(0.22))
                .overflow_hidden();
            if width * aspect * MAP_HEIGHT >= 68. && height * MAP_HEIGHT >= 28. {
                cell = cell
                    .px_2()
                    .py_1()
                    .child(label(
                        entry.map_or("Other usage", |entry| &entry.name).to_owned(),
                    ))
                    .when(height * MAP_HEIGHT >= 49., |cell| {
                        cell.child(quiet(format::bytes(tile.bytes), cx))
                    });
            }
            map = map.child(
                cell.id(("space-tile", index))
                    .when_some(target, |cell, at| {
                        cell.cursor_pointer()
                            .hover(|style| style.bg(tint.opacity(0.35)))
                            .on_click(cx.listener(move |this, _, _, cx| this.drill(at, cx)))
                    }),
            );
        }

        let start = self.page * PAGE;
        let end = (start + PAGE).min(folder.children.len());
        let rows = folder.children[start..end].iter().map(|&at| {
            let entry = &usage.entries[at];
            let name = if entry.directory {
                format!("{}/", entry.name)
            } else {
                entry.name.clone()
            };
            div()
                .id(("space-row", at))
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(colors.border)
                .child(label(name))
                .child(quiet(format::bytes(entry.bytes), cx).flex_none())
                .when(entry.directory, |row| {
                    row.debug_selector(|| "space-directory".into())
                        .cursor_pointer()
                        .hover(|style| style.bg(colors.focus.opacity(0.1)))
                        .on_click(cx.listener(move |this, _, _, cx| this.drill(at, cx)))
                })
        });

        div()
            .flex()
            .flex_col()
            .gap(GAP)
            .child(
                Panel::new("Allocated space")
                    .note(format::bytes(folder.bytes))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children(folder.parent.map(|parent| {
                                marked("space-up").child(button("space-up", "Up").on_click(
                                    cx.listener(move |this, _, _, cx| this.drill(parent, cx)),
                                ))
                            }))
                            .child(label(usage.path(self.folder, scope))),
                    )
                    .when(usage.partial, |panel| {
                        panel.child(quiet(
                            "Partial results. Some entries could not be read.",
                            cx,
                        ))
                    })
                    .when(folder.bytes > 0, |panel| panel.child(map)),
            )
            .child(
                Panel::new("Contents")
                    .note(folder.children.len().to_string())
                    .when(folder.children.is_empty(), |panel| {
                        panel.child(quiet("No entries", cx))
                    })
                    .children(rows)
                    .when(folder.children.len() > PAGE, |panel| {
                        panel.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    button("space-prev", "Previous")
                                        .disabled(start == 0)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.page = this.page.saturating_sub(1);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("space-next", "Next")
                                        .disabled(end == folder.children.len())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.page += 1;
                                            cx.notify();
                                        })),
                                )
                                .child(quiet(
                                    format!("{}–{} of {}", start + 1, end, folder.children.len()),
                                    cx,
                                )),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Drop for Analysis {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Render for Analysis {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scan = match &self.pending {
            None => {
                button("space-scan", "Scan").on_click(cx.listener(|this, _, _, cx| this.scan(cx)))
            }
            Some(pending) => button("space-cancel", "Cancel")
                .disabled(pending.stop.load(Ordering::Relaxed))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.cancel();
                    cx.notify();
                })),
        };
        let status = self.error.as_deref().or_else(|| {
            self.pending.as_ref().map(|pending| {
                if pending.stop.load(Ordering::Relaxed) {
                    "Cancelling scan…"
                } else {
                    "Scanning folder…"
                }
            })
        });
        let header = Panel::new("Disk space")
            .trailing(button("space-back", "Disk activity").on_click(cx.listener(
                |this, _, _, cx| {
                    this.cancel();
                    cx.emit(Back);
                },
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        marked("space-input")
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.input)),
                    )
                    .child(marked("space-action").child(scan)),
            )
            .children(status.map(|status| quiet(status.to_owned(), cx)));
        let results = self
            .usage
            .as_ref()
            .map(|(scope, usage)| self.results(scope, usage, window, cx));
        scrolled(
            "disk-space",
            &self.scroll,
            div()
                .flex()
                .flex_col()
                .gap(GAP)
                .p(GAP)
                .child(header)
                .children(results),
        )
    }
}

fn button(id: &'static str, text: &'static str) -> Button {
    Button::new(id, text)
        .variant(ButtonVariant::Secondary)
        .size(ControlSize::Sm)
}

fn label(text: String) -> gpui::Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .child(text)
}
