//! The work of every machine.

use std::rc::Rc;

use ely_core::layout::Scrollbar;
use ely_core::primitives::IconName;
use ely_core::theme::{ActiveTheme as _, Palette, TextSize};
use gpui::{
    div, prelude::*, px, AnyElement, App, Axis, Context, Div, Entity, FontWeight, Hsla, Pixels,
    Point, ScrollStrategy, Window,
};
use gpui_components::{Align, Column, ColumnTree, ContextMenu, Menu, MenuItem, TreeRow};
use syswatch_core::fleet::{Key, Row, Share, Subject, Table};
use syswatch_core::format;
use syswatch_core::order::{HostSort, Sort};
use syswatch_core::panels::RowUse;
use syswatch_core::procs::Offer;
use syswatch_core::series::Series;
use syswatch_core::signal::Signal;
use syswatch_core::tone::Tone;

use super::{Asked, Fleet};
use crate::command::View;
use crate::components::Panel;
use crate::layout::{GAP, PANEL_PADDING, ROW};
use crate::monitor::Monitor;
use crate::theme::{selected_tone, tone, Hue};
use crate::window::finder;
use crate::window::head::{self, Head};
use crate::window::process_activity::{self, Tint};
use crate::window::processes::{
    self, characters, key_menu_place, row_label, row_line, Press, ADVANCE,
};
use crate::window::row_menu;
use crate::window::section::{self, Glows, Sections};
use crate::window::{details, ending};

const COUNT: Pixels = px(64.);
const AGE: Pixels = px(processes::AGE);
const MEMORY: Pixels = px(96.);
/// The least a machine's column takes.
const MACHINE: Pixels = px(64.);
/// Room beside the hostname for the info icon and sort arrow.
const BETWEEN: Pixels = px(32.);
const LAST: Pixels = px(12.);
/// A line's column.
const LINE: Pixels = px(88.);
/// Clear of the scrollbar.
const END: Pixels = px(14.);
/// The least that names get where each machine has a column.
const NAMES: Pixels = px(242.);
/// A row's menu: what it was opened on, even when rows move meanwhile.
pub(super) struct RowMenu {
    pub subject: Subject,
    pub offer: Offer,
    /// Counts openings.
    pub number: u64,
    /// Where it is to open. Told once: a list that comes back on screen would open
    /// its menu again.
    pub at: Option<Point<Pixels>>,
}

impl RowMenu {
    fn request(&mut self) -> Option<(u64, Point<Pixels>)> {
        Some((self.number, self.at.take()?))
    }
}

/// The width that `characters` take with a column's space.
fn taken(characters: usize, size: Pixels) -> Pixels {
    (size * ADVANCE * characters as f32 + BETWEEN).ceil()
}

/// The width of each machine's column, where a list `width` wide has room for
/// them all, and whether it has for lines of each too.
fn own_columns(names: &[String], size: Pixels, width: Pixels) -> Option<(Vec<Pixels>, bool)> {
    let wide = |name: &String| taken(name.chars().count(), size).max(MACHINE);
    let columns: Vec<_> = names.iter().map(wide).collect();
    let rules = head::RULE * (names.len() + 2) as f32;
    let room =
        width - (GAP + PANEL_PADDING) * 2. - COUNT - AGE - MEMORY - LAST - END - NAMES - rules;
    let all = columns.iter().fold(px(0.), |all, width| all + *width);
    let lines = all + LINE * (names.len() + 1) as f32 <= room;
    (all <= room).then_some((columns, lines))
}

/// What a column after the names shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    /// The CPU of a machine.
    Cpu(usize),
    CpuLine(usize),
    Busiest,
    Count,
    Age,
    Memory,
    MemoryLine,
    /// Clear of the scrollbar.
    Last,
}

impl Cell {
    fn divided(self) -> bool {
        matches!(
            self,
            Self::Age | Self::Cpu(_) | Self::Busiest | Self::Memory
        )
    }
}

/// Draws the list's labels and cells.
struct Painter {
    table: Rc<Table>,
    /// The characters there is room for in a name.
    room: usize,
    /// The machines and their names.
    machines: Vec<Entity<Monitor>>,
    names: Vec<String>,
    columns: Vec<(Cell, Pixels)>,
    charts: bool,
    colors: Palette,
    activity: Option<Tint>,
}

