//! How much the chosen rows use now and used before.

use ely_core::theme::{ActiveTheme as _, Palette, Radius, TextSize};
use gpui::{div, prelude::*, px, App, Div, FontWeight, Pixels};
use syswatch_core::panels::RowUse;
use syswatch_core::procs::{Details, Used};
use syswatch_core::tone::Tone;

use super::{column, cut_at_start, Source};
use crate::components::{chart, quiet, Trace};
use crate::theme::{tone, Hue};
use crate::window::readings::GRID;

/// The graphs beside the list, and under it.
pub(super) const LOW: Pixels = px(28.);
pub(super) const HIGH: Pixels = px(100.);
/// Where a tile's text starts.
pub(super) const INSET: Pixels = px(11.);

/// How much of something is used, and its lines over time.
pub(super) struct Meter {
    used: Used,
    /// The computer it is on, where it is of several.
    of: Option<String>,
    traces: Vec<Trace>,
}

fn hue(used: &Used) -> Hue {
    match used.label {
        "Memory" => Hue::Memory,
        _ => Hue::Cpu,
    }
}

fn trace(history: &RowUse, hue: Hue, strong: bool, colors: &Palette) -> Trace {
    let series = match hue {
        Hue::Memory => history.memory.clone(),
        _ => history.cpu.clone(),
    };
    let color = match strong {
        true => hue.color(colors),
        false => colors.border_strong,
    };
    Trace::up(series, color).regular()
}

/// What is used on one machine.
pub(super) fn own(used: &[Used], history: Option<&RowUse>, colors: &Palette) -> Vec<Meter> {
    let meter = |used: &Used| Meter {
        used: used.clone(),
        of: None,
        traces: history
            .map(|history| trace(history, hue(used), true, colors))
            .into_iter()
            .collect(),
    };
    used.iter().map(meter).collect()
}

/// What the chosen rows use. A row on several computers has a line for each of them,
/// the one that uses most over the others.
pub(super) fn meters(details: &Details, source: &Source, cx: &App) -> Vec<Meter> {
    let colors = &cx.theme().colors;
    let recent = |id: Option<&str>, key| (source.recent)(id, key, cx);
    if details.machines.is_empty() {
        let key = details.key.as_ref();
        let history = key.and_then(|key| recent(details.machine.as_deref(), key));
        return own(&details.used, history.as_ref(), colors);
    }
    let histories: Vec<_> = details
        .machines
        .iter()
        .map(|part| recent(Some(&part.id), &part.row.key))
        .collect();
    let meter = |used: &Used| {
        let hue = hue(used);
        let strongest = match hue {
            Hue::Memory => details.largest(),
            _ => details.busiest(),
        };
        let others = (0..histories.len()).filter(|at| Some(*at) != strongest);
        let drawn = others.chain(strongest).filter_map(|at| {
            let history = histories[at].as_ref()?;
            Some(trace(history, hue, Some(at) == strongest, colors))
        });
        Meter {
            used: used.clone(),
            // Memory is of all of them.
            of: (hue == Hue::Cpu).then(|| used.of.clone()),
            traces: drawn.collect(),
        }
    };
    details.used.iter().map(meter).collect()
}

/// Something set into the panel.
pub(super) fn well(cx: &App) -> Div {
    let theme = cx.theme();
    column()
        .px(INSET - px(1.))
        .py_2()
        .rounded(theme.radius(Radius::Md))
        .border_1()
        .border_color(theme.colors.border)
        .bg(theme.colors.sunken)
}

/// Meters side by side: what each is of and how much, over its graph.
pub(super) fn tiles(meters: Vec<Meter>, height: Pixels, cx: &App) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let grid = colors.border.opacity(GRID);
    let tiles = meters.into_iter().map(|meter| {
        let label = meter.used.label;
        let of = meter.of.map(|of| {
            cut_at_start(&of)
                .text_size(theme.text_size(TextSize::Xs))
                .text_color(colors.fg_subtle)
        });
        let on = match meter.used.tone {
            Tone::Good => Tone::Primary,
            on => on,
        };
        well(cx)
            .debug_selector(move || format!("details-{label}"))
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(quiet(label, cx).flex_none())
                    .children(of.map(|of| div().flex_1().min_w_0().child(of)))
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .text_size(theme.text_size(TextSize::Md))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tone(on, colors))
                            .child(meter.used.value),
                    ),
            )
            // Several rows have none.
            .children((!meter.traces.is_empty()).then(|| {
                div()
                    .w_full()
                    .h(height)
                    .child(chart(meter.traces, Some(grid)))
            }))
    });
    div().flex().gap_2().children(tiles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use syswatch_core::{config::ChartStyle, series::Series};

    #[test]
    fn details_cards_use_the_selected_bar_width() {
        let series = Series::fixed([(0.5, 0.25), (1., 0.5)], 0.375, 1.);
        let history = RowUse {
            cpu: series.clone(),
            memory: series,
        };
        let colors = Palette::dark(false);
        for hue in [Hue::Cpu, Hue::Memory] {
            let card = trace(&history, hue, true, &colors);
            assert_eq!(card.bar(ChartStyle::Bars3), Some(3));
            assert_eq!(card.bar(ChartStyle::Bars5), Some(5));
            assert_eq!(card.bar(ChartStyle::Lines), None);
            assert_eq!(card.value(1.), Some(0.5));
        }
    }
}
