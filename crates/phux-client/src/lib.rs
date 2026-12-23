//! phux headless client library.
//!
//! The control-plane half of a phux client: connect over UDS, QUIC, or
//! WebSocket through the client runtime's one transport (ADR-0171), and
//! drive the wire verbs behind every `phux` agent verb and the `phux-mcp`
//! adapter (`docs/architecture.md#crates`). It owns
//! no PTY and no screen and links no `ratatui`; the interactive attach is
//! `phux-tui`, which depends on this crate (ADR-0100). The pane-interior
//! substrate is `phux-client-core`, re-exported as [`layout`].
//!
//! The `testkit` feature exposes the scripted server the workspace's
//! client-side tests speak to.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(rustdoc::private_intra_doc_links)]

// The agent projection behind `phux agent list|show|explain` and the MCP
pub mod agent;
pub mod agent_meta;
pub mod agent_prompt;
pub mod agent_record;
pub mod agent_session;
pub mod agent_session_record;
pub mod agent_wait;
pub mod app;
pub mod approvals;
pub mod archive;
pub mod ask;
pub mod attach;
#[cfg(feature = "line2")]
pub mod blocks;
pub mod checklist;
pub mod checkout;
pub mod conditional_kill;
pub mod contract;
pub mod conversation;
pub mod credentials;
pub mod deadline;
pub mod delegation;
pub mod detach;
pub mod diagnostics;
pub mod explain;
pub mod glance;
pub mod global_metadata;
pub mod hub_mail;
pub mod kill;
pub mod launch;
pub mod layout_ops;
pub mod mirror;
/// Dedicated SDK-owned agent controller and publication transport.
pub mod native_agent;
pub mod note;
pub mod org;
pub mod organize;
pub mod own_pane;
pub mod pane_move;
pub mod pane_requests;
pub mod perf;
pub mod ports;
pub mod privacy;
pub mod process;
pub mod project;
pub mod recovery;
pub mod share;
pub mod share_link;
pub mod terminal;
pub mod tree;
pub use phux_client_runtime::{
    agent_forward, local_forward, project_groups, project_identity, session_order,
};
pub mod copy;
pub mod download;
pub mod read;
pub mod record;
pub mod resize;
pub mod resource;
pub mod run;
pub mod search;
pub mod selector;
pub mod send_keys;
pub mod session;
pub mod session_list;
pub mod signal;
pub mod snapshot;
pub mod spatial;
pub mod spawn;
pub mod state;
pub mod tags;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
pub mod upgrade;
pub mod upload;
pub mod vcs;
pub mod wait;
pub mod watch;
pub mod whoami;
pub mod workspace_place;

pub use phux_client_core::session::agent_transcript;
pub use phux_client_core::{layout, other_major, rename};
