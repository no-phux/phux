//! What a listener knows of a server, and what is news to it.

use std::collections::BTreeMap;

use phux_protocol::v2::server::EventSent;
use phux_protocol::v2::terminal::{self, Detail};
use phux_protocol::v2::{
    self as wire, BlockKey, Change, DataAt, LeftWhy, Open, Outcome, RunState, SessionKey, TabKey,
};
use serde_json::{Value, json};

use crate::blocks::view::unnamed;
use crate::host::{DATA_CHANGED as DATA, HostEvent};
use crate::rex::events::{event, exited};

/// Any value may be another than the one that was read.
pub(super) fn any_data() -> HostEvent {
    event(DATA, None, None, json!({}))
}

#[derive(Debug, Default)]
pub(super) struct Known {
    sessions: BTreeMap<SessionKey, Session>,
    blocks: BTreeMap<BlockKey, Block>,
    /// Counts the readings.
    reading: u32,
}

#[derive(Debug, Default)]
struct Session {
    name: String,
    tabs: BTreeMap<TabKey, String>,
    view: u64,
}

#[derive(Debug)]
struct Block {
    id: String,
    session: SessionKey,
    /// The last reading that had it.
    reading: u32,
    /// Why it left, when a reading says so.
    left: Option<Open<LeftWhy>>,
    creator: String,
    is_running: bool,
    title: Option<String>,
    directory: Option<String>,
    /// What runs in front of a terminal.
    program: Option<String>,
}

impl Block {
    fn new(block: &wire::Block, reading: u32) -> Self {
        Self {
            id: format!("block:{}", block.alias.0),
            session: block.session,
            reading,
            left: None,
            creator: block.made_by.creator.as_str().to_owned(),
            is_running: is_running(block),
            title: None,
            directory: None,
            program: None,
        }
    }

    /// One of its events. Those of a terminal have Rex's names, and the same
    /// of any other block begins with `block`.
    fn event(&self, name: &str, fields: Value) -> HostEvent {
        let is_terminal = self.creator == terminal::CREATOR;
        let of = if is_terminal { "terminal" } else { "block" };
        self.told(&format!("{of}.{name}"), fields)
    }

    fn told(&self, name: &str, fields: Value) -> HostEvent {
        event(
            name,
            Some(session_id(self.session)),
            Some(self.id.clone()),
            fields,
        )
    }

    fn ended(&mut self, outcome: Option<&Open<Outcome>>) -> Option<HostEvent> {
        let was_running = std::mem::replace(&mut self.is_running, false);
        let Some(Open::Known(Outcome::Exited { code })) = outcome else {
            return None;
        };
        was_running.then(|| self.event("child_exited", exited(*code)))
    }

    /// It is in no session any more.
    fn gone(mut self) -> Vec<HostEvent> {
        let left = self.left.take();
        let outcome = match &left {
            Some(Open::Known(LeftWhy::Ended { outcome })) => Some(outcome),
            _ => None,
        };
        let ended = self.ended(outcome);
        ended.into_iter().chain([closed(&self)]).collect()
    }

    fn status(&mut self, status: &wire::Status) -> Vec<HostEvent> {
        let mut out = Vec::new();
        if status.title.is_some() && self.title != status.title {
            self.title.clone_from(&status.title);
            out.push(self.event("title_changed", json!({ "title": self.title })));
        }
        if status.directory.is_some() && self.directory != status.directory {
            self.directory.clone_from(&status.directory);
            out.push(self.event("pwd_changed", json!({ "pwd": self.directory })));
        }
        if let Some(program) = program(status)
            && self.program.as_ref() != Some(&program)
        {
            // The first is only what to compare with.
            let is_news = self.program.is_some();
            let fields = json!({ "foreground": { "name": program } });
            self.program = Some(program);
            out.extend(is_news.then(|| self.event("process_changed", fields)));
        }
        out
    }

    /// What its creator says of its own, as `CREATOR.EVENT`.
    fn custom(&self, name: &str, body: Option<&wire::Opaque>) -> HostEvent {
        if name == terminal::BELL && self.creator == terminal::CREATOR {
            return self.event("bell", json!({}));
        }
        let read = |body: &wire::Opaque| {
            let table = serde_json::from_slice(&body.bytes).ok();
            table.filter(Value::is_object).unwrap_or_else(|| {
                let text = String::from_utf8_lossy(&body.bytes);
                json!({ "format": body.format.as_str(), "body": text })
            })
        };
        let fields = body.map_or_else(|| json!({}), read);
        self.told(&format!("{}.{name}", self.creator), fields)
    }
}

