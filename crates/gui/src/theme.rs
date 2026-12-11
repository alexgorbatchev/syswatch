//! Colours from Ely's palette for the chosen appearance.

use ely_core::theme::{ActiveTheme as _, Mix as _, Mode, Palette, Theme as Ely};
use gpui::{App, Hsla, WindowAppearance};
use syswatch_core::config::ThemePreference;
use syswatch_core::tone::Tone;

use crate::FONT;

/// How far the selected row's fill moves from its surface to the focus colour.
const SELECTION: f32 = 0.2;
/// How far a chart hue moves toward the text colour to be read as text.
const HUE_TEXT: f32 = 0.35;

/// How far an idle row's name moves from secondary to body text.
const IDLE_NAME: f32 = 0.4;

/// What a chart's colour identifies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hue {
    Cpu,
    Memory,
    Down,
    Up,
    Read,
    Write,
}

impl Hue {
    pub fn color(self, colors: &Palette) -> Hsla {
        let [blue, teal, ochre, _, violet, green, rust, _] = colors.chart;
        match self {
            Self::Cpu => blue,
            Self::Memory => violet,
            Self::Down => teal,
            Self::Up => ochre,
            Self::Read => green,
            Self::Write => rust,
        }
    }
}

/// A tone's colour as text on the window and its panels.
pub fn tone(tone: Tone, colors: &Palette) -> Hsla {
    match tone {
        Tone::Primary => colors.fg,
        Tone::Muted | Tone::Idle => colors.fg_subtle,
        Tone::Good => colors.success,
        Tone::Warn => colors.warning,
        Tone::Critical => colors.danger,
        Tone::Memory => Hue::Memory.color(colors).mix(&colors.fg, HUE_TEXT),
    }
}

/// A tone on the selected row, where its usual colour would lose contrast.
pub fn selected_tone(on: Tone, colors: &Palette) -> Hsla {
    match on {
        Tone::Primary => colors.fg,
        Tone::Muted | Tone::Idle => colors.fg_muted,
        other => tone(other, colors).mix(&colors.fg, HUE_TEXT),
    }
}

/// The name of an idle row, which stands out from what else is gray.
pub fn idle_name(colors: &Palette) -> Hsla {
    colors.fg_muted.mix(&colors.fg, IDLE_NAME)
}

/// The colour of a name: idle ones are brighter than other gray text.
pub fn name_color(on: Tone, colors: &Palette) -> Hsla {
    match on {
        Tone::Idle => idle_name(colors),
        on => tone(on, colors),
    }
}

pub fn mode(appearance: WindowAppearance) -> Mode {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => Mode::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Mode::Dark,
    }
}

fn palette(mode: Mode) -> Palette {
    let palette = match mode {
        Mode::Light => Palette::light(false),
        Mode::Dark => Palette::dark(false),
    };
    Palette {
        active: palette.surface.mix(&palette.focus, SELECTION),
        tooltip_bg: palette.overlay,
        tooltip_fg: palette.fg,
        ..palette
    }
}

/// Set Ely up for the app.
pub fn init(cx: &mut App) {
    for mode in [Mode::Light, Mode::Dark] {
        Ely::set_palette(mode, Some(palette(mode)), cx);
    }
    Ely::update(cx, |ely| {
        ely.font_family = FONT.into();
        ely.mono_family = FONT.into();
        // A monitor must not spend the time it measures on animation.
        ely.reduced_motion = true;
    });
    follow(cx.window_appearance(), cx);
}

/// Match the system's light or dark appearance.
pub fn follow(appearance: WindowAppearance, cx: &mut App) {
    Ely::set_mode_now(mode(appearance), cx);
}

/// Apply a saved choice to the app palette and the native window chrome.
pub(crate) fn set_preference(preference: ThemePreference, cx: &mut App) {
    let appearance = forced_appearance(preference);
    cx.set_window_appearance(appearance);
    follow(appearance.unwrap_or_else(|| cx.window_appearance()), cx);
}

/// On a platform appearance change, keep any explicit user choice.
pub(crate) fn appearance_changed(
    preference: ThemePreference,
    appearance: WindowAppearance,
    cx: &mut App,
) {
    follow(forced_appearance(preference).unwrap_or(appearance), cx);
}

fn forced_appearance(preference: ThemePreference) -> Option<WindowAppearance> {
    match preference {
        ThemePreference::Light => Some(WindowAppearance::Light),
        ThemePreference::Dark => Some(WindowAppearance::Dark),
        ThemePreference::System => None,
    }
}

/// The palette shown.
pub fn colors(cx: &App) -> &Palette {
    &cx.theme().colors
}

#[cfg(test)]
mod tests {
    use super::*;
    use ely_core::theme::contrast;

    const TONES: [Tone; 6] = [
        Tone::Primary,
        Tone::Muted,
        Tone::Good,
        Tone::Warn,
        Tone::Critical,
        Tone::Memory,
    ];

    #[test]
    fn tooltips_use_readable_overlay_colours_in_both_modes() {
        for mode in [Mode::Light, Mode::Dark] {
            let colors = palette(mode);
            assert_eq!(colors.tooltip_bg, colors.overlay, "{mode:?}");
            assert_eq!(colors.tooltip_fg, colors.fg, "{mode:?}");
            assert!(contrast(colors.tooltip_fg, colors.tooltip_bg) >= 4.5);
        }
    }

    #[test]
    fn text_stays_readable_in_both_modes() {
        for mode in [Mode::Light, Mode::Dark] {
            let colors = palette(mode);
            for on in TONES {
                for ground in [colors.bg, colors.surface] {
                    let ratio = contrast(tone(on, &colors), ground);
                    assert!(ratio >= 4.5, "{mode:?} {on:?} {ratio}");
                }
                let ratio = contrast(selected_tone(on, &colors), colors.active);
                assert!(ratio >= 4.5, "{mode:?} {on:?} selected {ratio}");
            }
        }
    }

    #[test]
    fn finder_matches_stand_out_in_both_modes() {
        for mode in [Mode::Light, Mode::Dark] {
            let colors = palette(mode);
            assert!(contrast(colors.on_accent, colors.accent) >= 4.5, "{mode:?}");
            for ground in [colors.surface, colors.active, colors.hover] {
                let ratio = contrast(colors.accent, ground);
                assert!(ratio >= 3.0, "{mode:?} {ratio}");
            }
        }
    }

    #[test]
    fn charts_stand_out_from_their_panel() {
        for mode in [Mode::Light, Mode::Dark] {
            let colors = palette(mode);
            for hue in [
                Hue::Cpu,
                Hue::Memory,
                Hue::Down,
                Hue::Up,
                Hue::Read,
                Hue::Write,
            ] {
                let ratio = contrast(hue.color(&colors), colors.surface);
                assert!(ratio >= 3.0, "{mode:?} {hue:?} {ratio}");
            }
        }
    }

    #[test]
    fn selection_and_hover_differ_from_the_panel() {
        for mode in [Mode::Light, Mode::Dark] {
            let colors = palette(mode);
            assert_ne!(colors.active, colors.surface);
            assert_ne!(colors.active, colors.hover);
        }
    }

    #[test]
    fn modes_follow_the_system() {
        use WindowAppearance::{Dark, Light, VibrantDark, VibrantLight};
        for (appearance, expected) in [
            (Light, Mode::Light),
            (VibrantLight, Mode::Light),
            (Dark, Mode::Dark),
            (VibrantDark, Mode::Dark),
        ] {
            assert_eq!(mode(appearance), expected);
        }
    }
}
