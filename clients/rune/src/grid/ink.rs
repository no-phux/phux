//! How a grid's cells are coloured: the theme's selection and bold colours,
//! the minimum contrast its text keeps, and how an RGB triplet becomes a
//! Rune colour (sRGB, or Display P3 on a wide-colour window).

use std::sync::atomic::{AtomicBool, Ordering};

use phux_client_runtime::draw::{Legible, Theme};
use phux_client_runtime::publication::{CursorStyle, Rgb};
use rune::Color;

use crate::theme::{Selection, contrast, on_fill};

/// Read program and theme colours as Display P3 (`[rune] display-p3`),
/// fixed at launch with the window's colour space.
static DISPLAY_P3: AtomicBool = AtomicBool::new(false);

/// Read every grid and theme colour as Display P3 from now on. Only at
/// launch, before the window opens wide-colour (`App::wide_color`).
pub(crate) fn read_as_p3(on: bool) {
    DISPLAY_P3.store(on, Ordering::Relaxed);
}

/// Whether colours are read as Display P3.
pub(crate) fn p3() -> bool {
    DISPLAY_P3.load(Ordering::Relaxed)
}

fn decode(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// An 8-bit triplet as a Rune colour: sRGB, or Display P3 (extended
/// linear sRGB) when `read_as_p3` is on.
pub(crate) fn color(rgb: Rgb) -> Color {
    read(rgb, p3())
}

/// An 8-bit sRGB triplet as a Rune colour, whatever `read_as_p3` says:
/// the chrome's tokens are authored in sRGB.
pub(crate) fn srgb(rgb: Rgb) -> Color {
    read(rgb, false)
}

/// `rgb` read as Display P3 when `p3`, else as sRGB.
fn read(rgb: Rgb, p3: bool) -> Color {
    if p3 {
        let unit = |v: u8| f32::from(v) / 255.0;
        return Color::p3(unit(rgb.r), unit(rgb.g), unit(rgb.b));
    }
    Color {
        r: decode(rgb.r),
        g: decode(rgb.g),
        b: decode(rgb.b),
        a: 1.0,
    }
}

/// How bold text is coloured: `[rune] bold-is-bright`, and the theme's
/// colour for bold text in the default foreground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Bold {
    pub bright: bool,
    pub color: Option<u32>,
}

/// Everything besides the frame that decides a grid's colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ink {
    pub selection: Selection,
    pub bold: Bold,
    /// Text's least contrast on its background (`[rune] minimum-contrast`);
    /// 1 is off.
    pub min_contrast: f32,
    /// The glyph's colour under a solid block cursor, when the theme names
    /// one (Ghostty's `cursor-text`); else the cell's background.
    pub cursor_text: Option<u32>,
    /// A cursor shape that beats the program's (`[rune] cursor-style`).
    pub cursor_style: Option<CursorStyle>,
    /// A bar or underline cursor's points; `None` is two pixels.
    pub cursor_thickness: Option<f32>,
    pub cursor_rounded: bool,
}

impl Ink {
    /// The system selection with nothing else chosen.
    pub(crate) fn plain(selection: Selection) -> Self {
        Self {
            selection,
            bold: Bold::default(),
            min_contrast: 1.0,
            cursor_text: None,
            cursor_style: None,
            cursor_thickness: None,
            cursor_rounded: false,
        }
    }

    /// What changes the grid's rows, as a memo key: the cursor is drawn
    /// over the grid (`caret`), so its colours and shape are not in it.
    pub(crate) const fn key(&self) -> ([u32; 8], Bold, u32) {
        (self.selection.key(), self.bold, self.min_contrast.to_bits())
    }

    /// The runtime's theme for these choices.
    pub(crate) fn theme(&self) -> Theme<Color> {
        Theme {
            foreground: None,
            background: None,
            cursor: None,
            ansi: None,
            selection_foreground: self.selection.foreground,
            selection_background: self.selection.background,
            rgb: color,
            bold_is_bright: self.bold.bright,
            bold: self.bold.color.map(crate::theme::color),
            legible: (self.min_contrast > 1.0).then_some(Legible {
                min: self.min_contrast,
                fix: legible,
            }),
        }
    }
}

/// The least contrast Increase Contrast holds terminal text to: WCAG AA.
pub(crate) const INCREASED_CONTRAST: f32 = 4.5;

/// `fg`, or the colour nearest it on the way to black or white that
/// reaches `min` against `bg`: away from `bg` on `fg`'s own side when that
/// can reach it, else across to the other. A colour that already reaches
/// it comes back bit for bit; where nothing can, the better extreme.
pub(crate) fn legible(fg: Color, bg: Color, min: f32) -> Color {
    if contrast(fg, bg) >= min {
        return fg;
    }
    let ends = if fg.luminance() < bg.luminance() {
        [Color::BLACK, Color::WHITE]
    } else {
        [Color::WHITE, Color::BLACK]
    };
    let Some(toward) = ends.into_iter().find(|end| contrast(*end, bg) >= min) else {
        return on_fill(bg).alpha(fg.a);
    };
    let toward = toward.alpha(fg.a);
    // The least mix that reaches `min`: below it nothing does, above it
    // everything does, whichever end it heads for.
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..14 {
        let mid = f32::midpoint(low, high);
        if contrast(fg.mix(toward, mid), bg) >= min {
            high = mid;
        } else {
            low = mid;
        }
    }
    fg.mix(toward, high)
}

#[cfg(test)]
mod tests;
