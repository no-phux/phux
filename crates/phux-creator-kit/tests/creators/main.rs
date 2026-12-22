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
mod outside;
mod planted;
mod process;
mod support;
mod trust;
mod typing;
