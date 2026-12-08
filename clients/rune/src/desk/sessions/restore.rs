//! Restore: relaunch what a server restart ended, and say why a pane the
//! server refused stays ended.

use phux_client_core::org_ops::OrgOutcome;
use phux_protocol::ids::{OperationId, ResourceKey, SessionKey};
use phux_protocol::wire::frame::{Refusal, ResourceRecord};

use crate::desk::{Desk, NoticeKind};

impl Desk {
    /// Relaunch what a server restart ended, the selected session's first
    /// and then every other session's, so no session is left empty until
    /// someone visits it.
    pub fn restore_session(&mut self) {
        if self.connection.client.is_none() {
            return;
        }
        // Restoring is a fresh choice of what to show. The restarted server
        // numbers its terminals afresh, so a request for an old terminal
        // id, still waiting from before the restart, would name whichever
        // terminal now holds that number and is refused: drop requests for
        // terminals no longer listed, so the restored one opens on its own.
        let stale: Vec<_> = (self.connection.view_intents.keys())
            .filter(|id| !self.lists_resource(id))
            .cloned()
            .collect();
        for id in &stale {
            self.connection.view_intents.remove(id);
        }
        if (self.connection.wanted.as_ref()).is_some_and(|(id, _)| !self.lists_resource(id)) {
            self.connection.wanted = None;
        }
        let Some(client) = &self.connection.client else {
            return;
        };
        let selected = self.selected_entry(client).and_then(|s| s.key);
        for key in restart_order(client.organization().resources(), selected) {
            match client.with_control(|control| control.relaunch_resource(key)) {
                Ok(operation) => {
                    self.link.restore_ops.insert(operation);
                }
                Err(error) => {
                    self.connection.error = Some(format!("Couldn't restore a terminal: {error}"));
                }
            }
        }
    }

    /// One of Restore's relaunches settled: a refusal says why that pane
    /// stays ended, where Restore was pressed.
    pub(in crate::desk) fn restore_outcome(
        &mut self,
        operation: OperationId,
        outcome: &OrgOutcome,
    ) -> bool {
        if !self.link.restore_ops.remove(&operation) {
            return false;
        }
        let why = match outcome {
            OrgOutcome::Refused(refusal) => refusal_words(refusal),
            OrgOutcome::Error { message, .. } => Some(message.clone()),
            _ => None,
        };
        if let Some(why) = why {
            self.say(
                NoticeKind::Error,
                format!("A terminal wasn't restored: {why}"),
            );
        }
        true
    }
}

/// Every Terminal a server restart ended, in every session: `selected`'s
/// first, so the session on screen comes back before the rest.
pub(super) fn restart_order(
    resources: &[ResourceRecord],
    selected: Option<SessionKey>,
) -> Vec<ResourceKey> {
    let mut ended: Vec<_> = resources
        .iter()
        .filter(|r| r.kind == phux_protocol::ResourceKind::Terminal && r.live.is_none())
        .filter(|r| r.ended_by_restart())
        .collect();
    ended.sort_by_key(|r| Some(r.session) != selected);
    ended.iter().map(|r| r.key).collect()
}

/// Why the server refused a relaunch, in words. `None` when it raced the
/// server's own restore: the pane changed or already runs, nothing to say.
pub(super) fn refusal_words(refusal: &Refusal) -> Option<String> {
    match refusal {
        Refusal::Conflict { .. } | Refusal::Stale { .. } => None,
        Refusal::InvalidArgument { reason, .. } => Some(reason.clone()),
        Refusal::NotFound => Some("it is gone from the server".to_owned()),
        Refusal::Unsupported { capability } => {
            Some(format!("this server can't restore it ({capability})"))
        }
        Refusal::ExecutionUncertain => {
            Some("its last run may still be going; check `phux ls` on that computer".to_owned())
        }
        _ => Some("the server refused it".to_owned()),
    }
}
