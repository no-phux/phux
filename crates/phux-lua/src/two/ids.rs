//! The ids that scripts get, as [`super`] lists them, and their parsers.

use phux_core::SessionKey;
use phux_core::block::{Alias, TabKey};

use crate::host::ApiError;

pub(super) fn session(session: SessionKey) -> String {
    format!("session:{session}")
}

pub(super) fn window(session: SessionKey, tab: TabKey) -> String {
    format!("window:{session}/{tab}")
}

pub(super) fn layer(session: SessionKey, tab: TabKey) -> String {
    format!("layer:{session}/{tab}")
}

pub(super) fn split(session: SessionKey, tab: TabKey, path: &str) -> String {
    format!("split:{session}/{tab}/p{path}")
}

pub(super) fn block(block: Alias) -> String {
    format!("block:{}", block.0)
}

/// The session and the tab that a window's id names.
pub(super) fn parse_window(id: &str) -> Option<(SessionKey, TabKey)> {
    let (session, tab) = id.strip_prefix("window:")?.split_once('/')?;
    Some((session.parse().ok()?, tab.parse().ok()?))
}

/// `block:7`, `@7` or `7`.
pub(super) fn parse_block(id: &str) -> Result<Alias, ApiError> {
    let bare = id.strip_prefix("block:").unwrap_or(id);
    let number = bare.strip_prefix('@').unwrap_or(bare).parse();
    number
        .map(Alias)
        .map_err(|_| ApiError::bad_request(format!("invalid block id {id:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_read_as_it_was_written() {
        for id in ["block:7", "@7", "7"] {
            assert_eq!(parse_block(id), Ok(Alias(7)), "{id}");
        }
        for id in ["block:", "block:x", "@", "block:box/@3"] {
            assert_eq!(parse_block(id).unwrap_err().code, "bad_request", "{id}");
        }
        let (session, tab) = (
            SessionKey::from_bytes([1; 16]),
            TabKey::from_bytes([0xab; 16]),
        );
        assert_eq!(parse_window(&window(session, tab)), Some((session, tab)));
        assert_eq!(parse_window("window:x/y"), None);
        assert_eq!(parse_window("block:7"), None);
    }
}
