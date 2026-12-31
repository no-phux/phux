//! Where others than this user at this computer come in, and who does.
//!
//! The listeners are those of 1.x, with its certificate, its tokens and its
//! records of who was paired. A connection has proved who it is before it gets
//! here, and what it may do comes from its record. The socket of this user goes
//! through the same function, [`Guests::who`], and nothing else decides.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use phux_config::{ConnectorConfigEntry, PolicyCfg};
use phux_core::actor::Actor;
use phux_core::block::{Block, BlockKey, Caller, Evidence, Model};
use phux_protocol::ids::ResourceKey;
use phux_protocol::policy::TransportType;
use phux_protocol::wire::RemoteListenerSlot;
use phux_protocol::wire::frame::ErrorCode;
use tokio_util::sync::CancellationToken;

use super::client::Client;
use super::host::{Host, Server};
use super::old::Old;
use super::rights::{self, Rights};
use super::socket::{Entry, accept_outside};
use crate::audit::{self, AuditActor, Kind, Outcome, Transport, audit_actor};
use crate::auth::{BearerAdmission, ConnectionIdentity, Link, LinkTo, Standing};
use crate::edge::No;
use crate::policy::{ConnectionGrant, PolicyEngine, ScopedPolicy};
use crate::runtime::{ComesFirst, Home, Listening, ServerEnv, ServerError};
use crate::transport::Incoming;
use crate::transport::iroh::IrohListen;
use crate::transport::quic::QuicListener;
use crate::workload::{RegistryObservation, ReloadingWorkloadRegistry};

/// How many connections one device may have at once. Each may keep up to 32 MB
/// waiting that it does not read.
pub(super) const SEATS: usize = 32;

/// Where a server is reached beside its socket. Nowhere by default.
#[derive(Debug, Clone, Default)]
pub struct Listen {
    /// What the person's config says about others.
    pub policy: PolicyCfg,
    /// The addresses, and where the certificates, tokens and records are.
    pub env: ServerEnv,
    /// The relays that it is reached through.
    pub connectors: Vec<ConnectorConfigEntry>,
    /// The iroh endpoint, if it has one.
    pub iroh: Option<IrohListen>,
}

/// Who decides about whoever comes, and where they may. A server that `goes_on`
/// from another keeps what runs in it whatever the config says, and is then
/// reached at its socket alone.
///
/// # Errors
///
/// The config and the addresses contradict each other, or the records of who was
/// paired can't be used.
pub(super) fn asked(
    listen: Listen,
    goes_on: bool,
) -> Result<(Arc<dyn PolicyEngine>, Option<Listening>), super::Error> {
    match Listening::of(listen, goes_on) {
        Ok((policy, listening)) => Ok((policy, Some(listening))),
        Err(why) if goes_on => {
            tracing::error!(%why, "nobody else can connect until the config is mended");
            Ok((Arc::new(ScopedPolicy::local()), None))
        }
        Err(why) => Err(super::Error::Listen(why.to_string())),
    }
}

/// Where the tokens of the paired are, also when nobody can come in now.
pub(super) fn tokens_path(listening: Option<&Listening>) -> std::path::PathBuf {
    listening.map_or_else(crate::auth::default_token_store_path, |listening| {
        listening.env.tokens_path()
    })
}

/// This server, for whoever comes in on a listener.
#[derive(Clone)]
pub(super) struct Outside {
    pub(super) entry: Entry,
    pub(super) listening: Listening,
    pub(super) stop: CancellationToken,
}

impl fmt::Debug for Outside {
    /// Without the server, which has this.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("Outside");
        shown.field("listening", &self.listening);
        shown.finish_non_exhaustive()
    }
}

impl Server {
    /// Whether what the link was made for is still there. A block that was
    /// closed and opened again can have the key it had, and is younger than the
    /// link: so this holds also when the end of the link could not be written.
    pub(super) fn has_what_it_shows(&self, link: Link) -> bool {
        let created = match link.to {
            LinkTo::Session(key) => {
                let session = self
                    .known
                    .session(phux_core::SessionKey::from_bytes(*key.as_bytes()));
                session.map(|session| session.created)
            }
            LinkTo::Block(key) => {
                let block = self.known.block(BlockKey::from_bytes(*key.as_bytes()));
                block.map(|block| block.created)
            }
        };
        let made = u64::try_from(link.made.as_millisecond()).unwrap_or(0);
        created.is_some_and(|created| created.as_millis() <= made)
    }

    /// Browser links to a block that is gone, and can't come back, end with it.
    pub(super) fn end_links_to(&self, block: BlockKey) {
        let (Some(outside), Some(key)) = (&self.outside, ResourceKey::new(*block.as_bytes()))
        else {
            return;
        };
        let tokens = outside.listening.env.tokens_path();
        // It may write a file, and nobody waits for it: there is nothing to see.
        tokio::task::spawn_blocking(move || {
            if let Err(why) = crate::auth::end_links_to(&tokens, key) {
                tracing::error!(%why, "the links to a block that is gone were not ended");
            }
        });
    }
}

