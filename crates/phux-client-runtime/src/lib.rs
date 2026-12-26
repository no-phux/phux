//! The client runtime: everything between the sans-IO session kernel and a
//! language binding, implemented once. Each module's header says what it owns;
//! binding crates translate these into their language and hold no state machine
//! of their own.

// Denied, not forbidden: `hardware_key::enclave` alone reloads a Secure
// Enclave key through Security.framework, which has no safe binding for it.
#![deny(unsafe_code)]
#![deny(missing_docs)]
#![deny(rustdoc::private_intra_doc_links)]

pub mod activation;
#[cfg(unix)]
pub mod agent_forward;
pub mod approvals;
pub mod archived_relaunch;
pub mod connection;
pub mod control;
pub mod dial;
#[cfg(feature = "engine")]
pub mod draw;
pub mod engine;
pub mod enroll;
pub mod handshake;
pub mod hardware_key;
pub mod local_forward;
pub mod organize;
pub mod outline;
pub mod pairing;
pub mod perf;
pub mod project_groups;
pub mod project_identity;
#[cfg(feature = "engine")]
mod projection;
#[cfg(feature = "engine")]
pub mod publication;
pub mod reconnect;
pub mod release;
pub mod reverse_forward;
pub mod runtime;
pub mod session;
pub mod session_order;
#[cfg(all(feature = "engine", feature = "line2"))]
pub mod shown;
pub mod target;
#[cfg(test)]
mod test_trace;

pub use runtime::{
    Client, ClientOptions, ConnectOptions, Lane, Listener, PumpError, Runtime, Target, Transport,
};
mod view;
/// The TLS client identity a [`Target`] presents; re-exported so embedders
/// can name it without depending on `phux-dial`.
pub use phux_dial::TlsClientIdentity;
pub use view::ViewId;
