//! One session of blocks, followed by several clients of a real model.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::needless_pass_by_value,
    unreachable_pub,
    reason = "integration tests"
)]

mod asking;
mod cards;
mod client;
mod follow;
mod guests;
mod host;
mod hosts;
mod left;
mod news;
mod own;
mod random;
mod speed;
mod survive;
mod tiles;
