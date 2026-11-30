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

#![allow(
    clippy::redundant_pub_crate,
    reason = "pub(crate) module; pub would be crate-visible and unreachable_pub would reject it"
)]

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use phux_config::{JoinedAccess, SatelliteConfigEntry, ShareConfigEntry, UplinkLink};
use phux_protocol::share::{ShareAccess, ShareScope};
use serde::{Deserialize, Serialize};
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
/// `full: None` means the marker could not be read. That is not an empty
/// set: no satellite receives implicit share access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShareView {
    /// Folders this hub serves. Empty exposes nothing and creates nothing.
    pub folders: Vec<ShareConfigEntry>,
    /// Satellite names whose registry entry says `link = "full"` and is
    /// enabled. `None` when that list could not be read.
    pub full: Option<BTreeSet<String>>,
}

impl ShareView {
    /// The marker is unreadable: implicit share is off, and no folder is served.
    pub(crate) const fn unreadable() -> Self {
        Self {
            folders: Vec::new(),
            full: None,
        }
    }

    /// A successful read of the in-memory config. An absent `link` is not
    /// full, so those satellites are left out of the set.
    pub(crate) fn from_config(
        shares: &[ShareConfigEntry],
        satellites: &[SatelliteConfigEntry],
    ) -> Self {
        let full = satellites
            .iter()
            .filter(|entry| entry.enabled && entry.link == Some(UplinkLink::Full))
            .map(|entry| entry.name.clone())
            .collect();
        Self {
            folders: shares.to_vec(),
            full: Some(full),
        }
    }
}

type ShareConfigRead =
    dyn Fn() -> Result<(Vec<ShareConfigEntry>, Vec<SatelliteConfigEntry>), String> + Send + Sync;

/// Live reader of `[[share]]` and the satellite registry, installed by the
/// server runtime. A read error is an unreadable marker.
pub(crate) struct ShareConfigReader {
    read: Arc<ShareConfigRead>,
}

impl ShareConfigReader {
    pub(crate) fn new(
        read: impl Fn() -> Result<(Vec<ShareConfigEntry>, Vec<SatelliteConfigEntry>), String>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            read: Arc::new(read),
        }
    }

    pub(crate) fn install(&self, door: &ShareDoor) {
        let read = Arc::clone(&self.read);
        door.set_config_reader(move || read());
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
    /// The credential or the full-join marker is no longer live.
    Refused,
    /// The principal is live and may not write this path.
    Denied,
    /// The share is not configured. Nothing is created.
    Missing,
}

