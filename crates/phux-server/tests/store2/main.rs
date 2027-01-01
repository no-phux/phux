//! The 2.0 store, `org_store::v2`.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    unreachable_pub,
    reason = "integration tests"
)]

mod attacks;
mod blood;
mod cost;
mod crash;
mod creators;
mod damage;
mod data;
mod fuzz;
// The host that core's own tests hold to its rules.
#[path = "../../../phux-core/tests/block/ops/host.rs"]
#[allow(dead_code, reason = "core's tests use the rest")]
mod host;
mod kept;
mod kills;
mod lost;
mod newer;
mod numbers;
mod private;
mod refusals;
mod repeated;
mod restore;
mod server;
mod support;
