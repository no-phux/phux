//! Frontend-neutral client session and pane-interior substrate.
//!
//! This crate owns synchronous terminal-session state and the reusable client
//! policies that must compile unchanged for native and wasm frontends:
//!
//! - [`engine`] and [`session`] — the generic terminal adapter and synchronous
//!   session kernel.
//! - `grid` (feature `native-engine`) — the one plain-old-data cell layout
//!   and the projector that flattens a libghostty viewport into it;
//!   every binding lends or copies this buffer.
//! - [`handshake`] — `HELLO_OK` acceptance shared by every frontend.
//! - [`rename`] — the session-rename decision, write, and `GET_STATE`
//!   barrier shared by every frontend.
//! - [`layout`] — the pane-geometry layout tree, split math, and the CBOR
//!   metadata envelope that persists it server-side.
//! - [`motion`] — vi cursor motions within a row, for keyboard copy mode.
//! - [`multi_pane`] — layout tree → per-pane rectangles + the divider
//!   cells between them (pure compute; the chrome layer rasterizes the
//!   `DividerCell`s to VT).
//! - [`predict`] — Mosh-class predictive local echo over the pane mirror.
//! - [`input_replay`] — acknowledged input ordering and reconnect policy.
//! - [`org_ops`] — the organization operation retry journal and the
//!   kill-session planner.
//! - [`agent_record`] — the one `phux.agent/v1` record reader.
//! - [`ask`] — the ADR-0035 ask-sentinel reader every answer path guards
//!   with.
//! - [`blocks`] — one session of the 2.0 block model, what this client alone
//!   chose about it, and what both make a screen.
//! - [`pane_label`] — what a list calls a pane, shared by every client.
//! - `shown` (features `native-engine` and `line2`) — a view of one block over
//!   protocol 2, in the engine that a client draws from.
//! - [`sized_by`] — the one `phux.sized-by/v1` record reader.
//! - [`document_view`] — what a document publication draws as, by its
//!   content type.
//!
//! # Frontend boundary
//!
//! Transport, async execution, timers, rendering, clipboard delivery, and
//! frontend event parsing stay in host crates. This crate carries no
//! `ratatui`, `crossterm`, `tokio`, `web-sys`, or DOM dependency. The kernel
//! exposes borrowed adapter-owned replicas and declarative effects; hosts
//! execute those effects without re-entering an update.

#![forbid(unsafe_code)]
#![deny(rustdoc::private_intra_doc_links)]

pub mod agent_record;
pub use phux_protocol::approvals;
pub mod ask;
pub mod blocks;
pub mod document_input;
pub mod document_view;
pub mod engine;
#[cfg(all(feature = "native-engine", not(target_arch = "wasm32")))]
pub mod grid;
pub mod handshake;
pub mod history;
pub mod input_replay;
pub mod keys;
pub mod layout;
pub mod motion;
pub mod multi_pane;
pub mod newer_server;
pub mod note;
pub mod org_ops;
pub mod organization;
pub mod organize;
pub mod other_major;
pub mod pane_label;
pub mod perf;
pub mod predict;
pub mod recap;
pub mod rename;
pub mod session;
#[cfg(all(
    feature = "native-engine",
    feature = "line2",
    not(target_arch = "wasm32")
))]
pub mod shown;
pub mod sized_by;
