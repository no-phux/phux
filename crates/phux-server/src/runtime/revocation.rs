//! Live revocation (`docs/remote.md#managing-credentials`, ADR-0116).
//!
//! The `Watcher` re-judges every withdrawable grant when the registry or a
//! token store changes and at each expiry; `revoke_connection` then runs the revocation
//! under one lock (mark revoked, release what it held, goodbye, cancel).
//! Terminals are never killed and the owner socket is never watched. Only
//! real verdicts count: a token store that loaded cleanly, and a broken
//! registry only after it stays broken for `REGISTRY_GRACE`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use phux_core::PrincipalId;
use phux_protocol::kinds::Verbs;
use phux_protocol::scope::{EffectiveClause, Selector, TerminalScopeSet};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::auth::{BearerAdmission, ReloadingTokenStore, Standing, TokenStore};
use crate::policy::{
    Authority, ConnectionGrant, POLICY_TARGET, RegistryStamp, Revocation, WatchedConnection,
};
use crate::state::{ClientId, ServerState, SharedState};
use crate::workload::{
    BrokenRegistry, RegistryObservation, ReloadingWorkloadRegistry, WorkloadCredential,
    WorkloadRegistry,
};

#[cfg(test)]
mod tests;

/// Re-read interval while a watched connection is live; each poll costs one
/// `stat` per store.
pub(crate) const POLL: Duration = Duration::from_millis(250);

/// How long one broken registry state must persist before its empty
/// snapshot revokes the workload connections it stood behind.
pub(crate) const REGISTRY_GRACE: Duration = Duration::from_secs(5);

/// Spawn the watcher on the current `LocalSet`. It runs until `root` fires.
pub(crate) fn spawn_revocation_watcher(state: &SharedState, root: &CancellationToken) {
    tokio::task::spawn_local(watch(state.clone(), root.clone()));
}

