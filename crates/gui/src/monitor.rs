//! A sampled machine, which every view of it observes.

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::time::SystemTime;

pub(crate) use syswatch_core::signal::termination::Termination;
use syswatch_core::signal::termination::{Attempt, Terminations};

use gpui::{Context, EventEmitter, Task};
use syswatch_core::collect::{CollectorHandle, Probes, Snapshot};
use syswatch_core::config::HistorySettings;
use syswatch_core::history::History;
use syswatch_core::panels::{RowUse, SelfUse};
use syswatch_core::process_activity::Activity;
use syswatch_core::process_tree::{ForestCache, RowKey};
use syswatch_core::recording::Recording;
use syswatch_core::remote::askpass::{Prompt, Question};
use syswatch_core::remote::{Connection, Event, Measure, Request, Status};
use syswatch_core::signal::{self, Refusal, Signal, Target};
use syswatch_core::tiers::Tiers;

#[derive(Default)]
pub struct Monitor {
    pub history: History,
    /// The moments that can be looked back at.
    pub recording: Recording,
    /// The latest sample, once there is one.
    latest: Option<Rc<Snapshot>>,
    look: Option<Look>,
    /// Process grouping for the latest and the displayed sample, shared by
    /// the history and redraws.
    pub forests: ForestCache,
    activity: Activity,
    activity_baseline: bool,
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
    terminations: Terminations,
    remote_terminations: VecDeque<Attempt>,
    /// PID of the running SysWatch process when sampling this computer.
    self_pid: Option<u32>,
    self_use: Option<SelfUse>,
}

/// The past, while it is shown.
pub struct Look {
    /// The moment shown.
    pub at: SystemTime,
    /// What charts show. They stay as they were when it was picked.
    history: Box<History>,
    snapshot: Rc<Snapshot>,
    /// How much rows took then.
    tiers: Arc<Tiers>,
}

