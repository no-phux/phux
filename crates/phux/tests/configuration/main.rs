//! Configuration layers, distribution defaults, and CLI compatibility tests.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "integration tests")]

#[path = "../common/runner.rs"]
mod runner;

#[path = "../common/ambient.rs"]
mod common;

mod config_agents;
mod config_check_semantics;
mod config_distro;
mod config_import_tmux;
mod config_init_distro;
mod config_plugin_actions;
mod config_set;
mod config_show_layers;
