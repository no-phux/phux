//! Satellites that dial in (ADR-0182, `docs/remote.md#linking-machines`).
//!
//! A satellite with no reachable listener dials the hub's QUIC listener under
//! [`SATELLITE_ALPN`] and presents its satellite credential. The listener
//! hands an admitted connection to the [`SatelliteAdopter`]; the link
//! supervisor of the matching `inbound://` entry takes it in place of a dial
//! ([`super::link`]) and runs the ordinary relay session over a stream it
//! opens. A link is a link regardless of who dialed.
//!
//! One live connection per satellite: a newer one closes the older, and the
//! supervisor asking for the next one closes the one it held. A revoked or
//! expired credential closes its connection within `REVOCATION_POLL`.
//!
//! [`SATELLITE_ALPN`]: phux_protocol::policy::SATELLITE_ALPN

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use phux_protocol::ids::SatelliteHost;
use tokio::sync::Notify;

pub(crate) mod coord;
use tracing::{debug, info, warn};

/// How often a live adopted connection re-checks its credential.
pub(crate) const REVOCATION_POLL: Duration = Duration::from_secs(1);

use crate::transport::quic::AUTH_FAILED_CODE;

/// One admitted satellite connection, waiting for its link supervisor.
#[derive(Debug, Clone)]
pub(crate) struct Adopted {
    /// The listener's endpoint, kept alive while the link uses it.
    pub(crate) endpoint: quinn::Endpoint,
    /// The satellite's connection.
    pub(crate) connection: quinn::Connection,
    /// The satellite credential that admitted it.
    pub(crate) credential: String,
}

#[derive(Debug, Default)]
struct Slot {
    /// Admitted, not yet taken by the supervisor.
    waiting: Option<Adopted>,
    /// The connection the supervisor runs its session over.
    handed: Option<quinn::Connection>,
    notify: Arc<Notify>,
}

/// The `inbound://` satellites a hub accepts, and the connections waiting for
/// their link supervisors. Cheap to clone; shared by the QUIC listener and
/// `link::HubLinks`.
#[derive(Debug, Clone, Default)]
pub struct SatelliteAdopter {
    slots: Arc<Mutex<BTreeMap<SatelliteHost, Slot>>>,
    /// The store satellites' mail and claims go to ([`coord`]).
    work_store: Option<phux_work::Client>,
    /// Whether this server is leaving, for the satellites that wait for mail.
    leaving: tokio::sync::watch::Sender<bool>,
}

