//! The Terminal engine driven directly, with no server: actors over their
//! channels and input encoding.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests"
)]

mod actor;
mod common;
mod key_encode_snapshot;
mod statesync_convergence;
