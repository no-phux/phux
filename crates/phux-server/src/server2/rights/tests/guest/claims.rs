//! Keyboard and size claims sent by a guest.

use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{self as ask, FromClient, Hold};

/// Take the keyboard, for an hour at most.
pub(in crate::server2) fn lease_an_hour(block: wire::BlockRef, request_id: u32) -> FromClient {
    match lease(block, request_id) {
        FromClient::LeaseClaim(claim) => ask::LeaseClaim {
            for_ms: Some(3_600_000),
            ..claim
        }
        .into(),
        other => other,
    }
}

pub(in crate::server2) fn lease(block: wire::BlockRef, request_id: u32) -> FromClient {
    let lease = ask::LeaseClaim {
        request_id,
        caller: None,
        block,
        claim: Hold::Take,
        for_ms: None,
        asked_by: None,
    };
    lease.into()
}

pub(in crate::server2) fn size(block: wire::BlockRef, request_id: u32) -> FromClient {
    let size = ask::SizeClaim {
        request_id,
        caller: None,
        block,
        claim: Hold::Take,
        asked_by: None,
    };
    size.into()
}
