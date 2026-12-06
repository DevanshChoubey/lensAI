//! The terminal's colours (`.term` in `design/mock/index.html`): a dark surface in both themes,
//! with the colours the mock gives its prompt and replies, which are the dark theme's `accent`,
//! `ok`, `bad` and `warn` (the mock's `.p`, `.g`, `.r`, `.y`). A cell's SGR colour is mapped to
//! them here, so a `kubectl` red is the same red the rest of the app uses for "bad".
//!
//! Terminal output is untrusted (rule D5): a colour is a number, mapped to a swatch, and nothing
//! else about the bytes reaches the screen as anything but a cell.

use crate::theme::Palette;
use egui::Color32;
use kubecortex_core::TermColor;

/// The terminal's background (`.term{background:#0B0E12}`).
const BACKGROUND: Color32 = Color32::from_rgb(0x0B, 0x0E, 0x12);
/// The terminal's text (`.term{color:#D4DDE6}`).
const FOREGROUND: Color32 = Color32::from_rgb(0xD4, 0xDD, 0xE6);
/// Cyan, which the app's palette has no word for: a blue-green between `info` and `ok`.
const CYAN: Color32 = Color32::from_rgb(0x6C, 0xC6, 0xCF);

/// The colours the grid is drawn in.
#[derive(Debug, Clone, Copy)]
pub(super) struct TermPalette {
    /// The surface.
    pub(super) bg: Color32,
    /// The default text colour.
    pub(super) fg: Color32,
    /// The 16 ANSI colours.
    ansi: [Color32; 16],
}

/// A colour moved `amount` of 255 of the way to `to`, per channel, in integers (no floats, rule
/// A8): `amount` 0 is `from`, 255 is `to`.
fn mix(from: Color32, to: Color32, amount: u8) -> Color32 {
    let channel = |a: u8, b: u8| {
        let (a, b, t) = (u16::from(a), u16::from(b), u16::from(amount));
        let value = (a * (255 - t) + b * t + 127) / 255;
        u8::try_from(value).unwrap_or(u8::MAX)
    };
    Color32::from_rgb(
        channel(from.r(), to.r()),
        channel(from.g(), to.g()),
        channel(from.b(), to.b()),
    )
}

impl TermPalette {
    /// The palette: the dark theme's colours, whichever theme the app shows.
    pub(super) fn new() -> Self {
        let dark = Palette::dark();
        let normal = [
            dark.sheet_3,
            // The mock's `.term .r{color:#F08479}` is a literal, not `--bad`: Wave 19 U4 moves the
            // dark `--bad` off it, and the terminal's red stays as drawn.
            Color32::from_rgb(0xF0, 0x84, 0x79),
            dark.ok,
            dark.warn,
            dark.info,
            dark.accent,
            CYAN,
            dark.ink_2,
        ];
        let bright_of = |color: Color32| mix(color, Color32::WHITE, 56);
        let mut ansi = [Color32::BLACK; 16];
        for (slot, color) in ansi.iter_mut().zip(normal) {
            *slot = color;
        }
        for (slot, color) in ansi.iter_mut().skip(8).zip(normal) {
            *slot = bright_of(color);
        }
        // Bright black is the muted grey the mock uses for the path in a prompt, and bright
        // white is the theme's ink.
        if let Some(slot) = ansi.get_mut(8) {
            *slot = dark.ink_3;
        }
        if let Some(slot) = ansi.get_mut(15) {
            *slot = dark.ink;
        }
        Self {
            bg: BACKGROUND,
            fg: FOREGROUND,
            ansi,
        }
    }

    /// `color` faded towards the surface, for the dim attribute.
    pub(super) fn dim(&self, color: Color32) -> Color32 {
        mix(color, self.bg, 110)
    }

    /// The swatch for `color`; `default` stands for [`TermColor::Default`].
    pub(super) fn resolve(&self, color: TermColor, default: Color32) -> Color32 {
        match color {
            TermColor::Default => default,
            TermColor::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
            TermColor::Indexed(n) => self.indexed(n),
        }
    }

    /// An xterm 256-colour index: 0 to 15 the ANSI colours, 16 to 231 a 6x6x6 cube with levels
    /// 0, 95, 135, 175, 215, 255, and 232 to 255 a grey ramp from 8 in steps of 10.
    fn indexed(&self, n: u8) -> Color32 {
        if let Some(color) = self.ansi.get(usize::from(n)) {
            return *color;
        }
        if n >= 232 {
            let grey = 8 + 10 * (n - 232);
            return Color32::from_rgb(grey, grey, grey);
        }
        let cube = n - 16;
        let level = |i: u8| if i == 0 { 0 } else { 55 + 40 * i };
        Color32::from_rgb(level(cube / 36), level(cube / 6 % 6), level(cube % 6))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cube_and_grey_ramp_follow_xterm() {
        // derived: xterm's 256-colour scheme, "XTerm Control Sequences" (invisible-island.net,
        // ctlseqs, section "Color Names" and the 256-colour note in xterm's `256colres.pl`,
        // read 2026-11-29): index 16 + 36r + 6g + b with each level 0, 95, 135, 175, 215, 255;
        // greys 232..=255 are 8 + 10 * (n - 232).
        let p = TermPalette::new();
        assert_eq!(p.indexed(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(p.indexed(21), Color32::from_rgb(0, 0, 255));
        assert_eq!(p.indexed(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(p.indexed(46), Color32::from_rgb(0, 255, 0));
        assert_eq!(p.indexed(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(p.indexed(67), Color32::from_rgb(95, 135, 175));
        assert_eq!(p.indexed(232), Color32::from_rgb(8, 8, 8));
        assert_eq!(p.indexed(255), Color32::from_rgb(238, 238, 238));
    }

    #[test]
    fn the_mocks_prompt_colours_are_the_dark_palettes() {
        // observed: design/mock/index.html `.term .p{color:#F27AB9} .g{#5CCB98} .r{#F08479}
        // .y{#E9AE57} .muted{#8C96A4}`, which are the dark theme's accent, ok, bad, warn, ink_3.
        let p = TermPalette::new();
        assert_eq!(
            p.resolve(TermColor::Indexed(5), p.fg),
            Color32::from_rgb(0xF2, 0x7A, 0xB9)
        );
        assert_eq!(
            p.resolve(TermColor::Indexed(2), p.fg),
            Color32::from_rgb(0x5C, 0xCB, 0x98)
        );
        assert_eq!(
            p.resolve(TermColor::Indexed(1), p.fg),
            Color32::from_rgb(0xF0, 0x84, 0x79)
        );
        assert_eq!(
            p.resolve(TermColor::Indexed(3), p.fg),
            Color32::from_rgb(0xE9, 0xAE, 0x57)
        );
        assert_eq!(
            p.resolve(TermColor::Indexed(8), p.fg),
            Color32::from_rgb(0x8C, 0x96, 0xA4)
        );
    }

    #[test]
    fn default_and_truecolour_resolve_as_given() {
        let p = TermPalette::new();
        assert_eq!(p.resolve(TermColor::Default, p.bg), p.bg);
        assert_eq!(
            p.resolve(TermColor::Rgb(1, 2, 3), p.bg),
            Color32::from_rgb(1, 2, 3)
        );
    }

    #[test]
    fn every_index_resolves() {
        let p = TermPalette::new();
        for n in 0..=255u8 {
            let _ = p.resolve(TermColor::Indexed(n), p.fg);
        }
    }
}