/// What runs in front, when its creator says so.
fn program(status: &wire::Status) -> Option<String> {
    let detail = serde_json::from_value::<Detail>(status.detail.clone()?).ok()?;
    Some(detail.occupant?.foreground)
}

fn is_running(block: &wire::Block) -> bool {
    let run = block.run.as_ref();
    run.is_some_and(|run| !matches!(run.state, RunState::Ended | RunState::Failed))
}

fn session_id(session: SessionKey) -> String {
    format!("session:{session}")
}

fn window_id(session: SessionKey, tab: TabKey) -> String {
    format!("window:{session}/{tab}")
}

impl Known {
    /// Everything is read again.
    pub(super) const fn begin(&mut self) {
        self.reading += 1;
    }

    /// The blocks that this reading lacks. Only once all of it is there: one
    /// that moved is in another session.
    pub(super) fn lost(&mut self) -> Vec<HostEvent> {
        let now = self.reading;
        let lost = self.blocks.extract_if(.., |_, block| block.reading != now);
        lost.flat_map(|(_, block)| block.gone()).collect()
    }

    /// What a message of the server means to a script.
    pub(super) fn hear(&mut self, sent: &EventSent) -> Vec<HostEvent> {
        if let Some(Change::Data { at, key, revision }) = sent.event.change.known() {
            let told = self.data(sent.session, at, key, *revision);
            return told.into_iter().collect();
        }
        let (Some(at), Some(change)) = (sent.session, sent.event.change.known()) else {
            return Vec::new();
        };
        let mut out = self.change(at, change, sent.body.as_ref());
        // Several changes of one request count as one.
        if let Some(view) = sent.view.filter(|_| sent.more != Some(true)) {
            out.extend(self.viewed(at, view));
        }
        out
    }

    /// `None` for a block that no script has heard of yet.
    fn data(
        &self,
        session: Option<SessionKey>,
        at: &DataAt,
        key: &str,
        revision: Option<u64>,
    ) -> Option<HostEvent> {
        let block = match at {
            DataAt::Block(block) => Some(self.blocks.get(block)?.id.clone()),
            _ => None,
        };
        let mut fields = json!({ "key": key, "revision": revision.unwrap_or(0) });
        if let (DataAt::Tab(tab), Some(session)) = (at, session) {
            fields["window_id"] = window_id(session, *tab).into();
        }
        Some(event(DATA, session.map(session_id), block, fields))
    }

