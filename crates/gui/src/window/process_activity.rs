use std::ops::Range;
use std::time::{Duration, Instant};

use ely_core::theme::{ActiveTheme as _, Radius};
use gpui::{div, prelude::*, px, AnyElement, App, Context, Task, UniformListScrollHandle};
use gpui_components::Sections as Headers;
use syswatch_core::process_activity::{Activity, ActivityKey};

use crate::layout::ROW;

/// Maximum rows inspected before the scroll container has been laid out once.
const INITIAL_VISIBLE_ROWS: usize = 40;

/// Evaluates active row tints at one frame's clock reading.
pub(super) struct Tint {
    now: Instant,
    reduce_motion: bool,
}

impl Tint {
    pub fn new(cx: &App) -> Self {
        Self {
            now: cx.background_executor().now(),
            reduce_motion: cx.reduce_motion(),
        }
    }

    pub fn strength(&self, activity: &Activity, key: ActivityKey) -> f32 {
        let Some(pulse) = activity.pulse(key).filter(|pulse| pulse.active(self.now)) else {
            return 0.;
        };
        if self.reduce_motion {
            return pulse.peak();
        }
        pulse.level(self.now)
    }
}

/// Schedules a single paced redraw for active process-activity pulses.
pub(super) fn wake<T: 'static>(delay: Option<Duration>, cx: &mut Context<T>) -> Option<Task<()>> {
    let delay = delay?;
    let timer = cx.background_executor().timer(delay);
    Some(cx.spawn(async move |this, cx| {
        timer.await;
        let _ = this.update(cx, |_, cx| cx.notify());
    }))
}

/// Slice of rows currently visible in the scrolled tree.
pub(super) fn visible_rows(
    scroll: &UniformListScrollHandle,
    headers: &Headers,
    total: usize,
) -> Range<usize> {
    if total == 0 {
        return 0..0;
    }
    let base = &scroll.0.borrow().base_handle;
    let height = base.bounds().size.height;
    if height <= px(0.) {
        return 0..total.min(INITIAL_VISIBLE_ROWS);
    }
    let top = (-base.offset().y / ROW).floor().max(0.) as usize;
    let count = (height / ROW).ceil().max(1.) as usize + 2;
    let end_item = top.saturating_add(count);
    let start = partition(total, |row| headers.place(row) < top).saturating_sub(1);
    let end = partition(total, |row| headers.place(row) <= end_item);
    start.min(end)..end.min(total)
}

fn partition(len: usize, mut pred: impl FnMut(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, len);
    while low < high {
        let mid = low + (high - low) / 2;
        if pred(mid) {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

pub(super) fn background(
    row: usize,
    level: f32,
    section: Option<AnyElement>,
    cx: &App,
) -> Option<AnyElement> {
    if level == 0. {
        return section;
    }
    let theme = cx.theme();
    let color = if level > 0. {
        theme.colors.danger
    } else {
        theme.colors.info
    };
    let fill = div()
        .debug_selector(move || format!("process-activity-{row}"))
        .absolute()
        .inset_0()
        .rounded(theme.radius(Radius::Sm))
        .bg(color.opacity(0.24 * level.abs()));
    Some(
        div()
            .relative()
            .size_full()
            .children(section)
            .child(fill)
            .into_any_element(),
    )
}
