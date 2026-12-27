//! Making and closing on a computer over protocol 2.

use phux_client_core::blocks::Request;
use phux_core::block::CloseTarget;
use phux_core::session_name::check_session_name;
use phux_core::{OperationId, SessionKey};

use crate::desk::phone::Phone;
use crate::desk::phone::navigation::Verb;
use crate::desk::{Desk, NoticeKind};
use crate::two::Turn;
use crate::two::changes::{Closed, UNDO_FOR};

/// The word on a close's notice.
const UNDO: &str = "Undo";

impl Desk {
    /// The dock of the Sessions page: the session that is searched for, or a
    /// new one.
    pub(crate) fn open_session_in_two(&mut self) {
        let query = self.phone.as_ref().map(|phone| phone.query.text.trim());
        let name = query.unwrap_or_default().to_owned();
        if !name.is_empty()
            && let Err(why) = check_session_name(&name)
        {
            return self.say(NoticeKind::Error, why.to_string());
        }
        if let Some(on) = self
            .phone
            .as_mut()
            .and_then(Phone::two_mut)
            .filter(|on| !on.two.is_making())
        {
            on.two.open_session(&name);
        }
    }

    pub(crate) fn open_tab_in_two(&mut self, session: SessionKey) {
        if let Some(on) = self
            .phone
            .as_mut()
            .and_then(Phone::two_mut)
            .filter(|on| !on.two.is_making())
        {
            on.two.open_tab(session);
        }
    }

    /// Whether what a menu is about is still there.
    pub(crate) fn is_in_two(&self, session: SessionKey, thing: CloseTarget) -> bool {
        let name = self.two().and_then(|two| two.name_of(session, thing));
        name.is_some()
    }

    /// A choice from the menu of a session, a tab or a block.
    pub(crate) fn verb_on_two(&mut self, session: SessionKey, thing: CloseTarget, verb: Verb) {
        match (verb, thing) {
            (Verb::Open, CloseTarget::Block(block)) => {
                self.open_block_of_two(session, block);
                self.close_phone_sessions_picked();
            }
            (Verb::Open, _) => self.open_session_of_two(session),
            (Verb::NewPane, _) => self.open_tab_in_two(session),
            (Verb::Close, _) => self.close_in_two(session, thing),
            (Verb::Rename | Verb::Fold, _) => {}
        }
    }

    /// Close it. Nobody is asked first, because it can be taken back.
    pub(crate) fn close_in_two(&mut self, session: SessionKey, thing: CloseTarget) {
        let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) else {
            return;
        };
        if let Some(name) = on.two.name_of(session, thing) {
            on.two.close(thing, name);
        }
    }

    /// Follow what was made, and offer to take back what closes.
    pub(super) fn took_changes(&mut self, turn: &mut Turn) {
        if turn.changed {
            self.end_sending();
        }
        if turn.arrived {
            self.close_phone_sessions_picked();
        }
        let computer = self
            .phone
            .as_ref()
            .and_then(Phone::two)
            .map(|on| on.two.name.clone());
        let Some((Closed { name, close }, computer)) = turn.closed.take().zip(computer) else {
            return;
        };
        self.forget_undo();
        if let Some(phone) = &mut self.phone {
            phone.two.given.undo = Some((computer, close));
        }
        let secs = f64::from(UNDO_FOR);
        self.offer_for(
            secs,
            format!("Closed {name}"),
            UNDO,
            Self::undo_in_two,
            None,
        );
    }

    fn undo_in_two(&mut self) {
        let Some((computer, close)) = self.take_undo() else {
            return;
        };
        if let Some(on) = self
            .phone
            .as_mut()
            .and_then(Phone::two_mut)
            .filter(|on| on.two.name == computer)
        {
            return on.two.change(Request::undo_close(Some(close)));
        }
        let words = format!("Not undone: go back to {computer} first");
        self.say(NoticeKind::Error, words);
    }

    fn take_undo(&mut self) -> Option<(String, OperationId)> {
        self.phone.as_mut()?.two.given.undo.take()
    }

    /// Only the last close has a button, so that it takes back that one.
    fn forget_undo(&mut self) {
        if self.take_undo().is_some() {
            self.dismiss_notices(|notice| notice.action.is_some_and(|(word, _)| word == UNDO));
        }
    }
}
