//! The processes of a host, and one of their rows.

use std::rc::Rc;

use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, IconSize, Radius, TextSize};
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, Context, Div, Entity, EventEmitter,
    FontWeight, Hsla, Pixels, Render, SharedString, UniformListScrollHandle, Window,
};
use syswatch_core::format;
use syswatch_core::order::Sort;
use syswatch_core::panels::{HostPanel, RowUse};
use syswatch_core::process_tree::{RowKey, TreeState};
use syswatch_core::procs::{Details, ProcessRow, ProcessTable, Used};
use syswatch_core::signal::Target;
use syswatch_core::tone::Tone;
use syswatch_gui::components::{chart, glyph, marked, Trace};
use syswatch_gui::monitor::Monitor;
use syswatch_gui::theme::{name_color, tone, Hue};
use syswatch_gui::window::name_run;

use crate::parts::{small, GAP, TOUCH};
use crate::store::Store;

/// Points of a chart.
const DETAIL: usize = 100;
const CHART: Pixels = px(44.);
const INDENT: Pixels = px(14.);
const CHEVRON: Pixels = px(40.);
const CPU: Pixels = px(48.);
const LAST: Pixels = px(84.);

/// Asked of whoever shows the list.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// Show the row that is chosen.
    Row(RowKey),
}

pub struct List {
    monitor: Entity<Monitor>,
    store: Store,
    tree: TreeState,
    table: Rc<ProcessTable>,
    scroll: UniformListScrollHandle,
    about: Option<About>,
}

/// A row, as it was last there.
struct About {
    key: RowKey,
    details: Details,
    targets: Vec<Target>,
}

impl EventEmitter<Asked> for List {}

impl List {
    pub fn new(monitor: Entity<Monitor>, store: Store, cx: &mut Context<Self>) -> Self {
        cx.observe(&monitor, |this, _, cx| {
            this.refresh(cx);
            cx.notify();
        })
        .detach();
        let mut tree = TreeState::default();
        tree.sorting.sort = store.sort();
        let mut this = Self {
            monitor,
            store,
            tree,
            table: Rc::default(),
            scroll: UniformListScrollHandle::new(),
            about: None,
        };
        this.refresh(cx);
        this
    }

    pub fn table(&self) -> &ProcessTable {
        &self.table
    }

    fn refresh(&mut self, cx: &App) {
        let monitor = self.monitor.read(cx);
        if let Some(snap) = monitor.shown() {
            let forest = monitor.forests.get(snap);
            let tiers = monitor.tiers();
            let table = ProcessTable::navigable(snap, &forest, tiers, &mut self.tree);
            self.table = Rc::new(table);
        }
        let subject = self.table.subject.as_ref();
        let same = |about: &About| subject.is_some_and(|subject| subject.key == about.key);
        if self.about.as_ref().is_some_and(same) {
            self.keep();
        }
    }

    /// What is known of the row that is chosen.
    fn keep(&mut self) {
        self.about = self.table.subject.as_ref().map(|subject| About {
            key: subject.key.clone(),
            details: self.table.details.clone(),
            targets: subject.targets.clone(),
        });
    }

    /// Whether the row that was pressed last is not there any more. Something else is
    /// chosen in its place then.
    pub fn is_gone(&self) -> bool {
        let subject = self.table.subject.as_ref();
        self.about
            .as_ref()
            .is_some_and(|about| subject.is_none_or(|subject| subject.key != about.key))
    }

    /// What is known of the row that was pressed last, also once it is gone.
    pub fn about(&self) -> Option<&Details> {
        Some(&self.about.as_ref()?.details)
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
        cx.notify();
    }

    /// Show a row.
    pub fn press(&mut self, key: RowKey, cx: &mut Context<Self>) {
        self.tree.choose(key.clone());
        self.about = None;
        self.changed(cx);
        self.keep();
        cx.emit(Asked::Row(key));
    }

    pub fn toggle(&mut self, key: RowKey, cx: &mut Context<Self>) {
        if !self.tree.expanded.remove(&key) {
            self.tree.expanded.insert(key);
        }
        self.changed(cx);
    }

    pub fn sort(&mut self, by: Sort, cx: &mut Context<Self>) {
        let sort = match self.tree.sorting.sort == by {
            true => Sort::Tiers,
            false => by,
        };
        self.tree.sorting.sort = sort;
        // It is only an order: one that is not kept is there again the next time.
        let _ = self.store.set_sort(sort);
        self.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
        self.changed(cx);
    }

