//! Deciding what waits on a computer over protocol 2. The card, and the time
//! in which a decision can be taken back, are those of 1.x.

use phux_client_runtime::approvals::Decision;

use crate::desk::phone::Phone;
use crate::desk::{Desk, HeldSend, NoticeKind};

impl Desk {
    /// Decide it on the computer where it waits. False: that is not one over
    /// protocol 2.
    pub(in crate::desk) fn decide_on_two(&mut self, id: &str, decision: Decision) -> bool {
        let on = self.phone.as_mut().and_then(Phone::two_mut);
        if let Some(on) = on.filter(|on| on.two.has_approval(id)) {
            on.two.decide(id, decision == Decision::Approve);
            return true;
        }
        let is_shown = self.shows_two();
        if is_shown {
            self.say(NoticeKind::Error, "That was already answered.");
        }
        is_shown
    }

    /// Whether the decision about it is on its way.
    pub(crate) fn is_deciding(&self, id: &str) -> bool {
        self.two().is_some_and(|two| two.is_deciding(id))
    }

    /// The person goes to another computer: a decision about this one that
    /// could still be taken back goes to this one.
    pub(super) fn send_decision_for_two(&mut self) {
        let two = self.phone.as_ref().and_then(Phone::two).map(|on| &on.two);
        let is_its = |send: &HeldSend| matches!(send, HeldSend::Decide { id, .. } if two.is_some_and(|two| two.has_approval(id)));
        if self.held_answer(is_its).is_some() {
            self.send_held_answer();
        }
    }
}
