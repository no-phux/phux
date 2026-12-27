//! phux-client integration tests in one binary: connection establishment,
//! poll reuse, QUIC spawn streams, cross-pane search, uploads, and wait wakeups, each
//! driving a production server runtime.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

mod native_controller;
