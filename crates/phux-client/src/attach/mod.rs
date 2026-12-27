//! The headless half of attaching.
//!
//! Reaching a phux server and speaking the wire, with nothing that needs a
//! screen. The transport itself is the client runtime's
//! (`phux_client_runtime::session`, ADR-0171); [`connection::Connection`]
//! is the facade every caller holds. The terminal UI is a program of its
//! own, `blood/client`.

pub mod connection;
pub mod input;
pub mod input_replay;
pub mod outcome;
mod reply_deadline;

pub use connection::{CertTrust, Dial, NoServer, QuicDial, WsDial};
pub use input_replay::{InputReplayJournal, mint_input_operation_id};
pub use outcome::{AttachError, is_incompatible_protocol};
