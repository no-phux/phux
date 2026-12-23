//! The 2.0 model: records, the rules they keep, and a tab's layout.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

mod boundary;
mod edits;
mod geometry;
mod model;
mod names;
mod ops;
mod random;
mod records;
mod requests;
mod rules;
mod stored;
mod support;
