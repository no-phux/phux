//! Plugin installation, launch, lifecycle, and update integration tests.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

#[path = "../common/runner.rs"]
mod runner;

#[path = "../common/ambient.rs"]
mod common;

mod lua_scripts;
mod package_alias;
mod package_health;
mod package_health_io;
mod package_review;
mod package_state;
mod package_store;
mod plugin_demo_package;
mod plugin_guard;
mod plugin_install;
mod plugin_launch;
mod plugin_lifecycle;
mod plugin_ref;
mod plugin_remove;
mod plugin_startup;
mod support;
mod update_e2e;

mod builtin_plugins;
