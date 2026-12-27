//! phux-client-runtime integration tests in one binary: the control plane
//! and organization lanes driven sans-IO, and the runtime against a real
//! server over a Unix socket. `perf_counters` reads process-wide counters, so
//! it keeps its own binary.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

#[path = "../support/device.rs"]
mod device;
#[path = "../support/embedded.rs"]
mod embedded;

mod browsing_attach_live;
mod control_plane;
mod e2e_uds;
mod forward_live;
mod forward_registry_live;
mod forward_support;
#[cfg(unix)]
mod forward_unix_live;
mod local_forward_live;
mod local_forward_registry_live;
mod organization;
mod organization_bulk;
mod reverse_forward_live;
