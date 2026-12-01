//! The client runtime: everything between the sans-IO session kernel and a
//! language binding, implemented once (ADR-0133).
//!
//! - [`agent_forward`]: serve the local ssh-agent to a server's panes.
//! - [`local_forward`]: listen here and carry connections to a port on the
//!   server's machine (`phux forward -L`, loopback links from remote panes).
//! - [`approvals`]: the server-held approval record and decision
//!   (ADR-0128), shared by the one-shot verbs and the control plane.
//! - [`target`]: resolve `[USER@]HOST[:PORT]` against the `[[remote]]`
//!   registry (ADR-0093 rung 1).
//! - [`pairing`]: parse the canonical connect link without dialing or learning trust.
//! - [`dial`]: dial a resolved entry under the CLI's trust rules.
//! - [`reconnect`]: backoff ladders and fatal-refusal rules.
//! - [`control`]: the sans-IO control plane over `SessionKernel`.
//! - [`engine`]: the owner thread hosting the kernel and every replica.
//! - [`perf`]: owner-thread apply and publication telemetry.
//! - `publication` (feature `engine`): the published-resource table:
//!   double-buffered grids and whole documents.
//! - `draw` (feature `engine`): how a published frame paints, for any UI
//!   toolkit: colour, face, cursor and block rules, and a draw list.
//! - [`handshake`]: `HELLO` and `HELLO_OK` acceptance, shared by every lane.
//! - [`connection`]: the async driver (dial, framing, keepalive, reconnect).
//! - [`project_identity`]: a checkout's repository identity, from git files.
//! - [`project_groups`]: session rows grouped by that identity.
//! - [`release`]: channels, release asset names, and the channel manifest
//!   every updater reads (ADR-0176).
//! - [`organize`]: the organize judge, its Jev transport, and the undo
//!   journal (ADR-0174).
//! - [`session`]: one-shot sessions: a verb's negotiated connection, with
//!   correlated requests and QUIC per-Terminal streams (ADR-0171).
//! - [`runtime`]: [`runtime::Runtime::connect`] and the thread-safe
//!   [`runtime::Client`] a binding drives.
//!
//! Binding crates translate these into their language and hold no state
//! machine of their own.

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
pub mod publication;
pub mod reconnect;
pub mod release;
pub mod reverse_forward;
pub mod runtime;
pub mod session;
pub mod session_order;
pub mod target;

pub use runtime::{
    Client, ClientOptions, ConnectOptions, ControlGuard, Lane, Listener, PumpError, Runtime,
    Target, Transport,
};
mod view;
/// The TLS client identity a [`Target`] presents; re-exported so embedders
/// can name it without depending on `phux-dial`.
pub use phux_dial::TlsClientIdentity;
pub use view::ViewId;