    fn head(
        &self,
        by: Sort,
        title: &'static str,
        width: Option<Pixels>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let colors = &theme.colors;
        let sorted = self.tree.sorting.sort == by;
        marked(format!("sort-{title}"))
            .flex()
            .flex_none()
            .child(
                div()
                    .id(title)
                    .flex()
                    .items_center()
                    .h(px(40.))
                    .when_some(width, |head, width| head.w(width).justify_end())
                    .text_size(theme.text_size(TextSize::Sm))
                    .text_color(if sorted {
                        colors.focus
                    } else {
                        colors.fg_muted
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.sort(by, cx)))
                    .child(title)
                    .children((sorted && by != Sort::Tiers).then(|| {
                        Icon::new(IconName::ChevronDown)
                            .size(IconSize::Xs)
                            .color(colors.focus)
                    })),
            )
            .into_any_element()
    }

    fn row(&self, at: usize, row: &ProcessRow, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let colors = &theme.colors;
        let (pressed, key) = (colors.hover, row.key.clone());
        let toggled = row.key.clone();
        let chevron = match row.expanded {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };
        let color = name_color(row.tone(), colors);
        let main = row.tone();
        let ink = |on| match on {
            Tone::Muted if main != Tone::Muted => colors.fg_subtle,
            _ => color,
        };
        let name = match (&row.key, row.label.as_slice()) {
            (RowKey::Container(_), [name, id]) => div()
                .flex()
                .flex_col()
                .child(
                    name_run(std::slice::from_ref(name), ink)
                        .text_ellipsis_start()
                        .overflow_hidden()
                        .debug_selector(|| "container-name".into()),
                )
                .child(
                    small(id.as_str().trim_start_matches(" · ").to_owned(), cx)
                        .whitespace_nowrap()
                        .text_ellipsis_start()
                        .overflow_hidden()
                        .debug_selector(|| "container-id".into()),
                ),
            _ => name_run(&row.label, ink).text_ellipsis_start(),
        };
        let last = match self.tree.sorting.sort {
            Sort::Age => value(
                row.age.map(format::short_age).unwrap_or_default(),
                Tone::Muted,
                LAST,
                cx,
            ),
            _ => value(row.memory.text.clone(), row.memory.tone, LAST, cx),
        };
        div()
            .id(("row", at))
            .flex()
            .items_center()
            .w_full()
            .h(TOUCH)
            .pr(GAP)
            .active(move |style| style.bg(pressed))
            .on_click(cx.listener(move |this, _, _, cx| this.press(key.clone(), cx)))
            .child(div().flex_none().w(INDENT * row.depth as f32))
            .child(match row.expandable {
                true => marked(format!("open-{}", row.text()))
                    .flex_none()
                    .child(
                        div()
                            .id(("open", at))
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(CHEVRON)
                            .h(TOUCH)
                            // Not a press on the row.
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle(toggled.clone(), cx);
                            }))
                            .child(Icon::new(chevron).size(IconSize::Sm).color(colors.fg_muted)),
                    )
                    .into_any_element(),
                false => div().flex_none().w(CHEVRON).into_any_element(),
            })
            .child(glyph(row.icon, px(14.), color, cx).w(px(20.)))
            .child(
                // A path tells most at its end.
                name.flex_1().min_w_0().pl_1().overflow_hidden(),
            )
            .child(value(row.cpu.text.clone(), row.cpu.tone, CPU, cx))
            .child(last)
            .debug_selector({
                let text = row.text();
                move || format!("row-{text}")
            })
            .into_any_element()
    }

    /// What the host uses, over the list.
    fn summary(&self, cx: &App) -> Option<Div> {
        let monitor = self.monitor.read(cx);
        let snap = monitor.shown()?;
        let panel = HostPanel::new(snap, monitor.charts(), DETAIL);
        let colors = &cx.theme().colors;
        let used = format::bytes(panel.used);
        let usage = Tone::cpu(panel.usage);
        Some(tiles(
            [
                (
                    "CPU",
                    format!("{:.0}%", panel.usage),
                    usage,
                    vec![Trace::up(panel.cpu, Hue::Cpu.color(colors))],
                ),
                (
                    "Memory",
                    used,
                    Tone::Primary,
                    vec![Trace::up(panel.memory, Hue::Memory.color(colors))],
                ),
            ],
            cx,
        ))
    }
}