struct DoorInner {
    source: Mutex<Option<Arc<dyn Fn() -> ShareView + Send + Sync>>>,
    commits: Mutex<usize>,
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
                commits: Mutex::new(0),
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
        read: impl Fn() -> Result<(Vec<ShareConfigEntry>, Vec<SatelliteConfigEntry>), String>
        + Send
        + Sync
        + 'static,
    ) {
        let read = Arc::new(read);
        *self.source() = Some(Arc::new(move || match read() {
            Ok((shares, satellites)) => ShareView::from_config(&shares, &satellites),
            Err(_) => ShareView::unreadable(),
        }));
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
    let view = adopter.share().view();
    let Some(principal) = classify(&leaf, registry, &view) else {
        return refuse("not a share credential or a full join");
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

/// `Share { scopes }` keeps those scopes. `Satellite` with a positive
/// full-join marker is implicit. Every other leaf is refused.
fn classify(
    leaf: &[u8],
    registry: &ReloadingWorkloadRegistry,
    view: &ShareView,
) -> Option<Principal> {
    if let Some((id, _)) = registry.lookup_share_certificate(leaf) {
        return Some(Principal::Share {
            id: id.as_str().to_owned(),
        });
    }
    let (id, name) = registry.lookup_satellite_certificate(leaf)?;
    let full = view
        .full
        .as_ref()
        .is_some_and(|names| names.contains(&name));
    full.then_some(Principal::Full { id, name })
}

/// Whether `principal` may still use the share channel.
fn share_is_active(
    registry: &ReloadingWorkloadRegistry,
    principal: &Principal,
    view: &ShareView,
) -> bool {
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

fn share_grants(
    registry: &ReloadingWorkloadRegistry,
    id: &str,
    view: &ShareView,
) -> Vec<Effective> {
    let snapshot = registry.current();
    let Some(credential) = snapshot.lookup_share(id) else {
        return Vec::new();
    };
    let now = jiff::Timestamp::now().as_second();
    credential
        .share_scopes()
        .iter()
        .filter(|scope| scope.is_current_at(now) && folder_configured(view, scope.share.as_str()))
        .map(|scope| Effective {
            share: scope.share.as_str().to_owned(),
            prefix: scope.prefix.as_str().to_owned(),
            write: scope.access == ShareAccess::ReadWrite,
        })
        .collect()
}

/// Implicit access for one full-joined machine. Not owner-equivalent: the
/// folder list is the whole authority, `joined` narrows it, and `exclude`
/// drops a named machine. The first entry for a name wins.
fn implicit_grants(name: &str, folders: &[ShareConfigEntry]) -> Vec<Effective> {
    let mut seen = BTreeSet::new();
    let mut grants = Vec::new();
    for folder in folders {
        if !seen.insert(folder.name.clone()) || !valid_share_name(&folder.name) {
            continue;
        }
        if folder.exclude.iter().any(|excluded| excluded == name) {
            continue;
        }
        let Some(write) = (match folder.joined {
            JoinedAccess::Rw => Some(true),
            JoinedAccess::Ro => Some(false),
            JoinedAccess::None => None,
        }) else {
            continue;
        };
        grants.push(Effective {
            share: folder.name.clone(),
            prefix: String::new(),
            write,
        });
    }
    grants
}

fn folder_configured(view: &ShareView, name: &str) -> bool {
    view.folders.iter().any(|folder| folder.name == name)
}

fn valid_share_name(name: &str) -> bool {
    ShareScope::from_target(ShareAccess::Read, name).is_ok()
}

fn allows(grants: &[Effective], share: &str, path: &str, write: bool) -> bool {
    let Ok(probe) = probe_scope(share, path) else {
        return false;
    };
    grants.iter().any(|grant| {
        (!write || grant.write)
            && grant.share == share
            && grant_scope(grant).is_some_and(|scope| scope.covers(&probe.prefix))
    })
}

fn probe_scope(share: &str, path: &str) -> Result<ShareScope, ()> {
    let target = if path.is_empty() {
        share.to_owned()
    } else {
        format!("{share}/{path}")
    };
    ShareScope::from_target(ShareAccess::Read, &target).map_err(|_| ())
}

fn grant_scope(grant: &Effective) -> Option<ShareScope> {
    let target = if grant.prefix.is_empty() {
        grant.share.clone()
    } else {
        format!("{}/{}", grant.share, grant.prefix)
    };
    let access = if grant.write {
        ShareAccess::ReadWrite
    } else {
        ShareAccess::Read
    };
    ShareScope::from_target(access, &target).ok()
}

/// Close `connection` once the credential is revoked or expired, or the
/// full-join marker is gone.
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

#[allow(
    clippy::future_not_send,
    reason = "ADR-0014: connection tasks run on the server's LocalSet"
)]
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
    let reply = answer(&line, registry, principal, door);
    if let Err(err) = send.write_all(reply.as_bytes()).await {
        return debug!("share reply unsent: {err}");
    }
    drop(send.finish());
}

fn answer(
    line: &[u8],
    registry: &ReloadingWorkloadRegistry,
    principal: &Principal,
    door: &ShareDoor,
) -> String {
    let Ok(text) = std::str::from_utf8(line) else {
        return reply(&Response::bad("bad request"));
    };
    let text = text.trim_end_matches(['\r', '\n']);
    if text.is_empty() || text.contains('\n') {
        return reply(&Response::bad("bad request"));
    }
    let request: Request = match serde_json::from_str(text) {
        Ok(request) => request,
        Err(_) => return reply(&Response::bad("bad request")),
    };
    let response = match request.op.as_str() {
        "ping" => ping(registry, principal, &door.view()),
        "ls" => ls(registry, principal, &door.view()),
        "write" => write(registry, principal, door, request.share, request.path),
        _ => Response::bad("bad request"),
    };
    reply(&response)
}

fn ping(registry: &ReloadingWorkloadRegistry, principal: &Principal, view: &ShareView) -> Response {
    if share_is_active(registry, principal, view) {
        Response::ok("ping")
    } else {
        Response::bad("unauthorized")
    }
}

fn ls(registry: &ReloadingWorkloadRegistry, principal: &Principal, view: &ShareView) -> Response {
    if !share_is_active(registry, principal, view) {
        return Response::bad("unauthorized");
    }
    let shares = authority(registry, principal, view)
        .into_iter()
        .map(|grant| Listed {
            name: grant.share,
            prefix: grant.prefix,
            access: if grant.write { "rw" } else { "ro" }.to_owned(),
        })
        .collect();
    Response {
        ok: true,
        op: Some("ls"),
        shares: Some(shares),
        committed: None,
        error: None,
    }
}

