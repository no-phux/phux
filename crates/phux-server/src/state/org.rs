//! What a new record needs: keys and the time.

use phux_core::{FreshKeys, Stamp};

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
    Stamp(phux_resource::now_unix_ms())
}
