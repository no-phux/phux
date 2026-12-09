//! A stream asked for ahead of a pick: the consumer expects a person to
//! open a terminal soon (a pointer resting on its session, a highlight on
//! it), so its grid is published by the time they do. A prefetch casts no
//! geometry vote, so the terminal's program and its other viewers see
//! nothing until its session is really opened; one never opened is
//! released, and none outlives its connection.

use std::collections::HashSet;

use super::subscriptions::STREAMED;
use super::{ControlPlane, ResourceId};

impl ControlPlane {
    /// Stream `terminal_id` without resizing it. Returns the
    /// `TerminalAttached` correlation, or zero when it already streams, is
    /// already asked for, or the connection isn't ready.
    pub fn prefetch_terminal(&mut self, terminal_id: &ResourceId) -> u32 {
        // One already streaming, or asked for, keeps the geometry it has.
        if self.subscriptions.has_any(terminal_id, STREAMED)
            || self.attach_request_for_terminal(terminal_id).is_some()
        {
            return 0;
        }
        let request = self.attach_terminal_preserving_geometry(terminal_id);
        if request != 0 {
            self.prefetched.insert(terminal_id.clone());
        }
        request
    }

    /// End a prefetch nobody opened. True when its stream was dropped; a
    /// prefetch its session's switch adopted, or one already gone, is left
    /// alone.
    pub fn release_prefetch(&mut self, terminal_id: &ResourceId) -> bool {
        if !self.prefetched.contains(terminal_id) {
            return false;
        }
        self.detach_terminal(terminal_id);
        true
    }

    /// Whether `terminal_id` streams as a prefetch, unopened.
    #[must_use]
    pub fn is_prefetched(&self, terminal_id: &ResourceId) -> bool {
        self.prefetched.contains(terminal_id)
    }

    /// The session holding `target` was opened: its prefetched streams
    /// become ordinary ones and take this viewport, as an attach would have.
    pub(super) fn adopt_prefetches(&mut self, target: &HashSet<ResourceId>) {
        for id in target {
            if self.prefetched.remove(id) {
                self.preserve_terminal_geometry.remove(id);
                self.follow_viewport(id);
            }
        }
    }

    /// A new connection: prefetches belonged to the old one and are not
    /// replayed with the subscriptions that keep their geometry.
    pub(super) fn forget_prefetches(&mut self) {
        for id in self.prefetched.drain() {
            self.preserve_terminal_geometry.remove(&id);
        }
    }
}
