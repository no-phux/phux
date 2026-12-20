//! A pane's `phux.agent/v1` record across an upgrade: without it every
//! agent reads as an unknown terminal until it next reports, and the
//! detector would take over records an integration declared.

use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{RESOURCE_AGENT_KEY, Scope};

use crate::state::ServerState;
use crate::upgrade::blob::AgentRecordBlob;

/// The record stored on pane `wire_id` and who owns it, if it has one.
pub(super) fn carry(s: &ServerState, wire_id: u32) -> Option<AgentRecordBlob> {
    let wire = WireResourceId::local(wire_id);
    let value = s
        .metadata()
        .get(&Scope::Resource(wire.clone()), RESOURCE_AGENT_KEY)?;
    Some(AgentRecordBlob {
        value,
        marks: s.agent_records().carried(&wire),
    })
}

/// Store the carried record on its pane again, with its marks. No client is
/// attached yet, so nobody is told.
pub(super) fn restore(s: &mut ServerState, wire: &WireResourceId, record: &AgentRecordBlob) {
    s.agent_records_mut().restore(wire, record.marks);
    let _ = s.metadata_set(
        &Scope::Resource(wire.clone()),
        RESOURCE_AGENT_KEY,
        record.value.clone(),
    );
}

#[cfg(test)]
mod tests {
    use phux_agent_session::state::Marks;

    use super::*;

    #[test]
    fn a_record_and_its_marks_cross_to_the_resumed_image() {
        let mut old = ServerState::new();
        let wire = WireResourceId::local(7);
        let scope = Scope::Resource(wire.clone());
        let record = br#"{"name":"claude","kind":"claude","state":"working"}"#.to_vec();
        old.agent_records_mut().note_explicit_set(&wire, &record);
        old.metadata_set(&scope, RESOURCE_AGENT_KEY, record.clone());
        assert!(
            carry(&old, 8).is_none(),
            "a pane without a record carries none"
        );
        let Some(carried) = carry(&old, 7) else {
            panic!("the pane's record is carried");
        };
        assert_eq!(carried.value, record);
        assert!(carried.marks.declared && carried.marks.explicit_kind);

        let mut new = ServerState::new();
        restore(&mut new, &wire, &carried);
        assert_eq!(
            new.metadata().get(&scope, RESOURCE_AGENT_KEY).as_deref(),
            Some(&record[..])
        );
        assert!(new.agent_records().is_declared(&wire));
        assert!(new.agent_records().has_explicit_kind(&wire));
        assert_eq!(new.agent_records().carried(&wire), carried.marks);
        assert_ne!(carried.marks, Marks::default());
    }
}
