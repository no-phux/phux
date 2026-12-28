//! Lets nobody stay whose record was taken back, has run out or gives less.
//!
//! It is judged as on 1.x, by the same code. A client whose record gives less
//! than when it came has to come again: what it has open was opened with more.

use std::rc::Rc;
use std::time::Duration;

use phux_core::PrincipalId;
use phux_core::block::BlockKey;
use phux_protocol::kinds::Verb;
use tokio::sync::oneshot;

use super::host::{Host, Server};
use super::listeners::{Guests, paired};
use super::rights::{On, Rights};
use crate::policy::{ConnectionGrant, RegistryStamp, Revocation, WatchedConnection};
use crate::runtime::Watcher;
use crate::workload::is_canonical_credential_id;

/// Judge until the task is stopped: whenever someone comes, and as often as
/// 1.x looks whether a record changed.
pub(super) async fn watch(host: Host, guests: Rc<Guests>) {
    let comes = host.with(|server, _| server.comes.clone());
    let mut watcher = Watcher::new();
    loop {
        let pause = judge(&host, &mut watcher, &guests);
        let rest = async {
            match pause {
                Some(pause) => tokio::time::sleep(pause).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = comes.notified() => {}
            () = rest => {}
        }
    }
}

/// Judge everyone once. How long that holds, if there is anyone.
pub(super) fn judge(host: &Host, watcher: &mut Watcher, guests: &Guests) -> Option<Duration> {
    let (clients, left) = host.with(|server, _| (server.on_records(), server.left_on_records()));
    if clients.is_empty() && left.is_empty() {
        return None;
    }
    let (ids, proofs): (Vec<_>, Vec<_>) = clients.into_iter().unzip();
    // One that nobody depends on may be missing.
    let is_needed = !left.is_empty() || proofs.iter().any(WatchedConnection::is_on_registry);
    let registry = guests.policy.workload_registry().filter(|_| is_needed);
    // Reads files, so nothing of the server is held meanwhile.
    let (verdicts, pause) = watcher.judge(registry.as_ref(), &proofs);
    let grants = if left.is_empty() {
        None
    } else if watcher.has_given_up() {
        Some(Vec::new())
    } else {
        registry.as_deref().and_then(paired)
    };
    host.with(|server, _| {
        for (client, verdict) in ids.into_iter().zip(verdicts) {
            let link = server.clients.get(&client).and_then(|one| one.link);
            let is_over = link.is_some_and(|link| !server.has_what_it_shows(link));
            let verdict = if is_over {
                Err(Revocation::Revoked)
            } else {
                verdict
            };
            server.judged(client, verdict);
        }
        for (block, principal) in left {
            let theirs = |grants: &Vec<ConnectionGrant>| {
                let grant = grants.iter().find(|grant| *grant.principal() == principal);
                grant.is_some_and(|grant| server.types_in(grant, block))
            };
            // Records that can't be read for a moment are no verdict.
            if grants.as_ref().is_some_and(|grants| !theirs(grants)) {
                server.end_lease(block);
            }
        }
    });
    Some(pause)
}

/// Someone who went on to another computer. Of what is said there nothing is
/// known here, but the way ends with their record.
#[derive(Debug)]
pub(super) struct Passing {
    pub(super) proof: WatchedConnection,
    pub(super) ends: oneshot::Sender<Revocation>,
}

impl Server {
    /// The clients that are here on the word of a record.
    fn on_records(&self) -> Vec<(u32, WatchedConnection)> {
        let clients = self.clients.values();
        let clients = clients.filter_map(|one| Some((one.id, one.proof.clone()?)));
        let passing = self.passing.iter();
        let passing = passing.map(|(id, one)| (*id, one.proof.clone()));
        clients.chain(passing).collect()
    }

    /// What is held by those who left, and whose record can say no more of it.
    fn left_on_records(&self) -> Vec<(BlockKey, PrincipalId)> {
        let is_on_record = |of: &PrincipalId| matches!(of, PrincipalId::Credential(id) if is_canonical_credential_id(id));
        let left = self.leases.of_who_left();
        let left = left.filter(|(_, principal)| is_on_record(principal));
        left.map(|(block, of)| (block, of.clone())).collect()
    }

    fn types_in(&self, grant: &ConnectionGrant, block: BlockKey) -> bool {
        let Some(on) = self.known.block(block) else {
            return false;
        };
        let need = self.takes_in(block, Verb::Input);
        let rights = Rights::new(grant, false, &self.known);
        rights.check(&need, On::Block(on), "type into it").is_ok()
    }

    fn judged(&mut self, client: u32, verdict: Result<Option<RegistryStamp>, Revocation>) {
        match verdict {
            Err(why) => match self.passing.remove(&client) {
                Some(one) => drop(one.ends.send(why)),
                None => self.send_away(client, why),
            },
            Ok(Some(stamp)) => {
                let here = self.clients.get_mut(&client);
                let here = here.and_then(|one| one.proof.as_mut());
                let passing = self.passing.get_mut(&client);
                if let Some(proof) = here.or_else(|| passing.map(|one| &mut one.proof)) {
                    proof.grant.refresh(stamp);
                }
            }
            Ok(None) => {}
        }
    }

    /// From this step on it may do nothing, whatever it has sent already.
    fn send_away(&mut self, client: u32, why: Revocation) {
        let Some(one) = self.clients.get(&client) else {
            return;
        };
        tracing::info!(client, ?why, "its record gives a client nothing more");
        one.out.cut(why);
        for block in self.leases.of_client(client) {
            self.end_lease(block);
        }
        self.leave(client);
    }
}