impl Outside {
    pub(super) fn new(entry: &Entry, listening: Listening, stop: &CancellationToken) -> Self {
        let tailnet_owner = listening.tailnet_owner;
        let host = &entry.host;
        let outside = Self {
            entry: entry.clone(),
            listening,
            stop: stop.clone(),
        };
        host.with(|server, _| {
            server.tailnet_owner = Some(tailnet_owner);
            server.outside = Some(outside.clone());
        });
        outside
    }

    /// Listen until the server stops. An address that can't be had is left out,
    /// with a word in the log, or tried again if that may pass.
    pub(super) async fn listen(self) {
        if let Err(why) = self.listening.clone().serve(&self).await {
            tracing::error!(%why, "nobody else can connect any more");
        }
        // It holds the server that holds it.
        self.stop.cancelled().await;
        let host = &self.entry.host;
        host.with(|server, _| server.outside = None);
    }
}

impl Home for Outside {
    fn env(&self) -> Arc<ServerEnv> {
        self.listening.env.clone()
    }

    fn workload_mtls_required(&self) -> bool {
        self.listening.needs_record()
    }

    fn record(&self, slot: RemoteListenerSlot) {
        self.entry
            .host
            .with(|server, _| server.reached_at.record(slot));
    }

    fn adopt(&self, listener: QuicListener) -> QuicListener {
        let replies = listener.replies();
        let host = &self.entry.host;
        host.with(|server, _| server.reached_at.watch_quic_replies(replies));
        listener
            .with_tailnet_owner(self.listening.tailnet_owner)
            .with_satellites(self.entry.ways.inbound())
    }

    fn comes_first(&self) -> ComesFirst {
        let at = self.entry.host.with(|server, _| server.at.clone());
        Box::new(move || Old::looked_for(&at))
    }

    fn stops(&self) -> &CancellationToken {
        &self.stop
    }

    async fn accept<L: Incoming>(&self, listener: &L) -> Result<(), ServerError> {
        tokio::select! {
            () = self.stop.cancelled() => {}
            // Only a way that came to its end, as a relay's, and not an address.
            why = accept_outside(&self.entry, listener) => return Err(why.into()),
        }
        Ok(())
    }
}

/// Who may come in, and how many are here of each.
#[derive(Debug)]
pub(super) struct Guests {
    pub(super) policy: Arc<dyn PolicyEngine>,
    seats: RefCell<BTreeMap<String, usize>>,
}

/// The place of one connection, until it is dropped.
#[derive(Debug)]
pub(super) struct Seat {
    guests: Rc<Guests>,
    /// The device that has it. The user's own programs need none.
    of: Option<String>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let Some(of) = &self.of else {
            return;
        };
        let mut seats = self.guests.seats.borrow_mut();
        let left = seats.get(of).map_or(0, |taken| taken.saturating_sub(1));
        if left == 0 {
            seats.remove(of);
        } else {
            seats.insert(of.clone(), left);
        }
    }
}

/// Someone who is let in.
#[derive(Debug)]
pub(super) struct Who {
    pub(super) grant: ConnectionGrant,
    /// The token it came with, which can be taken back too.
    pub(super) bearer: Option<BearerAdmission>,
    pub(super) caller: Caller,
    /// Its program was started in a block here or by a creator, and is in none now.
    pub(super) has_left: bool,
    /// The same for the audit log.
    pub(super) actor: AuditActor,
    /// The browser link it came with.
    pub(super) link: Option<Link>,
    /// It is a part of this server that asks as a client does.
    pub(super) is_own: bool,
}

impl Guests {
    pub(super) fn new(policy: Arc<dyn PolicyEngine>) -> Rc<Self> {
        Rc::new(Self {
            policy,
            seats: RefCell::default(),
        })
    }

    /// `None` when that device has `most` already.
    pub(super) fn seat(
        self: &Rc<Self>,
        identity: &ConnectionIdentity,
        most: usize,
    ) -> Option<Seat> {
        let of = is_outside(identity).then(|| {
            let credential = identity.credential.as_ref();
            credential.map_or_else(String::new, |credential| credential.id.clone())
        });
        if let Some(of) = &of {
            let mut seats = self.seats.borrow_mut();
            let taken = seats.entry(of.clone()).or_default();
            if *taken >= most {
                return None;
            }
            *taken += 1;
        }
        Some(Seat {
            guests: self.clone(),
            of,
        })
    }

