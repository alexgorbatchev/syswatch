//! The work of every machine.

use std::rc::Rc;

use ely_core::layout::Scrollbar;
use ely_core::menus::{ContextMenu, Menu, MenuItem};
use ely_core::primitives::IconName;
use ely_core::theme::{ActiveTheme as _, Palette, TextSize};
use gpui::{
    div, prelude::*, px, AnyElement, App, Axis, ClipboardItem, Context, FontWeight, Hsla, Pixels,
    Point, ScrollStrategy,
};
use gpui_components::{Align, Column, ColumnTree, TreeRow};
use syswatch_core::fleet::{Row, Table};
use syswatch_core::tone::Tone;

use super::{Asked, Fleet};
use crate::command::View;
use crate::components::Panel;
use crate::layout::{GAP, PANEL_PADDING, ROW};
use crate::theme::{selected_tone, tone};
use crate::window::processes::{details, key_menu_place, row_label};

const COUNT: Pixels = px(84.);
const MEMORY: Pixels = px(100.);
const MACHINE: Pixels = px(112.);
const BUSIEST: Pixels = px(220.);
const LAST: Pixels = px(12.);
/// Clear of the scrollbar.
const END: Pixels = px(14.);
/// The least that names get where each machine has a column.
const NAMES: Pixels = px(320.);
/// What fits in a machine's column.
const MACHINE_NAME: usize = 13;

/// A row's menu: what it was opened on, even when rows move meanwhile.
pub(super) struct RowMenu {
    pub row: Row,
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

/// Whether each machine has a column of its own in a window this wide.
fn has_columns(machines: usize, width: Pixels) -> bool {
    let room = width - (GAP + PANEL_PADDING) * 2. - COUNT - MEMORY - LAST - END;
    MACHINE * machines as f32 + NAMES <= room
}

fn cut(name: &str) -> String {
    match name.char_indices().nth(MACHINE_NAME) {
        Some((end, _)) => {
            let end = name[..end].char_indices().last().map_or(0, |(at, _)| at);
            format!("{}…", &name[..end])
        }
        None => name.to_owned(),
    }
}

/// Draws the list's labels and cells.
struct Painter {
    table: Rc<Table>,
    /// The machines' names.
    names: Vec<String>,
    columns: bool,
    colors: Palette,
}

impl Painter {
    fn color(&self, row: usize, on: Tone) -> Hsla {
        if self.table.selected == Some(row) {
            selected_tone(on, &self.colors)
        } else {
            tone(on, &self.colors)
        }
    }

    fn label(&self, at: usize) -> AnyElement {
        let row = &self.table.rows[at];
        row_label(row.icon, &row.label, |on| self.color(at, on))
    }

