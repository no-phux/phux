//! Making and closing on a computer over protocol 2.

use phux_core::SessionKey;
use phux_core::block::{CloseTarget, Side};
use phux_core::session_name::check_session_name;
use phux_protocol::v2::HostKey;

use crate::desk::phone::navigation::Verb;
use crate::desk::{Desk, NoticeKind, Renaming};
use crate::server::Turn;
use crate::server::changes::Closed;

/// The word on a close's notice.
const UNDO: &str = "Undo";

impl Desk {
    /// The dock of the Sessions page: the session that is searched for, or a
    /// new one.
    pub(crate) fn open_session_on_server(&mut self) {
        let name = self.phone.query.text.trim().to_owned();
        self.make_session_on_server(&name);
    }

    /// Go to the session of that name, or make it. No name: one that is free.
    pub(super) fn make_session_on_server(&mut self, name: &str) {
        if !name.is_empty()
            && let Err(why) = check_session_name(name)
        {
            return self.say(NoticeKind::Error, why.to_string());
        }
        if let Some(on) = self.phone.server_mut().filter(|on| !on.server.is_making()) {
            on.server.open_session(name);
        }
    }

    pub(crate) fn open_tab_on_server(&mut self, session: SessionKey) {
        if let Some(on) = self.phone.server_mut().filter(|on| !on.server.is_making()) {
            on.server.open_tab(session);
        }
    }

    /// Whether what a menu is about is still there.
    pub(crate) fn is_on_server(&self, session: SessionKey, thing: CloseTarget) -> bool {
        let name = self
            .server()
            .and_then(|server| server.name_of(session, thing));
        name.is_some()
    }

    /// A choice from the menu of a session, a tab or a block, or a command.
    pub(crate) fn verb_on_server(&mut self, session: SessionKey, thing: CloseTarget, verb: Verb) {
        match (verb, thing) {
            (Verb::Open, CloseTarget::Block(block)) => {
                self.open_block_of_server(session, block);
                self.close_phone_sessions_picked();
            }
            (Verb::Open, _) => self.open_session_of_server(session),
            (Verb::NewPane, _) => self.open_tab_on_server(session),
            (Verb::Close, _) => self.close_on_server(session, thing),
            (Verb::Rename, _) => {
                self.close_phone_navigation();
                self.rename_on_server(session, thing);
            }
            (Verb::SplitRight, _) => self.split_on_server(session, thing, Side::Right),
            (Verb::SplitDown, _) => self.split_on_server(session, thing, Side::Below),
            (Verb::Fold, _) => {}
        }
    }

    /// A shell beside a block. The phone goes there, as to a new tab.
    fn split_on_server(&mut self, session: SessionKey, thing: CloseTarget, side: Side) {
        let on = self.phone.server_mut();
        if let CloseTarget::Block(block) = thing
            && let Some(on) = on.filter(|on| !on.server.is_making())
        {
            on.server.split(session, block, side);
        }
    }

    /// Ask for a new name.
    fn rename_on_server(&mut self, session: SessionKey, thing: CloseTarget) {
        let Some(server) = self.server() else { return };
        if let Some(host) = server.host() {
            let given = server.given_name(session, thing);
            self.open_rename(Renaming::OnServer(host, session, thing), given);
        }
    }

    /// The new name goes to the computer that it was asked for, wherever the
    /// person is by now.
    pub(in crate::desk) fn renamed_on_server(
        &mut self,
        host: HostKey,
        thing: CloseTarget,
        name: &str,
    ) {
        let mut computers = self.phone.server.computers();
        let server = computers.find(|server| server.host() == Some(host));
        if let Some(server) = server {
            server.rename(thing, name);
            return;
        }
        drop(computers);
        self.say(
            NoticeKind::Error,
            "Not renamed: that computer is not connected",
        );
    }

    /// Close it. Nobody is asked first, because it can be taken back.
    pub(crate) fn close_on_server(&mut self, session: SessionKey, thing: CloseTarget) {
        let Some(on) = self.phone.server_mut() else {
            return;
        };
        if let Some(name) = on.server.name_of(session, thing) {
            on.server.close(thing, name);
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
        self.phone.server.given.undo = Some((undo, until));
        let words = format!("Closed {name}");
        self.offer_for(left, words, UNDO, Self::undo_on_server, None);
    }

    /// Only the last close has a button, so that it takes back that one.
    fn forget_undo(&mut self) {
        let undo = self.phone.server.given.undo.take();
        if undo.is_some() {
            self.dismiss_notices(|notice| notice.action.is_some_and(|(word, _)| word == UNDO));
        }
    }
}
