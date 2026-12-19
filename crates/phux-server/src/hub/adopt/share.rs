//! The terminal-free share channel (`phux-share/1`).
//!
//! A connection is one of two principals, matched explicitly:
//! [`CredentialKind::Share`] receives exactly the scopes still current in
//! the live registry, and [`CredentialKind::Satellite`] receives implicit
//! access only when the hub has a positive full-join marker (`link = "full"`
//! on that satellite's registry entry). Mail-only satellites have no marker.
//! A missing or unreadable marker means no share. Anything else, including a
//! terminal credential, is `AUTH_FAILED`.
//!
//! Each stream is one JSON request line and one reply line. The handler
//! holds this module's door, never `ServerState` and never a terminal.
//! Authority is computed again on every request. A mutation re-checks the
//! registry under [`ShareDoor`]'s lock before it commits, so a revoke that
//! the [`super::REVOCATION_POLL`] watch has not yet observed cannot land.
//!
//! [`CredentialKind::Share`]: crate::workload::CredentialKind::Share
//! [`CredentialKind::Satellite`]: crate::workload::CredentialKind::Satellite

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use phux_config::{SatelliteConfigEntry, ShareCfg, ShareEntry};
use tokio::sync::Semaphore;
use tracing::{debug, info, warn};

use crate::transport::quic::AUTH_FAILED_CODE;
use crate::workload::ReloadingWorkloadRegistry;

/// Calls one share connection may have in flight; more wait their turn.
const MAX_CALLS: usize = 8;

/// Longest request line.
const MAX_LINE: usize = 1 << 20;

/// What the share channel may do for one principal, computed from the live
/// registry and the current folder list. Not stored.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Effective {
    share: String,
    /// Empty names the whole folder.
    prefix: String,
    write: bool,
}

/// Who an admitted share connection is. Scopes are not cached here.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Principal {
    /// A share credential. Its scopes are read from the registry per request.
    Share { id: String },
    /// A satellite credential with a positive full-join marker at admission.
    /// The marker is read again per request; losing it drops the authority.
    Full { id: String, name: String },
}

/// Configured folders and the positive full-join set.
///
/// `enabled = false` refuses the channel and lists nothing. `full: None`
/// means the marker could not be read. That is not an empty set: no
/// satellite receives implicit share access. A read error is that marker,
/// not the off switch, so share credentials still depend on the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShareView {
    /// The `[share]` switch. Off refuses the channel.
    pub enabled: bool,
    /// Folders this hub serves. Empty exposes nothing and creates nothing.
    pub folders: Vec<ShareEntry>,
    /// Satellite names whose registry entry says `link = "full"` and is
    /// enabled. `None` when that list could not be read.
    pub full: Option<BTreeSet<String>>,
}

impl ShareView {
    /// The marker is unreadable: implicit share is off, and no folder is served.
    pub(crate) const fn unreadable() -> Self {
        Self {
            enabled: true,
            folders: Vec::new(),
            full: None,
        }
    }

    /// A successful read of the in-memory config. An absent `link` is not
    /// full, so those satellites are left out of the set. `enabled` is the
    /// table switch: off refuses the channel even when `entries` is non-empty.
    pub(crate) fn from_config(share: &ShareCfg, satellites: &[SatelliteConfigEntry]) -> Self {
        let full = satellites
            .iter()
            .filter(|entry| entry.enabled && access::satellite_has_full_join(entry.link))
            .map(|entry| entry.name.clone())
            .collect();
        Self {
            enabled: share.enabled
                && phux_config::machine_policy::MachinePolicy::read()
                    .share()
                    .is_ok(),
            folders: share.entries.clone(),
            full: Some(full),
        }
    }
}

type ShareConfigRead =
    dyn Fn() -> Result<(ShareCfg, Vec<SatelliteConfigEntry>), String> + Send + Sync;

/// Live reader of `[share]` and the satellite registry, installed by the
/// server runtime. A read error is an unreadable marker. The table's
/// `enabled` flag is part of the read.
pub(crate) struct ShareConfigReader {
    read: Arc<ShareConfigRead>,
}

impl ShareConfigReader {
    pub(crate) fn new(
        read: impl Fn() -> Result<(ShareCfg, Vec<SatelliteConfigEntry>), String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            read: Arc::new(read),
        }
    }

    pub(crate) fn install(&self, door: &ShareDoor) {
        let read = Arc::clone(&self.read);
        door.set_config_reader(move || read());
    }

    /// The live `[share]` table. A read error is returned, not replaced with
    /// a startup snapshot.
    pub(crate) fn share_cfg(&self) -> Result<ShareCfg, String> {
        phux_config::machine_policy::MachinePolicy::read()
            .share()
            .map_err(|e| e.to_string())?;
        let read = Arc::clone(&self.read);
        read().map(|(share, _satellites)| share)
    }
}

