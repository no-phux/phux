//! Giving the keyboard back to the terminal.
//!
//! The terminal types only while no control has focus (`Desk::key`). Focus
//! that the keyboard or a screen reader put on a control stays there. Focus a
//! pointer press left behind does not, nor does focus Rune hands to a
//! neighbour when the control that had it goes away: the next key would press
//! something nobody chose.

use std::cell::Cell;

use rune::Cx;

use super::Desk;

#[derive(Default)]
pub(crate) struct Focus {
    /// The control with focus at the last poll.
    held: Option<String>,
    /// Whether a view has found `held` laid out, and has since missed it.
    seen: Cell<bool>,
    gone: Cell<bool>,
    /// The view has run with no sheet open.
    uncovered: Cell<bool>,
}

impl Desk {
    /// Watch the focused control, so its leaving the window is noticed in
    /// the commit that drops it.
    pub(crate) fn watch_focus(&self, cx: &Cx<Self>) {
        self.focus.uncovered.set(self.modal().is_none());
        let Some(held) = &self.focus.held else { return };
        if cx.layout_with(held, |_| ()).is_some() {
            self.focus.seen.set(true);
        } else if self.focus.seen.get() {
            self.focus.gone.set(true);
        }
    }
}
