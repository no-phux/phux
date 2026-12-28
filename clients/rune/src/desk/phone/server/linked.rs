//! A computer that the one this phone is paired with has linked. It has a
//! connection of its own, which that one passes on, and its own place on the
//! screen. The paired one stays connected behind it: it says what waits once
//! the app is closed, and going back is at once.

use std::sync::Arc;
use std::time::Duration;

use phux_client::blocks::{Computer, Tries};
use phux_client_runtime::Target;
use phux_core::SessionKey;
use rune::Tx;

use super::OnPhone;
use super::version::NAME;
use crate::desk::{Desk, NoticeKind};
use crate::server::way::BlockThere;
use crate::server::{Server, Turn};

/// Longer than the server there tries, so that it can say why not.
const WITHIN: Duration = Duration::from_secs(15);

impl OnPhone {
    /// The way to a computer that this one has linked..
    fn way_to(&self, computer: &str) -> Option<Target> {
        Some(self.way()?.behind(computer.to_owned()))
    }
}

impl Desk {
    /// The computer that this phone is paired with, on the screen or behind
    /// it.
    pub(crate) fn paired_server(&self) -> Option<&Server> {
        let behind = self.phone.server.behind.as_ref();
        behind.map_or_else(|| self.server(), |on| Some(&on.server))
    }

    /// Whether one that the paired computer has linked is on the screen.
    pub(crate) const fn shows_linked(&self) -> bool {
        self.phone.server.behind.is_some()
    }

    /// The Sessions page is opened: have what is linked.
    pub(in crate::desk::phone) fn ask_linked(&mut self) {
        let phone = &mut self.phone;
        if phone.server.behind.is_some() {
            return;
        }
        if let Some(on) = phone.server_mut().filter(|on| on.aside.is_none()) {
            on.server.ask_linked();
        }
    }

    /// Go to a computer that the one on the screen has linked, to that
    /// session or where this person was last.
    pub(crate) fn open_linked(&mut self, computer: &str, session: Option<SessionKey>) {
        self.open_beyond(computer, |server| {
            if let Some(session) = session {
                server.pick_session(session);
            }
        });
    }

    /// The same, to a block there.
    pub(crate) fn open_linked_block(&mut self, (computer, session, block): BlockThere) {
        if self.shows_linked() {
            let words = format!("{computer} can't be reached from here");
            return self.say(NoticeKind::Error, words);
        }
        self.open_beyond(&computer, |server| {
            server.show_block(session, block);
        });
    }

    fn open_beyond(&mut self, computer: &str, goes: impl FnOnce(&mut Server)) {
        let on = self.on_server().filter(|_| !self.shows_linked());
        let target = on.and_then(|on| on.way_to(computer));
        let Some((target, waker)) = target.zip(self.waker.clone()) else {
            return;
        };
        let tries = Tries {
            within: WITHIN,
            ..Tries::default()
        };
        let wake = Arc::new(move || waker());
        let Ok(there) = Computer::open(target.clone(), NAME, tries, wake) else {
            return;
        };
        let mut server = Server::new(there, computer.to_owned());
        goes(&mut server);
        let mut on = OnPhone::new(server);
        on.target = Some(target);
        self.put_before(on);
    }

    /// Show `on`, with the computer on the screen behind it.
    pub(crate) fn put_before(&mut self, on: OnPhone) {
        // What was asked is about blocks that go off the screen.
        self.retire_pending();
        self.send_decision_for_server();
        let mut behind = self.take_server();
        if let Some(behind) = &mut behind {
            behind.server.rest();
        }
        self.phone.server.behind = behind;
        self.put_server(Box::new(on));
    }

    /// Back to the computer that this phone is paired with. False: it is on
    /// the screen.
    pub(crate) fn back_to_paired(&mut self) -> bool {
        let behind = self.phone.server.behind.take();
        let Some(mut behind) = behind else {
            return false;
        };
        self.retire_pending();
        self.leave_server();
        let turn = behind.server.wake();
        self.put_server(behind);
        self.took_turn(turn);
        true
    }

    /// What became of the things that were given to the one behind.
    pub(super) fn poll_behind(&mut self, tx: &mut Tx) -> bool {
        let behind = self.phone.server.behind.as_mut();
        let Some(behind) = behind else {
            return false;
        };
        let turn = behind.server.poll(None);
        behind.wakes(tx);
        // What it shows is not on the screen.
        self.took_turn(Turn {
            moved: false,
            arrived: false,
            beyond: None,
            ..turn
        })
    }
}
