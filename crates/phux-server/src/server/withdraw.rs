//! What a client had open and may not have any more, because a block went
//! where its grant does not reach.

use std::collections::BTreeSet;

use phux_core::block::{Block, BlockKey, Delta, Model, Transition};
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::{EndWhy, EventSent};
use phux_resource::creator::OutputSpec;

use super::client::Client;
use super::host::Server;
use super::rights::On;
use super::sizes::ViewId;
use crate::edge::{No, whole_of};

/// The blocks that went to another session, or out of or into reach.
fn elsewhere(before: &Model, transition: &Transition) -> Vec<BlockKey> {
    let at = |block: &Block| (block.session, block.reach);
    let puts = transition.deltas.iter().filter_map(|delta| match delta {
        Delta::PutBlock(block) => Some(block),
        _ => None,
    });
    let went = puts.filter(|now| {
        let was = before.block(now.key);
        was.is_some_and(|was| at(was) != at(now))
    });
    went.map(|block| block.key).collect()
}

impl Server {
    /// The records changed. Nobody but the owner can lose something by that.
    pub(super) fn withdraw_after(&mut self, before: &Model, transition: &Transition) {
        let puts = |delta: &Delta| matches!(delta, Delta::PutBlock(_) | Delta::DropBlock(_));
        if !transition.deltas.iter().any(puts) {
            return;
        }
        for block in elsewhere(before, transition) {
            self.end_lease_of_who_left(block);
        }
        let guests = self.clients.iter_mut();
        let guests = guests.filter(|(_, one)| !one.rights.is_owners());
        let guests: Vec<_> = guests
            .map(|(id, one)| (*id, one.rights.follow(&self.known)))
            .collect();
        for (client, sees_others) in guests {
            self.withdraw(client);
            if sees_others {
                self.read_again(client);
            }
        }
    }

    /// End what this client has open and may not have.
    pub(super) fn withdraw(&mut self, client: u32) {
        for id in self.views.of_client(client) {
            self.withdraw_view(id);
        }
        for block in self.leases.of_client(client) {
            if self.may_in(client, block, Verb::Input, "type").is_err() {
                self.end_lease(block);
            }
        }
    }

    fn withdraw_view(&mut self, id: ViewId) {
        let Some(view) = self.views.all.get(&id) else {
            return;
        };
        let block = view.block;
        if let Some(why) = self.is_over(id) {
            self.end_view(id, why, None);
        } else if self.may_in(id.0, block, Verb::Bind, "size it").is_err() {
            self.unsized_by(block, id);
        }
    }

    /// Why a view is no longer for its client, if it is not.
    fn is_over(&self, id: ViewId) -> Option<EndWhy> {
        let (one, view) = (self.clients.get(&id.0)?, self.views.all.get(&id)?);
        // The view of one that is gone is ended with it.
        let block = self.known.block(view.block)?;
        if !one.viewer().sees_row(block) {
            // Here or elsewhere: for this client there is no such block.
            return Some(EndWhy::BlockGone);
        }
        let flavor = self.registry.flavor_of(view.block)?;
        let output = flavor.output(view.output.as_str())?;
        let may = self.may_watch(one, block, output);
        may.is_err().then_some(EndWhy::NotAllowed)
    }

    /// Refuse an output to who lacks what it takes on its block, or on the one
    /// that this is a part of: it shows what goes on there.
    pub(super) fn may_watch(
        &self,
        one: &Client,
        block: &Block,
        output: &OutputSpec,
    ) -> Result<(), No> {
        let what = format!("look at {} here", output.name);
        for block in [block, whole_of(&self.known, block)] {
            one.rights.check(&output.watch, On::Block(block), &what)?;
        }
        Ok(())
    }

    /// Have a client read again all that it listens to: it sees something
    /// else now, and no change to the records says what.
    pub(super) fn read_again(&self, client: u32) {
        let Some(one) = self.clients.get(&client) else {
            return;
        };
        let host = wire::HostKey::from_bytes(*self.known.host().as_bytes());
        let viewer = one.viewer();
        let sessions = self.known.sessions().map(|session| session.key);
        let sessions = sessions.filter(|key| viewer.sees_session(*key));
        let sessions = sessions.map(|key| wire::SessionKey::from_bytes(*key.as_bytes()));
        // What it asked for by name, whether that is there for it or not.
        let named = one.wants.sessions.iter().map(|on| on.session);
        let all: BTreeSet<_> = sessions.chain(named).map(Some).chain([None]).collect();
        let missed = all.into_iter().map(|session| EventSent {
            host,
            session,
            view: None,
            live: None,
            event: Box::new(wire::Event {
                change: wire::Change::Missed.into(),
                extra: wire::Extra::new(),
            }),
            body: None,
            more: None,
            operation: None,
        });
        one.tell(missed.collect());
    }
}
