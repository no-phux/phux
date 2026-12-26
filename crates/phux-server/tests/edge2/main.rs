//! The 2.0 edge without a connection: what a viewer reads, and what it is
//! told afterwards.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

mod asking;
mod facts;
mod follow;
mod host;
mod places;
mod play;
mod present;
mod price;
mod reading;
mod resolving;
mod strangers;