impl Painter {
    fn activity(&self, row: usize, cx: &App) -> f32 {
        let Some(tint) = &self.activity else {
            return 0.;
        };
        self.table.rows[row].activity(
            |at| self.machines[at].read(cx).latest()?.host.home.as_deref(),
            |at, key| {
                self.machines[at]
                    .read(cx)
                    .activity()
                    .map_or(0., |activity| tint.strength(activity, key))
            },
        )
    }

    fn color(&self, row: usize, on: Tone) -> Hsla {
        if self.table.chosen.contains(&row) {
            selected_tone(on, &self.colors)
        } else {
            tone(on, &self.colors)
        }
    }

    fn label(&self, at: usize, cx: &App) -> AnyElement {
        let row = &self.table.rows[at];
        let label = (&*row.label, &*row.marks, self.room);
        let termination = row
            .own
            .iter()
            .filter(|_| !row.expanded)
            .zip(&self.machines)
            .filter_map(|(own, monitor)| monitor.read(cx).termination(own.as_ref()?))
            .max_by_key(|state| matches!(state, crate::monitor::Termination::Failed { .. }));
        row_label(row.icon, label, &self.colors, cx, |on| self.color(at, on))
            .children(termination.map(|state| ending::mark(state, |tone| self.color(at, tone), cx)))
            .into_any_element()
    }

    fn cell(&self, at: usize, column: usize, cx: &App) -> AnyElement {
        let row = &self.table.rows[at];
        let (cell, width) = self.columns[column];
        let draw = |body: Div| {
            if cell.divided() {
                let charted = self.charts && matches!(cell, Cell::Cpu(_) | Cell::Memory);
                head::readout(body, width, self.colors.border, charted)
                    .debug_selector(|| format!("fleet-rule-{cell:?}-{at}"))
                    .into_any_element()
            } else {
                body.into_any_element()
            }
        };
        let text = |content: String, on: Tone| {
            #[cfg(test)]
            let content = div()
                .debug_selector(|| format!("fleet-value-{cell:?}-{at}"))
                .child(content);
            draw(
                div()
                    .whitespace_nowrap()
                    .text_color(self.color(at, on))
                    .child(content),
            )
        };
        let nothing = || draw(div());
        // Only load worth noticing is coloured.
        let load = |share: &Share| match share.tone {
            Tone::Good => Tone::label(share.cpu),
            on => on,
        };
        let line = |series, on, hue| {
            let emphasis = if self.table.chosen.contains(&at) {
                1.
            } else {
                self.activity(at, cx).abs()
            };
            self.line(at, series, on, hue, emphasis)
        };
        match cell {
            Cell::Cpu(machine) => match &row.cpu[machine] {
                Some(share) => text(share.text.clone(), load(share)),
                None => nothing(),
            },
            Cell::Busiest => match row.busiest() {
                // Idle everywhere.
                Some((_, share)) if share.cpu.is_some_and(|cpu| cpu < 0.5) => {
                    text(share.text.clone(), load(share))
                }
                Some((machine, share)) => {
                    let content = format!("{} {:>5}", self.names[machine], share.text);
                    text(content, load(share))
                }
                None => nothing(),
            },
            Cell::CpuLine(machine) => match (&row.cpu[machine], &row.own[machine]) {
                (Some(share), Some(own)) => {
                    let series = RowUse::cpu(&self.machines[machine].read(cx).history, own);
                    line(series, Tone::label(share.cpu), Hue::Cpu)
                }
                _ => nothing(),
            },
            Cell::MemoryLine => {
                let parts: Vec<_> = self
                    .machines
                    .iter()
                    .zip(&row.own)
                    .filter_map(|(machine, own)| {
                        let machine = machine.read(cx);
                        Some((&machine.history, own.as_ref()?, machine.memory()))
                    })
                    .collect();
                let series = RowUse::memory_together(&parts);
                line(series, row.memory.tone, Hue::Memory)
            }
            Cell::Count => text(row.count.to_string(), Tone::Muted),
            Cell::Age => match row.age {
                Some(age) => text(format::short_age(age), Tone::Muted),
                None => nothing(),
            },
            Cell::Memory => text(row.memory.text.clone().into_owned(), row.memory.tone),
            Cell::Last => nothing(),
        }
    }

