//! [`HostView`]: every session of a host, for a sidebar or a picker.

use std::collections::BTreeMap;

use phux_core::block::{BlockRef, HostKey, Open, Session, TabKey};
use phux_core::{InstanceId, SessionKey, Stamp};
use serde::{Deserialize, Serialize};

use super::live::ClientRef;
use super::mirror::Followed;
use super::view::Step;

/// Every session a host knows, those of linked hosts included, the hosts it
/// is linked to, and who is connected. Follow it with a
/// [`Mirror<HostView>`](super::Mirror).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostView {
    host: HostKey,
    server: InstanceId,
    name: String,
    intake: SessionKey,
    live: u64,
    sessions: BTreeMap<(HostKey, SessionKey), SessionLine>,
    hosts: BTreeMap<HostKey, HostLine>,
    clients: BTreeMap<u32, ClientLine>,
}

/// A host's lists, as one read returned them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRead {
    /// The host.
    pub host: HostKey,
    /// Its server process.
    pub server: InstanceId,
    /// What the host is called.
    pub name: String,
    /// The session that takes in what names no other.
    pub intake: SessionKey,
    /// How many changes to these lists it includes, counted by that server
    /// process.
    pub live: u64,
    /// Every session.
    pub sessions: Vec<SessionLine>,
    /// Every linked host.
    pub hosts: Vec<HostLine>,
    /// Every connected client.
    pub clients: Vec<ClientLine>,
}

/// One session in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionLine {
    /// The host it is on.
    pub host: HostKey,
    /// The session.
    pub session: Session,
    /// How many blocks it has.
    pub blocks: u32,
    /// How many of them wait for a person.
    pub needs_you: u32,
    /// In how many of them something finished or rang and this person has
    /// not looked since.
    #[serde(default)]
    pub unseen: u32,
    /// When this person was last shown it. Only the first read says it.
    #[serde(default)]
    pub shown_at: Option<Stamp>,
}

/// One linked host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostLine {
    /// The host.
    pub host: HostKey,
    /// What it is called here. Only a label.
    pub name: String,
    /// How the link is.
    pub link: Open<Link>,
    /// More about that, for a person.
    pub note: Option<String>,
}

/// How a link to another host is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// It works.
    Up,
    /// The host can't be reached. Its blocks stay where they are.
    Unreachable,
    /// It speaks another protocol version.
    NeedsUpdate,
    /// The machine at that address is not the one that was there before.
    DifferentHost,
}

/// One connected client and what it last said it shows. What it left out is
/// not known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientLine {
    /// The client.
    pub client: ClientRef,
    /// The device it says it runs on.
    pub platform: Option<String>,
    /// The session it shows.
    pub session: Option<SessionKey>,
    /// The tab it shows.
    pub tab: Option<TabKey>,
    /// The block that has its keyboard.
    pub block: Option<BlockRef>,
    /// Whether that block fills its screen.
    pub zoomed: Option<bool>,
}

/// What changed in a host's lists at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostUpdate {
    /// The server process that sent it.
    pub server: InstanceId,
    /// The number it raises, [`HostRead::live`]. A gap means that one was
    /// missed.
    pub live: u64,
    /// What changed. Empty when it was nothing kept here.
    pub changes: Vec<HostChange>,
}

/// One line of a host's lists that changed, given whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostChange {
    /// A session was made or changed, or one of its counts.
    Session(Box<SessionLine>),
    /// A session is gone.
    SessionGone(HostKey, SessionKey),
    /// A linked host changed.
    Host(HostLine),
    /// A host is no longer linked.
    HostGone(HostKey),
    /// A client connected, or shows something else.
    Client(ClientLine),
    /// A client left.
    ClientGone(u32),
    /// A change that could not be read, as [`super::Change::Unknown`].
    Unknown,
}

impl HostView {
    /// The host.
    #[must_use]
    pub const fn host(&self) -> HostKey {
        self.host
    }

    /// What it is called.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The session that takes in what names no other.
    #[must_use]
    pub const fn intake(&self) -> SessionKey {
        self.intake
    }

    /// Every session: this host's own first, then each linked host's, the
    /// oldest first.
    #[must_use]
    pub fn sessions(&self) -> Vec<&SessionLine> {
        let mut lines: Vec<_> = self.sessions.values().collect();
        lines.sort_by_key(|line| (line.host != self.host, line.host, line.session.standing()));
        lines
    }

    /// One session.
    #[must_use]
    pub fn session(&self, host: HostKey, session: SessionKey) -> Option<&SessionLine> {
        self.sessions.get(&(host, session))
    }

    /// How many blocks wait for a person, everywhere.
    #[must_use]
    pub fn needs_you(&self) -> u64 {
        let lines = self.sessions.values();
        lines.map(|line| u64::from(line.needs_you)).sum()
    }

    /// In how many blocks something finished or rang unseen, everywhere.
    #[must_use]
    pub fn unseen(&self) -> u64 {
        let lines = self.sessions.values();
        lines.map(|line| u64::from(line.unseen)).sum()
    }

    /// Every linked host.
    pub fn hosts(&self) -> impl Iterator<Item = &HostLine> {
        self.hosts.values()
    }

    /// Every connected client.
    pub fn clients(&self) -> impl Iterator<Item = &ClientLine> {
        self.clients.values()
    }

    fn change(&mut self, change: HostChange) {
        match change {
            HostChange::Session(line) => {
                let key = (line.host, line.session.key);
                self.sessions.insert(key, *line);
            }
            HostChange::SessionGone(host, session) => {
                self.sessions.remove(&(host, session));
            }
            HostChange::Host(line) => {
                self.hosts.insert(line.host, line);
            }
            HostChange::HostGone(host) => {
                self.hosts.remove(&host);
            }
            HostChange::Client(line) => {
                self.clients.insert(line.client.id, line);
            }
            HostChange::ClientGone(client) => {
                self.clients.remove(&client);
            }
            HostChange::Unknown => {}
        }
    }
}

impl Followed for HostView {
    type Read = HostRead;
    type Update = HostUpdate;
    type Notes = ();

    fn from_read(read: HostRead) -> Self {
        let mut view = Self {
            host: read.host,
            server: read.server,
            name: read.name,
            intake: read.intake,
            live: read.live,
            sessions: BTreeMap::new(),
            hosts: BTreeMap::new(),
            clients: BTreeMap::new(),
        };
        let sessions = read.sessions.into_iter();
        let sessions = sessions.map(|line| HostChange::Session(Box::new(line)));
        let hosts = read.hosts.into_iter().map(HostChange::Host);
        let clients = read.clients.into_iter().map(HostChange::Client);
        for change in sessions.chain(hosts).chain(clients) {
            view.change(change);
        }
        view
    }

    fn take(&mut self, update: HostUpdate, (): &mut ()) -> Step {
        if update.server == self.server && update.live <= self.live {
            return Step::Old;
        }
        let next = update.server == self.server && update.live == self.live + 1;
        if !next || update.changes.contains(&HostChange::Unknown) {
            return Step::ReadAgain;
        }
        self.live = update.live;
        for change in update.changes {
            self.change(change);
        }
        Step::Done
    }

    fn note_since(&self, _: Option<&Self>, (): &mut ()) {}

    fn is_ahead_of(&self, read: &HostRead) -> bool {
        self.server == read.server && read.live < self.live
    }
}
