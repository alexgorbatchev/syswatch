//! The font's icons.

use gpui::{div, prelude::*, px, App, Bounds, Div, Hsla, Pixels};

use crate::FONT;

/// How far an icon's middle is from that of the space it takes: many are drawn
/// past the end of it.
fn off_center(icon: char, size: Pixels, cx: &App) -> Pixels {
    let text = cx.text_system();
    let font = text.resolve_font(&gpui::font(FONT));
    let (Ok(bounds), Ok(space)) = (
        text.typographic_bounds(font, size, icon),
        text.advance(font, size, icon),
    ) else {
        return px(0.);
    };
    middle_off(bounds, space.width)
}

fn middle_off(bounds: Bounds<Pixels>, space: Pixels) -> Pixels {
    bounds.origin.x + bounds.size.width / 2. - space / 2.
}

/// An icon whose middle is the middle of where it is put.
pub fn glyph(icon: char, size: Pixels, color: Hsla, cx: &App) -> Div {
    div()
        .flex_none()
        .relative()
        .left(-off_center(icon, size, cx))
        .text_size(size)
        .text_color(color)
        .child(icon.to_string())
}

#[cfg(test)]
mod tests {
    use gpui::{point, size};

    use super::*;

    #[test]
    fn icons_are_moved_by_what_they_are_off() {
        let bounds = |left, width| Bounds::new(point(px(left), px(0.)), size(px(width), px(9.)));
        assert_eq!(middle_off(bounds(1., 6.), px(8.)), px(0.), "in the middle");
        // As wide as two characters, from where the first begins.
        assert_eq!(middle_off(bounds(0., 16.), px(8.)), px(4.));
        assert_eq!(middle_off(bounds(-2., 8.), px(8.)), px(-2.));
    }
}
