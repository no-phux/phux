//! Configured plugin actions and launch-template execution contracts.

#![allow(clippy::expect_used, reason = "integration tests")]

mod action_runtime;
mod catalog_runtime;
mod launch_runtime;
#[cfg(unix)]
mod legacy_edges;
#[cfg(unix)]
mod legacy_runtime;
mod support;
