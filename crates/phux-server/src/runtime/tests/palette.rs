//! Whose default colours a shared pane has (`VIEWPORT_COLORS`).

use super::*;
use phux_protocol::caps::{TerminalColor, TerminalDefaultColors};

const fn colors(background: u8) -> TerminalDefaultColors {
    const fn gray(v: u8) -> TerminalColor {
        TerminalColor { r: v, g: v, b: v }
    }
    TerminalDefaultColors {
        foreground: gray(255 - background),
        background: gray(background),
    }
}
