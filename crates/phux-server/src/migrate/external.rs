//! The id an agent conversation has in 2.0.

use phux_core::block::ExternalId;
use sha2::{Digest as _, Sha256};

/// What names a conversation of `provider` that calls itself `native_id`.
///
/// The agent creator must work out the ids of live conversations with this
/// too: then the first thing an agent says after the change finds the block
/// it had, and makes no second one.
#[must_use]
pub fn conversation_id(provider: &str, native_id: &str) -> ExternalId {
    let plain = format!("{provider}:{native_id}");
    ExternalId::new(plain.as_str()).unwrap_or_else(|_| {
        // 1.x allowed longer ones.
        let hash = hex::encode(Sha256::digest(plain));
        ExternalId::new(format!("sha256:{hash}"))
            .unwrap_or_else(|_| unreachable!("71 bytes are an id"))
    })
}