/// What changes about a machine more rarely than its readings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Standing {
    status: Option<Status>,
    paused: bool,
    measured: bool,
    /// The number of what `ssh` asks now.
    pub question: Option<u64>,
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
            self_pid: Some(std::process::id()),
            ..Self::default()
        }
    }

    /// Identify the SysWatch process in synthetic snapshots for self-usage display.
    pub fn track_self(&mut self, pid: u32) {
        self.self_pid = Some(pid);
        self.self_use = self
            .latest
            .as_deref()
            .and_then(|snap| SelfUse::of(snap, &self.forests.get(snap), pid));
    }

    /// Current CPU and resident memory of the local SysWatch application row.
    pub fn self_use(&self) -> Option<&SelfUse> {
        self.self_use.as_ref()
    }

    /// Show another machine from now on, keeping what was measured before.
    pub fn connect(&mut self, connection: Connection, cx: &mut Context<Self>) {
        let (snapshots, events) = (connection.snapshots(), connection.events());
        self.prompts.clear();
        self.told = false;
        self.terminations = Terminations::default();
        self.remote_terminations.clear();
        self.reset_activity();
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
        self.terminations = Terminations::default();
        self.remote_terminations.clear();
        self.reset_activity();
        cx.notify();
    }

    pub fn push(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        // Processes are read every few samples and regrouped as rarely.
        let forest = self.forests.get(&snapshot);
        let previous = self.latest.as_deref().filter(|_| self.activity_baseline);
        let changes = self
            .history
            .push_with_activity(&snapshot, &forest, previous);
        let now = cx.background_executor().now();
        self.activity.record(changes, now);
        self.activity_baseline = !self.paused;
        self.recording.push(&snapshot);
        self.terminations.observe(&snapshot, now);
        self.terminations.group(&snapshot, &forest);
        self.self_use = self
            .self_pid
            .and_then(|pid| SelfUse::of(&snapshot, &forest, pid));
        self.latest = Some(Rc::new(snapshot));
        cx.notify();
    }

    fn reset_activity(&mut self) {
        self.activity = Activity::default();
        self.activity_baseline = false;
    }

    pub(crate) fn activity(&self) -> Option<&Activity> {
        (!self.activity.is_empty() && self.is_live() && !self.paused).then_some(&self.activity)
    }

    /// Keep this much of the past from now on.
    pub fn keep(&mut self, history: HistorySettings, cx: &mut Context<Self>) {
        if self.recording.settings() != history {
            self.recording.set(history);
            self.history.set_range(history);
            if let Some(look) = &mut self.look {
                look.history.set_range(history);
            }
            if self
                .look
                .as_ref()
                .is_some_and(|look| self.recording.nearest(look.at) != Some(look.at))
            {
                self.look = None;
            }
            cx.notify();
        }
    }

    /// What views show: the latest sample, or a moment of the past.
    pub fn shown(&self) -> Option<&Rc<Snapshot>> {
        match &self.look {
            Some(look) => Some(&look.snapshot),
            None => self.latest.as_ref(),
        }
    }

    /// The latest sample, whatever views show.
    pub fn latest(&self) -> Option<&Rc<Snapshot>> {
        self.latest.as_ref()
    }

    /// The past, while it is shown.
    pub fn look(&self) -> Option<&Look> {
        self.look.as_ref()
    }

    /// Show the moment nearest to `t`.
    pub fn look_at(&mut self, t: SystemTime, cx: &mut Context<Self>) {
        if let Some(at) = self.recording.nearest(t) {
            self.show_moment(at, cx);
        }
    }

    /// Show the moment `by` away from the one shown.
    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let from = match &self.look {
            Some(look) => Some(look.at),
            // The last moment kept is the present one, or nearly.
            None => self.history.newest(),
        };
        let at = from.and_then(|from| self.recording.step(from, by));
        // There is nothing later than the present.
        if let Some(at) = at.filter(|_| by < 0 || self.look.is_some()) {
            self.show_moment(at, cx);
        }
    }

    fn show_moment(&mut self, at: SystemTime, cx: &mut Context<Self>) {
        let Some(snapshot) = self.recording.at(at) else {
            return;
        };
        let history = match self.look.take() {
            Some(look) if look.history.newest() >= Some(at) => look.history,
            // It is later than what was shown.
            _ => Box::new(self.history.clone()),
        };
        let tiers = history.tiers_at(at, snapshot.mem.total_bytes);
        self.look = Some(Look {
            at,
            history,
            snapshot: Rc::new(snapshot),
            tiers: Arc::new(tiers),
        });
        cx.notify();
    }

    /// Show the latest sample again.
    pub fn look_at_now(&mut self, cx: &mut Context<Self>) {
        self.look = None;
        cx.notify();
    }

    /// How much rows take, by what views show.
    pub fn tiers(&self) -> &Arc<Tiers> {
        match &self.look {
            Some(look) => &look.tiers,
            None => self.history.tiers(),
        }
    }

    /// What charts show.
    pub fn charts(&self) -> &History {
        match &self.look {
            Some(look) => &look.history,
            None => &self.history,
        }
    }

    /// What a row used up to what is shown.
    pub fn recent(&self, row: &RowKey) -> RowUse {
        let total = self.shown().map_or(0, |snap| snap.mem.total_bytes);
        RowUse::new(self.charts(), row, total)
    }

    /// What a row used until now, whatever is shown.
    pub fn recent_now(&self, row: &RowKey) -> RowUse {
        RowUse::new(&self.history, row, self.memory())
    }

    /// The memory there is.
    pub fn memory(&self) -> u64 {
        self.latest().map_or(0, |snap| snap.mem.total_bytes)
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
                self.queue_prompt(prompt, cx);
                return;
            }
            Event::Signalled {
                signal,
                asked,
                refusals,
            } => {
                if signal == Signal::Terminate {
                    if let Some(attempt) = self.remote_terminations.pop_front() {
                        self.finish_termination(attempt, &refusals, cx);
                    }
                }
                cx.emit(Signalled {
                    signal,
                    asked,
                    refusals,
                });
            }
        }
        cx.notify();
    }

    pub fn standing(&self) -> Standing {
        Standing {
            status: self.status.clone(),
            paused: self.paused,
            measured: self.latest.is_some(),
            question: self.question().map(|(number, _)| number),
        }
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

    pub(crate) fn queue_prompt(&mut self, prompt: Prompt, cx: &mut Context<Self>) -> u64 {
        self.asked += 1;
        self.prompts.push_back((self.asked, prompt));
        cx.notify();
        self.asked
    }

    pub(crate) fn clear_prompts(&mut self, ids: &[u64], cx: &mut Context<Self>) {
        if !ids.is_empty() {
            self.prompts.retain(|(id, _)| !ids.contains(id));
            cx.notify();
        }
    }

    /// Answer what `ssh` asks now, or decline to.
    pub fn answer(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        if let (Some((_, prompt)), Some(text)) = (self.prompts.pop_front(), text) {
            prompt.answer(text);
        }
        cx.notify();
    }

    pub(crate) fn termination(&self, key: &RowKey) -> Option<&Termination> {
        self.terminations.get(key)
    }

    fn finish_termination(
        &mut self,
        attempt: Attempt,
        refusals: &[Refusal],
        cx: &mut Context<Self>,
    ) {
        self.terminations
            .finish(attempt, refusals, cx.background_executor().now());
        cx.notify();
    }

    /// End processes on the machine shown.
    pub fn signal(&mut self, signal: Signal, targets: Vec<Target>, cx: &mut Context<Self>) {
        // Another machine's processes, which is not there. These are not its.
        if matches!((&self.source, &self.status), (Source::None, Some(_))) {
            return;
        }
        let attempt = (signal == Signal::Terminate).then(|| {
            cx.notify();
            let attempt = self.terminations.begin(&targets);
            if let Some(snapshot) = &self.latest {
                self.terminations
                    .group(snapshot, &self.forests.get(snapshot));
            }
            attempt
        });
        if let Source::Remote(connection) = &self.source {
            if let Some(attempt) = attempt {
                self.remote_terminations.push_back(attempt);
            }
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
            let _ = this.update(cx, |this, cx| {
                if let Some(attempt) = attempt {
                    this.finish_termination(attempt, &refusals, cx);
                }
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
        self.reset_activity();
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
