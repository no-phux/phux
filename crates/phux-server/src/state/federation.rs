//! Hub-only state (ADR-0007): the satellite table, relays, and link
//! supervisors; what each satellite advertised; the satellite spawn ledger
//! (ADR-0109); and the hub-side satellite input leases.
//!
//! The table, relays, and links are installed together at startup and are
//! `None` exactly when the server is not a hub; a registry reload swaps the
//! table in place. The federation protocol lives in the runtime and
//! [`crate::hub`]. Satellite-side uplinks stay on [`super::ServerState`].
//! Everything here is sync.

use std::collections::{BTreeMap, HashMap, HashSet};

use phux_protocol::ids::SatelliteHost;
use tokio::sync::mpsc;

use super::client::ClientId;
use crate::mailbox::Outbound;

mod leases;
mod spawns;

/// One hub-side satellite input lease: the holding hub consumer and its
/// mailbox, so a SEIZE by another consumer can notify the evicted holder
/// (the satellite sees only the link's single identity and cannot).
#[derive(Debug, Clone)]
pub(crate) struct SatelliteLease {
    /// The hub consumer that holds the lease.
    pub(crate) holder: ClientId,
    /// The holder's outbound mailbox, for the eviction notification.
    pub(crate) out_tx: mpsc::Sender<Outbound>,
}

/// A satellite terminal, by host and satellite-local id.
type SatelliteTerminal = (SatelliteHost, u32);

/// Every hub-only table; empty (and every handle `None`) off-hub.
#[derive(Debug, Default)]
pub(crate) struct Federation {
    /// Validated satellite table.
    table: Option<crate::hub::HubTable>,
    /// Per-satellite relay handles, used to route `ResourceId::Satellite`.
    relays: Option<crate::hub::relay::HubRelays>,
    /// The running link supervisors, so a reload can start and stop links.
    links: Option<crate::hub::link::HubLinks>,
    /// Where a reload re-reads `[[satellites]]`; `None` disables reload.
    source: Option<crate::hub::SatelliteSource>,
    /// Parent of link supervisors started by a later promotion. `None` until
    /// the runtime arms reload.
    cancel: Option<tokio_util::sync::CancellationToken>,
    /// What each satellite advertised on its current link (ADR-0127), set by
    /// the link's relay session when it negotiates.
    satellite_features: Vec<(SatelliteHost, phux_protocol::caps::ServerFeatureSet)>,
    /// Exact negotiated link owning every host-local fact below.
    link_epochs: HashMap<SatelliteHost, u64>,
    /// Where the QUIC listener hands satellites that dial in (ADR-0182); it
    /// accepts none until an `inbound://` link registers.
    adopter: crate::hub::adopt::SatelliteAdopter,
    /// Who spawned each satellite resource and whether another consumer
    /// attached it since (ADR-0109).
    spawns: spawns::SatelliteSpawnLedger,
    /// Hub-side lease per satellite terminal. All hub consumers
    /// share one identity on the satellite, so the hub gates relayed input
    /// and lease commands here before forwarding. Carries the holder's
    /// mailbox for SEIZE notifications.
    leases: BTreeMap<SatelliteTerminal, SatelliteLease>,
    /// Proxied satellite `ATTACH_RESOURCE`s. A relayed frame must match an
    /// exact `(client, host, terminal)` entry, so a consumer cannot address
    /// a satellite pane it never attached.
    proxy_attaches: HashSet<(ClientId, SatelliteHost, u32)>,
    /// One attachment lifetime per consumer, cancelled by whole-client detach.
    consumer_registrations: HashMap<ClientId, tokio_util::sync::CancellationToken>,
    /// Satellite terminals with an `ACQUIRE_INPUT` relay in flight; see
    /// [`Self::mirror_satellite_lease_event`].
    acquire_pending: HashMap<SatelliteTerminal, (u64, ClientId)>,
    next_acquire: u64,
    /// The satellite's `seq` of the last mirrored Acquired/Seized per
    /// terminal, when the link carries stamps.
    last_mirrored_seq: HashMap<SatelliteTerminal, u64>,
}

// -- hub handles ---------------------------------------------------------
impl Federation {
    /// The hub satellite table; `None` on a non-hub server.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn table(&self) -> Option<&crate::hub::HubTable> {
        self.table.as_ref()
    }
}
