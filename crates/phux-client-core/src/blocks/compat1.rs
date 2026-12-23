//! A 1.x server, shown as one that has blocks.
//!
//! [`Compat1`] is told what a 1.x server says: its records, its arrangements,
//! and what its events and metadata say of each pane. From that it makes the
//! same [`Read`]s and [`Update`]s a 2.0 server sends. Its [`Port`] turns each
//! small [`Request`] into the commands 1.x has. It reads and writes nothing
//! itself, so every client can use it with the connection it has.
//!
//! A change to the tabs is made on the arrangement the server holds, which is
//! then written whole at the revision it had. When somebody else was faster,
//! that one is read and the same small change is made on it. So nobody's work
//! is lost, and it is refused only when what it names is gone.
//!
//! # What 1.x can't say
//!
//! It stays empty, and nothing is made up: when something was made and by
//! whom, what a terminal was started with, when an agent finished before this
//! client listened, and why a block left unless an event said so. A pane of
//! another host is [`Home::Unmatched`](phux_core::block::Home::Unmatched), and
//! still has a handle to draw it by ([`Compat1::handle`]).
//!
//! # What 1.x can't do
//!
//! It is refused as `not_on_this_server`, and nothing happens: opening several
//! blocks at once, a swap between sessions, taking another block's place, and
//! running something again with other options.
//!
//! This goes when 2.0 no longer talks to 1.x servers.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use phux_core::block::{BlockKey, CloseTarget, HostKey, Outcome as Ended};
use phux_core::{OperationId, SessionKey, Stamp};
use phux_protocol::caps::{ServerFeatureExt2Set, ServerFeatureExtSet, ServerFeatureSet};
use phux_protocol::ids::{ArrangementKey, ResourceId, ServerInstance};
use phux_protocol::wire::frame::{
    AgentEvent, ArrangementValue, CloseReason, Command, OrgFilter, OrganizationPage,
    ResourceRecord, SessionRecord,
};
use phux_protocol::wire::info::ResourceInfo;
use thiserror::Error;

use super::ask::AskAnswer;
use super::host::{ClientLine, HostRead, HostUpdate};
use super::outcome::Outcome;
use super::port::{LeftWhy, Port, Read, Rules, Showing, Update};
use super::request::Request;

mod answer;
mod command;
mod describe;
mod edit;
mod facts;
mod going;
mod keys;
mod pane;
mod picture;
mod plan;
mod tabs;
mod tell;

use facts::Facts;
use going::Going;
use keys::{block_key, session_key};

/// The server a client is connected to, from what it said first.
#[derive(Debug, Clone)]
pub struct Server1 {
    /// This run of it.
    pub instance: ServerInstance,
    /// What the host is called.
    pub name: String,
    /// The number it gave this client.
    pub client: Option<u32>,
    /// What it can do.
    pub features: ServerFeatureSet,
    /// More of that.
    pub ext: ServerFeatureExtSet,
    /// And more.
    pub ext2: ServerFeatureExt2Set,
}

/// What to send to a 1.x server.
#[derive(Debug, Clone, PartialEq)]
pub enum Send1 {
    /// Send this, and hand its answer to [`Compat1::answered`].
    Command {
        /// What it is for.
        operation: OperationId,
        /// The command.
        command: Box<Command>,
    },
    /// Set a pane's metadata. Nobody waits for the answer.
    Set {
        /// The pane.
        pane: ResourceId,
        /// The key.
        key: &'static str,
        /// The value.
        value: &'static str,
    },
    /// Delete a pane's metadata.
    Delete {
        /// The pane.
        pane: ResourceId,
        /// The key.
        key: &'static str,
    },
    /// Type an answer into the question it names and nothing else, never
    /// twice, and tell [`Compat1::typed`].
    Answer {
        /// What it is for.
        operation: OperationId,
        /// The pane that asks.
        pane: ResourceId,
        /// The question.
        ask: String,
        /// What to type.
        text: Secret,
    },
}

