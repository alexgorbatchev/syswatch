//! Where a list's rows rank apart from those before them.

use std::time::{Duration, Instant};

use ely_core::theme::{ActiveTheme as _, Mix as _, Radius};
use gpui::{div, prelude::*, px, rems, AnyElement, App, Pixels, Rems};
use syswatch_core::procs::Section;

/// How far a section's line reaches over its first row, with its title.
pub(super) const OVER: Pixels = px(7.);
/// The line before a title, which begins where rows have their icons.
const LEAD: Pixels = px(22.);
/// Beside a title.
const SPACE: Pixels = px(8.);
/// Titles fit between the names of two rows.
const TITLE: Rems = rems(9. / 16.);
/// How long a section takes to light up under the pointer, and to fade.
const FADE: Duration = Duration::from_millis(180);
/// How much of the text colour a section under the pointer takes.
const TINT: f32 = 0.035;

/// The sections of a list's rows, and how lit each is.
pub(super) struct Sections {
    rows: Vec<Option<Section>>,
    /// The row that starts each row's section.
    starts: Vec<Option<usize>>,
    /// Each row's section's, 0..=1.
    lit: Vec<f32>,
}

/// The row that starts each row's section, where some rows start one.
fn starts(begins: impl IntoIterator<Item = bool>) -> Vec<Option<usize>> {
    let mut start = None;
    begins
        .into_iter()
        .enumerate()
        .map(|(at, begins)| {
            start = begins.then_some(at).or(start);
            start
        })
        .collect()
}

impl Sections {
    pub fn new<K: PartialEq>(
        rows: impl IntoIterator<Item = Option<Section>>,
        glows: &Glows<K>,
        now: Instant,
    ) -> Self {
        let rows: Vec<_> = rows.into_iter().collect();
        let starts = starts(rows.iter().map(Option::is_some));
        let lit = starts
            .iter()
            .map(|start| {
                let section = start.and_then(|start| rows[start].as_ref());
                section.map_or(0., |section| glows.level(section, now))
            })
            .collect();
        Self { rows, starts, lit }
    }

    /// The section a row is in.
    pub fn of(&self, row: usize) -> Option<&Section> {
        self.rows[self.starts[row]?].as_ref()
    }

    /// The line over the first row of a section, with the section's title over
    /// the names. Sections of one CPU band are divided less than bands are.
    pub fn line(&self, row: usize, cx: &App) -> Option<AnyElement> {
        let (section, lit) = (self.rows[row].as_ref()?, self.lit[row]);
        let colors = &cx.theme().colors;
        let quiet = match section.within {
            true => colors.border,
            false => colors.border_strong,
        };
        let stroke = || div().h(px(1.)).bg(quiet.mix(&colors.fg_subtle, lit / 2.));
        let line = div()
            .debug_selector(move || format!("section-{row}"))
            .h(OVER * 2.)
            .flex()
            .items_center()
            .child(stroke().flex_none().w(LEAD))
            .child(
                div()
                    .debug_selector(move || format!("section-title-{row}"))
                    .flex_none()
                    .px(SPACE)
                    .whitespace_nowrap()
                    .line_height(OVER * 2.)
                    .text_size(TITLE)
                    // Some lie on a selected row.
                    .text_color(colors.fg_muted.mix(&colors.fg, lit))
                    .child(section.title.clone()),
            )
            .child(stroke().flex_1());
        Some(line.into_any_element())
    }

    /// What a row of a lit section has behind it.
    pub fn tint(&self, row: usize, cx: &App) -> Option<AnyElement> {
        let lit = self.lit[row];
        if lit <= 0. {
            return None;
        }
        let theme = cx.theme();
        let radius = theme.radius(Radius::Md);
        let last = self.starts.get(row + 1) != Some(&self.starts[row]);
        let fill = div()
            .debug_selector(move || format!("section-tint-{row}"))
            .size_full()
            .bg(theme.colors.fg.opacity(TINT * lit))
            .when(self.starts[row] == Some(row), |fill| fill.rounded_t(radius))
            .when(last, |fill| fill.rounded_b(radius));
        Some(fill.into_any_element())
    }
}

/// One section on its way to being lit or not.
struct Glow<S> {
    section: S,
    from: f32,
    to: f32,
    since: Instant,
}

impl<S> Glow<S> {
    fn level(&self, now: Instant) -> f32 {
        let passed = now.saturating_duration_since(self.since);
        let part = (passed.as_secs_f32() / FADE.as_secs_f32()).min(1.);
        // Fast at first.
        let eased = 1. - (1. - part).powi(3);
        self.from + (self.to - self.from) * eased
    }

    fn settled(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) >= FADE
    }

    fn turn(&mut self, to: f32, now: Instant) {
        if self.to != to {
            self.from = self.level(now);
            (self.to, self.since) = (to, now);
        }
    }
}

