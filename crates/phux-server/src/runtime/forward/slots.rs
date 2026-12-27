//! One connection's forwards. A slot is reserved before `FORWARD_OPEN` dials;
//! reads and writes each lease one half, so a direction has at most one
//! command in flight. Ids are process-wide, never reused across connections.
//! [`Forwards::reap`] closes forwards unused within [`UNUSED_REAP`] or idle
//! for [`IDLE_REAP`]. A forward a server listener accepted also counts
//! toward that listener's [`Traffic`].

use std::sync::atomic::{AtomicU32, AtomicU64};

/// What one server listener's accepted connections carry, shared by the
/// listener's registration and each of its forwards' slots.
#[derive(Debug, Default)]
pub(crate) struct Traffic {
    active: AtomicU32,
    /// Bytes read from accepted connections.
    to_target: AtomicU64,
    /// Bytes written to accepted connections.
    from_target: AtomicU64,
}
