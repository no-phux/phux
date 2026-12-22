//! The creator contract's own rules: what a declaration may say, what an
//! answer must fit, and how every message is written.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

mod asks;
mod declarations;
mod messages;
mod ports;
