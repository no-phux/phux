//! What a client sets in libghostty for a [`crate::shown::Picture`]: the
//! colours of its theme, and what a program copies.

use libghostty_vt::Terminal;
use libghostty_vt::color::{Palette, PaletteIndex, Rgb as RgbColor};
use libghostty_vt::effect::ClipboardWrite;

/// The largest text that a program may copy.
const MAX_CLIPBOARD_BYTES: usize = 1 << 20;

/// Text a program asked to place on the clipboard. `Debug` reports only its
/// length: clipboards carry secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardText(pub String);

impl core::fmt::Debug for ClipboardText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ClipboardText")
            .field("len", &self.0.len())
            .finish()
    }
}

/// Client-side terminal colours: the default ANSI-16
/// palette plus default foreground, background, and cursor.
///
/// They are installed as libghostty *defaults*, so an application's OSC 4 /
/// 10 / 11 / 12 overrides still win and OSC 104 / 110 / 111 / 112 revert to
/// the theme rather than to libghostty's built-ins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalTheme {
    /// Palette entries 0..=15.
    pub ansi16: [RgbColor; 16],
    /// Palette entries 16..=255, generated from the theme; libghostty's
    /// xterm cube and grey ramp when `None`.
    pub extended: Option<[RgbColor; 240]>,
    pub foreground: RgbColor,
    pub background: RgbColor,
    pub cursor: RgbColor,
}

/// Install `theme` as `terminal`'s defaults, or clear them back to
/// libghostty's built-ins (the renderer's own fallback) with `None`.
pub(crate) fn apply_terminal_theme(
    terminal: &mut Terminal<'_>,
    theme: Option<&TerminalTheme>,
) -> Result<(), libghostty_vt::Error> {
    let palette = theme.map(|theme| {
        let mut palette = Palette::default();
        for (index, color) in (0u8..).zip(theme.ansi16) {
            palette.set(PaletteIndex(index), color);
        }
        for (index, color) in (16..=u8::MAX).zip(theme.extended.iter().flatten()) {
            palette.set(PaletteIndex(index), *color);
        }
        palette
    });
    terminal.set_default_color_palette(palette)?;
    terminal.set_default_fg_color(theme.map(|theme| theme.foreground))?;
    terminal.set_default_bg_color(theme.map(|theme| theme.background))?;
    terminal.set_default_cursor_color(theme.map(|theme| theme.cursor))?;
    Ok(())
}

/// The UTF-8 `text/plain` representation of a clipboard write.
///
/// `None` for a clear, a non-text write, or one over the limit for a copy.
/// Every destination (standard, selection, primary) means the host clipboard.
#[must_use]
pub(crate) fn clipboard_text(write: &ClipboardWrite<'_>) -> Option<String> {
    let content = write
        .contents()
        .find(|content| content.mime.starts_with(b"text/plain"))?;
    if content.data.len() > MAX_CLIPBOARD_BYTES {
        return None;
    }
    String::from_utf8(content.data.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn grey(v: u8) -> RgbColor {
        RgbColor { r: v, g: v, b: v }
    }

    fn theme() -> TerminalTheme {
        TerminalTheme {
            ansi16: std::array::from_fn(|i| grey(100 + u8::try_from(i).expect("16 entries"))),
            extended: None,
            foreground: grey(250),
            background: grey(10),
            cursor: grey(200),
        }
    }

    fn entry(terminal: &Terminal<'_>, index: u8) -> RgbColor {
        terminal
            .color_palette()
            .expect("palette")
            .get(PaletteIndex(index))
    }

    /// The theme is a default, not an override: an app's OSC 4 survives the
    /// theme being (re)applied, OSC 104 reverts to the theme, RIS keeps it,
    /// and clearing restores libghostty's built-ins.
    #[test]
    fn the_theme_is_a_default_apps_still_override() {
        let mut terminal = Terminal::new(10, 3).expect("terminal");
        let builtin_red = entry(&terminal, 1);
        terminal.vt_write(b"\x1b]4;1;rgb:01/01/01\x1b\\");
        apply_terminal_theme(&mut terminal, Some(&theme())).expect("theme");
        assert_eq!(entry(&terminal, 1), grey(1), "OSC 4 override survives");
        assert_eq!(entry(&terminal, 2), grey(102));
        assert_eq!(terminal.fg_color().expect("fg"), Some(grey(250)));
        assert_eq!(terminal.bg_color().expect("bg"), Some(grey(10)));
        terminal.vt_write(b"\x1b]104;1\x1b\\");
        assert_eq!(
            entry(&terminal, 1),
            grey(101),
            "OSC 104 reverts to the theme"
        );
        terminal.vt_write(b"\x1bc");
        assert_eq!(entry(&terminal, 2), grey(102), "RIS keeps the theme");
        apply_terminal_theme(&mut terminal, None).expect("clear");
        assert_eq!(entry(&terminal, 1), builtin_red);
        assert_eq!(terminal.fg_color().expect("fg"), None);
    }

    /// Generated entries 16..=255 replace libghostty's cube and ramp as
    /// defaults; an app's OSC 4 still wins over one.
    #[test]
    fn an_extended_palette_is_a_default_too() {
        let mut terminal = Terminal::new(10, 3).expect("terminal");
        let stock = entry(&terminal, 197);
        let extended = TerminalTheme {
            extended: Some(std::array::from_fn(|i| {
                grey(u8::try_from(i).expect("240 entries"))
            })),
            ..theme()
        };
        apply_terminal_theme(&mut terminal, Some(&extended)).expect("theme");
        assert_eq!(entry(&terminal, 16), grey(0));
        assert_eq!(entry(&terminal, 196), grey(180));
        assert_eq!(entry(&terminal, 255), grey(239));
        terminal.vt_write(b"\x1b]4;196;rgb:07/07/07\x1b\\");
        assert_eq!(entry(&terminal, 196), grey(7), "OSC 4 wins");
        apply_terminal_theme(&mut terminal, Some(&theme())).expect("theme");
        assert_eq!(entry(&terminal, 197), stock, "none keeps xterm's");
    }
}