    /// What that identity may do now, or `None` when it is not let in.
    pub(super) async fn who(&self, host: &Host, identity: &ConnectionIdentity) -> Option<Who> {
        let bearer = identity.bearer.clone();
        let standing = bearer.as_ref().map(BearerAdmission::standing);
        if standing.is_some_and(|now| !matches!(now, Some(Standing::Active { .. }))) {
            return None;
        }
        let credential = identity.credential.as_ref();
        let link = credential.and_then(Link::of);
        if link.is_some_and(|link| !host.with(|server, _| server.has_what_it_shows(link))) {
            return None;
        }
        let grant = self.policy.authorize_hello(&identity.peer, credential);
        let grant = grant.await.ok()?;
        let (caller, has_left) = if grant.is_owner() {
            let pid = pid_of(identity).unwrap_or(0);
            host.with(|server, _| {
                let caller = server.caller(pid);
                let has_left = caller.block.is_none() && server.has_left_a_block(pid);
                (caller, has_left)
            })
        } else {
            let caller = Caller {
                actor: Actor {
                    principal: grant.principal().clone(),
                    client: None,
                    on_behalf_of: grant.on_behalf_of().cloned(),
                },
                block: None,
                evidence: Evidence::Issued,
                label: credential.and_then(|credential| credential.subject.clone()),
                creator: None,
            };
            (caller, false)
        };
        Some(Who {
            grant,
            bearer,
            caller,
            has_left,
            actor: audit_actor(identity),
            link,
            is_own: pid_of(identity).is_some_and(is_this_process),
        })
    }
}

fn is_this_process(pid: i32) -> bool {
    u32::try_from(pid).is_ok_and(|pid| pid == std::process::id())
}

pub(super) fn pid_of(identity: &ConnectionIdentity) -> Option<i32> {
    identity.peer.pid.and_then(|pid| i32::try_from(pid).ok())
}

fn is_outside(identity: &ConnectionIdentity) -> bool {
    identity.peer.transport != TransportType::UnixSocket
}

/// Write down that an outside connection was refused after it proved who it is.
/// The listener does so for all others.
pub(super) fn refused(identity: &ConnectionIdentity, why: &str) {
    if let Some(from) = identity.peer.source_addr {
        audit::refused(Transport::of(identity.peer.transport), from, why);
    }
}

/// An outside connection in the audit log: when it came, and when it went.
#[derive(Debug)]
pub(super) struct Visit {
    actor: AuditActor,
    client: u32,
    from: Option<String>,
}

impl Visit {
    pub(super) fn begins(client: u32, identity: &ConnectionIdentity) -> Option<Self> {
        is_outside(identity).then(|| {
            let visit = Self {
                actor: audit_actor(identity),
                client,
                from: identity.peer.source_addr.map(|from| from.to_string()),
            };
            visit.note(Kind::ConnectionOpen, "open");
            visit
        })
    }

    fn note(&self, kind: Kind, action: &str) {
        let detail = serde_json::json!({ "client": self.client, "source": self.from });
        let actor = self.actor.clone();
        audit::emit(kind, actor, action, None, Outcome::Allowed, detail);
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        self.note(Kind::ConnectionClose, "close");
    }
}

/// What everyone may do who is paired, here or not. `None` when that can't be
/// read now.
pub(super) fn paired(registry: &ReloadingWorkloadRegistry) -> Option<Vec<ConnectionGrant>> {
    let RegistryObservation::Loaded(records) = registry.observe() else {
        return None;
    };
    let now = jiff::Timestamp::now().as_second();
    let active = records.credentials().iter();
    let active = active.filter(|record| record.is_active_at(now));
    // One that gives nothing that can be read lets nobody in either.
    let grants = active.filter_map(|record| ConnectionGrant::of_record(record, &records).ok());
    Some(grants.collect())
}

/// Everyone who could gain by a move, whether they are here now or come later.
pub(super) struct Others<'a> {
    pub(super) here: &'a BTreeMap<u32, Client>,
    pub(super) records: Option<&'a ReloadingWorkloadRegistry>,
    pub(super) known: &'a Model,
    /// Read for the first block of a move.
    pub(super) paired: OnceCell<Result<Vec<Rights>, No>>,
}

impl Others<'_> {
    /// Refuse who is not the owner to take a block where one of them may do
    /// more with it.
    pub(super) fn may_go(&self, mover: &Rights, was: &Block, now: &Block) -> Result<(), No> {
        if mover.is_owners() {
            return Ok(());
        }
        let paired = self.paired.get_or_init(|| self.read());
        let paired = paired.as_ref().map_err(Clone::clone)?;
        let here = self.here.values().map(|one| &one.rights);
        rights::may_go(here.chain(paired), was, now)
    }

    fn read(&self) -> Result<Vec<Rights>, No> {
        let Some(records) = self.records else {
            return Ok(Vec::new());
        };
        let grants = paired(records).ok_or_else(|| {
            let why = "it can't be read who is paired, so only the owner moves it now";
            No::new(ErrorCode::PermissionDenied, "gives_rights", why)
        })?;
        let rights = grants.iter();
        let rights = rights.map(|grant| Rights::new(grant, false, self.known));
        Ok(rights.collect())
    }
}

#[cfg(test)]
mod tests;
