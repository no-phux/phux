//! The organization write path (ADR-0162): [`ServerState::commit`] is the
//! only way a session, resource, or arrangement record changes.
//!
//! Order, all under the state lock: `phux_core::apply` validates the
//! command against the in-memory [`Org`]; the transition, its receipt, and
//! the journal position commit to the [`OrgStore`] in one transaction; only
//! then does the [`phux_core::Registry`] mirror it. A failed store write
//! refuses the command and leaves memory exactly as it was.
//!
//! Executor reports (`ActivationStarted`, `ActivationEnded`,
//! `ActivationLost`) commit as [`Actor::system`]; core refuses them from
//! anyone else.

use phux_core::{FreshKeys, Stamp};

mod activation;
mod create;
mod first_free;
mod journal;

/// [`FreshKeys`] from the OS CSPRNG.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct OsKeys;

impl FreshKeys for OsKeys {
    #[allow(
        clippy::expect_used,
        reason = "a server cannot mint record keys without its OS CSPRNG"
    )]
    fn fresh(&mut self) -> [u8; 16] {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).expect("OS CSPRNG unavailable for a record key");
        bytes
    }
}

/// Wall-clock now as a [`Stamp`]; `0` for a clock before the epoch.
#[must_use]
pub fn now_stamp() -> Stamp {
    Stamp(super::now_unix_ms())
}

pub(super) mod launch;
pub(crate) mod operation;

#[cfg(test)]
mod creation_bounds;
mod lifecycle;

#[cfg(test)]
mod tests;
