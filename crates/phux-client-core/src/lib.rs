//! What every client knows of a session, without I/O.
//!
//! - [`blocks`]: one session of the block model, what this client alone chose
//!   about it, and what both make a screen.
//! - `shown` (feature `native-engine`): a view of one terminal, in the engine
//!   that a client draws from.
//! - [`handshake`], [`other_major`], [`newer_server`]: whether a client and a
//!   server understand each other, and what to say if not.
//! - [`ask`], [`agent_record`], [`agent_stream`], [`agent_transcript`]: what
//!   an agent tells of itself.
//! - [`input_batch`], [`keys`], [`organization`]: small rules that the
//!   commands share.
//!
//! Connections, timers, drawing and the clipboard belong to the programs that
//! use this crate: it depends on no runtime and no toolkit.

#![forbid(unsafe_code)]
#![deny(rustdoc::private_intra_doc_links)]

pub mod agent_record;
pub mod agent_stream;
pub mod agent_transcript;
pub use phux_protocol::approvals;
pub mod ask;
pub mod blocks;
#[cfg(feature = "native-engine")]
pub mod engine;
pub mod handshake;
pub mod input_batch;
pub mod keys;
pub mod newer_server;
pub mod organization;
pub mod other_major;
pub mod rename;
#[cfg(feature = "native-engine")]
pub mod shown;