impl SatelliteAdopter {
    /// One that answers satellites' mail and claims from `work_store`. Without
    /// it every such call is refused.
    #[must_use]
    pub fn new(work_store: Option<phux_work::Client>) -> Self {
        Self {
            slots: Arc::default(),
            work_store,
            leaving: tokio::sync::watch::Sender::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<SatelliteHost, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The store satellites' mail and claims go to, if any.
    pub(crate) fn work_store(&self) -> Option<phux_work::Client> {
        self.work_store.clone()
    }

    /// The links that are up.
    pub(crate) fn connections(&self) -> Vec<quinn::Connection> {
        let mut all = Vec::new();
        for slot in self.lock().values() {
            let waiting = slot.waiting.as_ref().map(|adopted| &adopted.connection);
            let both = [waiting, slot.handed.as_ref()].into_iter().flatten();
            all.extend(both.filter(|link| link.close_reason().is_none()).cloned());
        }
        all
    }

    /// Hang up on satellites that use the work store, and on those that come
    /// while `leaving`. They ask again at once; without a word they would first
    /// wait for the silence to be long.
    pub(crate) fn set_leaving(&self, leaving: bool) {
        self.leaving.send_replace(leaving);
    }

    /// Whether a satellite is connected that uses the work store.
    pub(crate) fn has_mail_links(&self) -> bool {
        self.leaving.receiver_count() > 0
    }

    /// Resolves once this server leaves.
    pub(crate) fn left(&self) -> impl Future<Output = ()> + use<> {
        let mut leaving = self.leaving.subscribe();
        async move { drop(leaving.wait_for(|leaving| *leaving).await) }
    }

    /// Accept exactly `hosts` from now on. One that was accepted already keeps
    /// its connection.
    pub fn accept_only(&self, hosts: &[SatelliteHost]) {
        let mut slots = self.lock();
        let all = std::mem::take(&mut *slots);
        let (mut stay, gone): (BTreeMap<_, _>, BTreeMap<_, _>) =
            all.into_iter().partition(|(host, _)| hosts.contains(host));
        for host in hosts {
            stay.entry(host.clone()).or_default();
        }
        *slots = stay;
        drop(slots);
        for slot in gone.into_values() {
            close_slot(slot, b"satellite link stopped");
        }
    }

    /// The connection that `host` has here now. It stays for the next one who
    /// asks: on the server each client has a stream of its own on it.
    pub(crate) fn current(&self, host: &SatelliteHost) -> Option<Adopted> {
        self.with_slot(host, |slot| slot.waiting.clone())?
            .filter(|adopted| adopted.connection.close_reason().is_none())
    }

    /// Hand `arrival` to `host`'s supervisor, closing any older connection of
    /// the same satellite. `Err` returns it when `host` is not accepted.
    pub(crate) fn offer(&self, host: &SatelliteHost, arrival: Adopted) -> Result<(), Adopted> {
        let mut arrival = Some(arrival);
        let replaced = self.with_slot(host, |slot| {
            let older = (
                slot.waiting.take().map(|older| older.connection),
                slot.handed.take(),
            );
            slot.waiting = arrival.take();
            (older, Arc::clone(&slot.notify))
        });
        let Some((older, notify)) = replaced else {
            return arrival.map_or(Ok(()), Err);
        };
        for older in <[Option<quinn::Connection>; 2]>::from(older)
            .into_iter()
            .flatten()
        {
            older.close(0_u32.into(), b"superseded");
        }
        notify.notify_one();
        Ok(())
    }

    /// The next connection for `host`, closing the one handed out before
    /// (its session is over). `None` once `host` is no longer accepted.
    pub(crate) async fn next(&self, host: &SatelliteHost) -> Option<Adopted> {
        loop {
            let (ended, waiting, notify) = self.with_slot(host, |slot| {
                let ended = slot.handed.take();
                let waiting = slot.waiting.take();
                slot.handed = waiting.as_ref().map(|arrival| arrival.connection.clone());
                (ended, waiting, Arc::clone(&slot.notify))
            })?;
            if let Some(ended) = ended {
                ended.close(0_u32.into(), b"link ended");
            }
            match waiting {
                Some(arrival) if arrival.connection.close_reason().is_none() => {
                    return Some(arrival);
                }
                // Lost before its supervisor took it; `handed` is closed
                // and cleared on the next pass.
                Some(_) | None => notify.notified().await,
            }
        }
    }

    /// Run `f` on `host`'s slot under the lock; `None` when it has none.
    fn with_slot<R>(&self, host: &SatelliteHost, f: impl FnOnce(&mut Slot) -> R) -> Option<R> {
        self.lock().get_mut(host).map(f)
    }
}

/// Wait until the other end of `link`, which is closed here, has heard of it:
/// QUIC answers that word with one of its own. Whoever is gone never does.
pub(crate) async fn heard(link: &quinn::Connection) {
    while link.stats().frame_rx.connection_close == 0 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

fn close_slot(slot: Slot, why: &'static [u8]) {
    if let Some(waiting) = slot.waiting {
        waiting.connection.close(0_u32.into(), why);
    }
    if let Some(handed) = slot.handed {
        handed.close(0_u32.into(), why);
    }
    // Wake a waiting supervisor so it sees the slot gone.
    slot.notify.notify_one();
}

/// Admit one connection that negotiated the satellite ALPN, or close it.
///
/// That is with `AUTH_FAILED` and before any stream: the certificate must map to an active
/// satellite credential whose name is an accepted `inbound://` satellite.
pub fn admit(
    connection: quinn::Connection,
    endpoint: quinn::Endpoint,
    registry: Option<&Arc<crate::workload::ReloadingWorkloadRegistry>>,
    adopter: &SatelliteAdopter,
) {
    let remote = connection.remote_address();
    let refuse = |connection: &quinn::Connection, why: &str| {
        debug!(%remote, "satellite refused: {why}");
        connection.close(AUTH_FAILED_CODE.into(), b"unauthorized");
    };
    let Some(registry) = registry else {
        return refuse(
            &connection,
            "this listener verifies no workload certificates",
        );
    };
    let Some((credential, name)) =
        peer_leaf(&connection).and_then(|leaf| registry.lookup_satellite_certificate(&leaf))
    else {
        return refuse(&connection, "no active satellite credential");
    };
    let host = SatelliteHost::new(name.clone());
    let arrival = Adopted {
        endpoint,
        connection: connection.clone(),
        credential: credential.clone(),
    };
    if adopter.offer(&host, arrival).is_err() {
        warn!(
            satellite = %host,
            %remote,
            "satellite refused: no enabled inbound:// [[satellites]] entry names it"
        );
        return refuse(&connection, "not an inbound satellite");
    }
    info!(satellite = %host, %remote, %credential, "satellite dialed in; adopting its link");
    tokio::task::spawn_local(watch_revocation(
        connection,
        Arc::clone(registry),
        credential,
        name,
    ));
}

/// Close `connection` once its credential stops being an active satellite
/// credential of `name` (revoked, expired, or the registry broke).
pub(crate) async fn watch_revocation(
    connection: quinn::Connection,
    registry: Arc<crate::workload::ReloadingWorkloadRegistry>,
    credential: String,
    name: String,
) {
    loop {
        tokio::select! {
            _ = connection.closed() => return,
            () = tokio::time::sleep(REVOCATION_POLL) => {}
        }
        if !registry.satellite_is_active(&credential, &name) {
            warn!(satellite = %name, %credential, "satellite credential revoked or expired; closing its link");
            connection.close(AUTH_FAILED_CODE.into(), b"unauthorized");
            return;
        }
    }
}

pub(crate) fn peer_leaf(connection: &quinn::Connection) -> Option<Vec<u8>> {
    let identity = connection.peer_identity()?;
    let certs = identity.downcast_ref::<Vec<rustls::pki_types::CertificateDer<'static>>>()?;
    certs.first().map(|leaf| leaf.as_ref().to_vec())
}
