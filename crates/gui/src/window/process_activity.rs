use std::cell::Cell;
use std::time::Instant;

use ely_core::theme::{ActiveTheme as _, Radius};
use gpui::{div, prelude::*, AnyElement, App, Context, EntityId, Window};
use syswatch_core::process_activity::{Activity, ActivityKey};

/// Requests at most one frame while the list paints active tints.
pub(super) struct Tint {
    view: EntityId,
    now: Instant,
    reduce_motion: bool,
    requested: Cell<bool>,
}

impl Tint {
    pub fn new<T: 'static>(cx: &Context<T>) -> Self {
        Self {
            view: cx.entity_id(),
            now: cx.background_executor().now(),
            reduce_motion: cx.reduce_motion(),
            requested: Cell::new(false),
        }
    }

    pub fn strength(&self, activity: &Activity, key: ActivityKey, window: &Window) -> f32 {
        let Some(pulse) = activity.pulse(key).filter(|pulse| pulse.active(self.now)) else {
            return 0.;
        };
        if self.reduce_motion {
            return pulse.peak();
        }
        if !self.requested.replace(true) {
            let view = self.view;
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        pulse.level(self.now)
    }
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