impl std::fmt::Debug for ShareConfigReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShareConfigReader(..)")
    }
}

/// The decision a mutation makes while it holds the share lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    /// The re-check passed. The commit is recorded.
    Commit,
    /// Authorized, and the store for this op is not in this build.
    Pending,
    /// The credential or the full-join marker is no longer live.
    Refused,
    /// The principal is live and may not write this path.
    Denied,
    /// The share is not configured. Nothing is created.
    Missing,
}

struct DoorInner {
    source: Mutex<Option<Arc<dyn Fn() -> ShareView + Send + Sync>>>,
    /// The same reader `source` was built from, so a local share command can
    /// take the `ShareCfg` and not only the admission view.
    cfg: Mutex<Option<Arc<ShareConfigRead>>>,
    commits: Mutex<usize>,
    feed: Mutex<feed::FeedWaiters>,
}

/// Share-channel state shared by the listener and every share connection.
///
/// Cheap to clone. The commit counter is the mutation the lock guards; the
/// handler never reaches a terminal.
#[derive(Clone)]
pub(crate) struct ShareDoor {
    inner: Arc<DoorInner>,
}

impl Default for ShareDoor {
    fn default() -> Self {
        Self {
            inner: Arc::new(DoorInner {
                source: Mutex::new(None),
                cfg: Mutex::new(None),
                commits: Mutex::new(0),
                feed: Mutex::new(feed::FeedWaiters::default()),
            }),
        }
    }
}

impl std::fmt::Debug for ShareDoor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShareDoor(..)")
    }
}

impl ShareDoor {
    fn source(&self) -> MutexGuard<'_, Option<Arc<dyn Fn() -> ShareView + Send + Sync>>> {
        self.inner
            .source
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Re-read folders and the full-join marker. No source, or a source that
    /// was installed as unreadable, grants no implicit share.
    pub(crate) fn view(&self) -> ShareView {
        self.source()
            .as_ref()
            .map_or_else(ShareView::unreadable, |read| read())
    }

    /// Install a live reader. A read error becomes [`ShareView::unreadable`].
    pub(crate) fn set_config_reader(
        &self,
        read: impl Fn() -> Result<(ShareCfg, Vec<SatelliteConfigEntry>), String> + Send + Sync + 'static,
    ) {
        let read: Arc<ShareConfigRead> = Arc::new(read);
        *self.cfg() = Some(Arc::clone(&read));
        *self.source() = Some(Arc::new(move || match read() {
            Ok((shares, satellites)) => ShareView::from_config(&shares, &satellites),
            Err(_) => ShareView::unreadable(),
        }));
    }

    /// Whether a live reader is installed. A snapshot-only door is the
    /// embedder path and does not read the config file.
    pub(crate) fn has_live_reader(&self) -> bool {
        self.cfg().is_some()
    }

    /// The live `[share]` table. No reader, or a failed read, is an error.
    /// Callers must not substitute the startup snapshot for a failed read.
    pub(crate) fn share_cfg(&self) -> Result<ShareCfg, String> {
        phux_config::machine_policy::MachinePolicy::read()
            .share()
            .map_err(|e| e.to_string())?;
        let read = self.cfg().as_ref().cloned();
        read.map_or_else(
            || Err("share config reader is not installed".to_owned()),
            |read| read().map(|(share, _satellites)| share),
        )
    }

    fn cfg(&self) -> MutexGuard<'_, Option<Arc<ShareConfigRead>>> {
        self.inner
            .cfg
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Install one view, as a startup snapshot or a test.
    pub(crate) fn set_snapshot(&self, view: ShareView) {
        *self.source() = Some(Arc::new(move || view.clone()));
    }

    /// Run `decide` under the share lock and record a commit only when it
    /// returns [`Decision::Commit`]. The registry re-check belongs inside
    /// `decide`, so it observes the credential after the lock is held.
    fn decide(&self, decide: impl FnOnce(&ShareView) -> Decision) -> Decision {
        let mut commits = self
            .inner
            .commits
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let view = self.view();
        let decision = decide(&view);
        if decision == Decision::Commit {
            *commits = commits.saturating_add(1);
        }
        decision
    }

    fn acquire_feed(&self, id: &str) -> bool {
        self.inner
            .feed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_acquire(id)
    }

    fn release_feed(&self, id: &str) {
        self.inner
            .feed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .release(id);
    }
}