async fn watch(state: SharedState, root: CancellationToken) {
    let wake = state.with(ServerState::revocation_wake);
    let mut watcher = Watcher::new();
    loop {
        let pause = watcher.sweep(&state);
        let rest = async move {
            match pause {
                Some(pause) => tokio::time::sleep(pause).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = root.cancelled() => return,
            () = wake.notified() => {}
            () = rest => {}
        }
    }
}

/// The watcher's memory across sweeps.
pub(crate) struct Watcher {
    /// How long a broken registry state must persist before it revokes.
    grace: Duration,
    /// The broken registry state first seen, and when.
    broken_since: Option<(BrokenRegistry, Instant)>,
    /// The registry snapshot every watched grant was last judged against.
    confirmed: Option<Arc<WorkloadRegistry>>,
}

impl Watcher {
    /// A watcher with the production grace window.
    pub(crate) const fn new() -> Self {
        Self::with_grace(REGISTRY_GRACE)
    }

    /// A watcher whose broken-registry grace window is `grace`.
    pub(crate) const fn with_grace(grace: Duration) -> Self {
        Self {
            grace,
            broken_since: None,
            confirmed: None,
        }
    }

    /// Re-judge every watched connection now and revoke each whose
    /// authority is gone. Returns how long until the next judgement is due,
    /// or `None` when nothing is watched.
    pub(crate) fn sweep(&mut self, state: &SharedState) -> Option<Duration> {
        let mut watched = state.with(ServerState::watched_connections);
        let connections = watched.len();
        // A `--ttl` lease outlives its taker's connection, so its grant is
        // judged here too.
        watched.extend(state.with(ServerState::watched_leases));
        if watched.is_empty() {
            return None;
        }
        let registry = state.with(|s| s.config().policy_engine.workload_registry());
        let (verdicts, pause) = self.judge(registry.as_ref(), &watched);
        for (nth, (one, verdict)) in watched.iter().zip(verdicts).enumerate() {
            match verdict {
                Err(revocation) if nth < connections => {
                    revoke_connection(state, one.client, revocation);
                }
                Err(_) => release_principal_leases(state, one.grant.principal()),
                Ok(Some(stamp)) if nth < connections => {
                    state.with_mut(|s| s.refresh_connection_grant(one.client, stamp));
                }
                Ok(_) => {}
            }
        }
        Some(pause)
    }

    /// Judge each of `watched` now: whether its authority stands, with the
    /// newer registry state that still contains its grant, and how long until
    /// the next judgement is due. Reads files, so no server state may be held.
    pub(crate) fn judge(
        &mut self,
        registry: Option<&Arc<ReloadingWorkloadRegistry>>,
        watched: &[WatchedConnection],
    ) -> (Vec<Result<Option<RegistryStamp>, Revocation>>, Duration) {
        let registry = self.observe(registry);
        let mut stores = BearerStores::default();
        let now = Timestamp::now();
        let mut next_expiry = None;
        let verdicts = watched.iter().map(|one| {
            let kept = judge(one, &registry, &mut stores, now)?;
            next_expiry = earliest(next_expiry, kept.expires_at);
            Ok(kept.refresh)
        });
        let verdicts = verdicts.collect();
        if let RegistryView::Snapshot { registry, .. } = registry {
            self.confirmed = Some(registry);
        }
        let pause = next_expiry.map_or(POLL, |expiry| until(expiry, now).min(POLL));
        (verdicts, pause)
    }

    /// Whether the registry has been broken for so long that nobody has
    /// anything on its word any more.
    #[cfg(feature = "line2")]
    pub(crate) fn has_given_up(&self) -> bool {
        self.broken_since
            .as_ref()
            .is_some_and(|(_, since)| since.elapsed() >= self.grace)
    }

    /// Observe the registry the grants were minted from.
    fn observe(&mut self, registry: Option<&Arc<ReloadingWorkloadRegistry>>) -> RegistryView {
        let Some(registry) = registry else {
            self.broken_since = None;
            return RegistryView::Absent;
        };
        match registry.observe() {
            RegistryObservation::Loaded(snapshot) => {
                self.broken_since = None;
                let confirmed = self
                    .confirmed
                    .as_ref()
                    .is_some_and(|last| Arc::ptr_eq(last, &snapshot));
                RegistryView::Snapshot {
                    registry: snapshot,
                    confirmed,
                }
            }
            RegistryObservation::Broken(broken) => self.broken(broken),
            RegistryObservation::Transient => RegistryView::Unreadable,
        }
    }

    /// A broken registry is no verdict until the same broken state has
    /// persisted for the grace window; then its empty snapshot applies.
    fn broken(&mut self, broken: BrokenRegistry) -> RegistryView {
        let now = Instant::now();
        let since = match self.broken_since {
            Some((seen, since)) if seen == broken => since,
            _ => {
                warn!(target: POLICY_TARGET, grace = ?self.grace, "workload registry is missing, insecure, or malformed; its workload connections end if it stays so");
                self.broken_since = Some((broken, now));
                now
            }
        };
        if now.saturating_duration_since(since) < self.grace {
            return RegistryView::Unreadable;
        }
        RegistryView::Broken
    }
}

/// What the watcher learned from the engine's workload registry this sweep.
enum RegistryView {
    /// The engine reads no registry: only expiry ends its grants.
    Absent,
    /// No verdict this time: a transient read, or a broken state still
    /// inside its grace window.
    Unreadable,
    /// A broken state past its grace window: the empty snapshot applies.
    Broken,
    /// A valid registry; `confirmed` when it is the very snapshot every
    /// watched grant was last judged against.
    Snapshot {
        registry: Arc<WorkloadRegistry>,
        confirmed: bool,
    },
}

/// Each token store's verdict-bearing snapshot, read once per sweep however
/// many connections it admitted.
#[derive(Default)]
struct BearerStores(Vec<(Arc<ReloadingTokenStore>, Option<TokenStore>)>);

impl BearerStores {
    fn standing(&mut self, bearer: &BearerAdmission, now: Timestamp) -> Option<Standing> {
        self.snapshot_of(bearer.store())
            .map(|store| store.standing_at(&bearer.id, bearer.generation, now))
    }

    /// `store`'s verdict-bearing snapshot for this sweep, read on first use.
    fn snapshot_of(&mut self, store: &Arc<ReloadingTokenStore>) -> Option<&TokenStore> {
        let index =
            if let Some(index) = self.0.iter().position(|(seen, _)| Arc::ptr_eq(seen, store)) {
                index
            } else {
                self.0.push((Arc::clone(store), store.watch_snapshot()));
                self.0.len() - 1
            };
        self.0[index].1.as_ref()
    }
}

/// A connection whose authority still stands.
struct Kept {
    /// When it is next due to be judged for expiry.
    expires_at: Option<Timestamp>,
    /// A newer registry state that still contains its grant.
    refresh: Option<RegistryStamp>,
}

impl Kept {
    const fn unchanged(expires_at: Option<Timestamp>) -> Self {
        Self {
            expires_at,
            refresh: None,
        }
    }
}

/// Withdraw `client`'s authority while it is live (`docs/remote.md#managing-credentials`).
/// Idempotent: a connection already revoked is left alone.
pub(crate) fn revoke_connection(state: &SharedState, client: ClientId, revocation: Revocation) {
    let mut revoked_now = false;
    let detached_from = state.with_mut(|s| {
        if s.connection_revoked(client) {
            return None;
        }
        revoked_now = true;
        s.mark_connection_revoked(client, revocation);
        let detached_from = crate::runtime::connections::release_revoked_consumer_state(s, client);
        if let Some(token) = s.client_connection_cancellation(client) {
            token.cancel();
        }
        detached_from
    });
    if !revoked_now {
        return;
    }
    info!(target: POLICY_TARGET, ?client, ?revocation, "authority withdrawn; closing the connection");
    crate::runtime::connections::fire_client_detached(state, client, detached_from);
}

/// Release every input lease `principal` holds past its connections, its
/// credential gone, announced as a revoked connection's own leases are.
pub(crate) fn release_principal_leases(state: &SharedState, principal: &PrincipalId) {
    state.with_mut(|s| {
        for pane in s.release_principal_leases(principal) {
            info!(target: POLICY_TARGET, ?principal, ?pane, "authority withdrawn; input lease released");
            crate::runtime::connections::announce_lease_release(s, pane, None);
        }
    });
}

/// Whether `connection`'s authority still stands at `now`, and until when.
fn judge(
    connection: &WatchedConnection,
    registry: &RegistryView,
    stores: &mut BearerStores,
    now: Timestamp,
) -> Result<Kept, Revocation> {
    let bearer_expiry = match &connection.bearer {
        Some(bearer) => judge_bearer(stores.standing(bearer, now))?,
        None => None,
    };
    let mut kept = judge_grant(&connection.grant, registry, now)?;
    kept.expires_at = earliest(kept.expires_at, bearer_expiry);
    Ok(kept)
}

/// A bearer that a clean, non-empty store shows revoked, removed, or
/// expired ends the connection. No verdict keeps it.
const fn judge_bearer(standing: Option<Standing>) -> Result<Option<Timestamp>, Revocation> {
    match standing {
        Some(Standing::Revoked) => Err(Revocation::Revoked),
        Some(Standing::Expired) => Err(Revocation::Expired),
        Some(Standing::Active { expires_at }) => Ok(expires_at),
        None => Ok(None),
    }
}

/// A scoped grant ends at its expiry, and when its credential's current
/// registry record no longer contains every clause it minted. The owner's
/// grant has neither.
fn judge_grant(
    grant: &ConnectionGrant,
    registry: &RegistryView,
    now: Timestamp,
) -> Result<Kept, Revocation> {
    let Authority::Scoped { effective, .. } = &grant.authority else {
        return Ok(Kept::unchanged(None));
    };
    if grant.is_expired_at(now) {
        return Err(Revocation::Expired);
    }
    let unchanged = Kept::unchanged(grant.expires_at);
    let Some(id) = grant.credential_id.as_deref() else {
        return Ok(unchanged);
    };
    let (snapshot, confirmed) = match registry {
        RegistryView::Absent | RegistryView::Unreadable => return Ok(unchanged),
        RegistryView::Broken => return Err(Revocation::Revoked),
        RegistryView::Snapshot {
            registry,
            confirmed,
        } => (registry, *confirmed),
    };
    if confirmed && confirmed_by(grant, snapshot) {
        return Ok(unchanged);
    }
    let record = snapshot
        .credentials()
        .iter()
        .find(|record| record.id == id)
        .ok_or(Revocation::Revoked)?;
    let expires_at = judge_record(record, effective.clauses(), now)?;
    Ok(Kept {
        expires_at,
        refresh: Some(RegistryStamp {
            instance: snapshot.instance_id().map(str::to_owned),
            generation: snapshot.generation(),
            expires_at,
        }),
    })
}

/// Whether `snapshot` is the registry state that minted or last confirmed
/// `grant`. Keyed on the pair `(instance, generation)`, never the generation
/// alone, and a registry with no instance id confirms nothing. The
/// caller also requires the very snapshot the grant was last judged
/// against, so a hand edit that keeps the generation is still re-judged.
fn confirmed_by(grant: &ConnectionGrant, snapshot: &WorkloadRegistry) -> bool {
    snapshot.instance_id().is_some_and(|instance| {
        grant.registry_instance.as_deref() == Some(instance)
            && grant.registry_generation == snapshot.generation()
    })
}

/// Judge a credential's current record against the clauses a grant minted
/// from it. Returns the record's expiry when the grant still stands.
fn judge_record(
    record: &WorkloadCredential,
    clauses: &[EffectiveClause],
    now: Timestamp,
) -> Result<Option<Timestamp>, Revocation> {
    if record.revoked_at.is_some() {
        return Err(Revocation::Revoked);
    }
    let expires_at = record
        .expires_at
        .and_then(|seconds| Timestamp::from_second(seconds).ok());
    if expires_at.is_some_and(|expiry| expiry <= now) {
        return Err(Revocation::Expired);
    }
    let ceiling = record.ceiling().map_err(|_| Revocation::Revoked)?;
    if !clauses
        .iter()
        .all(|clause| contains_clause(&ceiling, clause))
    {
        return Err(Revocation::Revoked);
    }
    Ok(expires_at)
}

/// Whether some grant of `ceiling` still carries every verb of `clause` on a
/// selector containing one of the clause's selectors. A clause split across
/// grants is judged not contained (the safe direction). A hold only
/// restricts (ADR-0128): holding a verb the clause minted un-held revokes.
/// `INPUT`/`OBSERVE` on a `resource:` clause is kept only by the same
/// selector (`docs/authority.md`).
fn contains_clause(ceiling: &TerminalScopeSet, clause: &EffectiveClause) -> bool {
    use phux_protocol::kinds::Verb;
    let controls = clause.verbs.contains(Verb::Input) || clause.verbs.contains(Verb::Observe);
    let keeps = |outer: &Selector, inner: &Selector| {
        if controls && matches!(inner, Selector::Resource(_)) {
            outer == inner
        } else {
            covers(outer, inner)
        }
    };
    ceiling.grants().iter().any(|grant| {
        verbs_cover(grant.verbs, clause.verbs)
            && holds_no_more(grant, clause)
            && (keeps(&grant.selector, &clause.ceiling)
                || keeps(&grant.selector, &clause.requested))
    })
}

/// Whether `grant` leaves un-held every verb `clause` minted un-held.
const fn holds_no_more(grant: &phux_protocol::scope::ScopeGrant, clause: &EffectiveClause) -> bool {
    let unheld = clause.verbs.bits() & !clause.held.bits();
    grant.held.bits() & unheld == 0
}

const fn verbs_cover(have: Verbs, need: Verbs) -> bool {
    have.bits() & need.bits() == need.bits()
}

/// Whether `outer` contains every subject `inner` can contain, under any
/// topology. A Group contains a Terminal only while it is a member, so a
/// Group never statically covers a Terminal selector.
fn covers(outer: &Selector, inner: &Selector) -> bool {
    match (outer, inner) {
        // Control is never inherited: no broader selector carries it.
        (_, Selector::Control(..)) => outer == inner,
        (Selector::Global, _)
        | (
            Selector::HostLocal,
            Selector::Group(_)
            | Selector::TerminalLocal(_)
            | Selector::Session(_)
            | Selector::Resource(_),
        ) => true,
        (Selector::HostSatellite(host), Selector::TerminalSatellite(terminal_host, _)) => {
            host == terminal_host
        }
        _ => outer == inner,
    }
}

fn earliest(a: Option<Timestamp>, b: Option<Timestamp>) -> Option<Timestamp> {
    a.into_iter().chain(b).min()
}

fn until(when: Timestamp, now: Timestamp) -> Duration {
    Duration::try_from(when.duration_since(now)).unwrap_or(Duration::ZERO)
}
