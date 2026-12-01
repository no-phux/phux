//! phux headless client library.
//!
//! The control-plane half of a phux client: connect over UDS, QUIC, or
//! WebSocket through the client runtime's one transport (ADR-0171), and
//! drive the wire verbs behind every `phux` agent verb and the `phux-mcp`
//! adapter (`docs/architecture.md#crates`). It owns
//! no PTY and no screen and links no `ratatui`; the interactive attach is
//! `phux-tui`, which depends on this crate (ADR-0100). The pane-interior
//! substrate is `phux-client-core`, re-exported as [`layout`],
//! [`multi_pane`], and [`predict`].
//!
//! The `testkit` feature exposes the scripted server the workspace's
//! client-side tests speak to.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(rustdoc::private_intra_doc_links)]

// The agent projection behind `phux agent list|show|explain` and the MCP
// agent reads: the detector replay and the level-read documents.
pub mod agent;
pub mod agent_meta;
// `phux.agent/v1` wire round trips (ADR-0040); the record type is `agent_meta`.
pub mod agent_record;
pub mod note;
// The AgentSession resource (ADR-0103).
pub mod agent_session;
// Provider-native session provenance (`phux.agent-session/v1`), distinct
// from both `agent_record` and the `agent_session` resource.
pub mod agent_session_record;
// Acknowledged, idempotent input delivery to an agent (ADR-0053, ADR-0076).
pub mod agent_prompt;
// Edge-triggered lifecycle wait over `phux.agent/v1` (ADR-0076 point 5).
pub mod agent_wait;
// Applications as resources: the helper pane's argv and its documents.
pub mod app;
pub mod approvals;
pub mod ask;
pub mod attach;
pub mod checklist;
pub mod checkout;
pub mod share;
// Conditional kills bound to the server's instance token (ADR-0109).
pub mod conditional_kill;
// The `--json` error contract every surface reports failures on.
pub mod contract;
pub mod conversation;
pub mod credentials;
pub mod deadline;
// Delegated agent credentials (ADR-0163).
pub mod delegation;
// `DETACH_CLIENTS` (`phux detach`).
pub mod detach;
pub mod explain;
pub mod glance;
pub mod hub_mail;
pub mod share_link;
// `Global` L3 metadata reads and confirmed writes (`phux agent usage --publish`).
pub mod global_metadata;
// `SHUTDOWN` / `KILL_RESOURCES` / `KILL_RESOURCE` (`phux kill`).
pub mod kill;
pub mod layout_ops;
/// Dedicated SDK-owned agent controller and publication transport.
pub mod native_agent;
// Organization commands behind `ORGANIZATION` (`rm`, `relaunch`, `restore`,
// `mv`, bulk move, undo, Intake resolve).
pub mod mirror;
pub mod org;
pub mod organize;
pub mod pane_move;
pub mod perf;
pub mod ports;
pub mod privacy;
pub mod recovery;
// Complete-intention terminal creation and connected-server API discovery.
pub mod terminal;
pub mod tree;
// Project identity (ADR-0168): discovery, the stored document, grouping;
// and which links a forward must carry before they open here.
pub use phux_client_runtime::{
    agent_forward, local_forward, project_groups, project_identity, session_order,
};
// Kind dispatch for the snapshot, wait and send-keys verbs.
pub mod read;
pub mod record;
pub mod resize;
pub mod resource;
pub mod run;
pub mod selector;
pub mod send_keys;
// Session-identity writes over L3 (`phux rename`).
pub mod session;
// The `phux ls --json` document, shared by the CLI and MCP.
pub mod session_list;
// `ACQUIRE_INPUT` / `RELEASE_INPUT` / `SIGNAL_TERMINAL` (ADR-0033).
pub mod signal;
pub mod snapshot;
// `insert-pane` / `move-pane` / `swap-pane`, shared by the CLI and MCP.
pub mod spatial;
// `SPAWN_RESOURCE` and the placement rollback behind `phux spawn`.
pub mod spawn;
pub mod state;
// `phux.tags/v1` read/write (ADR-0027).
pub mod tags;
// Project tag and satellite spawn for `phux workspace` save and restore.
pub mod workspace_place;
// `UPGRADE` (`phux upgrade`, ADR-0032).
pub mod upgrade;
// Headless uploads through the managed runtime, shared by native consumers.
pub mod upload;
// Headless downloads over one connection, the inverse of `upload`.
pub mod download;
// `phux cp`: stream `GET_FILE` into `PUT_FILE` between two hosts.
pub mod copy;
// The scripted server every client-side test speaks to.
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
pub mod vcs;
pub mod wait;
pub mod watch;
// `phux whoami` (ADR-0106): the connection's identity, as the server sees it.
pub mod whoami;

pub use phux_client_core::{layout, multi_pane, org_ops, predict, rename};
// The `phux.transcript/v1` entry inside `provider_raw` records (ADR-0156).
pub use phux_client_core::session::agent_transcript;