/// Text that is not printed: it may be a password.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// What a client hears of a 1.x server, in the words of a 2.0 one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told1 {
    /// For the [`super::Mirror`] of a session.
    Session(SessionKey, Update),
    /// For the one of the host.
    Host(HostUpdate),
    /// What became of a request.
    Outcome(Outcome),
}

/// Nothing is connected, so nothing was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("not connected")]
pub struct NotConnected;

/// A 1.x server as one that has blocks. Keep one for as long as the client
/// runs, across connections.
#[derive(Debug, Default)]
pub struct Compat1 {
    server: Option<Server1>,
    connected: bool,
    now: Stamp,

    authority: Option<HostKey>,
    intake: Option<SessionKey>,
    sessions: BTreeMap<SessionKey, SessionRecord>,
    resources: BTreeMap<BlockKey, ResourceRecord>,
    arrangements: HashMap<ArrangementKey, ArrangementValue>,
    facts: HashMap<ResourceId, Facts>,
    clients: Vec<ClientLine>,
    /// Why records that were just removed are gone.
    over: BTreeMap<BlockKey, LeftWhy>,
    held: Vec<HeldClose>,

    /// What each session was when it was last told, for those followed.
    open: BTreeMap<SessionKey, Read>,
    host: Option<HostRead>,
    /// The highest number any of them was given.
    last: u64,

    going: Vec<Going>,
    /// The receipts of changes that can be undone, the oldest first.
    receipts: Vec<going::Receipt>,
    out: Vec<Send1>,
    ended: Vec<(Outcome, Vec<SessionKey>)>,
    showing: BTreeSet<ResourceId>,
}

/// A close the server waits with.
#[derive(Debug, Clone)]
struct HeldClose {
    close: OperationId,
    session: SessionKey,
    target: CloseTarget,
    panes: Vec<ResourceId>,
    blocks: Vec<HeldBlock>,
    /// How many there were.
    count: u16,
    asked: Stamp,
    until: Stamp,
}

#[derive(Debug, Clone, Copy)]
struct HeldBlock {
    key: BlockKey,
    number: u16,
    /// It left its tab.
    away: bool,
}

/// What a client tells it.
impl Compat1 {
    /// Nothing known yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// What time it is. Say so before anything else that is told, and again
    /// about every second while [`Self::waits`].
    pub const fn clock(&mut self, now: Stamp) {
        self.now = now;
    }

    /// Whether something here ends by itself.
    #[must_use]
    pub const fn waits(&self) -> bool {
        !self.held.is_empty()
    }

    /// Connected, for the first time or again. What was asked for and can be
    /// asked again without happening twice is.
    ///
    /// Everything was missed: read the records again, and every session and
    /// the host after that.
    pub fn connected(&mut self, server: Server1) {
        let old = self.server.as_ref().map(|old| old.instance);
        if old != Some(server.instance) {
            self.facts.clear();
            self.held.clear();
        }
        self.facts.values_mut().for_each(Facts::missed);
        self.server = Some(server);
        self.connected = true;
        self.showing.clear();
        self.open.clear();
        self.host = None;
        self.ask_again();
    }

    /// The connection ended.
    pub fn lost(&mut self) {
        self.connected = false;
        self.out.clear();
        self.give_up_what_cannot_be_asked_again();
    }

    /// Every record `filter` names, all pages together.
    pub fn records(&mut self, filter: OrgFilter, page: &OrganizationPage) {
        let authority = HostKey::from_bytes(*page.authority.as_bytes());
        if self
            .authority
            .replace(authority)
            .is_some_and(|old| old != authority)
        {
            self.another_host();
        }
        if let Some(intake) = page.inbox {
            self.intake = Some(session_key(intake));
        }
        self.forget_missing(filter, page);
        for new in &page.sessions {
            self.sessions.insert(session_key(new.key), new.clone());
        }
        for new in &page.resources {
            self.resources.insert(block_key(new.key), new.clone());
        }
    }

    fn another_host(&mut self) {
        self.sessions.clear();
        self.resources.clear();
        self.arrangements.clear();
        self.receipts.clear();
        self.open.clear();
        self.host = None;
        self.give_up_all();
    }

