//! The checks against every creator the kit has, and what the host must do
//! that no creator can be asked about.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

mod boundary;
mod conformance;
mod guide;
mod limits;
mod lines;
mod outside;
mod planted;
mod process;
mod puppet;
mod returning;
mod slow;
mod starting;
mod support;
mod trust;
mod typing;
