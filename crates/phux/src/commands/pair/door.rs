//! What a mint's link reaches the server through, and how long it lives.

/// What a mint's link reaches the server through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Door {
    /// A bound listener; with `enroll`, the link also carries a single-use
    /// enrollment ticket.
    Listener {
        /// `--enroll`.
        enroll: bool,
    },
    /// A relay route (`--relay-route`, ADR-0149); with `enroll`, as for a
    /// listener, enrolled end to end through the relay.
    Relay {
        /// The route.
        route: RelayRoute,
        /// `--enroll`.
        enroll: bool,
    },
    /// The server's iroh endpoint (`--iroh`), dialed by its public key.
    Iroh {
        /// `--enroll`.
        enroll: bool,
    },
}

/// `phux pair --relay-route ROUTE [--relay HOST:PORT]`: which relay route a
/// credential is minted for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RelayRoute {
    /// The route the relay enrolled this server's connector under.
    pub(crate) route: String,
    /// The `[[connector]]` entry's `relay`, when several are configured.
    pub(crate) relay: Option<String>,
}

/// A single-use link's window, the enrollment ticket's (#2398).
pub(super) const LINK_SECONDS: i64 = phux_server::workload::tickets::DEFAULT_TICKET_SECONDS;

/// `--reusable` and `--no-enroll`: what a mint leaves out of its link.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Lifetime {
    /// Mint the bearer valid until revoked (or `--expires`).
    pub(crate) reusable: bool,
    /// Leave the phone enrollment ticket out.
    pub(crate) no_enroll: bool,
    /// `--confirm`: hold the claim until the person approves its code.
    pub(crate) confirm: bool,
}

impl Lifetime {
    /// A printed link, or any mint meant for a phone, is single use (#2398);
    /// `--expires`, `--reusable`, and a plain `--json` mint (`phux host add`)
    /// keep a bearer any holder may use.
    pub(super) fn first_use_by(
        self,
        expires: bool,
        json: bool,
        door: &Door,
    ) -> Option<jiff::Timestamp> {
        let enroll = matches!(
            door,
            Door::Listener { enroll: true }
                | Door::Relay { enroll: true, .. }
                | Door::Iroh { enroll: true }
        );
        (!self.reusable && !expires && (!json || enroll))
            .then(|| jiff::Timestamp::now() + jiff::SignedDuration::from_secs(LINK_SECONDS))
    }
}