    fn line(&self, at: usize, series: Series, on: Tone, hue: Hue, emphasis: f32) -> AnyElement {
        div()
            .w_full()
            .debug_selector(|| format!("fleet-line-{hue:?}-{at}"))
            .child(row_line(series, on, hue, emphasis, &self.colors))
            .into_any_element()
    }
}

fn tree_row(row: &Row) -> TreeRow {
    let key = format!("{:?}", row.key);
    if row.expandable {
        TreeRow::branch(key, row.text(), row.depth, row.expanded)
    } else {
        TreeRow::leaf(key, row.text(), row.depth)
    }
}

fn columns(
    names: &[String],
    own: Option<(Vec<Pixels>, bool)>,
    size: Pixels,
    colors: &Palette,
) -> Vec<(Cell, Pixels, Column)> {
    let readout = |cell: Cell, width: Pixels| {
        let width = width + if cell.divided() { head::RULE } else { px(0.) };
        let column = Column::new("", width)
            .align(Align::End)
            .text_color(colors.fg_subtle);
        let column = if cell.divided() {
            head::divided(column, width, colors.border)
        } else {
            column
        };
        (cell, width, column)
    };
    let cpu = |cell, width| {
        let (cell, width, column) = readout(cell, width);
        (
            cell,
            width,
            column.text_color(colors.fg).font_weight(FontWeight::BOLD),
        )
    };
    let lined = own.as_ref().is_some_and(|(_, lines)| *lines);
    let (count, width, title) = readout(Cell::Count, COUNT);
    let mut columns = vec![
        (count, width, title.head(|_, cx| head::count(cx))),
        readout(Cell::Age, AGE),
    ];
    match own {
        Some((widths, lines)) => {
            for (at, width) in widths.into_iter().enumerate() {
                if lines {
                    // The chart takes the room reserved for a long hostname.
                    let line = LINE + width - head::CPU_WITH_CHART;
                    columns.push(readout(Cell::Cpu(at), head::CPU_WITH_CHART));
                    columns.push((
                        Cell::CpuLine(at),
                        line,
                        head::chart(line, colors.fg).font_weight(FontWeight::BOLD),
                    ));
                } else {
                    columns.push(cpu(Cell::Cpu(at), width));
                }
            }
        }
        None => {
            // The longest name and its CPU.
            let longest = names.iter().map(|name| name.chars().count()).max();
            let width = taken(
                (longest.unwrap_or_default() + 6).max("Busiest CPU".len()),
                size,
            );
            columns.push(cpu(Cell::Busiest, width));
        }
    }
    if lined {
        let line = LINE + MEMORY - head::MEMORY_WITH_CHART;
        columns.push(readout(Cell::Memory, head::MEMORY_WITH_CHART));
        columns.push((Cell::MemoryLine, line, head::chart(line, colors.fg_subtle)));
    } else {
        columns.push(readout(Cell::Memory, MEMORY));
    }
    // Memory does not touch the scrollbar.
    columns.push(readout(Cell::Last, LAST));
    columns
}

impl Fleet {
    /// A title that sorts rows.
    fn head(&self, by: HostSort, title: &str, cx: &App) -> Head {
        let preferences = self.preferences.clone();
        let now = preferences.read(cx).all_hosts_sort();
        // Every host's, where they are sorted by the one each row uses most of.
        let any = match (&now.host, &by.host) {
            (Some(now), Some(_)) => !self.columns.iter().any(|(_, id)| id == now),
            (now, by) => now.is_none() || by.is_none(),
        };
        let sorted = now.by == by.by && (any || now.host == by.host);
        let tip = match (by.by, sorted) {
            (Sort::Tiers, _) => "Default order".into(),
            (Sort::Cpu, false) if by.host.is_some() => {
                head::told(&format!("CPU of {title}"), false)
            }
            _ => head::told(title, sorted),
        };
        // The order there is without a press, also once there was one.
        let to = if sorted {
            HostSort::default()
        } else {
            by.clone()
        };
        Head {
            id: match &by.host {
                Some(host) => format!("host-{host}").into(),
                None => title.to_owned().into(),
            },
            title: title.to_owned().into(),
            sorted: sorted && by.by != Sort::Tiers,
            tip,
            press: Rc::new(move |cx| {
                let to = to.clone();
                preferences.update(cx, |preferences, cx| preferences.set_all_hosts_sort(to, cx));
            }),
        }
    }

