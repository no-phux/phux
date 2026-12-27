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
mod clipboard_e2e;
mod ghostty_theme_e2e;
mod notice_expiry_e2e;
mod popup_e2e;
mod recorded_e2e;
mod resize_e2e;
