//! The server's wire-id space (ADR-0016): the sessions, terminals, and
//! legacy-window bridges between `phux-core` handles and `phux-protocol`
//! `u32` ids, held here because those crates must not depend on each other.
//!
//! Windows are gone from the model; the window bridge interns the one
//! synthetic window a legacy `GET_STATE` reports per non-empty session
//! (R06), keyed by that session, so its id is stable across calls and
//! upgrades.
//!
//! All three are an [`IdBridge`] with one exhaustion rule: fail fast rather
//! than alias (see [`crate::id_bridge`]), so ids run `1..=u32::MAX - 1`.
//! Only `ResourceId::Local` is minted; satellite terminals never enter
//! these tables, so [`Self::resource_from_wire`] returns `None` for them.

#[cfg(test)]
mod tests {
    use super::*;
    use phux_core::registry::Registry;

    /// Two distinct handles in each space, from one registry.
    fn two_of_each() -> (Registry, [SessionId; 2], [ResourceId; 2]) {
        let mut state = crate::state::ServerState::new();
        let (s0, t0) = state.seed_session("s0");
        let (s1, t1) = state.seed_session("s1");
        let reg = Registry::new(state.org().clone());
        let s0 = reg
            .session_id(&state.registry().session_key(s0).expect("s0"))
            .expect("s0");
        let s1 = reg
            .session_id(&state.registry().session_key(s1).expect("s1"))
            .expect("s1");
        let t0 = reg
            .resource_id(&state.registry().resource_key(t0).expect("t0"))
            .expect("t0");
        let t1 = reg
            .resource_id(&state.registry().resource_key(t1).expect("t1"))
            .expect("t1");
        (reg, [s0, s1], [t0, t1])
    }

    #[test]
    fn a_damaged_stored_number_does_not_use_up_the_numbers() {
        let (_reg, sessions, terminals) = two_of_each();
        let mut space = IdSpace::new();
        space.skip_to(crate::org_store::FirstFree {
            pane: u32::MAX,
            session: u32::MAX,
        });
        space.reserve_terminals([(terminals[0], u32::MAX - 1)]);
        assert_eq!(
            space.intern_resource(terminals[1]),
            WireResourceId::local(1)
        );
        assert_eq!(space.intern_session(sessions[0]), WireSessionId(1));
    }

    // -- shape parity across the three spaces -------------------------

    #[test]
    fn retiring_does_not_recycle_wire_ids() {
        let (_reg, sessions, terminals) = two_of_each();
        let mut space = IdSpace::new();

        let s0 = space.intern_session(sessions[0]);
        let w0 = space.intern_window(sessions[0]);
        assert_eq!(space.intern_window(sessions[0]), w0, "stable per session");
        space.forget_session(sessions[0]);
        assert!(space.resolve_session(s0).is_none());
        assert!(space.window_wire(sessions[0]).is_none());
        assert_eq!(space.intern_session(sessions[1]), WireSessionId(2));
        assert_eq!(space.intern_window(sessions[1]), WireWindowId(2));

        let t0 = space.intern_resource(terminals[0]);
        assert_eq!(space.retire_terminal(terminals[0]), Some(t0.clone()));
        assert!(space.resource_from_wire(&t0).is_none());
        assert_eq!(
            space.intern_resource(terminals[1]),
            WireResourceId::local(2)
        );
    }

    #[test]
    fn a_reserved_id_goes_to_its_pane_once_and_a_duplicate_is_dropped() {
        let (_reg, _sessions, terminals) = two_of_each();
        let mut space = IdSpace::new();
        space.reserve_terminals([(terminals[0], 4), (terminals[1], 4), (terminals[1], 0)]);
        assert_eq!(
            space.intern_resource(terminals[1]),
            WireResourceId::local(5)
        );
        assert_eq!(
            space.intern_resource(terminals[0]),
            WireResourceId::local(4)
        );
        // Once retired, the pane takes a fresh id like any other.
        space.retire_terminal(terminals[0]);
        assert_eq!(
            space.intern_resource(terminals[0]),
            WireResourceId::local(6)
        );
    }
}
