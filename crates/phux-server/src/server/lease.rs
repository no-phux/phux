//! Who alone may type into a block, for as long as they hold it.
//!
//! `LEASE_CLAIM` takes that right and gives it up. While a client holds it,
//! what others put into the block is refused. It ends when the holder says
//! so, when its time is up and with the block. Without a time it ends with its
//! connection; with one it goes on after that and is the principal's that took
//! it, as in 1.x: a command that takes it for a while is gone at once. One of
//! somebody else than the owner ends then when the block goes elsewhere. A person
//! can always take it, also from another person, as in 1.x. An agent can't
//! take it from a person.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use phux_core::PrincipalId;
use phux_core::Stamp;
use phux_core::actor::PrincipalKind;
use phux_core::block::{Attribution, BlockKey, Caller};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{Hold, LeaseClaim};
use phux_protocol::wire::frame::ErrorCode;
use serde::{Deserialize, Serialize};
use tokio::task::AbortHandle;

use super::host::Server;
use super::same;
use super::within;
use crate::edge::{No, whole_of};

/// Every block that only one client may type into.
#[derive(Debug, Default)]
pub(super) struct Leases {
    all: BTreeMap<BlockKey, Lease>,
    /// Counts what was taken, so that the end of an earlier one is known.
    taken: u64,
}

/// A lease that outlasts the connection of who took it.
pub(super) type Held = (BlockKey, Lease);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Lease {
    client: wire::ClientRef,
    /// Its connection is gone, and it holds for its time. From then on every
    /// client of the same principal has it, so that who took it with one
    /// command can type with the next. Until then it is that client's alone.
    is_left: bool,
    /// The owner has it, whom no block is hidden from.
    #[serde(default)]
    is_owners: bool,
    kind: PrincipalKind,
    principal: PrincipalId,
    by: Attribution,
    until: Option<Stamp>,
    number: u64,
    /// Ends it in time.
    #[serde(skip)]
    _timer: Option<Rc<Timer>>,
}

/// A task that stops when nobody needs it any more.
#[derive(Debug)]
struct Timer(AbortHandle);

impl Drop for Timer {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Leases {
    /// What this client holds while it is here.
    pub(super) fn of_client(&self, client: u32) -> Vec<BlockKey> {
        let theirs = self.all.iter();
        let theirs = theirs.filter(|(_, lease)| lease.client.id == client);
        theirs.map(|(block, _)| *block).collect()
    }

    /// Who left, and holds a block for a time.
    pub(super) fn of_who_left(&self) -> impl Iterator<Item = (BlockKey, &PrincipalId)> + '_ {
        let left = self.all.iter().filter(|(_, lease)| lease.is_left);
        left.map(|(block, lease)| (*block, &lease.principal))
    }

    pub(super) fn forget(&mut self, block: BlockKey) {
        self.all.remove(&block);
    }

    /// Those that go on when every client is gone, for the next server process.
    pub(super) fn for_a_while(&self) -> impl Iterator<Item = Held> + '_ {
        let stays = |lease: &Lease| lease.until.is_some() && lease.principal != within::principal();
        let all = self.all.iter().filter(move |(_, lease)| stays(lease));
        all.map(|(block, lease)| (*block, lease.clone()))
    }

    /// Who has it, if that is not this client.
    fn other(&self, block: BlockKey, client: u32, caller: &Caller) -> Option<&Lease> {
        let lease = self.all.get(&block)?;
        (!lease.is_of(client, caller)).then_some(lease)
    }
}

impl Lease {
    fn is_of(&self, client: u32, caller: &Caller) -> bool {
        let same = self.principal == caller.actor.principal;
        self.client.id == client || (self.is_left && same)
    }
}

/// Whether one may take it from the other.
const fn may_take(from: PrincipalKind, to: PrincipalKind) -> bool {
    to.is_human() || !from.is_human()
}

impl Server {
    /// Carry out `LEASE_CLAIM`.
    pub(super) fn lease_claim(
        &mut self,
        client: u32,
        ask: &LeaseClaim,
        now: Stamp,
    ) -> Result<(), No> {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let block = self.seen_block(one, ask.block)?.key;
        match ask.claim {
            Hold::Take => self.take_lease(block, client, one.kind, ask.for_ms, now)?,
            Hold::Release => {
                if let Some(no) = self.held_from(block, client) {
                    return Err(no);
                }
                self.end_lease(block);
            }
            Hold::Pin | Hold::Unpin | Hold::Other(_) => {
                let why = "the right to type is taken or given up, and nothing else";
                return Err(No::new(ErrorCode::InvalidCommand, "no_such_claim", why));
            }
        }
        self.done(client, ask.request_id);
        Ok(())
    }

