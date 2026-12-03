//! `phux mission`: JSON goldens and the schema, `mission start`, and the
//! keeper's projection of agent state into task state.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]
#![cfg(unix)]

#[path = "../common/runner.rs"]
mod runner;

#[path = "../common/mod.rs"]
mod common;

mod golden;
mod json;
mod project;
mod start;
mod support;
