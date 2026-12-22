//! One session of blocks, followed by several clients of a real model.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

mod cards;
mod follow;
mod host;
mod own;
mod random;
mod speed;
mod survive;
