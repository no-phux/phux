//! phux-client integration tests in one binary: connection establishment,
//! command isolation, poll reuse, QUIC spawn streams, cross-pane search, uploads, and wait wakeups, each
//! driving a production server runtime.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

mod support;

mod command_isolation;
mod connection;
mod native_controller;
mod polling_reuse;
mod quic_spawn_stream;
mod search;
mod upload;
mod wait_wake;
