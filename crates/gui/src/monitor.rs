//! A sampled machine, which every view of it observes.

use std::collections::VecDeque;
use std::rc::Rc;

use gpui::{Context, EventEmitter, Task};
use syswatch_core::collect::{CollectorHandle, Probes, Snapshot};
use syswatch_core::history::History;
use syswatch_core::process_tree::ForestCache;
use syswatch_core::remote::askpass::{Prompt, Question};
use syswatch_core::remote::{Connection, Event, Measure, Request, Status};
use syswatch_core::signal::{self, Refusal, Signal, Target};

#[derive(Default)]
pub struct Monitor {
    pub history: History,
    /// The latest sample, once there is one.
    pub snapshot: Option<Rc<Snapshot>>,
    /// Process grouping for the displayed sample, shared by redraws.
    pub forests: ForestCache,
    paused: bool,
    /// Whether the connection was live, and so was told of a pause.
    told: bool,
    source: Source,
    /// Where the connection to another machine stands.
    status: Option<Status>,
    /// Questions `ssh` asks, numbered, the first one shown.
    prompts: VecDeque<(u64, Prompt)>,
    asked: u64,
    receive: Vec<Task<()>>,
}

#[derive(Default)]
enum Source {
    #[default]
    None,
    Local(CollectorHandle),
    Remote(Connection),
}

/// Processes were signalled.
#[derive(Debug, Clone, PartialEq)]
pub struct Signalled {
    pub signal: Signal,
    pub asked: usize,
    pub refusals: Vec<Refusal>,
}

impl EventEmitter<Signalled> for Monitor {}

/// The copy that was to be installed does not run there.
pub struct NotInstalled;

impl EventEmitter<NotInstalled> for Monitor {}

impl Monitor {
    /// Sample this machine every `tick_ms` until dropped.
    pub fn live(tick_ms: u64, cx: &mut Context<Self>) -> Self {
        let collector = CollectorHandle::spawn(tick_ms, Probes::APP);
        let snapshots = collector.snapshots();
        let receive = cx.spawn(async move |this, cx| {
            while let Ok(snapshot) = snapshots.recv().await {
                if this.update(cx, |this, cx| this.push(snapshot, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            source: Source::Local(collector),
            receive: vec![receive],
            ..Self::default()
        }
    }

    /// Show another machine from now on, keeping what was measured before.
    pub fn connect(&mut self, connection: Connection, cx: &mut Context<Self>) {
        let (snapshots, events) = (connection.snapshots(), connection.events());
        self.prompts.clear();
        self.told = false;
        self.source = Source::Remote(connection);
        self.status = Some(Status::Connecting);
        self.receive = vec![
            cx.spawn(async move |this, cx| {
                while let Ok(snapshot) = snapshots.recv().await {
                    if this.update(cx, |this, cx| this.push(snapshot, cx)).is_err() {
                        break;
                    }
                }
            }),
            cx.spawn(async move |this, cx| {
                while let Ok(event) = events.recv().await {
                    if this.update(cx, |this, cx| this.take(event, cx)).is_err() {
                        break;
                    }
                }
            }),
        ];
        cx.notify();
    }

    /// Leave the other machine, as the person at this one asked.
    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.receive.clear();
        self.source = Source::None;
        self.end_with("Disconnected".into(), cx);
    }

    fn end_with(&mut self, reason: String, cx: &mut Context<Self>) {
        self.prompts.clear();
        self.status = Some(Status::Ended(reason));
        cx.notify();
    }

    pub fn push(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.history.push(&snapshot);
        self.snapshot = Some(Rc::new(snapshot));
        cx.notify();
    }

    /// Take in what a connection reports.
    pub fn take(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Status(Status::Ended(reason)) => self.end_with(reason, cx),
            Event::Status(status) => {
                // A far end that was not live before does not know it was paused.
                let began = matches!(status, Status::Live(_)) && !self.told;
                self.told |= began;
                self.status = Some(status);
                if began && self.paused {
                    self.send_pause();
                }
            }
            Event::NotInstalled => cx.emit(NotInstalled),
            Event::Prompt(prompt) => {
                self.asked += 1;
                self.prompts.push_back((self.asked, prompt));
            }
            Event::Signalled {
                signal,
                asked,
                refusals,
            } => cx.emit(Signalled {
                signal,
                asked,
                refusals,
            }),
        }
        cx.notify();
    }

    /// Where the connection stands; `None` for this machine.
    pub fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    /// Whether samples are arriving.
    pub fn is_live(&self) -> bool {
        matches!(self.status, None | Some(Status::Live(_)))
    }

    /// Whether [`Self::install`] can give full detail.
    pub fn can_install(&self) -> bool {
        let shell = Measure::Shell { installable: true };
        self.status == Some(Status::Live(shell))
    }

    pub fn install(&self) {
        if let Source::Remote(connection) = &self.source {
            connection.install();
        }
    }

    /// What `ssh` asks now, and its number.
    pub fn question(&self) -> Option<(u64, &Question)> {
        let (number, prompt) = self.prompts.front()?;
        Some((*number, &prompt.question))
    }

    /// Answer what `ssh` asks now, or decline to.
    pub fn answer(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        if let (Some((_, prompt)), Some(text)) = (self.prompts.pop_front(), text) {
            prompt.answer(text);
        }
        cx.notify();
    }

    /// End processes on the machine shown.
    pub fn signal(&mut self, signal: Signal, targets: Vec<Target>, cx: &mut Context<Self>) {
        if let Source::Remote(connection) = &self.source {
            connection.send(Request::Signal { signal, targets });
            return;
        }
        let asked = targets.len();
        cx.spawn(async move |this, cx| {
            let refusals = cx
                .background_executor()
                .spawn(async move { signal::send(signal, &targets) })
                .await;
            // Nobody is left to tell once the window is gone.
            let _ = this.update(cx, |_, cx| {
                cx.emit(Signalled {
                    signal,
                    asked,
                    refusals,
                })
            });
        })
        .detach();
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        self.paused = !self.paused;
        self.send_pause();
        cx.notify();
    }

    fn send_pause(&self) {
        match &self.source {
            Source::None => {}
            Source::Local(collector) => collector.set_paused(self.paused),
            Source::Remote(connection) => connection.send(Request::Pause(self.paused)),
        }
    }
}
