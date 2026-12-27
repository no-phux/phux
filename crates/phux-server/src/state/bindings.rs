//! Parent bindings and the close ledger (ADR-0104).
//!
//! A resource may name one immutable parent at spawn; when the parent
//! leaves, its children leave in the same lock acquisition, so no client
//! sees an orphan. The graph is the registry's ([`Registry::children`]);
//! this module records why each resource is closing. A closer records the
//! reason before cancelling, and the resource's exit watcher claims it:
//! [`ServerState::begin_resource_close`] returns `None` for an already-reaped
//! resource, so exactly one closer emits each `RESOURCE_CLOSED`. A kill
//! reaps in its own lock while the process is still in its hangup
//! grace; the exit-watch ledger lets that process's watcher finish the rest.
//!
//! [`Registry::children`]: phux_core::registry::Registry::children

use phux_core::ids::ResourceId;
use phux_protocol::wire::frame::CloseReason;

use super::{CloseAttribution, ServerState};

#[derive(Debug)]
pub(super) struct PendingClose {
    reason: CloseReason,
    attribution: CloseAttribution,
}

impl ServerState {
    /// The parent `child` named at spawn; the close path must resolve it
    /// before the reap retires the binding.
    #[must_use]
    pub(crate) fn resource_parent(&self, child: ResourceId) -> Option<ResourceId> {
        self.sessions
            .registry
            .resource(child)
            .and_then(|resource| resource.parent)
    }
}

#[cfg(test)]
mod tests {
    use phux_core::ids::ResourceId;
    use phux_core::resource::AgentFacet;
    use phux_protocol::wire::frame::CloseReason;
    use tokio_util::sync::CancellationToken;

    use crate::state::{ClientId, CloseAttribution, ServerState};

    fn agent(provider: &str) -> AgentFacet {
        AgentFacet {
            provider: provider.to_owned(),
            native_id: None,
            state: None,
        }
    }

    /// Terminal → child → grandchild (re-parented after insert, since spawn
    /// refuses a second level).
    fn three_level_tree(state: &mut ServerState) -> (ResourceId, ResourceId, ResourceId) {
        let (_session, grandparent) = state.seed_session("main");
        let child = state
            .new_agent_session(grandparent, &agent("child"))
            .expect("child");
        let grandchild = state
            .new_agent_session(grandparent, &agent("grandchild"))
            .expect("grandchild seed");
        state
            .registry_mut()
            .resource_mut(grandchild)
            .expect("live")
            .parent = Some(child);
        (grandparent, child, grandchild)
    }

    #[test]
    fn kill_cascades_through_grandchildren() {
        let mut state = ServerState::new();
        let (grandparent, child, grandchild) = three_level_tree(&mut state);
        let grandchild_token = CancellationToken::new();
        state
            .resources
            .register_token_for_test(grandchild, grandchild_token.clone());

        let closed = state.close_resources(&[grandparent], CloseReason::Killed);

        assert_eq!(closed, 3, "grandparent, child, and grandchild");
        assert_eq!(
            state.pending_close_reason(grandparent),
            Some(CloseReason::Killed)
        );
        assert_eq!(
            state.pending_close_reason(child),
            Some(CloseReason::ParentClosed)
        );
        assert_eq!(
            state.pending_close_reason(grandchild),
            Some(CloseReason::ParentClosed),
            "a grandchild must close with its ancestor (ADR-0104 §2); a \
             frozen 0..len() range stops at the child and leaves this None"
        );
        assert!(
            grandchild_token.is_cancelled(),
            "the grandchild's actor must be cancelled, not left running"
        );
        assert_eq!(
            state.resource_descendants(grandparent),
            vec![child, grandchild]
        );
    }

    /// Whatever parents a handle ends up with, no close goes round.
    #[test]
    fn two_that_name_each_other_are_each_the_others_only_descendant() -> Result<(), &'static str> {
        let mut state = ServerState::new();
        let (terminal, child, grandchild) = three_level_tree(&mut state);
        let row = state.registry_mut().resource_mut(child);
        row.ok_or("the child is live")?.parent = Some(grandchild);
        assert_eq!(state.resource_descendants(child), [grandchild]);
        assert_eq!(state.resource_descendants(grandchild), [child]);
        assert_eq!(state.resource_descendants(terminal), []);
        assert_eq!(state.close_resources(&[child], CloseReason::Killed), 2);
        Ok(())
    }

    #[test]
    fn late_attribution_keeps_the_original_close_reason() {
        let mut state = ServerState::new();
        let (_, pane) = state.seed_session("main");
        let first = CloseAttribution {
            actor: Some(ClientId(1)),
            operation_id: None,
        };
        let later = CloseAttribution {
            actor: Some(ClientId(2)),
            operation_id: None,
        };
        state.mark_resource_closing(
            pane,
            CloseReason::ServerShutdown,
            CloseAttribution::default(),
        );
        state.close_resources_attributed(&[pane], CloseReason::Killed, first);
        state.close_resources_attributed(&[pane], CloseReason::Killed, later);

        assert_eq!(
            state.begin_resource_close(pane),
            Some((CloseReason::ServerShutdown, first))
        );
        state.reap_resource(pane);
        assert_eq!(state.begin_resource_close(pane), None);
    }

    /// phux-twft: reaping a parent directly (no close cascade first, as a
    /// failed publication does) removes its descendants from the registry,
    /// and their handles and engines go with them, so no handle outlives its
    /// record in the resource table.
    #[test]
    fn a_direct_reap_forgets_descendant_handles_and_cancels_their_engines() {
        let mut state = ServerState::new();
        let (grandparent, child, grandchild) = three_level_tree(&mut state);
        let mut tokens = Vec::new();
        for resource in [grandparent, child, grandchild] {
            let token = CancellationToken::new();
            let handle = if resource == grandparent {
                crate::state::tests::mk_handle()
            } else {
                crate::state::tests::mk_agent_handle(grandparent, token.clone())
            };
            state
                .register_resource_handle(resource, handle, token.clone())
                .unwrap();
            tokens.push(token);
        }

        let _ = state.reap_resource(grandparent);

        for resource in [grandparent, child, grandchild] {
            assert!(
                state.resources().handle(resource).is_none(),
                "{resource:?} must leave the resource table with its registry entry"
            );
            assert!(state.registry().record(resource).is_none());
        }
        assert!(state.resources().resource_ids().is_empty());
        assert!(
            tokens.iter().all(CancellationToken::is_cancelled),
            "no descendant engine may keep running unreachable"
        );
    }
}
