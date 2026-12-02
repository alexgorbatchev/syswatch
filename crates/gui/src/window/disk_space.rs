//! Live, read-only inspection of the selected machine's files.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ely_core::buttons::{Button, ButtonVariant};
use ely_core::forms::{Input, InputEvent, TextInput};
use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, ControlSize, IconSize};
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
const MODIFIED_WIDTH: f32 = 112.;
const SIZE_WIDTH: f32 = 82.;

pub(super) struct Back;

pub(super) struct Analysis {
    host: Option<Host>,
    ssh: Ssh,
    monitor: Entity<Monitor>,
    input: Entity<TextInput>,
    pending: Option<Pending>,
    error: Option<String>,
    usage: Option<Usage>,
    scope: Option<PathBuf>,
    parents: Vec<Parent>,
    page: usize,
    scroll: ScrollHandle,
}

struct Parent {
    scope: PathBuf,
    usage: Usage,
    error: Option<String>,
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
    Update(disk_space::Update),
    Done(std::io::Result<()>),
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
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Submit => this.scan(cx),
            InputEvent::Changed => cx.notify(),
            _ => {}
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
            scope: None,
            parents: Vec::new(),
            page: 0,
            scroll: ScrollHandle::new(),
        }
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        let input = self.input.read(cx).text();
        let input = if input.is_empty() { "~" } else { input };
        if !self
            .scope
            .as_deref()
            .is_some_and(|scope| scope_label(scope) == input)
        {
            self.parents.clear();
            self.scope = Some(PathBuf::from(input));
        }
        self.start(cx);
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.cancel();
        self.clear_pending(cx);
        let scope = self.scope.clone().expect("scan scope is set");
        let host = self.host.clone();
        let ssh = self.ssh.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);
        let (send, events) = async_channel::bounded(2);
        std::thread::spawn(move || {
            let publish = |update| {
                let _ = send.send_blocking(ScanEvent::Update(update));
            };
            let result = match host {
                Some(host) => {
                    let ask = send.clone();
                    disk_space::ssh(&ssh, &host, &scope, &stop_worker, publish, move |prompt| {
                        let _ = ask.send_blocking(ScanEvent::Ask(prompt));
                    })
                }
                None => disk_space::local(&scope, &stop_worker, publish),
            };
            let _ = send.send_blocking(ScanEvent::Done(result));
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
                    ScanEvent::Update(update) => {
                        this.usage.get_or_insert_with(Usage::default).apply(update);
                        this.rank();
                        cx.notify();
                    }
                    ScanEvent::Done(result) => this.finished(result, cx),
                });
                if updated.is_err() {
                    break;
                }
            }
        });
        self.error = None;
        self.usage = None;
        self.page = 0;
        self.scroll = ScrollHandle::new();
        self.pending = Some(Pending {
            stop,
            prompts: Vec::new(),
            _task: task,
        });
        cx.notify();
    }

    fn clear_pending(&mut self, cx: &mut Context<Self>) -> Option<Pending> {
        let pending = self.pending.take()?;
        self.monitor.update(cx, |monitor, cx| {
            monitor.clear_prompts(&pending.prompts, cx)
        });
        Some(pending)
    }

    fn finished(&mut self, result: std::io::Result<()>, cx: &mut Context<Self>) {
        let Some(pending) = self.clear_pending(cx) else {
            return;
        };
        if pending.stop.load(Ordering::Relaxed) {
            self.error = Some("Scan cancelled.".into());
        } else if let Err(error) = result {
            self.error = Some(scrubbed(error.to_string()));
        }
        if let Some(error) = self.error.as_mut().filter(|_| self.usage.is_some()) {
            error.push_str(" Showing results collected so far.");
        }
        cx.notify();
    }

    fn cancel(&mut self) {
        if let Some(pending) = &self.pending {
            pending.stop.store(true, Ordering::Relaxed);
        }
    }

    fn drill(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(usage) = &self.usage else {
            return;
        };
        let Some(entry) = usage.entries.get(at).filter(|entry| entry.directory) else {
            return;
        };
        let scope = self.scope.take().expect("scan scope is set");
        let child = scope.join(&entry.component);
        let error = if self.pending.is_some() {
            Some("Scan interrupted. Showing results collected so far.".into())
        } else {
            self.error.take()
        };
        self.parents.push(Parent {
            scope,
            usage: self.usage.take().expect("parent has scan results"),
            error,
            page: self.page,
            scroll: self.scroll.clone(),
        });
        self.show_scope(child, cx);
        self.start(cx);
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        let Some(parent) = self.parents.pop() else {
            return;
        };
        self.cancel();
        self.clear_pending(cx);
        self.show_scope(parent.scope, cx);
        self.usage = Some(parent.usage);
        self.error = parent.error;
        self.page = parent.page;
        self.scroll = parent.scroll;
        cx.notify();
    }

    fn show_scope(&mut self, scope: PathBuf, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_text(scope_label(&scope), cx));
        self.scope = Some(scope);
    }

    fn rank(&mut self) {
        if let Some(usage) = &mut self.usage {
            usage.rank((self.page + 1) * PAGE);
        }
    }

    fn results(&self, usage: &Usage, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = &cx.theme().colors;
        let aspect = f32::from(window.viewport_size().width - GAP * 4.) / MAP_HEIGHT;
        let tiles = usage.tiles(aspect);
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
                cell.id(("space-tile", tile.entry.unwrap_or(usize::MAX)))
                    .when_some(target, |cell, at| {
                        cell.cursor_pointer()
                            .hover(|style| style.bg(tint.opacity(0.35)))
                            .on_click(cx.listener(move |this, _, _, cx| this.drill(at, cx)))
                    }),
            );
        }

        let start = self.page * PAGE;
        let end = (start + PAGE).min(usage.entries.len());
        let rows = usage.ranked()[start..end].iter().map(|&at| {
            let entry = &usage.entries[at];
            let name = if entry.directory {
                format!("{}/", entry.name)
            } else {
                entry.name.clone()
            };
            div()
                .id(("space-row", at))
                .debug_selector(|| {
                    if entry.directory {
                        "space-directory"
                    } else {
                        "space-file"
                    }
                    .into()
                })
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(colors.border)
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(14.)).flex_none().when(entry.directory, |slot| {
                            slot.child(
                                Icon::new(IconName::ChevronRight)
                                    .size(IconSize::Xs)
                                    .color(colors.fg_muted),
                            )
                        }))
                        .child(label(name)),
                )
                .child(column(
                    format::date_utc(entry.modified).unwrap_or_else(|| "—".into()),
                    MODIFIED_WIDTH,
                    cx,
                ))
                .child(column(format::bytes(entry.bytes), SIZE_WIDTH, cx))
                .when(entry.directory, |row| {
                    row.cursor_pointer()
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
                    .note(format::bytes(usage.bytes))
                    .when(usage.partial, |panel| {
                        panel.child(quiet(
                            "Partial results. Some entries could not be read.",
                            cx,
                        ))
                    })
                    .when(usage.bytes > 0, |panel| panel.child(map)),
            )
            .child(
                Panel::new("Contents")
                    .note(usage.entries.len().to_string())
                    .when(usage.entries.is_empty(), |panel| {
                        panel.child(quiet(
                            if self.pending.is_some() {
                                "Waiting for entries…"
                            } else {
                                "No entries"
                            },
                            cx,
                        ))
                    })
                    .when(!usage.entries.is_empty(), |panel| {
                        panel.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .px_2()
                                .py_1()
                                .border_b_1()
                                .border_color(colors.border)
                                .child(quiet("Name", cx).pl(px(22.)).flex_1().min_w_0())
                                .child(
                                    column("Last modified", MODIFIED_WIDTH, cx)
                                        .debug_selector(|| "space-modified-header".into()),
                                )
                                .child(column("Size", SIZE_WIDTH, cx)),
                        )
                    })
                    .children(rows)
                    .when(usage.entries.len() > PAGE, |panel| {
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
                                        .disabled(end == usage.entries.len())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if this.usage.as_ref().is_some_and(|usage| {
                                                (this.page + 1) * PAGE < usage.entries.len()
                                            }) {
                                                this.page += 1;
                                                this.rank();
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(quiet(
                                    format!("{}–{} of {}", start + 1, end, usage.entries.len()),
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
        let status = self.pending.as_ref().map(|pending| {
            if pending.stop.load(Ordering::Relaxed) {
                "Cancelling scan…"
            } else {
                "Scanning folder…"
            }
        });
        let input = self.input.read(cx).text();
        let input = if input.is_empty() { "~" } else { input };
        let location = self
            .scope
            .as_deref()
            .map(scope_label)
            .filter(|scope| scope != input);
        let header = Panel::new("Disk space")
            .when_some(status, |panel, status| panel.note(status))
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
                    .when(!self.parents.is_empty(), |row| {
                        row.child(
                            marked("space-up").child(
                                button("space-up", "Up")
                                    .on_click(cx.listener(|this, _, _, cx| this.up(cx))),
                            ),
                        )
                    })
                    .child(
                        marked("space-input")
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.input)),
                    )
                    .child(
                        marked("space-action").child(
                            div()
                                .when(self.pending.is_some(), |action| {
                                    action.debug_selector(|| "space-cancel".into())
                                })
                                .child(scan),
                        ),
                    ),
            )
            .when_some(location, |panel, scope| panel.child(label(scope)))
            .children(self.error.as_ref().map(|error| {
                quiet(error.clone(), cx).debug_selector(|| "space-scan-error".into())
            }));
        let results = self
            .usage
            .as_ref()
            .map(|usage| self.results(usage, window, cx));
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

fn scope_label(scope: &Path) -> String {
    scrubbed(scope.to_string_lossy().into_owned())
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

fn column(text: impl IntoElement, width: f32, cx: &App) -> gpui::Div {
    quiet(text, cx)
        .w(px(width))
        .flex_none()
        .whitespace_nowrap()
        .text_right()
}
