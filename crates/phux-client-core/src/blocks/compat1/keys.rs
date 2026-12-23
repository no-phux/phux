//! 1.x ids as those of a block, a tab and a session.

use phux_core::block::{BlockKey, TabKey};
use phux_core::{InstanceId, OperationId, Revision, SessionKey};
use phux_protocol::ids as wire;
use sha2::{Digest as _, Sha256};

/// Sixteen bytes worked out from others, the same every time.
///
/// `legacy1` in the server works out the same ones, and so does the
/// conversion to 2.0. So what a client keeps by tab still fits after it.
pub(super) fn derived(what: &str, from: &[&[u8]]) -> [u8; 16] {
    let mut hash = Sha256::new();
    hash.update(b"phux 1.x ");
    hash.update(what.as_bytes());
    for part in from {
        hash.update([0]);
        hash.update(part);
    }
    let digest = hash.finalize();
    std::array::from_fn(|at| digest[at])
}

/// Worked out from both ids: 1.x lets the groups of two sessions share one.
pub(super) fn tab_key(session: SessionKey, group: [u8; 16]) -> TabKey {
    TabKey::from_bytes(derived("tab", &[session.as_bytes(), &group]))
}

pub(super) const fn block_key(key: wire::ResourceKey) -> BlockKey {
    BlockKey::from_bytes(*key.as_bytes())
}

pub(super) const fn resource_key(key: BlockKey) -> Option<wire::ResourceKey> {
    wire::ResourceKey::new(*key.as_bytes())
}

pub(super) const fn session_key(key: wire::SessionKey) -> SessionKey {
    SessionKey::from_bytes(*key.as_bytes())
}

pub(super) const fn wire_session(key: SessionKey) -> Option<wire::SessionKey> {
    wire::SessionKey::new(*key.as_bytes())
}

pub(super) const fn revision(old: wire::Revision) -> Revision {
    Revision(old.get())
}

pub(super) const fn wire_revision(new: Revision) -> wire::Revision {
    wire::Revision::new(new.get())
}

pub(super) const fn instance(old: wire::ServerInstance) -> InstanceId {
    InstanceId::from_bytes(*old.as_bytes())
}

pub(super) const fn wire_operation(operation: OperationId) -> Option<wire::OperationId> {
    wire::OperationId::new(*operation.as_bytes())
}
