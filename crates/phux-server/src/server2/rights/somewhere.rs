//! What a client is told of its own rights when it is greeted
//! (`HELLO_OK.may`, `HELLO_OK.held`), so that it offers nothing that is refused.
//!
//! The rights themselves are asked, in every place there is. So this can't say
//! more than they give, and nothing here grants anything.

use std::iter;

use phux_core::block::Model;
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::wire::frame::ControlClass;

use super::{Allowed, On, Rights};

/// Each class of content that a grant can name.
const CLASSES: [ControlClass; 3] = [
    ControlClass::Page,
    ControlClass::Window,
    ControlClass::Display,
];

/// Two lists that have no verb in common.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::server2) struct Somewhere {
    /// What nobody has to be asked for.
    pub(in crate::server2) may: Vec<String>,
    /// What only the owner's yes to a request gives.
    pub(in crate::server2) held: Vec<String>,
}

impl Rights {
    /// What it may do in one place at least: on the machine, in a session, with
    /// a block or with content of one class. Which block takes it is for that
    /// block to say.
    pub(in crate::server2) fn somewhere(&self, model: &Model) -> Somewhere {
        let sessions = model.sessions().map(|session| On::Session(session.key));
        let blocks = model.blocks().map(On::Block);
        let places = iter::once(On::Host).chain(sessions).chain(blocks);
        let places = places.map(|on| self.on(on));
        let classes = CLASSES.map(|class| self.scope.on(On::Host, Some(class)));
        let sum = places
            .chain(classes)
            .fold(Allowed::NOTHING, |sum, here| Allowed {
                verbs: sum.verbs.union(here.verbs),
                held: sum.held.union(here.held),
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
