//! What another session shows, before the person goes there.

use std::collections::BTreeMap;

use phux_client::blocks::State;
use phux_client_core::blocks::{Own, title};
use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::{GET_SCREEN, SCREEN_JSON, ScreenAsked};

use super::{Server, block_ref};

/// The session that is looked at, and what was read of each.
#[derive(Debug, Default)]
pub(crate) struct Peek {
    session: Option<SessionKey>,
    read: BTreeMap<SessionKey, Read>,
    /// What came and nobody took yet.
    came: Vec<(SessionKey, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    Asked(u32),
    Came,
    /// Its block has no screen, or this device may not see it.
    Refused,
}

impl Peek {
    /// What was read is of before: read it again.
    pub(super) fn forget(&mut self) {
        self.read.clear();
    }
}

impl Server {
    /// Look at a session without going there. None: it is on the screen.
    pub(crate) fn peek(&mut self, session: Option<SessionKey>) {
        if self.peek.session != session {
            self.peek.session = session;
            self.computer.peek(session);
        }
        self.read_peeked();
    }

    /// Nobody looks any more. The next look reads again.
    pub(crate) fn end_peek(&mut self) {
        self.peek(None);
        let is_open = |_: &SessionKey, read: &mut Read| matches!(read, Read::Asked(_));
        self.peek.read.retain(is_open);
    }

    /// Ask what it shows, once its records say which block that is.
    fn read_peeked(&mut self) {
        let new = |key: &SessionKey| !self.peek.read.contains_key(key);
        let Some(session) = self.peek.session.filter(new) else {
            return;
        };
        let (State::Here(welcome), Some((block, _))) =
            (self.computer.state(), self.front_of(session))
        else {
            return;
        };
        let ask = ScreenAsked {
            cells: true,
            ..ScreenAsked::default()
        };
        let ask = wire::Opaque::new(SCREEN_JSON, serde_json::to_vec(&ask).unwrap_or_default());
        let to = wire::Target::Block(block_ref(welcome.host, block));
        if let Some(number) = self.computer.read(to, GET_SCREEN, ask) {
            self.peek.read.insert(session, Read::Asked(number));
        }
    }

    /// The block that is on the screen after going there, and its title.
    pub(crate) fn front_of(&self, session: SessionKey) -> Option<(BlockKey, String)> {
        self.computer.records(|records| {
            let view = records.session(session)?;
            let block = if self.session == Some(session) {
                self.own.focused(view)?
            } else {
                let mut own = Own::new(None);
                own.settle(view);
                own.focused(view)?
            };
            Some((block, title(view, block)))
        })
    }

    /// Take an answer. `false`: the message is about something else.
    pub(super) fn hear_peek(&mut self, message: &ToClient) -> bool {
        let (number, screen) = match message {
            ToClient::BlockResult(answer) => (Some(answer.request_id), Some(&answer.result.bytes)),
            ToClient::Failed(failed) => (failed.request_id, None),
            _ => return false,
        };
        let mut read = self.peek.read.iter_mut();
        let asked = read.find(|(_, read)| number.is_some_and(|n| **read == Read::Asked(n)));
        let Some((session, read)) = asked else {
            return false;
        };
        let screen = screen.and_then(|bytes| String::from_utf8(bytes.to_vec()).ok());
        *read = if screen.is_some() {
            Read::Came
        } else {
            Read::Refused
        };
        self.peek.came.extend(screen.map(|text| (*session, text)));
        true
    }

    /// Whether what it shows can't be read.
    pub(crate) fn has_no_screen(&self, session: SessionKey) -> bool {
        self.peek.read.get(&session) == Some(&Read::Refused)
    }

    /// The screens that came since, as `GET_SCREEN` says them.
    pub(crate) fn take_screens(&mut self) -> Vec<(SessionKey, String)> {
        std::mem::take(&mut self.peek.came)
    }
}
