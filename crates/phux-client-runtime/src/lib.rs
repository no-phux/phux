//! How a client reaches a phux server, implemented once for the command line
//! and the phone apps: targets and pins, dialing, pairing and enrollment,
//! one-shot sessions, forwarding, and checked releases. Each module's header
//! says what it owns.

// Denied, not forbidden: `hardware_key::enclave` alone reloads a Secure
// Enclave key through Security.framework, which has no safe binding for it.
#![deny(unsafe_code)]
#![deny(missing_docs)]
#![deny(rustdoc::private_intra_doc_links)]

#[cfg(unix)]
pub mod agent_forward;
pub mod approvals;
pub mod connection;
pub mod dial;
pub mod enroll;
pub mod forward;
pub mod handshake;
pub mod hardware_key;
pub mod ids;
pub mod local_forward;
pub mod pairing;
pub mod project_identity;
pub mod reconnect;
pub mod release;
pub mod session;
pub mod target;
#[cfg(test)]
mod test_trace;

pub use connection::{Target, Transport};
/// The TLS client identity a [`Target`] presents; re-exported so embedders
/// can name it without depending on `phux-dial`.
pub use phux_dial::TlsClientIdentity;
