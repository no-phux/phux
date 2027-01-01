//! Server-side connections: accept, authenticate, dispatch, and publish replies.
//!
//! This is the daemon's handling of connected peers. Client dialing, reconnect
//! policy, and UI orchestration belong to `phux-client-runtime`.
//! Each private module owns its implementation and imports its dependencies;
//! only the server operations below are shared with the rest of the runtime.

pub mod socket;
