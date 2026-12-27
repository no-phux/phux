//! Themes: terminal palettes the person picks from the shared catalog. A
//! theme is only the solver's input; the chrome's roles come from
//! `phux_design` through `ui::tokens`.
//!
//! "System" follows the OS: the house look in its appearance, and the
//! house terminal palette (`phux`, `phux-light`) on the grid. A program's
//! own OSC colours beat any theme.

use phux_client_runtime::engine::TerminalTheme;
use phux_client_runtime::publication::Rgb;
use rune::Color;

mod builtin;
pub(crate) use builtin::themes;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    pub ansi: [u32; 16],
    pub foreground: u32,
    pub background: u32,
    pub cursor: u32,
    pub accent: u32,
    /// The theme's own terminal selection fill, when it names one.
    pub selection: Option<u32>,
}

const fn bytes(hex: u32) -> [u8; 3] {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b]
}

/// `hex` as a Rune colour, decoded the way grid cells are.
pub(crate) fn color(hex: u32) -> Color {
    let [r, g, b] = bytes(hex);
    crate::grid::color(Rgb { r, g, b })
}

/// How far apart two colours read, 1 to 21 (WCAG's contrast ratio).
pub(crate) fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.luminance(), b.luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Black or white, whichever reads on `fill`. One always clears WCAG AA.
pub(crate) fn on_fill(fill: Color) -> Color {
    if contrast(Color::WHITE, fill) >= contrast(Color::BLACK, fill) {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

/// The terminal's selection colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Selection {
    pub foreground: Color,
    pub background: Color,
}

impl Selection {
    /// These colours as a memo key: a new theme repaints the grid.
    pub(crate) const fn key(self) -> [u32; 8] {
        let (f, b) = (self.foreground, self.background);
        [
            f.r.to_bits(),
            f.g.to_bits(),
            f.b.to_bits(),
            f.a.to_bits(),
            b.r.to_bits(),
            b.g.to_bits(),
            b.b.to_bits(),
            b.a.to_bits(),
        ]
    }

    /// The house look's selection, before a window knows its appearance.
    pub(crate) fn system() -> Self {
        use crate::ui::tokens::Paint;
        let s = phux_design::Roles::house(phux_design::Mode::Dark).selection;
        Self {
            foreground: s.fg.paint(),
            background: s.bg.paint(),
        }
    }
}

impl Theme {
    /// The house terminal palette for the system appearance: the grid
    /// matches the chrome with no theme picked.
    pub fn system_terminal(dark: bool) -> TerminalTheme {
        builtin::required(if dark { "phux" } else { "phux-light" }).terminal()
    }

    /// The engine's defaults for every replica.
    pub fn terminal(&self) -> TerminalTheme {
        TerminalTheme {
            ansi16: self.ansi.map(bytes),
            extended: false,
            foreground: bytes(self.foreground),
            background: bytes(self.background),
            cursor: bytes(self.cursor),
        }
    }
}

/// A remembered id; `None` is System, and so is one no longer on offer.
/// Old ids (`midnight`, `catppuccin`) still find their theme.
pub(crate) fn find(id: &str) -> Option<&'static Theme> {
    builtin::named(id)
}

#[cfg(test)]
mod tests;
