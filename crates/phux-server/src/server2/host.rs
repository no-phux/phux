//! Everything the server has, and the one way to it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use phux_core::block::{Caller, Model, YOUNG_MS, Young};
use phux_core::{Actor, InstanceId, OperationId, Stamp};
use tokio::sync::Notify;

use super::answers::Answers;
use super::client::Client;
use super::keep::Stored;
use super::lease::Leases;
use super::rest::Rest;
use super::sizes::Sizes;
use super::views::Views;
use crate::creators::{ConnId, Registry, Said};
use crate::edge2::Live;
use crate::org_store::v2::{Claimed, RECEIPT_CAP, RECEIPT_HORIZON_MS};
use crate::state::now_stamp;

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
    pub(super) clients: BTreeMap<u32, Client>,
    pub(super) views: Views,
    pub(super) sizes: Sizes,
    pub(super) leases: Leases,
    pub(super) young: Young,
    /// Requests that were carried out and whose answers are lost.
    pub(super) claimed: BTreeSet<OperationId>,
    pub(super) answers: Answers,
    pub(super) last_client: u32,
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
        known: Model,
        id: InstanceId,
        name: String,
        claimed: Vec<Claimed>,
        judges_within: Duration,
    ) -> Self {
        let waits = Rc::new(Notify::new());
        let door_waits = Rc::new(Notify::new());
        let young = Young::of(&known, now_stamp());
        let server = Rc::new_cyclic(|me| {
            RefCell::new(Server {
                registry,
                known,
                live: Live::default(),
                id,
                name,
                clients: BTreeMap::new(),
                views: Views::default(),
                sizes: Sizes::default(),
                leases: Leases::default(),
                young,
                claimed: claimed.into_iter().map(|one| one.operation).collect(),
                answers: Answers::new(judges_within),
                last_client: 0,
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
        server.tell(now);
        // More than one door may be waiting. The wake loop has its own notify,
        // and is told only when it has something to retry.
        self.door_waits.notify_waiters();
        if server.registry.wakes_at(now).is_some() {
            self.waits.notify_one();
        }
        done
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

    /// Take what a creator built into the server says, until it is over.
    pub(super) async fn pump(self, creator: ConnId, said: Said) {
        while said.more().await {
            self.with(|server, now| server.registry.listen(creator, now));
        }
        self.with(|server, _| server.registry.disconnected(creator));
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
