//! Lane-selected agent automation and workspace archive acceptance tests.
//! nextest preserves per-test process isolation across these suite modules.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/runner.rs"]
mod runner;

mod examples_e2e;
mod own_pane_e2e;
mod own_pane_unknown_e2e;
mod plugin_agent_bench_e2e;
mod resource_e2e;
mod run_wait_e2e;
mod send_keys_e2e;
mod workspace_archive_e2e;
