//! Organization rules, registry handles, and layout trees, including
//! randomized command sequences.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

mod commands;
mod create_placement;
mod invariants;
mod layout;
mod parents;
mod registry;
mod support;
