//! Lane-selected failure, idle-exit, upgrade, relay, and remote acceptance tests.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/crossing.rs"]
mod crossing;
#[path = "../common/listeners.rs"]
mod listeners;
#[path = "../automation_e2e/mcp.rs"]
mod mcp;
#[path = "../common/paired.rs"]
mod paired;
#[path = "../common/runner.rs"]
mod runner;

mod added_computer_e2e;
mod agent_stats_e2e;
mod busy_upgrade_e2e;
mod chat_e2e;
mod checklist_e2e;
mod document_upgrade_e2e;
mod empty_session_e2e;
mod failure_ux_e2e;
mod forward_e2e;
mod held_close_upgrade_e2e;
mod hermetic;
mod host_add_e2e;
mod idle_exit_e2e;
mod layout_edits_e2e;
mod pair_enable_e2e;
mod pane_scope_e2e;
mod plugin_startup_e2e;
#[cfg(feature = "line2")]
mod preview_upgrade_e2e;
mod producer_kit_e2e;
mod program_resume_e2e;
mod project_link_e2e;
mod relay_route_e2e;
mod remote_session_verbs_e2e;
mod remote_target_e2e;
mod retain_on_exit_e2e;
mod reverse_enrollment_e2e;
mod scrollback_e2e;
mod server_log_level_e2e;
mod shared_home_e2e;
mod slot_tabs_e2e;
#[cfg(feature = "line2")]
mod ssh_bootstrap_e2e;
mod upgrade_crossing_e2e;
mod upgrade_e2e;
mod upgrade_fd_e2e;
mod upgrade_preflight_e2e;
mod usage_e2e;
mod whoami_e2e;
mod workload_e2e;
