//! Colours.

use ely_core::theme::{Density, Mode, Palette, Theme as Ely};
use gpui::{rgb, App, Global, Hsla, Rgba};
use syswatch_core::tone::Tone;

use crate::FONT;

/// A colour ramp sampled over 0..=1.
#[derive(Debug, Clone, PartialEq)]
pub struct Ramp {
    stops: Vec<Rgba>,
}

impl Ramp {
    pub fn at(&self, share: f32) -> Hsla {
        let last = self.stops.len() - 1;
        let position = share.clamp(0.0, 1.0) * last as f32;
        let index = (position as usize).min(last.saturating_sub(1));
        let next = self.stops[(index + 1).min(last)];
        mix(self.stops[index], next, position - index as f32).into()
    }

    /// The one colour that stands for the ramp beside its graph.
    pub fn mid(&self) -> Hsla {
        self.at(0.55)
    }

    /// Faint at the baseline through bright at the peak. High means busy, not
    /// bad: a saturated disk during a backup is doing its job.
    fn magnitude(base: Rgba, background: Rgba) -> Self {
        let white = rgb(0xffffff);
        Self {
            stops: vec![
                mix(background, base, 0.30),
                mix(background, base, 0.62),
                base,
                mix(base, white, 0.42),
                mix(base, white, 0.76),
            ],
        }
    }

    /// For bounded values where high really is bad.
    fn severity(good: Rgba, warn: Rgba, critical: Rgba) -> Self {
        Self {
            stops: vec![
                good,
                mix(good, warn, 0.5),
                warn,
                mix(warn, critical, 0.5),
                critical,
            ],
        }
    }
}

fn mix(from: Rgba, to: Rgba, share: f32) -> Rgba {
    let channel = |a: f32, b: f32| a + (b - a) * share;
    Rgba {
        r: channel(from.r, to.r),
        g: channel(from.g, to.g),
        b: channel(from.b, to.b),
        a: 1.0,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub background: Hsla,
    pub border: Hsla,
    pub accent: Hsla,
    pub primary: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub good: Hsla,
    pub warn: Hsla,
    pub critical: Hsla,
    pub selection: Hsla,
    pub hover: Hsla,
    /// The first direction in a panel: CPU, network down, disk read.
    pub inbound: Ramp,
    /// The second direction: memory, network up, disk write.
    pub outbound: Ramp,
    pub load: Ramp,
}

impl Global for Theme {}

impl Theme {
    pub fn dark() -> Self {
        let background = rgb(0x0c1418);
        let (cyan, green) = (rgb(0x5fdcff), rgb(0x5cd989));
        let (amber, red) = (rgb(0xf0c060), rgb(0xff7878));
        Self {
            background: background.into(),
            border: rgb(0x445660).into(),
            accent: cyan.into(),
            primary: rgb(0xc5d1d6).into(),
            secondary: rgb(0xa0b0b6).into(),
            muted: rgb(0x6d828a).into(),
            good: green.into(),
            warn: amber.into(),
            critical: red.into(),
            selection: rgb(0x1a3340).into(),
            hover: rgb(0x122229).into(),
            inbound: Ramp::magnitude(green, background),
            outbound: Ramp::magnitude(cyan, background),
            load: Ramp::severity(green, amber, red),
        }
    }

    pub fn tone(&self, tone: Tone) -> Hsla {
        match tone {
            Tone::Primary => self.primary,
            Tone::Muted => self.muted,
            Tone::Good => self.good,
            Tone::Warn => self.warn,
            Tone::Critical => self.critical,
            Tone::Memory => self.outbound.mid(),
        }
    }

    /// Give Ely's components these colours and the app's font and density.
    pub fn apply_to_ely(&self, cx: &mut App) {
        Ely::set_mode_now(Mode::Dark, cx);
        let palette = Palette {
            bg: self.background,
            hover: self.hover,
            active: self.selection,
            border: self.border,
            fg: self.primary,
            fg_muted: self.muted,
            fg_subtle: self.muted,
            accent: self.accent,
            ..cx.global::<Ely>().colors.clone()
        };
        Ely::set_palette(Mode::Dark, Some(palette), cx);
        // At once: the window opens in these colours.
        Ely::set_mode_now(Mode::Dark, cx);
        Ely::update(cx, |ely| {
            ely.font_family = FONT.into();
            ely.mono_family = FONT.into();
            ely.density = Density::Compact;
            ely.radius_scale = 0.;
            ely.reduced_motion = true;
        });
    }

    /// A tone on the selected row, where muted text would lose contrast.
    pub fn selected_tone(&self, tone: Tone) -> Hsla {
        match tone {
            Tone::Muted => self.secondary,
            tone => self.tone(tone),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramps_hit_their_ends_and_stay_in_range() {
        let ramp = Ramp {
            stops: vec![rgb(0x000000), rgb(0xff0000), rgb(0xffffff)],
        };
        assert_eq!(ramp.at(-1.0), rgb(0x000000).into());
        assert_eq!(ramp.at(0.5), rgb(0xff0000).into());
        assert_eq!(ramp.at(7.0), rgb(0xffffff).into());
        let single = Ramp {
            stops: vec![rgb(0x123456)],
        };
        assert_eq!(single.at(0.5), rgb(0x123456).into());
    }

    #[test]
    fn muted_text_brightens_on_the_selected_row_only() {
        let theme = Theme::dark();
        assert_ne!(theme.selected_tone(Tone::Muted), theme.tone(Tone::Muted));
        for tone in [
            Tone::Primary,
            Tone::Good,
            Tone::Warn,
            Tone::Critical,
            Tone::Memory,
        ] {
            assert_eq!(theme.selected_tone(tone), theme.tone(tone));
        }
    }

    /// WCAG contrast ratio.
    fn contrast(text: Hsla, background: Hsla) -> f32 {
        let luminance = |color: Hsla| {
            let color = Rgba::from(color);
            let linear = |channel: f32| match channel {
                low if low <= 0.04045 => low / 12.92,
                high => ((high + 0.055) / 1.055).powf(2.4),
            };
            0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
        };
        let (a, b) = (luminance(text) + 0.05, luminance(background) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn text_stays_readable() {
        let theme = Theme::dark();
        for tone in [
            Tone::Primary,
            Tone::Muted,
            Tone::Good,
            Tone::Warn,
            Tone::Critical,
            Tone::Memory,
        ] {
            let plain = contrast(theme.tone(tone), theme.background);
            let selected = contrast(theme.selected_tone(tone), theme.selection);
            assert!(plain >= 4.5, "{tone:?} {plain}");
            assert!(selected >= 4.5, "{tone:?} selected {selected}");
        }
        // Lines only: too faint for text.
        assert!(contrast(theme.border, theme.background) < 4.5);
    }
}
