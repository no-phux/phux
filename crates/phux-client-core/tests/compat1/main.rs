//! A 1.x server shown as one with blocks. The server here is the real one's
//! core: what it accepts and refuses is what 1.x does.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::needless_pass_by_value,
    unreachable_pub,
    reason = "integration tests"
)]

mod asking;
mod client;
mod closing;
mod edits;
mod opening;
mod ops;
mod random;
mod server;
mod shown;
mod words;
