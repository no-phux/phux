//! The id of a block as a client writes it: `block:7`, or `block:box/@7` for
//! one of a satellite.

use phux_protocol::ids::{ResourceId, SatelliteHost};

use crate::host::ApiError;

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
}
