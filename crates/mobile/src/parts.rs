//! What screens are made of, in sizes for fingers.

use ely_core::buttons::ButtonVariant;
use ely_core::forms::{Input, TextInput};
use ely_core::primitives::{Icon, IconName};
use ely_core::theme::{ActiveTheme as _, ControlSize, IconSize, Radius, TextSize};
use gpui::{
    div, prelude::*, px, AnyElement, App, Div, Edges, ElementId, Entity, FontWeight, Hsla, Pixels,
    SharedString, Stateful, Window,
};
use syswatch_gui::components::marked;

/// The least a finger hits.
pub const TOUCH: Pixels = px(48.);
/// Between things, and between them and the edge.
pub const GAP: Pixels = px(16.);

/// What names the screen, with a way back and what can be done on it.
pub fn bar(
    title: impl Into<SharedString>,
    note: Option<String>,
    back: Option<AnyElement>,
    actions: Vec<AnyElement>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(64.))
        .pl(if back.is_none() { GAP } else { px(4.) })
        .pr_1()
        .gap_1()
        .children(back)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(theme.text_size(TextSize::Lg))
                        .font_weight(FontWeight::BOLD)
                        .child(title.into()),
                )
                .children(note.map(|note| small(note, cx).truncate())),
        )
        .children(actions)
}

/// A symbol to press.
pub fn symbol(
    id: &'static str,
    icon: IconName,
    press: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    tinted_symbol(id, icon, cx.theme().colors.fg, press, cx)
}

/// A symbol to press, in a colour that says something.
pub fn tinted_symbol(
    id: &'static str,
    icon: IconName,
    color: Hsla,
    press: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let pressed = cx.theme().colors.hover;
    marked(id)
        .child(
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(TOUCH)
                .rounded_full()
                .active(move |style| style.bg(pressed))
                .on_click(move |_, window, cx| press(window, cx))
                .child(Icon::new(icon).size(IconSize::Lg).color(color)),
        )
        .into_any_element()
}

/// A wide button.
pub fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    press: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    enabled_button(id, label, variant, true, press, cx)
}

/// A wide button that may do nothing yet.
pub fn enabled_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    enabled: bool,
    press: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let (ground, fg) = match variant {
        ButtonVariant::Primary => (colors.fg, colors.bg),
        ButtonVariant::Danger => (colors.danger, colors.on_accent),
        _ => (colors.surface, colors.fg),
    };
    // What does nothing yet is quiet, and still read.
    let (ground, fg) = match enabled {
        true => (ground, fg),
        false => (colors.sunken, colors.fg_subtle),
    };
    let id = id.into();
    marked(id.to_string()).w_full().child(
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .min_h(TOUCH)
            .px_4()
            .rounded(theme.radius(Radius::Md))
            .border_1()
            .border_color(match variant {
                ButtonVariant::Primary | ButtonVariant::Danger if enabled => ground,
                _ if enabled => colors.border_strong,
                _ => colors.border,
            })
            .bg(ground)
            .text_color(fg)
            .text_size(theme.text_size(TextSize::Md))
            .when(enabled, |button| {
                button
                    .active(|style| style.opacity(0.8))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        press(window, cx);
                    })
            })
            .child(label.into()),
    )
}

/// A field, with room around it for fingers.
pub fn field(id: impl Into<SharedString>, input: &Entity<TextInput>, wrong: bool) -> Div {
    let (id, focus) = (id.into(), input.clone());
    marked(id.to_string()).w_full().child(
        div()
            .id(id)
            .w_full()
            .py_1()
            .on_click(move |_, window, cx| {
                let focus = focus.read(cx).focus().clone();
                window.focus(&focus, cx);
            })
            .child(Input::new(input).size(ControlSize::Lg).invalid(wrong)),
    )
}

/// Quieter text that wraps.
pub fn small(text: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .text_size(theme.text_size(TextSize::Sm))
        .text_color(theme.colors.fg_muted)
        .child(text.into())
}

/// Text that explains a screen.
pub fn text(text: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .text_size(theme.text_size(TextSize::Md))
        .text_color(theme.colors.fg_muted)
        .child(text.into())
}

/// What went wrong.
pub fn problem(text: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .text_size(theme.text_size(TextSize::Md))
        .text_color(theme.colors.danger)
        .child(text.into())
}

/// Something to choose among others, with what is said of it.
pub fn choice(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    note: impl Into<SharedString>,
    icon: (IconName, Hsla),
    press: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let colors = &theme.colors;
    let (icon, color) = icon;
    let pressed = colors.hover;
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_3()
        .px(GAP)
        .py_2()
        .min_h(px(60.))
        .active(move |style| style.bg(pressed))
        .on_click(move |_, window, cx| press(window, cx))
        .child(Icon::new(icon).size(IconSize::Lg).color(color))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(theme.text_size(TextSize::Md))
                        .child(name.into()),
                )
                .child(small(note, cx)),
        )
        .child(
            Icon::new(IconName::ChevronRight)
                .size(IconSize::Sm)
                .color(colors.fg_subtle),
        )
}

/// Choices under each other.
pub fn choices(all: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let theme = cx.theme();
    let (border, radius) = (theme.colors.border, theme.radius(Radius::Lg));
    div()
        .flex()
        .flex_col()
        .rounded(radius)
        .border_1()
        .border_color(border)
        .bg(theme.colors.surface)
        .overflow_hidden()
        .children(all.into_iter().enumerate().map(|(at, choice)| {
            div()
                .when(at > 0, |line| line.border_t_1().border_color(border))
                .child(choice)
        }))
}

/// Something over the screen that has to be answered, at its foot where fingers are.
/// `foot` stays in sight while the rest scrolls.
pub fn sheet(
    id: &'static str,
    away: impl Fn(&mut Window, &mut App) + 'static,
    (body, foot): (Div, Option<Div>),
    clear: Edges<Pixels>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(id)
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .justify_end()
        .pt(clear.top)
        .bg(gpui::black().opacity(0.5))
        .on_click(move |_, window, cx| away(window, cx))
        .child(
            marked(format!("{id}-body"))
                .id("sheet-body")
                .occlude()
                // Not a press beside it.
                .on_click(|_, _, cx| cx.stop_propagation())
                .max_h(gpui::relative(0.9))
                .flex()
                .flex_col()
                .gap_3()
                .pt_3()
                .px(GAP)
                .pb(clear.bottom + GAP)
                .rounded_t(theme.radius(Radius::Lg))
                .border_t_1()
                .border_color(theme.colors.border_strong)
                .bg(theme.colors.surface)
                // It goes away with a press beside it.
                .child(
                    div()
                        .flex_none()
                        .mx_auto()
                        .w(px(36.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(theme.colors.border_strong),
                )
                .child(
                    div()
                        .id("sheet-scroll")
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(body.flex().flex_col().gap_3()),
                )
                .children(foot.map(|foot| foot.flex_none())),
        )
        .into_any_element()
}

/// The title of a sheet.
pub fn heading(title: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(cx.theme().text_size(TextSize::Lg))
        .font_weight(FontWeight::BOLD)
        .child(title.into())
}
