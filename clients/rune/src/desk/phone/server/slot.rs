//! Where a phone keeps the computer that it shows over protocol 2, and those
//! that it left while they owed something.

use std::time::Duration;

use rune::Tx;

use super::OnPhone;
use crate::desk::phone::Phone;
use crate::desk::{Desk, NoticeKind};
use crate::server::given::Given;
use crate::server::{Server, Turn};

/// How often to look whether one that was left is done with: its files and its
/// Undo end by the clock, of which nothing else says anything.
const LOOKS: Duration = Duration::from_secs(1);

/// See the [module](self).
#[derive(Debug, Default)]
pub(crate) struct Slot {
    on: Option<Box<OnPhone>>,
    /// The paired computer, while one that it has linked is on the screen.
    pub(super) behind: Option<Box<OnPhone>>,
    pub(crate) given: Given,
}

impl Slot {
    /// The one on the screen, and the one behind it.
    pub(super) fn all(&self) -> impl Iterator<Item = &OnPhone> {
        let all = self.on.iter().chain(&self.behind);
        all.map(|on| &**on)
    }

    /// Those, and the ones that were left while they owed something.
    pub(super) fn computers(&mut self) -> impl Iterator<Item = &mut Server> {
        let on = self.on.iter_mut().chain(&mut self.behind);
        on.map(|on| &mut on.server).chain(&mut self.given.left)
    }
}

impl Phone {
    pub(crate) fn server(&self) -> Option<&OnPhone> {
        self.server.on.as_deref()
    }

    pub(crate) fn server_mut(&mut self) -> Option<&mut OnPhone> {
        self.server.on.as_deref_mut()
    }
}

impl Desk {
    pub(super) fn put_server(&mut self, on: Box<OnPhone>) {
        self.phone.server.on = Some(on);
    }

    pub(super) const fn take_server(&mut self) -> Option<Box<OnPhone>> {
        self.phone.server.on.take()
    }

    /// Ask it to say what waits at `to` once this app is closed.
    pub(in crate::desk) fn server_goes_away(
        &mut self,
        device: &str,
        to: serde_json::Value,
    ) -> bool {
        let slot = &mut self.phone.server;
        let paired = slot.behind.as_mut().or(slot.on.as_mut());
        paired.is_some_and(|on| on.server.goes_away(device, to))
    }

    /// Go to another computer. This one is kept while it owes something, or a
    /// close on it can be taken back ([`Self::poll_left`]).
    pub(crate) fn leave_server(&mut self) {
        self.send_decision_for_server();
        let left = self.take_server().map(|on| on.server.leave());
        let phone = &mut self.phone;
        let behind = phone.server.behind.take().map(|on| on.server.leave());
        phone
            .server
            .given
            .left
            .extend(left.into_iter().chain(behind));
    }

    /// Say what became of the things that were given to computers that are
    /// not on the screen any more.
    pub(super) fn poll_left(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let phone = &mut self.phone;
        let given = &mut phone.server.given;
        let mut all = Turn::default();
        for server in &mut given.left {
            let turn = server.poll_left();
            all.changed |= turn.changed;
            all.refused.extend(turn.refused);
            all.unheard.extend(turn.unheard);
            all.closed = turn.closed.or(all.closed);
            all.drafts.extend(turn.drafts);
        }
        let changed = self.took_turn(all);
        let phone = &mut self.phone;
        let given = &mut phone.server.given;
        let undo = given.undo.filter(|(_, until)| clock < *until);
        let is_kept =
            |server: &Server| server.owes() || undo.is_some_and(|(undo, _)| server.closed_it(undo));
        given.left.retain(is_kept);
        if !given.left.is_empty() {
            tx.wake_after(LOOKS);
        }
        changed
    }

    /// Take back the last close, on whichever computer it was.
    pub(super) fn undo_on_server(&mut self) {
        let phone = &mut self.phone;
        let slot = &mut phone.server;
        let Some((undo, _)) = slot.given.undo.take() else {
            return;
        };
        if !slot.computers().any(|server| server.take_back(undo)) {
            let words = "Not undone: that computer is not connected";
            self.say(NoticeKind::Error, words);
        }
    }
}
