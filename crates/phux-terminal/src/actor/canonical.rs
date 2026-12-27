//! The terminal of a pane, which may still take in its history.

use super::GhosttyTerminal;

#[derive(Debug)]
pub(super) enum CanonicalTerminal {
    /// `None` only while it moves out of [`Self::Filling`].
    Plain(Option<GhosttyTerminal<'static>>),
    /// It goes on from another engine, and not all of its history is there.
    /// Whoever reads that, or a new width, needs [`Self::fill`] before.
    Filling(Box<super::goes_on::Filling>),
}

impl CanonicalTerminal {
    /// Take in one more part of the history. Whether more is left.
    pub(super) fn fill_a_part(&mut self) -> bool {
        let Self::Filling(filling) = self else {
            return false;
        };
        let more = filling.step().unwrap_or_else(|why| {
            tracing::error!(%why, "a terminal goes on without some of its history");
            false
        });
        if !more && let Self::Filling(filling) = std::mem::replace(self, Self::Plain(None)) {
            *self = Self::Plain(Some(filling.into_terminal()));
        }
        more
    }

    /// Take in all of the history.
    pub(super) fn fill(&mut self) {
        while self.fill_a_part() {}
    }

    /// The terminal. Callers degrade rather than abort without one.
    pub(super) const fn try_terminal(&self) -> Option<&GhosttyTerminal<'static>> {
        match self {
            Self::Plain(terminal) => terminal.as_ref(),
            Self::Filling(filling) => Some(filling.terminal()),
        }
    }

    /// Like `try_terminal`, to change it in place.
    pub(super) fn try_terminal_mut(&mut self) -> Option<&mut GhosttyTerminal<'static>> {
        match self {
            Self::Plain(terminal) => terminal.as_mut(),
            Self::Filling(filling) => Some(filling.terminal_mut()),
        }
    }

    /// Degrades rather than aborts without a terminal.
    pub(super) fn vt_write(&mut self, bytes: &[u8]) {
        match self {
            Self::Plain(Some(terminal)) => terminal.vt_write(bytes),
            Self::Plain(None) => {
                tracing::error!(
                    bytes = bytes.len(),
                    "vt_write with the plain canonical terminal taken; dropping the write"
                );
            }
            Self::Filling(filling) => filling.terminal_mut().vt_write(bytes),
        }
    }

    /// Refuses rather than aborts when the terminal is taken.
    pub(super) fn resize(
        &mut self,
        cols: u16,
        rows: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) -> libghostty_vt::error::Result<()> {
        self.fill();
        match self {
            Self::Plain(Some(terminal)) => {
                terminal.resize(cols, rows, cell_width_px, cell_height_px)
            }
            Self::Plain(None) => {
                tracing::error!("resize with the plain canonical terminal taken; refusing it");
                Err(libghostty_vt::error::Error::InvalidValue)
            }
            Self::Filling(filling) => {
                let terminal = filling.terminal_mut();
                terminal.resize(cols, rows, cell_width_px, cell_height_px)
            }
        }
    }
}