/// Admit one connection that negotiated the share ALPN and serve its calls,
/// or close it with `AUTH_FAILED` before any stream.
pub(crate) fn admit(
    connection: quinn::Connection,
    registry: Option<&Arc<ReloadingWorkloadRegistry>>,
    adopter: &super::SatelliteAdopter,
) {
    let remote = connection.remote_address();
    let refuse = |why: &str| {
        debug!(%remote, "share refused: {why}");
        connection.close(AUTH_FAILED_CODE.into(), b"unauthorized");
    };
    let Some(registry) = registry else {
        return refuse("this listener verifies no workload certificates");
    };
    let Some(leaf) = super::peer_leaf(&connection) else {
        return refuse("no client certificate");
    };
    let class = access::class_of_leaf(&leaf, registry);
    let principal = match access::view_after_class(class, || adopter.share().view()) {
        Ok(principal) => principal,
        Err(why) => return refuse(why),
    };
    info!(%remote, "share channel open");
    let door = adopter.share().clone();
    tokio::task::spawn_local(watch(
        connection.clone(),
        Arc::clone(registry),
        principal.clone(),
        door.clone(),
    ));
    tokio::task::spawn_local(serve(connection, Arc::clone(registry), principal, door));
}

/// Whether `principal` may still use the share channel.
fn share_is_active(
    registry: &ReloadingWorkloadRegistry,
    principal: &Principal,
    view: &ShareView,
) -> bool {
    if !view.enabled {
        return false;
    }
    match principal {
        Principal::Share { id } => {
            let now = jiff::Timestamp::now().as_second();
            registry
                .current()
                .lookup_share(id)
                .is_some_and(|credential| {
                    credential
                        .share_scopes()
                        .iter()
                        .any(|scope| scope.is_current_at(now))
                })
        }
        Principal::Full { id, name } => {
            registry.satellite_is_active(id, name)
                && view.full.as_ref().is_some_and(|names| names.contains(name))
        }
    }
}

/// Scopes for a share credential, or the implicit grant for a full join,
/// from the registry and folder list as they are right now.
fn authority(
    registry: &ReloadingWorkloadRegistry,
    principal: &Principal,
    view: &ShareView,
) -> Vec<Effective> {
    if !share_is_active(registry, principal, view) {
        return Vec::new();
    }
    match principal {
        Principal::Share { id } => share_grants(registry, id, view),
        Principal::Full { name, .. } => implicit_grants(name, &view.folders),
    }
}

#[path = "share_access.rs"]
mod access;

use access::{implicit_grants, share_grants};

#[path = "share_feed.rs"]
mod feed;

#[path = "share_ops.rs"]
mod ops;

pub(crate) use feed::{ChangePrincipal, ChangeRow, visible_change};

async fn watch(
    connection: quinn::Connection,
    registry: Arc<ReloadingWorkloadRegistry>,
    principal: Principal,
    door: ShareDoor,
) {
    loop {
        tokio::select! {
            _ = connection.closed() => return,
            () = tokio::time::sleep(super::REVOCATION_POLL) => {}
        }
        if !share_is_active(&registry, &principal, &door.view()) {
            warn!("share credential revoked, expired, or unmarked; closing its channel");
            connection.close(AUTH_FAILED_CODE.into(), b"unauthorized");
            return;
        }
    }
}

async fn serve(
    connection: quinn::Connection,
    registry: Arc<ReloadingWorkloadRegistry>,
    principal: Principal,
    door: ShareDoor,
) {
    let calls = Arc::new(Semaphore::new(MAX_CALLS));
    while let Ok((send, recv)) = connection.accept_bi().await {
        let Ok(turn) = Arc::clone(&calls).acquire_owned().await else {
            return;
        };
        let registry = Arc::clone(&registry);
        let principal = principal.clone();
        let door = door.clone();
        tokio::task::spawn_local(async move {
            call(send, recv, &registry, &principal, &door).await;
            drop(turn);
        });
    }
}

async fn call(
    mut send: quinn::SendStream,
    mut recv: quinn::RecvStream,
    registry: &ReloadingWorkloadRegistry,
    principal: &Principal,
    door: &ShareDoor,
) {
    let line = match recv.read_to_end(MAX_LINE).await {
        Ok(line) => line,
        Err(err) => return debug!("share call unread: {err}"),
    };
    let reply = ops::answer(&line, registry, principal, door);
    if let Err(err) = send.write_all(reply.as_bytes()).await {
        return debug!("share reply unsent: {err}");
    }
    drop(send.finish());
}

#[cfg(test)]
#[path = "share_tests.rs"]
mod tests;
