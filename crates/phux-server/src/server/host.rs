//! Everything the server has, and the one way to it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use phux_core::block::{Applied, BlockKey, Caller, Command, Model, Op, Opaque, YOUNG_MS, Young};
use phux_core::{Actor, FreshKeys as _, InstanceId, OperationId, Stamp};
use tokio::sync::{Notify, watch};
use tokio::time::Instant;

use super::absent::Absent;
use super::again::Read;
use super::agents::Talkers;
use super::agents::Told;
use super::answers::Answers;
use super::approvals::Approvals;
use super::awake::Awake;
use super::came::Came;
use super::client::Client;
use super::clipboard::Clipboards;
use super::closing::Closing;
use super::forwards::Forwards;
use super::handover::{Door, Waits};
use super::hooks::Did;
use super::keep::Stored;
use super::keys::Offer;
use super::lease::Leases;
use super::linked::Linked;
use super::listeners::Outside;
use super::makers::Makers;
use super::plugins::Plugins;
use super::rest::Rest;
use super::send::Sent;
use super::settings::Current;
use super::sizes::Sizes;
use super::typed_on::Gone;
use super::views::Views;
use super::watch::Passing;
use crate::creators::{Asked, ConnId, Failed, Opening, Registry, Said};
use crate::edge::Live;
use crate::hub::links::Links;
use crate::org_store::v2::{Claimed, RECEIPT_CAP, RECEIPT_HORIZON_MS};
use crate::runtime::listeners::ListenerReport;
use crate::ssh_agent::Broker;
use crate::state::{OsKeys, now_stamp};

/// The server's state. Clones are the same one.
#[derive(Debug, Clone)]
pub(super) struct Host {
    server: Rc<RefCell<Server>>,
    /// The registry may want to go on by itself.
    waits: Rc<Notify>,
    /// Doors waiting to read on, or to hear that they were let go.
    door_waits: Rc<Notify>,
}

/// See [`Host`].
#[derive(Debug)]
pub(super) struct Server {
    pub(super) registry: Registry<Stored, Rest>,
    /// The records as every client was told of them. The registry's own are
    /// ahead of it until [`Self::tell`] has caught up.
    pub(super) known: Model,
    pub(super) live: Live,
    pub(super) id: InstanceId,
    pub(super) name: String,
    pub(super) settings: Current,
    /// What the blocks that agents run in were told of them.
    pub(super) agents: Told,
    pub(super) awake: Awake,
    pub(super) absent: Absent,
    pub(super) keys: Broker<Offer>,
    pub(super) clipboards: Clipboards,
    pub(super) linked: Linked,
    /// What came along from a 1.x server, if anything did.
    pub(super) came: Option<Came>,
    pub(super) clients: BTreeMap<u32, Client>,
    /// How many of them there are, for who waits for that.
    pub(super) count: watch::Sender<usize>,
    pub(super) views: Views,
    pub(super) sizes: Sizes,
    pub(super) leases: Leases,
    pub(super) closing: Closing,
    pub(super) young: Young,
    /// What people read of blocks that they may start again.
    pub(super) read: BTreeMap<BlockKey, Read>,
    /// Requests that were carried out and whose answers are lost.
    pub(super) claimed: BTreeSet<OperationId>,
    pub(super) answers: Answers,
    pub(super) sent: Sent,
    /// What was typed on connections that are over.
    pub(super) gone: Gone,
    pub(super) approvals: Approvals,
    /// None before they are started, and when nobody wants any.
    pub(super) plugins: Option<Plugins>,
    /// What hooks heard of the server process before, until they are started.
    pub(super) heard_before: Option<Vec<Did>>,
    pub(super) last_client: u32,
    /// Someone came whose record is to be watched.
    pub(super) comes: Rc<Notify>,
    /// Those who went on to another computer on the word of a record.
    pub(super) passing: BTreeMap<u32, Passing>,
    /// Creators that are started here when they are needed.
    pub(super) makers: Makers,
    /// The programs that read the conversations of agents.
    pub(super) talkers: Arc<Talkers>,
    /// Links with computers that one of the two has to open by itself.
    pub(super) links: Option<Rc<Links>>,
    /// The ports that clients forward.
    pub(super) forwards: Forwards,
    /// Its socket.
    pub(super) at: PathBuf,
    /// Whether the owner's own tailnet devices come in without a record, once
    /// that is known.
    pub(super) tailnet_owner: Option<bool>,
    /// How others come in, unless the config is wrong.
    pub(super) outside: Option<Outside>,
    /// Where they do, and what became of each listener.
    pub(super) reached_at: ListenerReport,
    pub(super) door: Door,
    /// When somebody said that it is to be ended and started again.
    pub(super) returns: Option<Instant>,
    /// What clients say while the server is about to be replaced.
    pub(super) waiting: Option<Vec<Waits>>,
    /// Programs at the creator door, before and after they register.
    pub(super) doors: usize,
    me: Weak<RefCell<Self>>,
    waits: Rc<Notify>,
    door_waits: Rc<Notify>,
}

