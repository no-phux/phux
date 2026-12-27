#[cfg(test)]
mod tests {
    use phux_core::ids::ResourceId;
    use phux_core::resource::AgentFacet;
    use phux_core::{ArrangementOwner, Op};
    use phux_protocol::wire::frame::{RESOURCE_AGENT_SESSION_KEY, Scope};

    use super::ServerState;

    #[test]
    fn workspace_revision_moves_with_topology_and_archived_metadata_only() {
        let mut state = ServerState::new();
        let empty = state.workspace_revision();
        assert_eq!(empty, state.workspace_revision(), "stable when idle");

        let _ = state.seed_empty_session("work").expect("work");
        let seeded = state.workspace_revision();
        assert_ne!(seeded, empty, "a new session");

        let _ = state.rename_session("work", "play");
        let renamed = state.workspace_revision();
        assert_ne!(renamed, seeded, "a rename");

        // Hot, unarchived keys (agent state) do not move it.
        let _ = state.metadata_set(&Scope::Global, "phux.agent/v1", b"busy".to_vec());
        assert_eq!(state.workspace_revision(), renamed);

        // A layout envelope key is opaque metadata the archive never reads.
        let _ = state.metadata_set(&Scope::Global, "phux.tui.layout/v1/1", b"{}".to_vec());
        assert_eq!(state.workspace_revision(), renamed);

        let _ = state.metadata_set(&Scope::Global, RESOURCE_AGENT_SESSION_KEY, b"r".to_vec());
        assert_ne!(
            state.workspace_revision(),
            renamed,
            "an agent-session record"
        );
    }

    /// The archive saves each session's arrangement, so an edit that keeps
    /// membership (a tab rename here) must still wake the autosave probe.
    #[test]
    fn workspace_revision_moves_with_arrangement_content() {
        let mut state = ServerState::new();
        let (session, _pane) = state.seed_session("main");
        let session = state.registry().session_key(session).expect("session key");
        let key = state
            .org()
            .session(&session)
            .and_then(|record| record.arrangement)
            .expect("a seeded session has an arrangement");
        let arrangement = state.org().arrangement(&key).expect("arrangement").clone();
        let before = state.workspace_revision();

        let mut groups = arrangement.groups;
        groups[0].name = Some("renamed".to_owned());
        state
            .commit_system(Op::ArrangementReplace {
                owner: ArrangementOwner::Session(session),
                expected: arrangement.revision,
                groups,
                slot_tabs: false,
            })
            .expect("replace commits");

        assert_eq!(
            state.org().session(&session).and_then(|r| r.arrangement),
            Some(key),
            "same arrangement, same members"
        );
        assert_ne!(state.workspace_revision(), before, "an arrangement edit");
    }

    /// Set a field of `agent`'s facet in place.
    fn edit_agent(state: &mut ServerState, agent: ResourceId, edit: impl FnOnce(&mut AgentFacet)) {
        let facet = state
            .registry_mut()
            .resource_mut(agent)
            .and_then(|resource| resource.agent.as_mut())
            .expect("agent facet");
        edit(facet);
    }

    #[test]
    fn workspace_revision_tracks_live_agent_identity_not_state() {
        let mut state = ServerState::new();
        let (_session, pane) = state.seed_session("main");
        let before = state.workspace_revision();
        let agent = state
            .new_agent_session(
                pane,
                &AgentFacet {
                    provider: "claude".to_owned(),
                    native_id: None,
                    state: None,
                },
            )
            .expect("agent session");
        let spawned = state.workspace_revision();
        assert_ne!(spawned, before, "a live agent session");

        edit_agent(&mut state, agent, |facet| {
            facet.state = Some("busy".to_owned());
        });
        assert_eq!(
            state.workspace_revision(),
            spawned,
            "busy/idle is not archived"
        );

        edit_agent(&mut state, agent, |facet| {
            facet.native_id = Some("conversation-1".to_owned());
        });
        assert_ne!(state.workspace_revision(), spawned, "a native id to resume");
    }
}
