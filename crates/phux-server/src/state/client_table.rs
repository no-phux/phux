//! The per-client table: every map keyed on a connected client, plus the
//! [`ClientId`] allocator.
//!
//! Two lifetimes, cleared by different edges:
//!
//! * **Attachment-scoped**: [`Self::attached`], the subscription maps, and
//!   session-create result keys, cleared by `ServerState::detach` (a
//!   mid-connection `DETACH` or transport close).
//! * **Connection-scoped**: layers, peer identity, grants, names, viewers,
//!   cancellation and revocation signals, cleared only by
//!   `ServerState::forget_connection` (a second HELLO is a protocol error,
//!   so nothing can restore them).
//!
//! This type owns the bookkeeping, not the policy; logic spanning other
//! tables stays on `ServerState`. Everything is `pub(super)` and sync.
