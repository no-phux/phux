//! TUI layering, pre-handshake output safety, and
//! the status-bar widget contracts. The real-server sidebar scenario keeps
//! its process-environment isolation.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

mod attach_layering;
mod graceful_failure;
mod status_bar;
