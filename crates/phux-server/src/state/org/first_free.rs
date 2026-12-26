//! The numbers that the store keeps, so that none is given twice.

use phux_core::{Delta, Transition};

use super::ServerState;
use crate::org_store::FirstFree;

impl ServerState {
    /// The first ids that stay free whatever is given out before the next
    /// commit: a pane or session takes its id after the commit that made it,
    /// so every one without an id counts. A crash in between loses a number
    /// and never gives one twice.
    pub(super) fn first_free_after(&self, transition: &Transition) -> FirstFree {
        let registry = &self.sessions.registry;
        let (mut panes, mut sessions) = (0_u32, 0_u32);
        for delta in &transition.deltas {
            match delta {
                Delta::PutResource(r) if registry.resource_id(&r.key).is_none() => {
                    panes += 1;
                }
                Delta::PutSession(s) if registry.session_id(&s.key).is_none() => {
                    sessions += 1;
                }
                _ => {}
            }
        }
        for resource in registry.org().resources() {
            let id = registry.resource_id(&resource.key);
            panes += u32::from(id.is_some_and(|id| self.idspace.takes_fresh_id(id)));
        }
        for session in registry.org().sessions() {
            let id = registry.session_id(&session.key);
            sessions += u32::from(id.is_some_and(|id| self.idspace.session_wire(id).is_none()));
        }
        FirstFree {
            pane: self.idspace.next_terminal_wire().saturating_add(panes),
            session: self.idspace.next_session_wire().saturating_add(sessions),
        }
    }
}
