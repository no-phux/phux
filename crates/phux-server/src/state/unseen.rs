//! `phux.unseen/v1`: what happened in a pane since anyone last looked
//! (`docs/scripting.md#unseen-marks`).
//!
//! Output, a bell and an agent finishing set it, unless some attached view
//! reports showing the pane (`phux.in-view/v1`). Coming into view, or a
//! client's `DELETE_METADATA`, sets it to `seen` for everyone.

use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{PaneUnseen, RESOURCE_UNSEEN_KEY, Scope};

use super::ServerState;

impl ServerState {
    /// Mark a pane whose agent record went from under way to `done`.
    pub(super) fn mark_unseen_finish(
        &mut self,
        pane: &WireResourceId,
        before: Option<&[u8]>,
        after: &[u8],
    ) {
        use phux_agent_session::state::stored_state;
        if matches!(stored_state(before).as_deref(), Some("working" | "blocked"))
            && stored_state(Some(after)).as_deref() == Some("done")
        {
            self.mark_unseen(pane, PaneUnseen::Finished);
        }
    }

    fn mark_unseen(&mut self, pane: &WireResourceId, mark: PaneUnseen) {
        // A satellite's marks are its own server's.
        if !pane.is_local() || self.in_view(pane) {
            return;
        }
        let scope = Scope::Resource(pane.clone());
        let held = self.metadata().get(&scope, RESOURCE_UNSEEN_KEY);
        if held.as_deref().and_then(PaneUnseen::decode) < Some(mark) {
            let _ = self.metadata_set(
                &scope,
                RESOURCE_UNSEEN_KEY,
                mark.as_str().as_bytes().to_vec(),
            );
        }
    }

    fn in_view(&self, pane: &WireResourceId) -> bool {
        self.attached().values().any(|c| c.in_view.contains(pane))
    }
}

#[cfg(test)]
mod tests;
