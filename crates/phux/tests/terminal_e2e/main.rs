//! Lane-selected terminal geometry, fleet sidebar, and plugin surface
//! acceptance tests.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/listeners.rs"]
mod listeners;
#[path = "../common/paired.rs"]
mod paired;
#[path = "../common/runner.rs"]
mod runner;

mod ask_e2e;
mod attach_roles_e2e;
mod clipboard_e2e;
mod cursor_color_e2e;
#[cfg(feature = "decision-inbox")]
mod decision;
mod ending_signals_e2e;
mod engine_failure_e2e;
mod far_host_e2e;
mod far_links_e2e;
mod far_ssh_e2e;
mod fleet_sidebar_e2e;
mod ghostty_theme_e2e;
mod native_e2e;
mod notice_expiry_e2e;
mod open_url_e2e;
mod plugin_surfaces_e2e;
mod popup_e2e;
mod quic_restore_e2e;
mod recorded_e2e;
mod resize_e2e;
mod spatial_e2e;
mod update_notice_e2e;
