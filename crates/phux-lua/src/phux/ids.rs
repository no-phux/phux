//! The opaque Rex ids `PhuxHost` hands to Lua, and their parsers.
//!
//! See the scheme in the parent module's documentation.

use phux_protocol::ids::{ResourceId, SatelliteHost, hex16, parse_hex16};
use phux_protocol::wire::info::SessionInfo;

use crate::host::ApiError;

/// `session:<key>`, or `session:<name>` from a server that reports no key.
#[must_use]
pub fn session_id(session: &SessionInfo) -> String {
    format!("session:{}", session_token(session))
}

/// The part of a session id after `session:`.
pub(super) fn session_token(session: &SessionInfo) -> String {
    session
        .key
        .map_or_else(|| session.name.clone(), |key| key.to_string())
}

/// Whether `query` names `session`: its id, its key, or its name.
pub(super) fn names_session(session: &SessionInfo, query: &str) -> bool {
    let bare = query.strip_prefix("session:").unwrap_or(query);
    bare == session_token(session) || bare == session.name
}

/// `window:<session token>/<group id in hex>`.
pub(super) fn window_id(session_token: &str, group: &[u8; 16]) -> String {
    format!("window:{session_token}/{}", hex16(group))
}

/// The group a window id names, when it is one.
pub(super) fn parse_window(id: &str) -> Option<(&str, [u8; 16])> {
    let (session, group) = id.strip_prefix("window:")?.rsplit_once('/')?;
    Some((session, parse_hex16(group)?))
}

/// `layer:<session token>/<group id in hex>`: a window's one tiled layer.
pub(super) fn layer_id(session_token: &str, group: &[u8; 16]) -> String {
    format!("layer:{session_token}/{}", hex16(group))
}

/// `split:<session token>/<group id in hex>/p<path>`, the path a run of
/// `0` (before) and `1` (after) steps from the window's root.
pub(super) fn split_id(session_token: &str, group: &[u8; 16], path: &str) -> String {
    format!("split:{session_token}/{}/p{path}", hex16(group))
}

/// `block:<n>` for a local Terminal, `block:<host>/@<n>` for a satellite's.
#[must_use]
pub fn block_id(id: &ResourceId) -> String {
    match id {
        ResourceId::Local { id } => format!("block:{id}"),
        ResourceId::Satellite { host, id } => format!("block:{}/@{id}", host.as_str()),
    }
}

/// Parses a block id: `block:7`, `@7`, `7`, or `block:host/@7`.
///
/// # Errors
///
/// `bad_request` for anything else.
pub fn parse_block(text: &str) -> Result<ResourceId, ApiError> {
    let bare = text.strip_prefix("block:").unwrap_or(text);
    let invalid = || ApiError::bad_request(format!("invalid block id {text:?}"));
    if let Some((host, rest)) = bare.rsplit_once('/') {
        let id = rest
            .trim_start_matches('@')
            .parse()
            .map_err(|_| invalid())?;
        if host.is_empty() {
            return Err(invalid());
        }
        return Ok(ResourceId::Satellite {
            host: SatelliteHost::new(host),
            id,
        });
    }
    let id = bare.strip_prefix('@').unwrap_or(bare);
    id.parse().map(ResourceId::local).map_err(|_| invalid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_ids_round_trip_in_every_accepted_form() {
        for text in ["block:7", "@7", "7"] {
            assert_eq!(parse_block(text), Ok(ResourceId::local(7)), "{text}");
        }
        let local = ResourceId::local(42);
        assert_eq!(parse_block(&block_id(&local)), Ok(local));
        let remote = ResourceId::satellite("box", 3);
        assert_eq!(block_id(&remote), "block:box/@3");
        assert_eq!(parse_block("block:box/@3"), Ok(remote));
    }

    #[test]
    fn malformed_block_ids_are_bad_requests() {
        for text in ["block:", "block:x", "@", "/@3", "block:box/@x"] {
            let err = parse_block(text).unwrap_err();
            assert_eq!(err.code, "bad_request", "{text}");
        }
    }

    #[test]
    fn window_ids_round_trip() {
        let group = [0xab; 16];
        let id = window_id("abc", &group);
        assert_eq!(id, format!("window:abc/{}", "ab".repeat(16)));
        assert_eq!(parse_window(&id), Some(("abc", group)));
        assert_eq!(parse_window("window:abc/zz"), None);
        assert_eq!(parse_window("block:7"), None);
    }

    #[test]
    fn sessions_match_by_id_key_or_name() {
        let session = SessionInfo::new(phux_protocol::ids::SessionId::new(1), "work");
        assert_eq!(session_id(&session), "session:work");
        assert!(names_session(&session, "session:work"));
        assert!(names_session(&session, "work"));
        assert!(!names_session(&session, "session:play"));
    }
}
