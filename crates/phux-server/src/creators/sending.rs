//! Sending what piled up, no faster than a creator reads.
//!
//! A creator that was away can have thousands of stops and starts waiting.
//! All at once they are more than its queue holds, and it would be cut off
//! for not reading before it had a chance to, each time it comes back.

use std::collections::VecDeque;

use phux_core::Stamp;
use phux_core::block::{BlockKey, RunId};

use super::registry::{ConnId, Registry};
use super::{Around, Keep, QUEUED_MESSAGES};

/// Room there has to be before more is sent: looking for what to send costs
/// more than sending it.
const ENOUGH: usize = QUEUED_MESSAGES / 4;

/// What waits until a creator has read more.
#[derive(Debug, Default)]
pub(super) struct Unsent {
    /// Runs it is asked to start.
    starts: VecDeque<(BlockKey, RunId)>,
    /// Something else did not fit: stops, or word that a run is free. What
    /// that is, is on record.
    pub(super) more: bool,
}

impl Unsent {
    pub(super) fn is_empty(&self) -> bool {
        self.starts.is_empty() && !self.more
    }
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// A creator took something out of its queue: go on with what waited for
    /// that. Call it after each message that was written to it. It costs
    /// nothing when nothing waits.
    pub fn read_on(&mut self, id: ConnId, now: Stamp) {
        let waits = self.conns.get(&id).is_some_and(|conn| {
            let has_room = conn.peer.room() >= ENOUGH;
            has_room && !conn.unsent.is_empty()
        });
        if waits {
            self.send_on(id, now);
        }
    }

    pub(super) fn send_on(&mut self, id: ConnId, now: Stamp) {
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.unsent.more = false;
        }
        self.deliver_stops(id);
        self.tell_released();
        while self.has_room(id) {
            let conn = self.conns.get_mut(&id);
            let next = conn.and_then(|conn| conn.unsent.starts.pop_front());
            let Some((block, run)) = next else {
                return;
            };
            self.start_now(id, block, run, now);
        }
    }

    pub(super) fn has_room(&self, id: ConnId) -> bool {
        self.conns.get(&id).is_some_and(|conn| conn.peer.room() > 0)
    }

    /// Something did not fit. It is looked for again.
    pub(super) fn send_later(&mut self, id: ConnId) {
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.unsent.more = true;
        }
    }

    /// Ask whoever holds a run to start it, in its turn.
    pub(super) fn ask_to_start(&mut self, block: BlockKey, run: RunId, now: Stamp) {
        let Some((id, _)) = self.owner(block) else {
            return;
        };
        let has_room = self.has_room(id);
        if let Some(conn) = self.conns.get_mut(&id)
            && !(has_room && conn.unsent.starts.is_empty())
        {
            conn.unsent.starts.push_back((block, run));
            return;
        }
        self.send_start(block, run, now);
    }

    /// Whether the one that holds a run was not asked to start it yet.
    pub(super) fn is_unasked(&self, block: BlockKey) -> bool {
        let owner = self.owner(block).and_then(|(id, at)| {
            let conn = self.conns.get(&id)?;
            Some(conn.unsent.starts.contains(&(block, at.run)))
        });
        owner == Some(true)
    }

    /// Send a start that waited, if it is still wanted from this creator.
    fn start_now(&mut self, id: ConnId, block: BlockKey, run: RunId, now: Stamp) {
        let owner = self.owner(block);
        if owner.is_none_or(|(owner, at)| (owner, at.run) != (id, run)) {
            return;
        }
        self.send_start(block, run, now);
        self.repeat_stop(id, block);
    }
}
