//! Reliable, coalesced OSC 7501 publication through existing L3 metadata.

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{Record, publish};
    use crate::hooks::{AGENT_STATE_CHANGED, HookDispatcher};
    use crate::state::SharedState;

    fn record(state: &'static str) -> Record {
        Record {
            id: "build".to_owned(),
            state,
            kind: None,
            progress: None,
            app: Some("mytool".to_owned()),
            title: None,
            msg: None,
        }
    }

    /// phux-jqlh0.9: an OSC 7501 projection onto `phux.agent/v1` owes the
    /// `agent-state-changed` hook on each effective edge, and only then.
    #[test]
    fn program_status_projection_fires_agent_state_changed_on_real_edges() {
        let state = SharedState::new();
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        state.with_mut(|s| s.set_hook_dispatcher(HookDispatcher::from_sender(tx)));
        let (_session, pane) = state.with_mut(|s| s.seed_session("osc-hook"));
        let terminal = state.with_mut(|s| s.idspace.intern_resource(pane));
        let mut published = HashMap::new();
        let mut projection = None;
        let mut step = |records: &[Record]| {
            state.with_mut(|s| publish(s, &terminal, records, &mut published, &mut projection))
        };

        let first = step(&[record("working")]).expect("first sighting is an edge");
        assert_eq!(first.name, AGENT_STATE_CHANGED);
        assert_eq!(first.context.get("from"), None);
        assert_eq!(first.context.get("to").map(String::as_str), Some("working"));
        assert_eq!(
            first.context.get("agent-kind").map(String::as_str),
            Some("mytool")
        );
        assert!(step(&[record("working")]).is_none(), "no edge, no hook");
        let blocked = step(&[record("blocked")]).expect("working -> blocked");
        assert_eq!(
            blocked.context.get("from").map(String::as_str),
            Some("working")
        );
        assert_eq!(
            blocked.context.get("to").map(String::as_str),
            Some("blocked")
        );
        let cleared = step(&[]).expect("clearing the status withdraws the record");
        assert_eq!(
            cleared.context.get("from").map(String::as_str),
            Some("blocked")
        );
        assert_eq!(
            cleared.context.get("to").map(String::as_str),
            Some("unknown")
        );
        assert!(step(&[]).is_none(), "nothing left to withdraw");
        // `publish` only computes the hook; the drain fires it after release.
        assert!(rx.try_recv().is_err());
    }
}
