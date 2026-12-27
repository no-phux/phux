//! The desktop palette opens on a short list. Typing searches the full
//! catalog, independent of which rows happened to be suggested.

use crate::desk::Desk;
use crate::palette::Hit;

impl Desk {
    /// Every input path uses the same row order as the view. Keep the
    /// complete result count for typed searches and the other pickers.
    pub(crate) fn palette_rows(&self) -> Vec<Hit> {
        self.palette_hits()
    }
}

#[cfg(test)]
mod tests {}
