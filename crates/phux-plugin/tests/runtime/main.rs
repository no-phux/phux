//! Configured plugin actions and launch-template execution contracts.

#![allow(clippy::expect_used, reason = "integration tests")]

mod action_runtime;
mod catalog_runtime;
#[cfg(unix)]
mod continuation_runtime;
#[cfg(unix)]
mod courier_runtime;
#[cfg(unix)]
mod exit_runtime;
mod launch_runtime;
#[cfg(unix)]
mod legacy_edges;
#[cfg(unix)]
mod legacy_runtime;
#[cfg(unix)]
mod session_bounds;
#[cfg(unix)]
mod session_cleanup;
#[cfg(unix)]
mod session_runtime;
mod wire_runtime;
