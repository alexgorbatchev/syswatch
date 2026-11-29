//! How full something is.

use ely_core::theme::{ActiveTheme as _, Palette, TextSize};
use ely_core::typography::Ellipsis;
use gpui::{div, prelude::*, px, relative, App, Div, Hsla, SharedString};

/// The bar's colour: `calm`, then amber and red from the limits.
fn fill(share: f32, (warn, danger): (f32, f32), calm: Hsla, colors: &Palette) -> Hsla {
    if share >= danger {
        colors.danger
    } else if share >= warn {
        colors.warning
    } else {
        calm
    }
}

/// A label and a reading over a bar filled to `share`, 0..=1. Without limits the
/// bar keeps its colour however full it is.
pub fn meter(
    label: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    share: f32,
    limits: Option<(f32, f32)>,
    calm: Hsla,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let colors = &theme.colors;
    let share = share.clamp(0., 1.);
    let limits = limits.unwrap_or((f32::INFINITY, f32::INFINITY));
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_1()
        .text_size(theme.text_size(TextSize::Xs))
        .child(
            div()
                .flex()
                .justify_between()
                .gap_3()
                .child(div().flex_1().min_w_0().child(Ellipsis::new(label)))
                .child(
                    div()
                        .flex_none()
                        .text_color(colors.fg_subtle)
                        .child(detail.into()),
                ),
        )
        .child(
            div()
                .h(px(6.))
                .rounded_full()
                .overflow_hidden()
                .bg(colors.border)
                .child(
                    div()
                        .h_full()
                        .w(relative(share))
                        .rounded_full()
                        .bg(fill(share, limits, calm, colors)),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_warn_at_their_limits() {
        let colors = Palette::dark(false);
        let at = |share| fill(share, (0.8, 0.95), colors.info, &colors);
        assert_eq!(at(0.79), colors.info);
        assert_eq!(at(0.8), colors.warning);
        assert_eq!(at(0.95), colors.danger);
    }
}
