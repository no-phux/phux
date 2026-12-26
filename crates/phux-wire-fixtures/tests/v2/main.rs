//! Protocol 2: its schema, what survives a relay, what damage does, and that
//! its records are the ones core stores.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

mod contract;
mod coverage;
mod damage;
mod drift;
mod formats;
mod future;
mod fuzz;
mod memory;
mod probe;
mod published;
mod schema;
mod support;
mod sweep;
