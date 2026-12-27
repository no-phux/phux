//! What a client is told of its own rights when it is greeted
//! (`HELLO_OK.may`, `HELLO_OK.held`), so that it offers nothing that is refused.
//!
//! The rights themselves are asked, in every place there is. So this can't say
//! more than they give, and nothing here grants anything.

use std::iter;

use phux_core::block::Model;
use phux_protocol::kinds::{Verb, Verbs};

use super::{Allowed, On, Rights};

/// Two lists that have no verb in common.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::server2) struct Somewhere {
    /// What nobody has to be asked for.
    pub(in crate::server2) may: Vec<String>,
    /// What only the owner's yes to a request gives.
    pub(in crate::server2) held: Vec<String>,
}

impl Rights {
    /// What it may do in one place at least: on the machine, in a session or
    /// with a block.
    pub(in crate::server2) fn somewhere(&self, model: &Model) -> Somewhere {
        let sessions = model.sessions().map(|session| On::Session(session.key));
        let blocks = model.blocks().map(On::Block);
        let all = iter::once(On::Host).chain(sessions).chain(blocks);
        let sum = all.fold(Allowed::NOTHING, |sum, on| {
            let here = self.on(on);
            Allowed {
                verbs: sum.verbs.union(here.verbs),
                held: sum.held.union(here.held),
            }
        });
        Somewhere {
            may: words(sum.verbs),
            held: words(sum.held.without(sum.verbs)),
        }
    }
}

fn words(verbs: Verbs) -> Vec<String> {
    let named = Verb::ALL.into_iter().filter(|verb| verbs.contains(*verb));
    named.map(|verb| verb.name().to_lowercase()).collect()
}
