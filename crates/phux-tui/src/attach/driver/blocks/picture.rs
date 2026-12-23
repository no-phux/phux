//! What a block is drawn from.

use libghostty_vt::Terminal;

use crate::attach::outcome::AttachError;

/// A terminal that is a new one with every starting picture.
pub(super) struct Picture {
    pub(super) terminal: Terminal<'static>,
    /// Tells it from the one before, for the renderer.
    pub(super) number: u128,
    extent: (u16, u16),
}

impl Picture {
    pub(super) fn new(
        (cols, rows): (u16, u16),
        cell: (u16, u16),
        number: u128,
    ) -> Result<Self, AttachError> {
        let mut terminal = Terminal::new(cols, rows)?;
        phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal)?;
        terminal.resize(cols, rows, cell.0.into(), cell.1.into())?;
        Ok(Self {
            terminal,
            number,
            extent: (cols, rows),
        })
    }

    pub(super) const fn extent(&self) -> (u16, u16) {
        self.extent
    }
}