/// How often old answers are forgotten.
const PRUNE_EVERY: Duration = Duration::from_secs(3_600);

impl Host {
    pub(super) fn new(
        registry: Registry<Stored, Rest>,
        id: InstanceId,
        name: String,
        settings: Current,
        claimed: Vec<Claimed>,
        judges_within: Duration,
        door: Door,
    ) -> Self {
        let waits = Rc::new(Notify::new());
        let known = registry.model().clone();
        let door_waits = Rc::new(Notify::new());
        let young = Young::of(&known, now_stamp());
        let server = Rc::new_cyclic(|me| {
            RefCell::new(Server {
                registry,
                known,
                live: Live::default(),
                id,
                name,
                settings,
                agents: Told::default(),
                awake: Awake::default(),
                absent: Absent::default(),
                keys: Broker::default(),
                clipboards: Clipboards::default(),
                linked: Linked::default(),
                came: None,
                clients: BTreeMap::new(),
                count: watch::Sender::default(),
                views: Views::default(),
                sizes: Sizes::default(),
                leases: Leases::default(),
                closing: Closing::default(),
                young,
                read: BTreeMap::new(),
                claimed: claimed.into_iter().map(|one| one.operation).collect(),
                answers: Answers::new(judges_within),
                sent: Sent::default(),
                gone: Gone::default(),
                approvals: Approvals::default(),
                plugins: None,
                heard_before: None,
                last_client: 0,
                comes: Rc::default(),
                passing: BTreeMap::new(),
                makers: Makers::default(),
                talkers: Arc::default(),
                links: None,
                forwards: Forwards::default(),
                at: PathBuf::new(),
                tailnet_owner: None,
                outside: None,
                reached_at: ListenerReport::default(),
                door,
                returns: None,
                waiting: None,
                doors: 0,
                me: me.clone(),
                waits: waits.clone(),
                door_waits: door_waits.clone(),
            })
        });
        Self {
            server,
            waits,
            door_waits,
        }
    }

    /// Do one step, and tell everyone what it changed.
    pub(super) fn with<R>(&self, step: impl FnOnce(&mut Server, Stamp) -> R) -> R {
        let mut server = self.server.borrow_mut();
        let now = now_stamp();
        let done = step(&mut server, now);
        server.settle_clipboards();
        server.tell(now);
        server.wait_for_due();
        // More than one door may be waiting. The wake loop has its own notify,
        // and is told only when it has something to retry.
        self.door_waits.notify_waiters();
        if server.registry.wakes_at(now).is_some() {
            self.waits.notify_one();
        }
        done
    }

    /// Whether what is recorded from now on waits for the disk, as it does at
    /// first. See [`Store::wait_for_disk`](crate::org_store::v2::Store::wait_for_disk).
    ///
    /// Programs run on when it can't be set: it is about speed, or about what
    /// is on disk when the machine fails.
    pub(super) fn wait_for_disk(&self, waits: bool) {
        let set =
            self.with(|server, _| server.registry.keep_mut().store_mut()?.wait_for_disk(waits));
        if let Err(why) = set {
            tracing::error!(%why, waits, "how the store writes can't be set");
        }
    }

