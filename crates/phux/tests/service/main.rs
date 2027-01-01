//! Server auto-spawn, service management, and socket recovery integration tests.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/runner.rs"]
mod runner;

mod harness_contracts;
mod server_ensure;
mod service_install_guard;
mod service_reconcile;
mod support;
