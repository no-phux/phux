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
mod known_faults;
mod layout;
mod layout_steps;
mod oracle;
mod parent_walks;
mod parents;
mod registry;
mod support;
