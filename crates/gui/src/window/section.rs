//! Where a list's rows rank apart from those before them.

use std::rc::Rc;
use std::time::{Duration, Instant};

use ely_core::primitives::Tooltip;
use ely_core::theme::{ActiveTheme as _, Radius};
use gpui::{
    canvas, div, fill, point, prelude::*, px, rems, size, AnyElement, App, Bounds, Hsla, Pixels,
    Rems,
};
use gpui_components::Sections as Headers;
use syswatch_core::procs::Section;

use super::head::ColumnRules;

/// The header of the section scrolled to, held over the rows.
const BAR: Pixels = px(20.);
/// The line before a title, which begins where rows have their icons.
const LEAD: Pixels = px(22.);
/// Beside a title.
const SPACE: Pixels = px(8.);
/// Titles are no rows.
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

    /// A section's header, by its first row: a line with the section's title over
    /// the names. Sections of one tier are divided less than tiers are. Tells
    /// when the pointer comes over it or leaves.
    pub fn header(
        &self,
        row: usize,
        held: bool,
        rules: Rc<ColumnRules>,
        hover: impl Fn(bool, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        let colors = &cx.theme().colors;
        let (title, within) = match &self.rows[row] {
            Some(section) => (section.title.clone(), section.within),
            None => Default::default(),
        };
        let quiet = match within {
            true => colors.border,
            false => colors.border_strong,
        };
        let border = colors.border;
        let crossed = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for stroke in rules.strokes(bounds, window.scale_factor()) {
                    window.paint_quad(fill(stroke, border));
                }
                // The tier line stays legible at every intersection.
                let top = bounds.center().y - px(0.5);
                let stroke =
                    Bounds::new(point(bounds.left(), top), size(bounds.size.width, px(1.)));
                window.paint_quad(fill(stroke, quiet));
            },
        )
        .h_full()
        .flex_1();
        let place = if held { "held" } else { "section" };
        div()
            .id((place, row))
            .debug_selector(move || format!("{place}-{row}"))
            .size_full()
            .flex()
            .items_center()
            // Rows scroll under it.
            .when(held, |header| header.bg(colors.surface))
            .child(div().h(px(1.)).bg(quiet).flex_none().w(LEAD))
            .child(
                div()
                    .id("section-title")
                    .debug_selector(move || format!("{place}-title-{row}"))
                    .flex_none()
                    .px(SPACE)
                    .whitespace_nowrap()
                    .text_size(TITLE)
                    .text_color(colors.fg_muted)
                    .child(title)
                    .when(!within, |title| {
                        title.tooltip(Tooltip::text(
                            "Tiers use recent CPU and current resident memory as shares of the machine. Light starts at 2%, Busy at 10%, and Heavy at 30%. A row can stay in its tier as usage falls. The CPU column shows the latest reading.",
                        ))
                    }),
            )
            .child(crossed)
            .on_hover(move |over, _, cx| hover(*over, cx))
            .into_any_element()
    }

    /// What a row of a lit section has behind it. Its header has nothing.
    pub fn tint(&self, row: usize, cx: &App) -> Option<AnyElement> {
        let lit = self.lit[row];
        if lit <= 0. {
            return None;
        }
        let theme = cx.theme();
        let radius = theme.radius(Radius::Md);
        let first = self.starts[row] == Some(row);
        let last = self.starts.get(row + 1) != Some(&self.starts[row]);
        let fill = div()
            .debug_selector(move || format!("section-tint-{row}"))
            .size_full()
            .bg(tint(lit, theme.colors.fg))
            .when(first, |fill| fill.rounded_t(radius))
            .when(last, |fill| fill.rounded_b(radius));
        Some(fill.into_any_element())
    }
}

fn tint(lit: f32, color: Hsla) -> Hsla {
    color.opacity(TINT * lit)
}

/// Where rows have headers, which some rows start.
pub(super) fn headers(begins: impl IntoIterator<Item = bool>) -> Headers {
    let begins = begins.into_iter().enumerate();
    Headers::new(begins.filter(|(_, begins)| *begins).map(|(row, _)| row))
}

/// What is kept free over the rows for the header held there.
pub(super) fn bar(headers: &Headers) -> Pixels {
    match headers.is_empty() {
        true => px(0.),
        false => BAR,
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
    /// A row, or the header over it.
    pointed: Option<(K, bool)>,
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
    /// another. Or it did so with the header over the row.
    pub fn hover(
        &mut self,
        (row, header): (K, bool),
        over: bool,
        section: Option<S>,
        now: Instant,
    ) {
        let place = (row, header);
        if over {
            self.pointed = Some(place);
            self.light(section, now);
        } else if self.pointed.as_ref() == Some(&place) {
            self.pointed = None;
            self.light(None, now);
        }
    }

    /// The row pointed at may be in another section by now, or gone.
    pub fn follow(&mut self, find: impl FnOnce(&K) -> Option<S>, now: Instant) {
        if let Some((row, _)) = &self.pointed {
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
        glows.hover((1, false), true, Some('a'), start);
        assert_eq!(glows.level(&'a', start), 0.);
        let early = glows.level(&'a', at(60));
        assert!(early > 0.3 && early < 1., "{early}");
        assert!(glows.moving(at(60)) && !glows.moving(at(180)));
        assert_eq!(glows.level(&'a', at(180)), 1.);
        // Another row of it changes nothing, whichever is told first.
        glows.hover((2, false), true, Some('a'), at(300));
        glows.hover((1, false), false, Some('a'), at(300));
        assert!(!glows.moving(at(300)));
        glows.hover((2, false), false, Some('a'), at(400));
        glows.hover((3, false), true, Some('a'), at(400));
        assert_eq!(glows.level(&'a', at(400)), 1.);
        assert_eq!(glows.level(&'a', at(700)), 1.);
        // Nor does the header over it.
        glows.hover((3, true), true, Some('a'), at(800));
        glows.hover((3, false), false, Some('a'), at(800));
        glows.hover((3, false), true, Some('a'), at(900));
        glows.hover((3, true), false, Some('a'), at(900));
        assert_eq!(glows.level(&'a', at(950)), 1.);
        // Into another section: one fades as the other lights.
        glows.hover((4, false), true, Some('b'), at(1000));
        glows.hover((3, false), false, Some('a'), at(1000));
        let levels = |glows: &Glows<i32, char>, millis| {
            (glows.level(&'a', at(millis)), glows.level(&'b', at(millis)))
        };
        assert_eq!(levels(&glows, 1000), (1., 0.));
        assert_eq!(levels(&glows, 1180), (0., 1.));
        // Turned back half way, it goes on from there.
        glows.hover((4, false), false, Some('b'), at(2000));
        let half = glows.level(&'b', at(2060));
        assert!(half > 0. && half < 1., "{half}");
        glows.hover((4, false), true, Some('b'), at(2060));
        assert_eq!(levels(&glows, 2060), (0., half));
        assert_eq!(levels(&glows, 2240), (0., 1.));
    }

    #[test]
    fn the_light_follows_the_row_pointed_at() {
        let now = Instant::now();
        let mut glows = Glows::default();
        glows.hover((7, false), true, Some('a'), now);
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
