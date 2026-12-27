//! Read-only hub mirror of three satellite Terminal metadata keys (ADR-0136).
//!
//! L3 stays server-local. This module is the one carve-out: a hub copies
//! `phux.agent/v1`, `phux.agent.asked/v1` and `phux.pane-occupant/v1` from a satellite terminal's
//! `Local` scope into its own store under `Satellite { host, id }`. Every
//! other key, and any already-satellite-tagged scope, is ignored.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{RESOURCE_ASKED_KEY, Scope};

use crate::state::ServerState;

/// Byte the owning server stores while an ask is pending.
pub(crate) const ASKED_PRESENT: &[u8] = b"1";

/// Write or tombstone the asked flag for a terminal this server owns.
///
/// `asked` is the ladder after the mutation that just landed. Equal bytes
/// suppress a broadcast, so a report that does not change the flag is quiet.
pub(crate) fn publish_asked_flag(state: &mut ServerState, wire: &ResourceId, asked: bool) {
    let scope = Scope::Resource(wire.clone());
    if asked {
        state.metadata_set(&scope, RESOURCE_ASKED_KEY, ASKED_PRESENT.to_vec());
    } else {
        state.metadata_delete(&scope, RESOURCE_ASKED_KEY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SharedState;

    fn host() -> SatelliteHost {
        SatelliteHost::new("gpubox")
    }

    fn local_scope(id: u32) -> Scope {
        Scope::Resource(ResourceId::local(id))
    }

    fn satellite_scope(id: u32) -> Scope {
        Scope::Resource(ResourceId::satellite(host(), id))
    }

    fn get(state: &SharedState, scope: &Scope, key: &str) -> Option<Vec<u8>> {
        state.with(|s| s.metadata().get(scope, key))
    }

    #[test]
    fn the_asked_flag_is_one_byte_or_a_tombstone() {
        let state = SharedState::new();
        let scope = Scope::Resource(ResourceId::local(3));
        state.with_mut(|s| publish_asked_flag(s, &ResourceId::local(3), true));
        assert_eq!(
            get(&state, &scope, RESOURCE_ASKED_KEY).as_deref(),
            Some(ASKED_PRESENT)
        );
        state.with_mut(|s| publish_asked_flag(s, &ResourceId::local(3), false));
        assert!(get(&state, &scope, RESOURCE_ASKED_KEY).is_none());
    }

    #[test]
    fn the_link_retags_a_changed_record_and_a_get_reply() {
        use phux_protocol::caps::BootstrapLimits;
        use phux_protocol::wire::frame::FrameKind;

        use crate::hub::relay::{RelayRequest, RelaySession};

        let mut session = RelaySession::new(host(), BootstrapLimits::default());
        let state = SharedState::new();
        session.set_journal(Some(state.clone()));
        let mirror = || RelayRequest::MirrorTerminal { terminal: 7 };
        let frames = session.prepare_request(&mirror());
        assert!(session.handle_request_checked(mirror()).is_none());
        assert_eq!(
            frames.len(),
            6,
            "subscribe and get, for each allowlisted key"
        );
        assert!(
            session.prepare_request(&mirror()).is_empty(),
            "a second mirror on the same connection sends nothing"
        );
        let mut feed = |frame: FrameKind| {
            let mut buf = bytes::BytesMut::new();
            frame.encode(&mut buf);
            // Ignored frames must not tear the link either.
            session.handle_inbound(&buf).expect("in-bounds frame");
        };
        let changed = |scope, key: &str, value: &[u8]| FrameKind::MetadataChanged {
            scope,
            key: key.to_owned(),
            value: Some(value.to_vec()),
            actor: None,
        };

        let record = br#"{"name":"reviewer"}"#.as_slice();
        feed(changed(local_scope(7), RESOURCE_AGENT_KEY, record));
        assert_eq!(
            get(&state, &satellite_scope(7), RESOURCE_AGENT_KEY).as_deref(),
            Some(record)
        );
        feed(changed(local_scope(7), "phux.tags/v1", b"nope"));
        assert!(get(&state, &satellite_scope(7), "phux.tags/v1").is_none());
        // Hub-and-spoke does not chain.
        feed(changed(
            satellite_scope(7),
            RESOURCE_ASKED_KEY,
            ASKED_PRESENT,
        ));
        assert!(get(&state, &satellite_scope(7), RESOURCE_ASKED_KEY).is_none());

        // Answer the mirror's GET of the asked key.
        let request_id = frames
            .iter()
            .find_map(|frame| match FrameKind::decode(frame).expect("decodes").0 {
                FrameKind::GetMetadata {
                    request_id, key, ..
                } if key == RESOURCE_ASKED_KEY => Some(request_id),
                _ => None,
            })
            .expect("the mirror reads the asked key");
        feed(FrameKind::MetadataValue {
            request_id,
            value: Some(ASKED_PRESENT.to_vec()),
        });
        let asked = get(&state, &satellite_scope(7), RESOURCE_ASKED_KEY);
        assert_eq!(asked.as_deref(), Some(ASKED_PRESENT));
    }
}