    fn take_lease(
        &mut self,
        block: BlockKey,
        client: u32,
        kind: PrincipalKind,
        for_ms: Option<u32>,
        now: Stamp,
    ) -> Result<(), No> {
        let flavor = self.registry.flavor_of(block);
        if flavor.is_some_and(|flavor| flavor.input.is_empty()) {
            let why = "nobody can type into that block";
            return Err(No::new(ErrorCode::InvalidCommand, "no_input", why));
        }
        let other = self.leases.other(block, client, &self.caller_of(client));
        if other.is_some_and(|other| !may_take(other.kind, kind))
            && let Some(no) = self.held_from(block, client)
        {
            return Err(no);
        }
        self.leases.taken += 1;
        let number = self.leases.taken;
        // Zero is no end, as in 1.x.
        let for_ms = for_ms.filter(|ms| *ms > 0).map(u64::from);
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let by = self.caller_of(client);
        let lease = Lease {
            client: one.reference(),
            is_left: false,
            is_owners: one.rights.is_owners(),
            kind,
            by: by.attribution(),
            principal: by.actor.principal,
            until: for_ms.map(|ms| Stamp(now.as_millis().saturating_add(ms))),
            number,
            _timer: for_ms.and_then(|ms| self.lease_timer(block, number, ms)),
        };
        self.leases.all.insert(block, lease);
        self.tell_lease(block);
        Ok(())
    }

    /// Go on with one of the server process before. No client has its number
    /// any more.
    pub(super) fn hold_again(&mut self, (block, lease): Held, now: Stamp) {
        let left = lease
            .until
            .map(|at| at.as_millis().saturating_sub(now.as_millis()));
        let Some(left) = left.filter(|left| *left > 0 && self.known.block(block).is_some()) else {
            return;
        };
        self.leases.taken += 1;
        let number = self.leases.taken;
        let lease = Lease {
            client: wire::ClientRef {
                id: 0,
                name: lease.client.name.clone(),
            },
            is_left: true,
            number,
            _timer: self.lease_timer(block, number, left),
            ..lease
        };
        self.leases.all.insert(block, lease);
        self.tell_lease(block);
    }

