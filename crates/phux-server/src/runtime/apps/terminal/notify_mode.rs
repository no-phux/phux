//! `phux.notify/v1`: a pane's notify mode. Clients read and write it as
//! ordinary metadata; the server also keeps it on the pane's launch record,
//! which outlives the process, and reinstalls it at every activation and
//! after an upgrade.

#[cfg(test)]
mod tests {
    use super::*;
    use phux_core::LaunchSpec;

    fn stored(state: &SharedState, pane: phux_core::ids::ResourceId) -> Option<String> {
        state.with(
            |s| match &s.registry().record(pane).expect("record").launch {
                Some(LaunchSpec::Terminal(launch)) => launch.notify.clone(),
                other => panic!("terminal launch: {other:?}"),
            },
        )
    }

    #[test]
    fn a_mode_outlives_the_metadata_on_the_record_and_on_clears_it() {
        let state = SharedState::new();
        let (_session, pane) = state.with_mut(|s| s.seed_session("mute"));
        let wire = state.with_mut(|s| s.idspace.intern_resource(pane));
        let scope = Scope::Resource(wire.clone());
        assert_eq!(refusal(&scope, RESOURCE_NOTIFY_KEY, b"unread-only"), None);
        assert!(refusal(&scope, RESOURCE_NOTIFY_KEY, b"mute").is_some());
        assert!(refusal(&Scope::Global, RESOURCE_NOTIFY_KEY, b"off").is_some());

        persist(&state, &scope, RESOURCE_NOTIFY_KEY, Some(b"off"));
        assert_eq!(stored(&state, pane).as_deref(), Some("off"));
        // A new server image holds no pane metadata until it is reinstalled.
        state.with_mut(|s| s.metadata_delete(&scope, RESOURCE_NOTIFY_KEY));
        state.with_mut(|s| super::super::resume::reinstall_launch_metadata(s, &wire));
        let held = state.with(|s| s.metadata().get(&scope, RESOURCE_NOTIFY_KEY));
        assert_eq!(held.as_deref(), Some(&b"off"[..]));

        persist(&state, &scope, RESOURCE_NOTIFY_KEY, Some(b"on"));
        assert_eq!(stored(&state, pane), None);
        persist(&state, &scope, RESOURCE_NOTIFY_KEY, Some(b"unread-only"));
        persist(&state, &scope, RESOURCE_NOTIFY_KEY, None);
        assert_eq!(stored(&state, pane), None, "a delete clears it");
    }
}
