//! `phux pair` — mint, rotate, or revoke remote credentials.
//!
//! The token authenticates a device that attaches over `wss://` or QUIC; the
//! server reads the token store at `PHUX_WS_TOKENS`. Minting first asks
//! the running server which remote listeners it has bound (`GET_STATE`'s
//! listener report) and refuses when none would accept the credential, so a
//! token, link, or QR is only printed for a door that is open, and the
//! link names the address that door is bound to. When
//! nothing is bound because `[policy] mode` is unset, a terminal offers to
//! write `paired` and restart the server (`--enable` does that without
//! asking; `--json` does not ask). `ls`, `prune`, `rotate`, and `revoke` only edit the store and
//! need no server.

pub use phux_client_runtime::pairing::{ConnectLink, parse_connect_link};
use usage::Subcommands;

use super::duration::{DAY_MS, DurationArg, Secs};

mod addresses;
mod browser;
mod browser_link;
mod card;
mod certificate;
mod confirm;
mod connector;
mod door;
#[cfg(test)]
mod endpoint_tests;
mod fresh;
mod guest;
mod identity;
mod iroh_door;
mod link;
mod link_name;
#[cfg(test)]
mod link_tests;
mod listener_endpoint;
mod live;
mod manage;
mod mint;
mod opens;
mod paired_mode;
mod present;
mod qr;
mod rebind;
mod relay_link;
mod reviewed;
#[cfg(test)]
mod tests;

pub(crate) use browser_link::how_it_opens;
pub use browser_link::{link_to, says_how_it_opens};
pub(crate) use certificate::pin as browser_pin;
pub use certificate::{State as CertificateState, state as certificate_state};
pub(crate) use confirm::{answer as answer_claim, open as waits_still, spaced_code};
pub(crate) use door::{Door, Lifetime, RelayRoute};
pub(crate) use guest::{MayArg, STARTS_FOR_SECONDS, rows as guest_rows};
pub(crate) use identity::resolve_certificate_paths;
pub use link_name::percent_encode;
pub use listener_endpoint::{Advertised, advertised_quic_endpoint, advertised_wss_url};
use live::{ListenerQueryError, LiveListeners, live_listeners, no_live_server};
pub(crate) use manage::rfc3339 as listed_time;
pub use mint::{PairHost, run, tokens_path};
pub(crate) use opens::{Opens, opens as opens_in_a_browser};
pub use paired_mode::write_paired_mode;
pub(crate) use present::format_rfc3339;
pub use rebind::rebind_server;
pub use reviewed::what_it_runs;

/// `pair --expires`: from 1 second through 30 days.
pub(crate) type Expiry = DurationArg<Secs, 1_000, { 30 * DAY_MS }>;

#[derive(Debug, Subcommands)]
pub enum PairAction {
    /// List stored credentials: id, minted, last seen, status, and expiry
    Ls,
    /// Revoke credentials unused for at least DURATION
    Prune {
        /// How long a credential may sit idle before prune revokes it
        /// (`30d`, `24h`, `90m`, or a bare number of seconds). Idle time is
        /// `last_seen` when recorded, otherwise the mint time.
        #[usage(long = "unused-for", value_name = "DURATION")]
        unused_for: DurationArg<Secs, 1_000>,
    },
    /// Replace a credential's bearer secret with a bounded overlap
    Rotate {
        /// Stable credential ID printed when the credential was minted.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,

        /// How long the previous generation remains valid, at most 24h. A
        /// bare number is seconds. Its existing absolute expiry still wins
        /// when it is sooner; an already-expired credential cannot be
        /// rotated. Live sessions still on the previous generation are
        /// disconnected when the overlap ends.
        #[usage(long, default = "5m", value_name = "DURATION")]
        overlap_seconds: DurationArg<Secs, 0, { DAY_MS }>,
    },
    /// Revoke a credential: new connections are refused and live ones end
    ///
    /// Every generation of it ends, and no restart is needed.
    ///
    /// A `sha256:` id names an enrolled workload client certificate (the id
    /// `phux host add` and `phux workload add-key` print); it is revoked in
    /// the workload registry, exactly as `phux workload revoke` would.
    Revoke {
        /// Stable credential ID printed when the credential was minted, or
        /// an enrolled certificate's `sha256:` credential id, or the `t-` id
        /// of a guest.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,
    },
    /// Approve the `phux pair --confirm` claim whose device shows CODE
    Confirm {
        /// The six-digit code on the device's screen.
        #[usage(value_name = "CODE")]
        code: String,
    },
    /// Refuse the `phux pair --confirm` claim whose device shows CODE
    Reject {
        /// The six-digit code on the device's screen.
        #[usage(value_name = "CODE")]
        code: String,
    },
}

/// The words of the refusal when the server has no remote listener bound.
/// `phux host add` recognizes them to restart a server that disabled its
/// listeners at boot: a contract with that caller.
pub(crate) const NO_BOUND_LISTENER: &str = "has no remote listener bound";