    fn lease_timer(&self, block: BlockKey, number: u64, ms: u64) -> Option<Rc<Timer>> {
        let host = self.host()?;
        let task = tokio::task::spawn_local(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            host.with(|server, _| {
                let lease = server.leases.all.get(&block);
                if lease.is_some_and(|lease| lease.number == number) {
                    server.end_lease(block);
                }
            });
        });
        Some(Rc::new(Timer(task.abort_handle())))
    }

    /// The block whose lease goes for what is typed or answered in this one. A
    /// part of a block that nobody types into has none of its own.
    pub(super) fn leased_as(&self, block: BlockKey) -> BlockKey {
        let flavor = self.registry.flavor_of(block);
        if flavor.is_some_and(|flavor| !flavor.input.is_empty()) {
            return block;
        }
        let known = self.known.block(block);
        known.map_or(block, |block| whole_of(&self.known, block).key)
    }

    /// Why this client may not type into a block now, if it may not.
    pub(super) fn held_from(&self, block: BlockKey, client: u32) -> Option<No> {
        let lease = self.leases.other(block, client, &self.caller_of(client))?;
        let why = format!("only {} may type into it now", lease.client.name);
        let mut no = No::new(ErrorCode::InputLeaseHeld, "held", why);
        no.refusal.held_by = Some(lease.client.clone().into());
        Some(no)
    }

    /// Everyone may type into it again.
    pub(super) fn end_lease(&mut self, block: BlockKey) {
        if self.leases.all.remove(&block).is_some() {
            self.tell_lease(block);
        }
    }

    /// A client is gone, and with it what it held for no certain time.
    pub(super) fn end_leases_of(&mut self, client: u32) {
        let elsewhere = within::principal();
        let all = self.leases.all.iter_mut();
        let mut over = Vec::new();
        for (block, lease) in all.filter(|(_, lease)| lease.client.id == client) {
            lease.is_left = lease.until.is_some() && lease.principal != elsewhere;
            if !lease.is_left {
                over.push(*block);
            }
        }
        for block in over {
            self.end_lease(block);
        }
    }

    /// A block went elsewhere. Nobody can say any more whether one who is gone
    /// may type into it there, so only the owner goes on holding it.
    pub(super) fn end_lease_of_who_left(&mut self, block: BlockKey) {
        let lease = self.leases.all.get(&block);
        if lease.is_some_and(|lease| lease.is_left && !lease.is_owners) {
            self.end_lease(block);
        }
    }

    fn tell_lease(&mut self, block: BlockKey) {
        let lease = self.leases.all.get(&block).and_then(|lease| {
            let lease = wire::InputLease {
                holder: lease.client.clone().into(),
                by: same::record(&lease.by)?,
                until: lease.until.map(|at| wire::Stamp(at.as_millis())),
            };
            Some(lease.into())
        });
        let news = self.live.lease(&self.known, block, lease);
        self.announce(&news);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use phux_protocol::v2::client::{FromClient, Hello};
    use phux_protocol::v2::server::Done;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::UnixStream;
    use tokio::sync::watch;
    use tokio::task::{LocalSet, spawn_local};

    use super::PrincipalKind::{Agent, Automation, Human};
    use super::*;
    use crate::hub::SatelliteSource;
    use crate::policy::ScopedPolicy;
    use crate::server::listeners::Guests;
    use crate::server::peer::own_peer;
    use crate::server::rights::tests::guest::Tested;
    use crate::server::socket::{Entry, serve};
    use crate::server::{fixture, way};

    /// The holder still has its side open, so only a write tells that it is
    /// gone. The server's own side is shut down here: to shut down reading at
    /// the other fails a write on Linux, but macOS throws away what is written.
    #[tokio::test]
    async fn it_ends_when_the_holder_cannot_be_written_to() -> Tested {
        let (_dir, host) = fixture::a_host()?;
        let (_open, is_open) = watch::channel(true);
        let entry = Entry {
            host: host.clone(),
            guests: Guests::new(Arc::new(ScopedPolicy::local())),
            ways: way::Ways::new(SatelliteSource::new(|| Ok(Vec::new())), "ssh".into(), None),
            is_open,
        };
        let (here, mut there) = UnixStream::pair()?;
        let here = here.into_std()?;
        let side = here.try_clone()?;
        let here = UnixStream::from_std(here)?;
        let identity = own_peer(&here).ok_or("not of this user")?;
        let ends = async move {
            let served = spawn_local(serve(entry, identity, here));
            let mut hello = bytes::BytesMut::new();
            FromClient::Hello(Hello::new("a test")).encode(&mut hello)?;
            there.write_all(&hello).await?;
            assert!(there.read(&mut [0; 1024]).await? > 0);
            let block = BlockKey::from_bytes([1; 16]);
            let taken = host.with(|server, now| server.take_lease(block, 1, Human, None, now));
            assert!(taken.is_ok());
            side.shutdown(std::net::Shutdown::Write)?;
            assert!(host.with(|server, _| server.leases.all.contains_key(&block)));
            host.with(|server, _| {
                let client = server.clients.get(&1);
                let done = Done {
                    request_id: 1,
                    operation: None,
                };
                client.map(|one| one.out.say(done))
            })
            .ok_or("no client")?;
            // The client hangs up only after this.
            while host.with(|server, _| server.leases.all.contains_key(&block)) {
                tokio::task::yield_now().await;
            }
            drop(there);
            served.await?;
            Ok(())
        };
        let tasks = LocalSet::new();
        tokio::time::timeout(Duration::from_secs(30), tasks.run_until(ends)).await?
    }

    /// Everyone at the socket is a person until others can connect, so the
    /// tests from outside can't show this.
    #[test]
    fn only_a_person_takes_it_from_a_person() {
        assert!(may_take(Human, Human));
        assert!(may_take(Agent, Human));
        assert!(may_take(Agent, Automation));
        assert!(!may_take(Human, Agent));
        assert!(!may_take(Human, Automation));
    }
}