    /// Drop what a read should have had and did not.
    fn forget_missing(&mut self, filter: OrgFilter, page: &OrganizationPage) {
        let (sessions, resources): (Vec<_>, Vec<_>) = match filter {
            OrgFilter::All => (
                self.sessions.keys().copied().collect(),
                self.resources.keys().copied().collect(),
            ),
            OrgFilter::Session(session) => {
                let members = self.resources.iter();
                let members = members.filter(|(_, old)| old.session == session);
                (
                    vec![session_key(session)],
                    members.map(|(key, _)| *key).collect(),
                )
            }
            OrgFilter::Resource(key) => (Vec::new(), vec![block_key(key)]),
            // What it leaves out may still be there.
            _ => return,
        };
        let here: BTreeSet<_> = page
            .sessions
            .iter()
            .map(|new| session_key(new.key))
            .collect();
        for key in sessions.iter().filter(|key| !here.contains(key)) {
            self.sessions.remove(key);
        }
        let here: BTreeSet<_> = page
            .resources
            .iter()
            .map(|new| block_key(new.key))
            .collect();
        for key in resources.iter().filter(|key| !here.contains(key)) {
            // It may have gone to another session, whose read comes next.
            self.forget(*key, filter == OrgFilter::All);
        }
    }

    fn forget(&mut self, key: BlockKey, for_good: bool) {
        let Some(old) = self.resources.remove(&key) else {
            return;
        };
        let handle = old.live.as_ref().or(old.finished.as_ref());
        let facts = handle.and_then(|handle| self.facts.get(handle));
        let said = facts.and_then(|facts| facts.over.clone());
        if let Some(handle) = handle.filter(|_| for_good) {
            self.facts.remove(handle);
        }
        let ended = old.activation.as_ref().and_then(describe::outcome);
        let ended = ended.filter(|how| *how != Ended::Unobserved);
        let ended = ended.map(|how| LeftWhy::Ended {
            outcome: how.into(),
        });
        if let Some(why) = said.or(ended) {
            self.over.insert(key, why);
        }
    }

    /// Arrangements that must be read ([`Command::ArrangementGet`]) before
    /// their sessions can be shown. Read one again when an event says that it
    /// changed.
    #[must_use]
    pub fn missing(&self) -> Vec<ArrangementKey> {
        let all = self.sessions.values().filter_map(|old| old.arrangement);
        all.filter(|key| !self.arrangements.contains_key(key))
            .collect()
    }

    /// An arrangement, as it was read. The newest is kept.
    pub fn arrangement(&mut self, value: ArrangementValue) {
        let newer = |old: &ArrangementValue| old.revision > value.revision;
        if !self.arrangements.get(&value.key).is_some_and(newer) {
            self.arrangements.insert(value.key, value);
        }
    }

    /// What the state snapshot says of a pane.
    pub fn info(&mut self, info: &ResourceInfo) {
        self.facts.entry(info.id.clone()).or_default().info(info);
    }

    /// A pane's metadata, as read or as it changed. `None` when the key is
    /// not set.
    pub fn metadata(&mut self, pane: &ResourceId, key: &str, value: Option<&[u8]>) {
        let now = self.now;
        let facts = self.facts.entry(pane.clone()).or_default();
        facts.metadata(key, value, now);
    }

    /// An event about a pane. Those about records only say what to read
    /// again.
    pub fn event(&mut self, pane: &ResourceId, event: &AgentEvent) {
        self.facts.entry(pane.clone()).or_default().event(event);
    }

    /// A terminal has another size.
    pub fn resized(&mut self, pane: &ResourceId, cols: u16, rows: u16) {
        let facts = self.facts.entry(pane.clone()).or_default();
        facts.resized((cols, rows));
    }