fn write(
    registry: &ReloadingWorkloadRegistry,
    principal: &Principal,
    door: &ShareDoor,
    share: Option<String>,
    path: Option<String>,
) -> Response {
    let Some(share) = share.filter(|share| valid_share_name(share)) else {
        return Response::bad("bad request");
    };
    let path = path.unwrap_or_default();
    if probe_scope(&share, &path).is_err() {
        return Response::bad("bad request");
    }
    let decision = door.decide(|view| {
        if !share_is_active(registry, principal, view) {
            return Decision::Refused;
        }
        let grants = authority(registry, principal, view);
        if grants.iter().all(|grant| grant.share != share) {
            return Decision::Missing;
        }
        if allows(&grants, &share, &path, true) {
            Decision::Commit
        } else {
            Decision::Denied
        }
    });
    match decision {
        Decision::Commit => Response {
            ok: true,
            op: Some("write"),
            shares: None,
            committed: Some(true),
            error: None,
        },
        Decision::Refused => Response::bad("commit refused"),
        Decision::Denied => Response::bad("unauthorized"),
        Decision::Missing => Response::bad("not found"),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    op: String,
    #[serde(default)]
    share: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Serialize)]
struct Listed {
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    prefix: String,
    access: String,
}

#[derive(Debug, Serialize)]
struct Response {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    op: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shares: Option<Vec<Listed>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    committed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
}

impl Response {
    const fn ok(op: &'static str) -> Self {
        Self {
            ok: true,
            op: Some(op),
            shares: None,
            committed: None,
            error: None,
        }
    }

    const fn bad(error: &'static str) -> Self {
        Self {
            ok: false,
            op: None,
            shares: None,
            committed: None,
            error: Some(error),
        }
    }
}

fn reply(response: &Response) -> String {
    let mut line = serde_json::to_string(response)
        .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"bad request\"}".to_owned());
    line.push('\n');
    line
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
mod tests {
    use super::*;

    fn folder(name: &str, joined: JoinedAccess, exclude: &[&str]) -> ShareConfigEntry {
        ShareConfigEntry {
            name: name.to_owned(),
            joined,
            exclude: exclude.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    #[test]
    fn implicit_grant_follows_joined_and_exclude_and_ignores_a_missing_marker() {
        let folders = vec![
            folder("notes", JoinedAccess::Rw, &[]),
            folder("notes", JoinedAccess::Ro, &[]),
            folder("album", JoinedAccess::Ro, &["sandbox"]),
            folder("secret", JoinedAccess::None, &[]),
            folder("Bad", JoinedAccess::Rw, &[]),
        ];
        let grants = implicit_grants("box", &folders);
        assert_eq!(
            grants,
            vec![
                Effective {
                    share: "notes".to_owned(),
                    prefix: String::new(),
                    write: true,
                },
                Effective {
                    share: "album".to_owned(),
                    prefix: String::new(),
                    write: false,
                },
            ]
        );
        assert!(
            implicit_grants("sandbox", &folders)
                .iter()
                .all(|grant| grant.share != "album"),
            "an excluded machine does not receive that folder"
        );
        let unmarked = ShareView::unreadable();
        assert!(unmarked.full.is_none());
        let marked = ShareView::from_config(&folders, &[]);
        assert_eq!(marked.full.as_ref().map(BTreeSet::len), Some(0));
    }

    #[test]
    fn a_revocation_under_the_share_lock_refuses_the_commit() {
        let door = ShareDoor::default();
        door.set_snapshot(ShareView {
            folders: vec![folder("notes", JoinedAccess::Rw, &[])],
            full: Some(BTreeSet::from(["box".to_owned()])),
        });
        let mut live = true;
        let first = door.decide(|_| {
            if live {
                Decision::Commit
            } else {
                Decision::Refused
            }
        });
        assert_eq!(first, Decision::Commit);
        assert_eq!(*door.inner.commits.lock().unwrap(), 1);
        live = false;
        let second = door.decide(|_| {
            if live {
                Decision::Commit
            } else {
                Decision::Refused
            }
        });
        assert_eq!(second, Decision::Refused);
        assert_eq!(
            *door.inner.commits.lock().unwrap(),
            1,
            "a refused re-check does not commit"
        );
    }

    #[test]
    fn an_unreadable_marker_source_grants_no_full_join() {
        let door = ShareDoor::default();
        door.set_config_reader(|| Err("config unreadable".to_owned()));
        let view = door.view();
        assert!(view.full.is_none());
        assert!(view.folders.is_empty());
    }
}
