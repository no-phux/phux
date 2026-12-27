//! One connection's forwards. A slot is reserved before `FORWARD_OPEN` dials;
//! reads and writes each lease one half, so a direction has at most one
//! command in flight. Ids are process-wide, never reused across connections.
//! [`Forwards::reap`] closes forwards unused within [`UNUSED_REAP`] or idle
//! for [`IDLE_REAP`]. A forward a server listener accepted also counts
//! toward that listener's [`Traffic`].
