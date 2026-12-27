//! Which rects a fit may trust.
//!
//! A pane's rect is reported a frame after the layout pass that measured
//! it: a poll changes what the window draws, the view is built and laid
//! out, and the reports come after the next frame's poll. So when the
//! layout on screen changes, every rect held is of the layout before, and
//! so is a report that arrives in that same frame: it was measured before
//! the change. A size sent from one of those is a size for a layout that
//! is gone, corrected a frame later with a second resize, or never when
//! that resize is refused.
//!
//! The layout is the tree's places and the [`Stage`] they are put in. A
//! change of either opens a wait ([`Phase`]) that the following frames'
//! polls step through, the way the reports come in. A divider on the move
//! and the window's own size are no change: their panes report as they
//! go, and the rects held are the ones on screen until they do.

use super::super::Desk;

impl Desk {
    /// The poll's fit, after noting what the layout has come to. A phone's
    /// pane fills its stage and is given that rect as it opens.
    pub(in crate::desk) fn fit_polled(&mut self) {
        self.fit();
    }
}
