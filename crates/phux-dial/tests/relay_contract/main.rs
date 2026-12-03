//! Production relay admission, routing, and tunnel lifecycle contracts.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

#[path = "../common/mod.rs"]
mod common;

mod relay_auth;
mod relay_backpressure;
mod relay_lifecycle;
mod relay_routing;