    /// A pane closed. Its record goes when it is read again.
    pub fn closed(
        &mut self,
        pane: &ResourceId,
        exit: Option<i32>,
        signal: Option<i32>,
        reason: CloseReason,
    ) {
        let how = signal.map(|signal| Ended::Signaled { signal });
        let how = how.or_else(|| exit.map(|code| Ended::Exited { code }));
        let facts = self.facts.entry(pane.clone()).or_default();
        facts.closed(how, reason);
    }

    /// Who is connected.
    pub fn clients(&mut self, clients: Vec<ClientLine>) {
        self.clients = clients;
    }
}

/// What a client asks of it.
impl Compat1 {
    /// Read a session, and follow it from now on. `None` while it is not
    /// here, or its arrangement is still [`Self::missing`].
    pub fn read(&mut self, session: SessionKey) -> Option<Read> {
        if !self.open.contains_key(&session) {
            let mut read = self.picture(session)?;
            read.view = self.next_number();
            read.live = read.view;
            read.session.view = read.view;
            self.open.insert(session, read);
        }
        self.open.get(&session).cloned()
    }

    /// One that no earlier read had, so that none is taken for an old one.
    const fn next_number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// Stop following a session.
    pub fn leave(&mut self, session: SessionKey) {
        self.open.remove(&session);
    }

    /// Read the lists of the host, and follow them from now on.
    pub fn read_host(&mut self) -> Option<HostRead> {
        if self.host.is_none() {
            let mut host = self.lists()?;
            host.live = self.next_number();
            self.host = Some(host);
        }
        self.host.clone()
    }

    /// What to send, in this order.
    pub fn outgoing(&mut self) -> Vec<Send1> {
        std::mem::take(&mut self.out)
    }

    /// What 1.x calls a block: what output, input and size go by there.
    /// `None` while it does not run.
    #[must_use]
    pub fn handle(&self, block: BlockKey) -> Option<ResourceId> {
        if let Some(old) = self.resources.get(&block) {
            return old.live.clone();
        }
        let mut sessions = self.sessions.keys();
        sessions.find_map(|session| self.handle_in(&self.layout(*session)?, block))
    }

    /// The block 1.x calls this. For a pane of another host only while a tab
    /// has it.
    #[must_use]
    pub fn block_of(&self, pane: &ResourceId) -> Option<BlockKey> {
        let mut here = self.resources.iter();
        let here = here.find(|(_, old)| old.live.as_ref() == Some(pane));
        here.map(|(key, _)| *key).or_else(|| {
            let mut sessions = self.sessions.keys().filter(|_| !pane.is_local());
            sessions.find_map(|session| {
                let layout = self.layout(*session)?;
                let mut remote = layout.remote();
                let found =
                    remote.find(|(key, _)| self.handle_in(&layout, *key).as_ref() == Some(pane));
                found.map(|(key, _)| key)
            })
        })
    }
}

impl Port for Compat1 {
    type Error = NotConnected;

    /// Neither: each client has its own dividers, and the last to resize
    /// decides.
    fn rules(&self) -> Rules {
        Rules {
            shared_dividers: false,
            one_size_owner: false,
        }
    }

    fn client(&self) -> Option<u32> {
        self.server.as_ref()?.client
    }

    fn send(&mut self, operation: OperationId, request: &Request) -> Result<(), NotConnected> {
        self.check_connected()?;
        self.start(operation, request);
        Ok(())
    }

    fn answer(&mut self, operation: OperationId, answer: &AskAnswer) -> Result<(), NotConnected> {
        self.check_connected()?;
        self.start_answer(operation, answer);
        Ok(())
    }

    fn showing(&mut self, showing: &Showing) -> Result<(), NotConnected> {
        self.check_connected()?;
        self.show(&showing.visible);
        Ok(())
    }

    fn seen(&mut self, blocks: &[(BlockKey, Stamp)]) -> Result<(), NotConnected> {
        self.check_connected()?;
        self.mark_seen(blocks);
        Ok(())
    }
}

impl Compat1 {
    const fn check_connected(&self) -> Result<(), NotConnected> {
        if self.connected {
            return Ok(());
        }
        Err(NotConnected)
    }
}