    fn cell(&self, at: usize, column: usize) -> AnyElement {
        let row = &self.table.rows[at];
        let text = |content: String, on: Tone| {
            div()
                .whitespace_nowrap()
                .text_color(self.color(at, on))
                .child(content)
                .into_any_element()
        };
        let cpu = match self.columns {
            true => self.names.len(),
            false => 1,
        };
        if column < cpu {
            let found = match self.columns {
                true => row.cpu[column].as_ref().map(|share| (column, share)),
                false => row.busiest(),
            };
            let Some((machine, share)) = found else {
                return div().into_any_element();
            };
            let on = match share.tone {
                // Only load worth noticing is coloured.
                Tone::Good => Tone::label(share.cpu),
                on => on,
            };
            let content = match self.columns {
                true => share.text.clone(),
                // Idle everywhere.
                false if share.cpu.is_some_and(|cpu| cpu < 0.5) => share.text.clone(),
                false => format!("{} {:>5}", cut(&self.names[machine]), share.text),
            };
            return text(content, on);
        }
        match column - cpu {
            0 if row.count == 1 => div().into_any_element(),
            0 => text(row.count.to_string(), Tone::Muted),
            1 => text(row.memory.text.clone(), row.memory.tone),
            _ => div().into_any_element(),
        }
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

fn columns(names: &[String], own: bool, colors: &Palette) -> Vec<Column> {
    let readout = |title: String, width: Pixels| {
        Column::new(title, width)
            .align(Align::End)
            .text_color(colors.fg_subtle)
    };
    let cpu = |title: String, width| {
        readout(title, width)
            .text_color(colors.fg)
            .font_weight(FontWeight::BOLD)
    };
    let mut columns: Vec<_> = match own {
        true => names.iter().map(|name| cpu(cut(name), MACHINE)).collect(),
        false => vec![cpu("Busiest CPU".into(), BUSIEST)],
    };
    columns.push(readout("Processes".into(), COUNT));
    columns.push(readout("Memory".into(), MEMORY));
    // Memory does not touch the scrollbar.
    columns.push(readout("".into(), LAST));
    columns
}

impl Fleet {
    pub(super) fn open_menu_by_key(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.table.selected else {
            return;
        };
        self.scroll
            .scroll_to_item(selected, ScrollStrategy::Nearest);
        let at = key_menu_place(selected, &self.scroll);
        self.open_menu(selected, at, cx);
    }

    fn menu(&self, cx: &mut Context<Self>) -> Menu {
        let Some(RowMenu { row, .. }) = &self.menu else {
            return Menu::new();
        };
        let this = cx.entity();
        let mut menu = Menu::new();
        if row.expandable {
            let (view, key, expanded) = (this.clone(), row.key.clone(), row.expanded);
            let label = if expanded { "Collapse" } else { "Expand" };
            menu = menu.item(MenuItem::new(label).on_click(move |_, cx| {
                view.update(cx, |view, cx| view.expand(&key, !expanded, cx));
            }));
        }
        let machine = row.key.machine().and_then(|id| {
            let found = self.columns.iter().find(|(_, own)| own == id);
            found.cloned()
        });
        if let Some((name, id)) = machine {
            let item = MenuItem::new(format!("Show {name}"))
                .icon(IconName::Server)
                .on_click(move |_, cx| {
                    this.update(cx, |_, cx| cx.emit(Asked::Show(id.clone())));
                });
            menu = menu.item(item);
        }
        let name = row.label[0].text.clone();
        menu.item(MenuItem::new("Copy Name").icon(IconName::Copy).on_click(
            move |_, cx: &mut App| {
                cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
            },
        ))
    }

    pub(super) fn list(&mut self, width: Pixels, cx: &mut Context<Self>) -> Panel {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let small = theme.text_size(TextSize::Xs);
        let names: Vec<_> = self.columns.iter().map(|(name, _)| name.clone()).collect();
        let own = has_columns(names.len(), width);
        let titles = columns(&names, own, &colors);
        let painter = Rc::new(Painter {
            table: self.table.clone(),
            names,
            columns: own,
            colors: colors.clone(),
        });
        let rows: Vec<TreeRow> = self.table.rows.iter().map(tree_row).collect();
        let (labels, cells) = (painter.clone(), painter);
        let (select, toggle, menu) = (cx.entity(), cx.entity(), cx.entity());
        let quiet = colors.fg_subtle;
        let tree = ColumnTree::new("fleet", rows)
            .title("Name", move |title| {
                title.pl_2().text_size(small).text_color(quiet)
            })
            .columns(titles.into_iter().map(|column| column.text_size(small)))
            .label(move |row, _, _| labels.label(row))
            .cell(move |row, column, _, _| cells.cell(row, column))
            .selected(self.table.selected)
            .row_height(ROW)
            .track_scroll(&self.scroll)
            .on_select(move |row, _, cx| select.update(cx, |this, cx| this.select(row, cx)))
            .on_toggle(move |row, _, _, cx| toggle.update(cx, |this, cx| this.toggle(row, cx)))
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
        let bar = {
            let state = self.scroll.0.borrow();
            Scrollbar::new("fleet-bar", &state.base_handle, Axis::Vertical)
        };
        Panel::new(View::Processes.title())
            .icon(View::Processes.icon(), colors.fg_muted)
            .note(format!(
                "{} groups · {} processes · CPU per computer",
                self.table.work, self.table.pids
            ))
            .size_full()
            .child(div().relative().flex_1().min_h_0().child(tree).child(
                // Beside the rows, not their titles.
                div().absolute().top(ROW).bottom_0().right_0().child(bar),
            ))
            .child(details(&self.table.details, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machines_have_columns_where_they_fit() {
        assert!(has_columns(5, px(1400.)));
        assert!(!has_columns(8, px(1400.)));
        assert!(has_columns(2, px(900.)));
        assert!(!has_columns(3, px(820.)));
    }

    #[test]
    fn long_names_are_cut_to_their_column() {
        assert_eq!(cut("build-machine"), "build-machine");
        assert_eq!(cut("build-machine-2"), "build-machin…");
    }
}
