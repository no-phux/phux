//! A minimum contrast for text, as Ghostty's `minimum-contrast`.
//!
//! A glyph whose colour reads too faintly on its cell's background is moved
//! toward whichever of black or white reads there, until it clears the ratio.
//!
//! The renderer owns colour arithmetic, so [`Legible`] carries its own
//! function; this module only decides which glyphs it applies to. Cells
//! whose foreground equals their background stay as they are (programs
//! conceal text that way), and so do glyphs that draw shapes rather than
//! letters: box drawing, block elements, legacy computing symbols and
//! Powerline separators join neighbouring cells and must keep the exact
//! colour of the run they continue.

use super::CellColors;

/// A renderer's minimum contrast for text.
#[derive(Clone, Copy, Debug)]
pub struct Legible<C> {
    /// The least contrast a glyph may have on its background, as WCAG's
    /// ratio from 1 (anything) to 21 (black on white).
    pub min: f32,
    /// `fix(foreground, background, min)`: `foreground`, or a colour of its
    /// hue that reaches `min` on `background`. A colour that already
    /// reaches it must come back unchanged.
    pub fix: fn(C, C, f32) -> C,
}

/// Whether `text` draws a shape that joins its neighbours instead of a
/// letter: these keep the colour the program gave them.
#[must_use]
pub fn decorative(text: &str) -> bool {
    let mut chars = text.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else {
        return false;
    };
    matches!(
        u32::from(ch),
        // Box drawing and block elements.
        0x2500..=0x259F
        // Powerline and its extra separators.
        | 0xE0B0..=0xE0D7
        // Symbols for legacy computing.
        | 0x1FB00..=0x1FBFF
    )
}

/// `colors` with the glyph's colour held to `legible`'s minimum. An
/// underline in the glyph's colour follows it; one the program coloured
/// keeps its own.
#[must_use]
pub fn apply<C: Copy + PartialEq>(
    legible: Option<&Legible<C>>,
    colors: CellColors<C>,
    text: &str,
) -> CellColors<C> {
    let Some(legible) = legible else {
        return colors;
    };
    if legible.min <= 1.0 || colors.foreground == colors.background || decorative(text) {
        return colors;
    }
    let foreground = (legible.fix)(colors.foreground, colors.background, legible.min);
    let underline = if colors.underline == colors.foreground {
        foreground
    } else {
        colors.underline
    };
    CellColors {
        foreground,
        underline,
        ..colors
    }
}
