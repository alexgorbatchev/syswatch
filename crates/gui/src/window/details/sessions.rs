//! Selection-driven session discovery for the GPUI details pane.

use crate::monitor::Monitor;
use gpui::{Context, Global, Task};
use std::time::Duration;
use syswatch_core::procs::Details;
use syswatch_core::sessions::Query;
pub use syswatch_core::sessions::{Guess, Session};

/// What answers lookups in place of the helper, by harness and PID: a made-up
/// computer has no sessions to look up.
#[derive(Clone, Copy)]
pub struct Answer(pub fn(&str, u32) -> Vec<Session>);

impl Global for Answer {}

pub(super) enum Result {
    Loading,
    Failed,
    Found(Vec<Session>),
}

#[derive(Default)]
pub(crate) struct Lookup {
    query: Option<Query>,
    result: Option<Result>,
    task: Option<Task<()>>,
}

pub(crate) fn query(details: &Details, monitor: &Monitor) -> Option<Query> {
    if monitor.status().is_some() || monitor.look().is_some() {
        return None;
    }
    Query::selected(details, &monitor.latest()?.procs)
}

impl Lookup {
    pub(super) fn result(&self) -> Option<&Result> {
        self.result.as_ref()
    }

    pub(crate) fn refresh<T: 'static>(
        &mut self,
        query: Option<Query>,
        get: fn(&mut T) -> &mut Self,
        cx: &mut Context<T>,
    ) {
        if self.query == query {
            return;
        }
        self.query.clone_from(&query);
        self.result = query.as_ref().map(|_| Result::Loading);
        self.task = query.map(|query| {
            cx.spawn(async move |this, cx| {
                let background = cx.background_executor();
                background.timer(Duration::from_millis(150)).await;
                let request = query.clone();
                let answer = cx.update(|cx| cx.try_global::<Answer>().copied());
                let result = background
                    .spawn(async move {
                        match answer {
                            Some(Answer(answer)) => Ok(request.answered(answer)),
                            None => request.read(),
                        }
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let lookup = get(this);
                    if lookup.query.as_ref() == Some(&query) {
                        lookup.result = Some(result.map_or(Result::Failed, Result::Found));
                        cx.notify();
                    }
                });
            })
        });
    }
}
