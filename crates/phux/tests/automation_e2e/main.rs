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

mod acp_e2e;
mod agent_fork_e2e;
mod agent_list_e2e;
mod agent_mcp_e2e;
mod agent_record_e2e;
mod agent_session_e2e;
mod child_pane_e2e;
mod controller_client_e2e;
mod examples_e2e;
mod kind_dispatch_e2e;
mod ls_process_e2e;
mod mcp;
mod own_pane_e2e;
mod own_pane_unknown_e2e;
mod pane_link_e2e;
mod plugin_agent_bench_e2e;
mod resource_e2e;
mod run_wait_e2e;
mod seen_e2e;
mod send_keys_e2e;
mod workspace_archive_e2e;
