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

use phux_client_core::layout::LayoutNode;
use phux_protocol::ids::ResourceId;

use super::super::Desk;

/// What puts the same tree's panes somewhere else, beside the window's
/// size: whether the window is drawn without its chrome, and whether the
/// sidebar is asked for. Nothing here follows the window's size, which
/// is itself learnt from the reports the rects come in.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stage {
    chromeless: bool,
    sidebar: bool,
}

/// How far the layout on screen has been measured.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Every rect held is of the layout on screen.
    #[default]
    Settled,
    /// The layout changed this frame: no rect is of it yet, not even one
    /// reported now.
    Stale,
    /// Its layout pass has run and reports this frame: a pane just
    /// measured has its rect, the others may not have reported yet.
    Reporting,
}

/// The layout the panes' rects were last known to be measured in.
#[derive(Debug, Default)]
pub(crate) struct Measure {
    laid: Option<LayoutNode>,
    stage: Stage,
    phase: Phase,
    /// The clock of the last poll: a second poll in one frame, after its
    /// handlers, steps nothing.
    polled: Option<f64>,
}

/// Whether two layouts put the same panes in the same places, whatever
/// their splits' ratios: a divider on the move changes only those, and
/// its panes report their rects as it goes.
fn same_places(a: Option<&LayoutNode>, b: Option<&LayoutNode>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(LayoutNode::Leaf(a)), Some(LayoutNode::Leaf(b))) => a == b,
        (
            Some(LayoutNode::Split {
                dir: a_dir,
                left: a_left,
                right: a_right,
                ..
            }),
            Some(LayoutNode::Split {
                dir: b_dir,
                left: b_left,
                right: b_right,
                ..
            }),
        ) => {
            a_dir == b_dir
                && same_places(Some(a_left), Some(b_left))
                && same_places(Some(a_right), Some(b_right))
        }
        _ => false,
    }
}

impl Desk {
    /// The stage the panes are laid out in now.
    const fn stage(&self) -> Stage {
        Stage {
            chromeless: self.bare_chromeless() || self.quick.is_some(),
            sidebar: self.sidebar_preferred(),
        }
    }

    /// Whether the layout on screen is not the one the rects held were
    /// measured in.
    fn layout_moved(&self) -> bool {
        let measure = &self.connection.pointer.resize.converge.measure;
        measure.stage != self.stage()
            || !same_places(measure.laid.as_ref(), self.connection.layout.as_ref())
    }

    /// The poll's fit, after noting what the layout has come to. A phone's
    /// pane fills its stage and is given that rect as it opens.
    pub(in crate::desk) fn fit_polled(&mut self) {
        if self.phone.is_none() {
            self.follow_layout();
        }
        self.fit();
    }

    /// Step the wait for the layout on screen to be measured: opened by a
    /// change, and moved on by the first poll of each frame after.
    fn follow_layout(&mut self) {
        let moved = self.layout_moved();
        let (stage, clock) = (self.stage(), self.clock);
        let layout = self.connection.layout.as_ref();
        let measure = &mut self.connection.pointer.resize.converge.measure;
        let new_frame = measure.polled.replace(clock) != Some(clock);
        if moved {
            // With no layout before, no rect of another is held or on its way.
            measure.phase = if measure.laid.is_some() {
                Phase::Stale
            } else {
                Phase::Settled
            };
            measure.laid = layout.cloned();
            measure.stage = stage;
        } else if new_frame {
            measure.phase = match measure.phase {
                Phase::Stale => Phase::Reporting,
                Phase::Reporting | Phase::Settled => Phase::Settled,
            };
        }
        // The polls that end the wait must come, news or none.
        if let Some(waker) = (self.waker.as_ref()).filter(|_| measure.phase != Phase::Settled) {
            waker();
        }
    }

    /// The panes a fit may size now, when a layout pass just `measured`
    /// one: only those whose rect is of the layout on screen.
    pub(super) fn measured_panes(&self, measured: Option<ResourceId>) -> Vec<ResourceId> {
        if self.phone.is_some() {
            return self.fitted_panes();
        }
        let measure = &self.connection.pointer.resize.converge.measure;
        // A change no poll has seen yet is as one just seen, unless no
        // layout was there before it for a rect to be left over from.
        let unseen = measure.laid.is_some() && self.layout_moved();
        match measure.phase {
            Phase::Stale => Vec::new(),
            _ if unseen => Vec::new(),
            Phase::Reporting => measured.into_iter().collect(),
            Phase::Settled => self.fitted_panes(),
        }
    }
}