/// Which section the pointer is in, and how lit that one and those it left are.
/// Rows are told apart by `K`.
pub(super) struct Glows<K, S = Section> {
    pointed: Option<K>,
    glows: Vec<Glow<S>>,
}

impl<K, S> Default for Glows<K, S> {
    fn default() -> Self {
        Self {
            pointed: None,
            glows: Vec::new(),
        }
    }
}

impl<K: PartialEq, S: PartialEq> Glows<K, S> {
    /// The pointer came over a row, or left one, which it may have done for
    /// another.
    pub fn hover(&mut self, row: K, over: bool, section: Option<S>, now: Instant) {
        if over {
            self.pointed = Some(row);
            self.light(section, now);
        } else if self.pointed.as_ref() == Some(&row) {
            self.pointed = None;
            self.light(None, now);
        }
    }

    /// The row pointed at may be in another section by now, or gone.
    pub fn follow(&mut self, find: impl FnOnce(&K) -> Option<S>, now: Instant) {
        if let Some(row) = &self.pointed {
            let section = find(row);
            if section.is_none() {
                self.pointed = None;
            }
            self.light(section, now);
        }
        self.glows.retain(|glow| glow.to > 0. || !glow.settled(now));
    }

    fn light(&mut self, section: Option<S>, now: Instant) {
        let mut found = false;
        for glow in &mut self.glows {
            let lit = Some(&glow.section) == section.as_ref();
            found |= lit;
            glow.turn(if lit { 1. } else { 0. }, now);
        }
        if let (false, Some(section)) = (found, section) {
            self.glows.push(Glow {
                section,
                from: 0.,
                to: 1.,
                since: now,
            });
        }
    }

    /// How lit a section is, 0..=1.
    pub fn level(&self, section: &S, now: Instant) -> f32 {
        let found = self.glows.iter().find(|glow| &glow.section == section);
        found.map_or(0., |glow| glow.level(now))
    }

    /// Whether the next frame differs.
    pub fn moving(&self, now: Instant) -> bool {
        self.glows.iter().any(|glow| !glow.settled(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_in_the_section_that_started_last() {
        let found = starts([false, true, false, false, true, false]);
        assert_eq!(found, [None, Some(1), Some(1), Some(1), Some(4), Some(4)]);
    }

    #[test]
    fn a_section_lights_up_and_fades() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut glows = Glows::default();
        assert!(!glows.moving(start));
        glows.hover(1, true, Some('a'), start);
        assert_eq!(glows.level(&'a', start), 0.);
        let early = glows.level(&'a', at(60));
        assert!(early > 0.3 && early < 1., "{early}");
        assert!(glows.moving(at(60)) && !glows.moving(at(180)));
        assert_eq!(glows.level(&'a', at(180)), 1.);
        // Another row of it changes nothing, whichever is told first.
        glows.hover(2, true, Some('a'), at(300));
        glows.hover(1, false, Some('a'), at(300));
        assert!(!glows.moving(at(300)));
        glows.hover(2, false, Some('a'), at(400));
        glows.hover(3, true, Some('a'), at(400));
        assert_eq!(glows.level(&'a', at(400)), 1.);
        assert_eq!(glows.level(&'a', at(700)), 1.);
        // Into another section: one fades as the other lights.
        glows.hover(4, true, Some('b'), at(1000));
        glows.hover(3, false, Some('a'), at(1000));
        let levels = |glows: &Glows<i32, char>, millis| {
            (glows.level(&'a', at(millis)), glows.level(&'b', at(millis)))
        };
        assert_eq!(levels(&glows, 1000), (1., 0.));
        assert_eq!(levels(&glows, 1180), (0., 1.));
        // Turned back half way, it goes on from there.
        glows.hover(4, false, Some('b'), at(2000));
        let half = glows.level(&'b', at(2060));
        assert!(half > 0. && half < 1., "{half}");
        glows.hover(4, true, Some('b'), at(2060));
        assert_eq!(levels(&glows, 2060), (0., half));
        assert_eq!(levels(&glows, 2240), (0., 1.));
    }

    #[test]
    fn the_light_follows_the_row_pointed_at() {
        let now = Instant::now();
        let mut glows = Glows::default();
        glows.hover(7, true, Some('a'), now);
        glows.follow(|_| Some('b'), now + FADE);
        let later = now + FADE * 2;
        assert_eq!(
            (glows.level(&'a', later), glows.level(&'b', later)),
            (0., 1.)
        );
        // What has faded is let go.
        glows.follow(|_| Some('b'), later);
        assert_eq!(glows.glows.len(), 1);
        // The row ended.
        glows.follow(|_| None, later);
        assert_eq!(glows.level(&'b', later + FADE), 0.);
        glows.follow(|_| Some('b'), later + FADE);
        assert!(glows.pointed.is_none() && glows.glows.is_empty());
    }
}