    pub(super) fn open_menu_by_key(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.table.selected else {
            return;
        };
        let headers = self.headers();
        let place = headers.place(selected);
        self.scroll.scroll_to_item(place, ScrollStrategy::Nearest);
        let at = key_menu_place(selected, &headers, &self.scroll);
        self.open_menu(selected, at, cx);
    }

    fn menu(&self, cx: &mut Context<Self>) -> Menu {
        let Some(RowMenu { subject, offer, .. }) = &self.menu else {
            return Menu::new();
        };
        let this = cx.entity();
        let row = &subject.row;
        let (view, asked) = (this.clone(), subject.clone());
        let ask = move |signal: Signal, cx: &mut App| {
            let subject = Box::new(asked.clone());
            view.update(cx, |_, cx| cx.emit(Asked::End { signal, subject }));
        };
        let targets = subject.on.iter().flat_map(|on| &on.targets);
        let mut menu = Menu::new()
            .item(ending::item(targets, true, ask))
            .separator();
        if row.expandable && subject.rows == 1 {
            menu = row_menu::branch_items(menu, row.expanded, cx, |expanded, all| {
                let (view, key) = (this.clone(), row.key.clone());
                move |_: &mut Window, cx: &mut App| {
                    view.update(cx, |view, cx| view.expand(&key, expanded, all, cx));
                }
            });
        }
        // All of it is on one machine.
        if let [on] = subject.on.as_slice() {
            let (view, id) = (this.clone(), on.id.clone());
            let item = MenuItem::new(format!("Show {}", on.name))
                .icon(IconName::Server)
                .on_click(move |_, cx| {
                    view.update(cx, |_, cx| cx.emit(Asked::Show(id.clone())));
                });
            menu = menu.item(item);
        }
        // Several rows of several machines are ended and copied, nothing else.
        if (row.expandable && subject.rows == 1) || subject.on.len() == 1 {
            menu = menu.separator();
        }
        menu = row_menu::copies(menu, &offer.copies);
        if subject.rows == 1 {
            let (view, name) = (this.clone(), subject.label.clone());
            let find = MenuItem::new("Find by This Name").icon(IconName::Search);
            menu = menu.separator().item(find.on_click(move |window, cx| {
                view.update(cx, |view, cx| view.look_for(&name, window, cx));
            }));
        }
        if let (Some(parent), [on]) = (offer.parent.clone(), subject.on.as_slice()) {
            let (view, key) = (this.clone(), Key::Row(on.id.clone(), parent));
            let show = MenuItem::new("Show Parent").icon(IconName::ArrowUp);
            menu = menu.item(show.on_click(move |window, cx| {
                let key = key.clone();
                view.update(cx, |view, cx| view.drill(key, window, cx));
            }));
        }
        menu
    }

    /// The sections of the rows, lit where the pointer is.
    fn sections(&mut self, window: &Window, cx: &App) -> Sections {
        let (now, table) = (cx.background_executor().now(), &self.table);
        let of = || table.rows.iter().map(|row| row.section.clone());
        let resting = Sections::new(of(), &Glows::<Key>::default(), now);
        let find = |key: &Key| {
            let row = table.rows.iter().position(|row| &row.key == key)?;
            resting.of(row).cloned()
        };
        self.glows.follow(find, now);
        if self.glows.moving(now) {
            window.request_animation_frame();
        }
        Sections::new(of(), &self.glows, now)
    }

