//! `phux mcp` as a program: its catalog, its tools on real servers, and its
//! older name.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

#[path = "../common/runner.rs"]
mod runner;

mod coord;
mod discovery;
mod live;
mod older_name;
mod parity;
