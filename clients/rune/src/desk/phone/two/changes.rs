//! Making and closing on a computer over protocol 2.

use phux_core::SessionKey;
use phux_core::block::{CloseTarget, Side};
use phux_core::session_name::check_session_name;
use phux_protocol::v2::HostKey;

use crate::desk::phone::Phone;
use crate::desk::phone::navigation::Verb;
use crate::desk::{Desk, NoticeKind, Renaming};
use crate::two::Turn;
use crate::two::changes::Closed;

/// The word on a close's notice.
const UNDO: &str = "Undo";

impl Desk {
    /// The dock of the Sessions page: the session that is searched for, or a
    /// new one.
    pub(crate) fn open_session_in_two(&mut self) {
        let query = self.phone.as_ref().map(|phone| phone.query.text.trim());
        let name = query.unwrap_or_default().to_owned();
        self.make_session_in_two(&name);
    }

    /// Go to the session of that name, or make it. No name: one that is free.
    pub(super) fn make_session_in_two(&mut self, name: &str) {
        if !name.is_empty()
            && let Err(why) = check_session_name(name)
        {
            return self.say(NoticeKind::Error, why.to_string());
        }
        if let Some(on) = self
            .phone
            .as_mut()
            .and_then(Phone::two_mut)
            .filter(|on| !on.two.is_making())
        {
            on.two.open_session(name);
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

    /// A choice from the menu of a session, a tab or a block, or a command.
    pub(crate) fn verb_on_two(&mut self, session: SessionKey, thing: CloseTarget, verb: Verb) {
        match (verb, thing) {
            (Verb::Open, CloseTarget::Block(block)) => {
                self.open_block_of_two(session, block);
                self.close_phone_sessions_picked();
            }
            (Verb::Open, _) => self.open_session_of_two(session),
            (Verb::NewPane, _) => self.open_tab_in_two(session),
            (Verb::Close, _) => self.close_in_two(session, thing),
            (Verb::Rename, _) => {
                self.close_phone_navigation();
                self.rename_in_two(session, thing);
            }
            (Verb::SplitRight, _) => self.split_in_two(session, thing, Side::Right),
            (Verb::SplitDown, _) => self.split_in_two(session, thing, Side::Below),
            (Verb::Fold, _) => {}
        }
    }

    /// A shell beside a block. The phone goes there, as to a new tab.
    fn split_in_two(&mut self, session: SessionKey, thing: CloseTarget, side: Side) {
        let on = self.phone.as_mut().and_then(Phone::two_mut);
        if let CloseTarget::Block(block) = thing
            && let Some(on) = on.filter(|on| !on.two.is_making())
        {
            on.two.split(session, block, side);
        }
    }

    /// Ask for a new name.
    fn rename_in_two(&mut self, session: SessionKey, thing: CloseTarget) {
        let Some(two) = self.two() else { return };
        if let Some(host) = two.host() {
            let given = two.given_name(session, thing);
            self.open_rename(Renaming::OnTwo(host, session, thing), given);
        }
    }

    /// The new name goes to the computer that it was asked for, wherever the
    /// person is by now.
    pub(in crate::desk) fn renamed_in_two(
        &mut self,
        host: HostKey,
        thing: CloseTarget,
        name: &str,
    ) {
        let slot = self.phone.as_mut().map(|phone| &mut phone.two);
        let two = slot.and_then(|slot| slot.computers().find(|two| two.host() == Some(host)));
        match two {
            Some(two) => two.rename(thing, name),
            None => self.say(
                NoticeKind::Error,
                "Not renamed: that computer is not connected",
            ),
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
        let Some(Closed { name, undo, left }) = turn.closed.take() else {
            return;
        };
        self.forget_undo();
        if left <= 0.0 {
            return self.say(NoticeKind::Info, format!("Closed {name}"));
        }
        let until = self.clock + left;
        if let Some(phone) = &mut self.phone {
            phone.two.given.undo = Some((undo, until));
        }
        let words = format!("Closed {name}");
        self.offer_for(left, words, UNDO, Self::undo_in_two, None);
    }

    /// Only the last close has a button, so that it takes back that one.
    fn forget_undo(&mut self) {
        let undo = self
            .phone
            .as_mut()
            .and_then(|phone| phone.two.given.undo.take());
        if undo.is_some() {
            self.dismiss_notices(|notice| notice.action.is_some_and(|(word, _)| word == UNDO));
        }
    }
}