    pub(super) fn list(
        &mut self,
        room: details::Room,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Panel {
        let width = room.list();
        let sections = Rc::new(self.sections(window, cx));
        let (lines, tints) = (sections.clone(), sections.clone());
        let (hovered, hover) = (self.table.clone(), cx.entity());
        let (titled, title_hover) = (self.table.clone(), cx.entity());
        let headers = self.headers();
        let bar = section::bar(&headers);
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let small = theme.text_size(TextSize::Xs);
        let names: Vec<_> = self.columns.iter().map(|(name, _)| name.clone()).collect();
        let pixels = |size: TextSize| theme.text_size(size).to_pixels(window.rem_size());
        let own = own_columns(&names, pixels(TextSize::Xs), width);
        let charts = own.as_ref().is_some_and(|(_, lines)| *lines);
        let mut columns = columns(&names, own, pixels(TextSize::Sm), &colors);
        let name = self.head(HostSort::default(), "Name", cx);
        for (cell, _, column) in &mut columns {
            let all = |by| HostSort { by, host: None };
            let cpu = |host: &str| HostSort {
                by: Sort::Cpu,
                host: Some(host.to_owned()),
            };
            let (head, measurement) = match (*cell, charts) {
                (Cell::Cpu(at), false) | (Cell::CpuLine(at), true) => {
                    let (name, id) = &self.columns[at];
                    (self.head(cpu(id), name, cx), head::CPU)
                }
                (Cell::Busiest, _) => (self.head(all(Sort::Cpu), "Busiest CPU", cx), head::BUSIEST),
                (Cell::Age, _) => (self.head(all(Sort::Age), "Age", cx), head::AGE),
                (Cell::Memory, false) | (Cell::MemoryLine, true) => {
                    (self.head(all(Sort::Memory), "Memory", cx), head::MEMORY)
                }
                _ => continue,
            };
            *column = column.clone().head(move |_, cx| head.draw(measurement, cx));
        }
        let widths = columns.iter().map(|(_, width, _)| *width);
        let name_room = characters(width, widths, pixels(TextSize::Sm));
        let rules = Rc::new(head::ColumnRules::new(
            columns
                .iter()
                .map(|(cell, width, _)| (*width, cell.divided())),
        ));
        let (cells, titles): (Vec<_>, Vec<_>) = columns
            .into_iter()
            .map(|(cell, width, column)| ((cell, width), column))
            .unzip();
        // A machine that is gone is left out with its column.
        let machines = self.columns.iter().filter_map(|(_, id)| {
            let member = self.members.iter().find(|member| &member.id == id)?;
            Some(member.monitor.clone())
        });
        let machines: Vec<_> = machines.collect();
        let now = cx.background_executor().now();
        let has_activity = machines
            .iter()
            .any(|monitor| monitor.read(cx).activity().is_some());
        let activity = has_activity.then(|| Tint::new(cx));
        let next_wake = (!cx.reduce_motion() && has_activity)
            .then(|| {
                let visible =
                    process_activity::visible_rows(&self.scroll, &headers, self.table.rows.len());
                let mut soonest = None;
                for row in &self.table.rows[visible] {
                    row.visit_activity(
                        |at| machines[at].read(cx).latest()?.host.home.as_deref(),
                        |at, key| {
                            if let Some(delay) = machines[at]
                                .read(cx)
                                .activity()
                                .and_then(|activity| activity.pulse(key)?.next_step(now))
                            {
                                soonest = Some(match soonest {
                                    Some(prev) => std::cmp::min(prev, delay),
                                    None => delay,
                                });
                            }
                        },
                    );
                }
                soonest
            })
            .flatten();
        self.activity_wake = process_activity::wake(next_wake, cx);
        let painter = Rc::new(Painter {
            room: name_room,
            table: self.table.clone(),
            machines,
            names,
            columns: cells,
            charts,
            colors: colors.clone(),
            activity,
        });
        let rows: Vec<TreeRow> = self.table.rows.iter().map(tree_row).collect();
        let (labels, backgrounds, cells) = (painter.clone(), painter.clone(), painter);
        let (select, toggle, menu) = (cx.entity(), cx.entity(), cx.entity());
        let quiet = colors.fg_subtle;
        let chosen = self.table.chosen.clone();
        let tree = ColumnTree::new("fleet", rows)
            .title("", {
                let name = name.draw(head::NAME, cx);
                move |title| {
                    title
                        .flex()
                        .pl_2()
                        .text_size(small)
                        .text_color(quiet)
                        .child(name)
                }
            })
            .columns(titles.into_iter().map(|column| column.text_size(small)))
            .label(move |row, _, cx| labels.label(row, cx))
            .sections(headers, bar, move |row, held, _, cx| {
                let (key, section) = (titled.rows[row].key.clone(), lines.of(row).cloned());
                let this = title_hover.clone();
                let hover = move |over, cx: &mut App| {
                    this.update(cx, |this, cx| {
                        let now = cx.background_executor().now();
                        let place = (key.clone(), true);
                        this.glows.hover(place, over, section.clone(), now);
                        cx.notify();
                    });
                };
                lines.header(row, held, rules.clone(), hover, cx)
            })
            .behind(move |row, _, cx| {
                let section = tints.tint(row, cx);
                let level = backgrounds.activity(row, cx);
                process_activity::background(row, level, section, cx)
            })
            .on_hover(move |row, over, _, cx| {
                let key = hovered.rows[row].key.clone();
                let section = sections.of(row).cloned();
                hover.update(cx, |this, cx| {
                    let now = cx.background_executor().now();
                    this.glows.hover((key, false), over, section, now);
                    cx.notify();
                });
            })
            .cell(move |row, column, _, cx| cells.cell(row, column, cx))
            .selected(self.table.selected)
            .also_selected(move |row| chosen.contains(&row))
            .row_height(ROW)
            .track_scroll(&self.scroll)
            .on_select(move |row, window, cx| {
                let press = Press::of(window, cx);
                select.update(cx, |this, cx| this.select(row, press, cx));
            })
            .on_toggle(move |row, expanded, window, cx| {
                let all = window.modifiers().secondary(cx);
                toggle.update(cx, |this, cx| this.toggle(row, expanded, all, cx));
            })
            .on_secondary(move |row, at, _, cx| {
                menu.update(cx, |this, cx| this.open_menu(row, at, cx));
            })
            .size_full()
            .pr(END);
        let request = self.menu.as_mut().and_then(RowMenu::request);
        let tree = ContextMenu::new("fleet-menu", self.menu(cx))
            .manual(request)
            .size_full()
            .child(tree);
        let over = cx.listener(|this, over: &bool, _, cx| {
            this.over = *over;
            cx.notify();
        });
        let tree = div()
            .id("fleet-held")
            .size_full()
            .on_hover(over)
            .child(tree);
        let bar = {
            let state = self.scroll.0.borrow();
            Scrollbar::new("fleet-bar", &state.base_handle, Axis::Vertical)
        };
        Panel::new(View::Processes.title())
            .icon(View::Processes.icon(), colors.fg_muted)
            .note(match self.table.of {
                Some(all) => finder::count(self.table.rows.len(), all),
                None => format!(
                    "{} · CPU per computer",
                    processes::process_counts(self.table.work, self.table.pids)
                ),
            })
            .trailing(room.toolbar(finder::field(self.finder.as_ref(), cx), &self.preferences))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(tree)
                    .child(
                        // Beside the rows, not their titles.
                        div().absolute().top(ROW).bottom_0().right_0().child(bar),
                    )
                    .children(
                        self.table
                            .rows
                            .is_empty()
                            .then_some(self.table.of)
                            .flatten()
                            .map(|_| finder::none(cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_room_for_what_columns_leave() {
        let room =
            |width, columns: &[Pixels]| characters(px(width), columns.iter().copied(), px(12.));
        let columns = [px(100.), px(60.)];
        assert_eq!(room(129. + 160. + 72. + 1., &columns), 10);
        assert_eq!(room(129. + 160. + 72. - 1., &columns), 9);
        assert_eq!(room(50., &columns), 0);
    }

    #[test]
    fn machines_have_columns_where_their_whole_names_fit() {
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let columns = |of: &[&str], width: f32| {
            let of: Vec<String> = names(of);
            own_columns(&of, px(11.), px(width))
        };
        let short = columns(&["web", "db"], 1100.).unwrap();
        assert_eq!(short, (vec![MACHINE, MACHINE], true));
        let tight = columns(&["web", "db"], 800.).unwrap();
        assert_eq!(tight, (vec![MACHINE, MACHINE], false));
        let (long, _) = columns(&["a-name-of-some-length", "db"], 1100.).unwrap();
        assert!(long[0] >= px(21. * 6.6 + 20.), "{long:?}");
        // With an age beside them, in a window as wide as at first.
        let hosts = ["studio", "web", "db", "build-mac", "a-longer-host-name"];
        assert!(columns(&hosts, 1028.).is_some());
        assert!(columns(&["web", "db"], 640.).is_none());
        assert!(columns(&["a-name-of-some-length"; 5], 1100.).is_none());
    }
}
