//! Where a phone keeps the computer that it shows over protocol 2, and those
//! that it left while they owed something.

use std::time::Duration;

use rune::Tx;

use super::OnPhone;
use crate::desk::phone::Phone;
use crate::desk::{Desk, NoticeKind};
use crate::two::given::Given;
use crate::two::{Turn, Two};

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
    pub(super) fn computers(&mut self) -> impl Iterator<Item = &mut Two> {
        let on = self.on.iter_mut().chain(&mut self.behind);
        on.map(|on| &mut on.two).chain(&mut self.given.left)
    }
}

impl Phone {
    pub(crate) fn two(&self) -> Option<&OnPhone> {
        self.two.on.as_deref()
    }

    pub(crate) fn two_mut(&mut self) -> Option<&mut OnPhone> {
        self.two.on.as_deref_mut()
    }
}

impl Desk {
    pub(super) fn put_two(&mut self, on: Box<OnPhone>) {
        if let Some(phone) = &mut self.phone {
            phone.two.on = Some(on);
        }
    }

    pub(super) fn take_two(&mut self) -> Option<Box<OnPhone>> {
        self.phone.as_mut()?.two.on.take()
    }

    /// Ask it to say what waits at `to` once this app is closed.
    pub(in crate::desk) fn two_goes_away(&mut self, device: &str, to: serde_json::Value) -> bool {
        let Some(slot) = self.phone.as_mut().map(|phone| &mut phone.two) else {
            return false;
        };
        let paired = slot.behind.as_mut().or(slot.on.as_mut());
        paired.is_some_and(|on| on.two.goes_away(device, to))
    }

    /// Go to another computer. This one is kept while it owes something, or a
    /// close on it can be taken back ([`Self::poll_left`]).
    pub(crate) fn leave_two(&mut self) {
        self.send_decision_for_two();
        let left = self.take_two().map(|on| on.two.leave());
        if let Some(phone) = &mut self.phone {
            let behind = phone.two.behind.take().map(|on| on.two.leave());
            phone.two.given.left.extend(left.into_iter().chain(behind));
        }
    }

    /// Say what became of the things that were given to computers that are
    /// not on the screen any more.
    pub(super) fn poll_left(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let Some(phone) = &mut self.phone else {
            return false;
        };
        let given = &mut phone.two.given;
        let mut all = Turn::default();
        for two in &mut given.left {
            let turn = two.poll_left();
            all.changed |= turn.changed;
            all.refused.extend(turn.refused);
            all.unheard.extend(turn.unheard);
            all.closed = turn.closed.or(all.closed);
            all.drafts.extend(turn.drafts);
        }
        let changed = self.took_turn(all);
        let Some(phone) = &mut self.phone else {
            return changed;
        };
        let given = &mut phone.two.given;
        let undo = given.undo.filter(|(_, until)| clock < *until);
        let is_kept = |two: &Two| two.owes() || undo.is_some_and(|(undo, _)| two.closed_it(undo));
        given.left.retain(is_kept);
        if !given.left.is_empty() {
            tx.wake_after(LOOKS);
        }
        changed
    }

    /// Take back the last close, on whichever computer it was.
    pub(super) fn undo_in_two(&mut self) {
        let Some(phone) = &mut self.phone else { return };
        let slot = &mut phone.two;
        let Some((undo, _)) = slot.given.undo.take() else {
            return;
        };
        if !slot.computers().any(|two| two.take_back(undo)) {
            let words = "Not undone: that computer is not connected";
            self.say(NoticeKind::Error, words);
        }
    }
}
