//! Protocol 2 beside 1.x: that each turns the other away in words it can
//! read, and that typing and output cost no memory.
//!
//! Also that words for a block mean one thing, whoever says them.
//!
//! What needs a sample of every message is in `phux-wire-fixtures`.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests"
)]

mod greeting;
mod hot;
mod talk;
mod words;
