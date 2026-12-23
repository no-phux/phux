//! Picking a session, pane, or creating a new session from phone navigation:
//! holding the page briefly over an existing terminal, or going straight onto
//! the switch cover on a new session or cold open.

use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::Page;
use crate::desk::Desk;
use crate::desk::phone::swipe::PICK_HOLD;

impl Desk {
    pub fn phone_session(&mut self, name: &str) {
        self.show_session(name);
        self.hold_page_for_switch();
    }

    /// A Sessions row was picked: its pane is asked for at once, and the
    /// page stays up over the old terminal until that pane can show
    /// (`Desk::settle_pick`), so Sessions never clears onto the old
    /// terminal under the new name.
    pub fn phone_pick_pane(&mut self, id: &ResourceId, session: &str) {
        self.show(id, session);
        self.hold_page_for_switch();
    }

    /// A terminal was just asked for from a page (a Sessions row, the
    /// switcher's Open): its size goes out behind it, and the page stays
    /// up a moment for it, then goes onto it or onto its stand-in.
    pub(in crate::desk::phone) fn hold_page_for_switch(&mut self) {
        // A visually dismissed native menu may still have an answer in flight.
        self.close_phone_menu();
        // Its size goes out right behind its subscription.
        if let Some(client) = self.connection.client.clone() {
            self.fit_wanted_pane(&client);
        }
        if !self.switch_pending() {
            self.close_picked_page();
            return;
        }
        let clock = self.clock;
        // With no visible grid, go straight to the new cover. An older
        // cover's deadline must never time out this pick.
        if (self.connection.shown.is_none() || self.switch_covers())
            && let Some(covered) = self.covering(clock)
        {
            if let Some(phone) = &mut self.phone {
                phone.swipe.switch.picked = None;
                phone.swipe.switch.covered = Some(covered);
            }
            self.close_picked_page();
            return;
        }
        if let Some(phone) = &mut self.phone {
            phone.swipe.switch.picked = Some(clock);
        }
    }

    /// The page a pick was made on goes: Sessions done with its search,
    /// any other as it would.
    fn close_picked_page(&mut self) {
        if self.phone_page() == Some(Page::Sessions) {
            self.close_phone_sessions_picked();
        } else {
            self.close_phone_navigation();
        }
    }

    /// The pane a picked Sessions row asked for and is waiting on, while
    /// the page stays up: its row stays pressed.
    pub fn phone_picking(&self) -> Option<&ResourceId> {
        let phone = self.phone.as_ref()?;
        phone.swipe.switch.picked?;
        self.connection.wanted.as_ref().map(|(id, _)| id)
    }

    /// Once a poll: a page held over a pick goes when its pane shows, or
    /// after [`PICK_HOLD`] onto where that pane is on its way to, never
    /// onto the old terminal. True when the page went.
    pub(in crate::desk::phone) fn settle_pick(&mut self, pending: bool, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let Some(since) = self.phone.as_ref().and_then(|p| p.swipe.switch.picked) else {
            return false;
        };
        if pending && clock - since < PICK_HOLD {
            tx.wake_after(std::time::Duration::from_secs_f64(
                PICK_HOLD - (clock - since),
            ));
            return false;
        }
        self.finish_pick_hold();
        if self.phone_page().is_some() {
            self.close_picked_page();
        }
        tx.animated();
        true
    }

    /// A newer action owns the page. Retire the delayed dismissal while
    /// still shielding the old grid until the requested pane arrives.
    pub(super) fn finish_pick_hold(&mut self) {
        let Some(phone) = &mut self.phone else { return };
        if phone.swipe.switch.picked.take().is_none() {
            return;
        }
        let covered = if self.switch_pending() {
            self.covering(self.clock)
        } else {
            None
        };
        if let Some(phone) = &mut self.phone {
            phone.swipe.switch.covered = covered;
        }
    }

    /// Let a held pick's moment pass now, as the poll would once it had.
    #[cfg(test)]
    pub(crate) fn pass_pick_hold(&mut self, tx: &mut Tx) {
        if let Some(since) = self
            .phone
            .as_mut()
            .and_then(|p| p.swipe.switch.picked.as_mut())
        {
            *since -= PICK_HOLD;
        }
        let pending = self.switch_pending();
        self.settle_pick(pending, tx);
    }

    pub fn phone_create_session(&mut self) {
        // A queued second tap can arrive after the dock was dismissed.
        // Preserve both the first request's deadline and any newer search.
        if self.session_creation_pending() {
            self.say(crate::desk::NoticeKind::Info, "Opening your new session…");
            return;
        }
        if self.phone_action_blocked(crate::keys::Shortcut::NewSession) {
            return;
        }
        let name = self
            .phone
            .as_ref()
            .map(|phone| phone.query.text.trim().to_owned());
        self.close_phone_sessions_picked();
        match name.filter(|name| !name.is_empty()) {
            Some(name) => self.create_session(name),
            None => self.new_session(),
        }
        self.cover_pending_session();
    }

    fn cover_pending_session(&mut self) {
        if !self.session_creation_pending() {
            return;
        }
        let Some(name) = self.connection.pending_session.clone() else {
            return;
        };
        self.phone_unpark();
        let clock = self.clock;
        if let Some(phone) = &mut self.phone {
            phone.swipe.switch.picked = None;
            phone.swipe.switch.covered = Some(crate::desk::phone::swipe::Covered {
                name,
                since: clock,
                cue: false,
            });
        }
    }
}
