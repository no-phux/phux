//! Workspace inspection, worktree serialization, and command output contracts.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

#[path = "../common/runner.rs"]
mod runner;

#[path = "../common/ambient.rs"]
mod common;

mod output_hygiene;
mod workspace_inspect;
mod worktree_json;
