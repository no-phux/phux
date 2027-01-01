//! The server stops for good, and with it what its creators have in hand.

use std::collections::BTreeSet;

use phux_core::block::{BlockKey, RunId};
use phux_resource::creator::ToCreator;

use super::registry::how;
use super::{Around, Keep, Registry};

impl<K: Keep, A: Around> Registry<K, A> {
    /// Tell every program that is a creator to stop what ends with this
    /// server, and give which runs that are. From here on such a run ended
    /// with the server, whatever its creator says of how: its block stays, as
    /// that of a terminal does.
    ///
    /// Creators built into the server end theirs by themselves. One that is
    /// away hears nothing, as after a crash.
    pub fn leave(&mut self) -> BTreeSet<(BlockKey, RunId)> {
        let ends: Vec<_> = self.model.ends_with_server().collect();
        for (block, run) in ends {
            let owner = self.owner(block).and_then(|(id, _)| self.conns.get(&id));
            let is_program = owner.is_some_and(|conn| conn.said.is_none());
            let how = how(false);
            if is_program && self.tell(block, |at| ToCreator::BlockStop { at, how }) {
                self.leaves.insert((block, run));
            }
        }
        self.leaves.clone()
    }
}