    /// See [`has_room`](crate::org_store::v2::has_room).
    pub(super) fn store_has_room(&self) -> Result<(), crate::org_store::v2::Error> {
        self.with(|server, _| {
            crate::org_store::v2::has_room(server.registry.keep_mut().store_mut()?.path())
        })
    }

    /// Wait until a creator may be read again, or is gone.
    pub(super) async fn takes_more(&self, creator: ConnId) -> bool {
        loop {
            let notified = self.door_waits.notified();
            let ready = self.server.borrow().registry.takes_more(creator);
            let connected = self.server.borrow().registry.is_connected(creator);
            if !connected {
                return false;
            }
            if ready {
                return true;
            }
            notified.await;
        }
    }

    /// Wait until a step makes it so. `false`: not `within` this long.
    pub(super) async fn until(&self, within: Duration, is_so: impl Fn(&Server) -> bool) -> bool {
        tokio::time::timeout(within, self.becomes(is_so))
            .await
            .is_ok()
    }

    /// The same, however long that takes.
    pub(super) async fn becomes(&self, is_so: impl Fn(&Server) -> bool) {
        loop {
            let notified = self.door_waits.notified();
            if is_so(&self.server.borrow()) {
                return;
            }
            notified.await;
        }
    }

    /// Wait until the registry has let a creator go.
    pub(super) async fn gone(&self, creator: ConnId) {
        loop {
            let notified = self.door_waits.notified();
            let connected = self.server.borrow().registry.is_connected(creator);
            if !connected {
                return;
            }
            notified.await;
        }
    }

    /// Take what a creator built into the server says.
    pub(super) async fn pump(self, creator: ConnId, said: Said) {
        loop {
            said.more().await;
            self.with(|server, now| server.registry.listen(creator, now));
        }
    }

    /// Let the registry go on when it says so, and forget old answers.
    pub(super) async fn wake(self) {
        let mut prune = tokio::time::interval(PRUNE_EVERY);
        loop {
            let now = now_stamp();
            let wakes = self.with(|server, now| server.registry.wakes_at(now));
            let left = wakes.map(|at| at.as_millis().saturating_sub(now.as_millis()));
            let sleep = async {
                match left {
                    Some(left) => tokio::time::sleep(Duration::from_millis(left)).await,
                    None => self.waits.notified().await,
                }
            };
            tokio::select! {
                () = sleep => {}
                _ = prune.tick() => self.with(Server::prune),
            }
            if left.is_some() {
                self.with(|server, now| server.registry.retry(now));
            }
        }
    }
}

impl Server {
    /// The way back here for a task that waits for something.
    pub(super) fn host(&self) -> Option<Host> {
        Some(Host {
            server: self.me.upgrade()?,
            waits: self.waits.clone(),
            door_waits: self.door_waits.clone(),
        })
    }

    /// Change the records as the server itself, with the options of new blocks.
    pub(super) fn settle(
        &mut self,
        op: &Op,
        options: Vec<Opaque>,
        now: Stamp,
    ) -> Result<Applied, Failed> {
        let command = Command {
            operation: OperationId::from_bytes(OsKeys.fresh()),
            op: op.clone(),
        };
        let asked = Asked {
            may: &|_, _| true,
            options,
            saved: None,
            opening: Opening::default(),
        };
        self.registry
            .request(&Caller::server(), &command, asked, now)
    }

    fn prune(&mut self, now: Stamp) {
        let ago = |ms: u64| Stamp(now.as_millis().saturating_sub(ms));
        let (before, young) = (ago(RECEIPT_HORIZON_MS), ago(YOUNG_MS));
        self.registry.prune_receipts(before, RECEIPT_CAP, young);
        self.known.prune_receipts(before, RECEIPT_CAP, young);
    }
}

/// Whoever is at this user's own socket.
pub(super) fn owner() -> Caller {
    Caller {
        actor: Actor::owner(),
        ..Caller::server()
    }
}
