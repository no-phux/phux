//! `phux take` / `phux give` / `phux signal` — the supervisory verbs
//! (ADR-0033, "take the wheel + kill").
//!
//! `take` / `give` resolve a selector client-side to one pane (the same
//! front door `send-keys` / `run` use) and issue a single control command
//! built by [`phux_client::signal`]. `signal` calls
//! [`phux_client::signal::deliver`], the same path MCP `phux_signal` uses.

/// Version of the `take`, `give`, and `signal` `--json` documents.
pub(crate) const SUPERVISE_SCHEMA_VERSION: u8 = 1;