    fn change(
        &mut self,
        at: SessionKey,
        change: &Change,
        body: Option<&wire::Opaque>,
    ) -> Vec<HostEvent> {
        match change {
            Change::Session(session) => self.session(session).into_iter().collect(),
            Change::SessionGone => self.session_gone(at),
            Change::Tab(tab) => self.tab(tab).into_iter().collect(),
            Change::TabGone { tab } => self.tab_gone(at, *tab).into_iter().collect(),
            Change::Block(block) => self.block(block),
            Change::BlockGone { block, left } => {
                self.block_gone(*block, left.as_ref().map(|left| &left.why))
            }
            Change::Status { block, status } => {
                let block = self.blocks.get_mut(block);
                block.map_or_default(|block| block.status(status))
            }
            Change::Custom { block, name } => {
                let block = self.blocks.get(block);
                block
                    .map(|block| block.custom(name, body))
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// A session as it is now, and what is different.
    pub(super) fn read(&mut self, view: &wire::SessionView) -> Vec<HostEvent> {
        let key = view.session.key;
        let mut out: Vec<_> = self.session(&view.session).into_iter().collect();
        out.extend(view.tabs.iter().filter_map(|tab| self.tab(tab)));
        for block in &view.blocks {
            out.extend(self.block(&block.block));
            if let (Some(status), Some(known)) =
                (&block.status, self.blocks.get_mut(&block.block.key))
            {
                out.extend(known.status(status));
            }
        }
        for left in &view.left {
            if let Some(block) = self.blocks.get_mut(&left.block) {
                block.left = Some(left.why.clone());
            }
        }
        for tab in self.tabs_not_in(view) {
            out.extend(self.tab_gone(key, tab));
        }
        out.extend(self.viewed(key, view.view));
        out
    }

    fn tabs_not_in(&self, view: &wire::SessionView) -> Vec<TabKey> {
        let is_there = |key: &TabKey| view.tabs.iter().any(|tab| tab.key == *key);
        let had = self.sessions.get(&view.session.key);
        let had = had
            .into_iter()
            .flat_map(|session| session.tabs.keys().copied());
        had.filter(|key| !is_there(key)).collect()
    }

    /// Only these sessions are still there.
    pub(super) fn only(&mut self, sessions: &[SessionKey]) -> Vec<HostEvent> {
        let mut out = Vec::new();
        while let Some(gone) = self.gone(sessions) {
            out.extend(self.unlisted(gone));
        }
        out
    }

    fn gone(&self, sessions: &[SessionKey]) -> Option<SessionKey> {
        let mut had = self.sessions.keys();
        had.find(|one| !sessions.contains(one)).copied()
    }

    fn session(&mut self, session: &wire::Session) -> Option<HostEvent> {
        let id = session_id(session.key);
        let is_new = !self.sessions.contains_key(&session.key);
        let known = self.sessions.entry(session.key).or_default();
        if known.name == session.name {
            return None;
        }
        known.name.clone_from(&session.name);
        let (name, fields) = if is_new {
            let made = json!({ "session_id": id, "label": session.name });
            ("session_created", json!({ "session": made }))
        } else {
            ("session_label_changed", json!({ "label": session.name }))
        };
        Some(event(name, Some(id), None, fields))
    }

    fn session_gone(&mut self, key: SessionKey) -> Vec<HostEvent> {
        let theirs = self.blocks.extract_if(.., |_, block| block.session == key);
        let closed = theirs.map(|(_, block)| closed(&block));
        let mut out: Vec<_> = closed.collect();
        out.extend(self.unlisted(key));
        out
    }

    fn unlisted(&mut self, key: SessionKey) -> Option<HostEvent> {
        self.sessions.remove(&key)?;
        let id = session_id(key);
        let fields = json!({ "session_id": id });
        Some(event("session_destroyed", Some(id), None, fields))
    }

    fn tab(&mut self, tab: &wire::Tab) -> Option<HostEvent> {
        let label = tab
            .name
            .clone()
            .unwrap_or_else(|| unnamed(&tab.key.to_string()));
        let known = self.sessions.entry(tab.session).or_default();
        let had = known.tabs.insert(tab.key, label.clone());
        let name = match had {
            None => "window_created",
            Some(had) if had != label => "window_label_changed",
            Some(_) => return None,
        };
        let fields = json!({ "window_id": window_id(tab.session, tab.key), "label": label });
        Some(event(name, Some(session_id(tab.session)), None, fields))
    }

    fn tab_gone(&mut self, session: SessionKey, tab: TabKey) -> Option<HostEvent> {
        self.sessions.get_mut(&session)?.tabs.remove(&tab)?;
        let fields = json!({ "window_id": window_id(session, tab) });
        Some(event(
            "window_closed",
            Some(session_id(session)),
            None,
            fields,
        ))
    }

    fn block(&mut self, block: &wire::Block) -> Vec<HostEvent> {
        let Some(known) = self.blocks.get_mut(&block.key) else {
            let new = Block::new(block, self.reading);
            let told = new.told("block_created", json!({ "block_id": new.id }));
            self.blocks.insert(block.key, new);
            return vec![told];
        };
        known.session = block.session;
        known.reading = self.reading;
        known.left = None;
        if is_running(block) {
            known.is_running = true;
            return Vec::new();
        }
        let outcome = block.run.as_ref().and_then(|run| run.outcome.as_ref());
        known.ended(outcome).into_iter().collect()
    }

    fn block_gone(&mut self, key: BlockKey, why: Option<&Open<LeftWhy>>) -> Vec<HostEvent> {
        if let Some(Open::Known(LeftWhy::Moved { to: Some(to) })) = why {
            // It comes there as it was, and may have come already.
            if let Some(block) = self.blocks.get_mut(&key) {
                block.session = *to;
            }
            return Vec::new();
        }
        let Some(mut block) = self.blocks.remove(&key) else {
            return Vec::new();
        };
        block.left = why.cloned();
        block.gone()
    }

    /// What is where in a session changed.
    fn viewed(&mut self, session: SessionKey, view: u64) -> Option<HostEvent> {
        let known = self.sessions.get_mut(&session)?;
        if std::mem::replace(&mut known.view, view) == view {
            return None;
        }
        let fields = json!({ "revision": view });
        Some(event(
            "session_view_changed",
            Some(session_id(session)),
            None,
            fields,
        ))
    }
}

fn closed(block: &Block) -> HostEvent {
    block.told("block_closed", json!({ "block_id": block.id }))
}
