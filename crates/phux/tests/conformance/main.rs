//! Cross-surface layout and cell projection conformance tests.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

#[path = "../common/runner.rs"]
mod runner;

mod cell_projection_conformance;
mod layout_conformance;
