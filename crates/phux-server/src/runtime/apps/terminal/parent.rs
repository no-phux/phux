//! `phux.parent/v1`: the pane a pane was started from. Clients read and
//! write it as ordinary metadata; the server also keeps it on the pane's
//! launch record and reinstalls it at every activation and after an upgrade,
//! as it does the notify mode. It binds no lifecycle: closing the parent
//! leaves the child naming it, and lists show such a child at the top level.

#[cfg(test)]
mod tests {
    use super::*;
    use phux_core::LaunchSpec;

    #[test]
    fn a_parent_outlives_the_metadata_on_the_record_and_a_delete_clears_it() {
        let state = SharedState::new();
        let (_session, pane) = state.with_mut(|s| s.seed_session("kids"));
        let wire = state.with_mut(|s| s.idspace.intern_resource(pane));
        let own = wire.local_id().expect("local pane").to_string();
        let scope = Scope::Resource(wire.clone());
        assert_eq!(refusal(&scope, RESOURCE_PARENT_KEY, b"7"), None);
        for bad in [&b"@7"[..], b"0", b"", b"-1", b" 7"] {
            assert!(
                refusal(&scope, RESOURCE_PARENT_KEY, bad).is_some(),
                "{bad:?}"
            );
        }
        assert!(refusal(&scope, RESOURCE_PARENT_KEY, own.as_bytes()).is_some());
        assert!(refusal(&Scope::Global, RESOURCE_PARENT_KEY, b"7").is_some());

        persist(&state, &scope, RESOURCE_PARENT_KEY, Some(b"7"));
        let stored = || {
            state.with(
                |s| match &s.registry().record(pane).expect("record").launch {
                    Some(LaunchSpec::Terminal(launch)) => launch.parent,
                    other => panic!("terminal launch: {other:?}"),
                },
            )
        };
        assert_eq!(stored(), Some(7));
        // A new server image holds no pane metadata until it is reinstalled.
        state.with_mut(|s| s.metadata_delete(&scope, RESOURCE_PARENT_KEY));
        state.with_mut(|s| super::super::resume::reinstall_launch_metadata(s, &wire));
        let held = state.with(|s| s.metadata().get(&scope, RESOURCE_PARENT_KEY));
        assert_eq!(held.as_deref(), Some(&b"7"[..]));

        persist(&state, &scope, RESOURCE_PARENT_KEY, None);
        assert_eq!(stored(), None, "a delete clears it");
    }
}