fn value(text: impl Into<SharedString>, on: Tone, width: Pixels, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .flex_none()
        .justify_end()
        .w(width)
        .whitespace_nowrap()
        .text_size(cx.theme().text_size(TextSize::Sm))
        .text_color(tone(on, colors))
        .child(text.into())
}

type Tile = (&'static str, String, Tone, Vec<Trace>);

/// How much of things is used, side by side over their graphs.
fn tiles(all: [Tile; 2], cx: &App) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    div()
        .flex()
        .flex_none()
        .gap_2()
        .px(GAP)
        .children(all.map(|(label, used, on, traces)| {
            let on = match on {
                Tone::Good => Tone::Primary,
                on => on,
            };
            div()
                .debug_selector(move || format!("tile-{label}"))
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .p_2()
                .rounded(theme.radius(Radius::Md))
                .border_1()
                .border_color(colors.border)
                .bg(colors.surface)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .whitespace_nowrap()
                        .child(small(label, cx))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::BOLD)
                                .text_size(theme.text_size(TextSize::Sm))
                                .text_color(tone(on, colors))
                                .child(used),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(CHART)
                        .child(chart(traces, Some(colors.border)).size_full()),
                )
        }))
}

impl Render for List {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (count, border) = (self.table.rows.len(), theme.colors.border);
        let last = match self.tree.sorting.sort {
            Sort::Age => ("Age", Sort::Age),
            _ => ("Memory", Sort::Memory),
        };
        let spread = div().flex_1();
        div()
            .flex()
            .flex_col()
            .size_full()
            .pt_2()
            .gap_1()
            .text_size(theme.text_size(TextSize::Base))
            .children(self.summary(cx))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_4()
                    .px(GAP)
                    .border_b_1()
                    .border_color(border)
                    .child(self.head(Sort::Tiers, "Default", None, cx))
                    .child(self.head(Sort::Age, "Age", None, cx))
                    .child(spread)
                    .child(
                        div()
                            .flex()
                            .child(self.head(Sort::Cpu, "CPU", Some(CPU), cx))
                            .child(match last {
                                ("Memory", by) => self.head(by, "Memory", Some(LAST), cx),
                                _ => div().w(LAST).into_any_element(),
                            }),
                    ),
            )
            .child(
                uniform_list(
                    "rows",
                    count,
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        let table = Rc::clone(&this.table);
                        range
                            .filter_map(|at| Some(this.row(at, table.rows.get(at)?, cx)))
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0(),
            )
    }
}

/// The row that was pressed last, as a screen of its own.
pub fn page(list: &Entity<List>, cx: &App) -> Option<Div> {
    let state = list.read(cx);
    let About { key, details, .. } = state.about.as_ref()?;
    let theme = cx.theme();
    let colors = &theme.colors;
    let recent: RowUse = state.monitor.read(cx).recent(key);
    let find = |label: &str| {
        let used = details.used.iter().find(|used: &&Used| used.label == label);
        used.map_or((String::new(), Tone::Primary), |used| {
            (used.value.clone(), used.tone)
        })
    };
    let (cpu, memory) = (find("CPU"), find("Memory"));
    let hue = |hue: Hue| -> Hsla { hue.color(colors) };
    let graphs = tiles(
        [
            (
                "CPU",
                cpu.0,
                cpu.1,
                vec![Trace::up(recent.cpu, hue(Hue::Cpu))],
            ),
            (
                "Memory",
                memory.0,
                memory.1,
                vec![Trace::up(recent.memory, hue(Hue::Memory))],
            ),
        ],
        cx,
    );
    let facts = details.facts.iter().map(|fact| {
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap_4()
            .child(small(fact.label, cx).flex_none())
            .child(div().min_w_0().text_right().child(fact.value.clone()))
    });
    let lists = details.lists.iter().map(|list| {
        let more = (list.more > 0).then(|| small(format!("{} more", list.more), cx));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(small(list.label, cx))
            .children(list.items.clone())
            .children(more)
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_4()
            .pt_2()
            .pb_6()
            .text_size(theme.text_size(TextSize::Base))
            .child(graphs)
            .child(div().px(GAP).flex().flex_col().gap_2().children(facts))
            .child(div().px(GAP).flex().flex_col().gap_4().children(lists)),
    )
}

/// What a row is called, and what it is.
pub fn title(list: &List) -> Option<(String, String)> {
    let About {
        details, targets, ..
    } = list.about.as_ref()?;
    let what = match targets.len() {
        1 => details.kind.name().to_owned(),
        count => format!("{} · {count} processes", details.kind.name()),
    };
    Some((details.title.clone(), what))
}
