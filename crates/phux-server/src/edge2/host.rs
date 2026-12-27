//! The host's own lists: its sessions, who is connected, what it is linked
//! to and what has yet to end.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use phux_core::block::{HostKey, Model, Session};
use phux_core::{SessionKey, Stamp};
use phux_protocol::v2 as wire;
use phux_protocol::v2::Change;

use super::convert::{self, Mismatch, same};
use super::live::Live;
use super::news::{HostChange, News};
use super::now::Now;
use super::seen::{Seen, Viewer};
use super::view::Moment;

/// What the host's lists hold beside its records.
#[derive(Debug, Clone, Default)]
pub(super) struct HostLive {
    /// Rises with every change to any of the lists.
    pub(super) count: u64,
    clients: BTreeMap<u32, wire::Kept<wire::ClientLine>>,
    links: BTreeMap<HostKey, wire::Kept<wire::HostLine>>,
}

impl Moment<'_> {
    /// The host, which is called `name`, as far as a viewer may see it.
    ///
    /// Someone from whom anything is hidden gets the sessions it may see and
    /// nothing else. The other lists name devices, machines and blocks that
    /// are the owner's business. Sessions of linked hosts are not in it yet.
    ///
    /// # Errors
    ///
    /// [`Mismatch`], which only a bug causes.
    pub fn host(&self, name: &str, viewer: &Viewer<'_>) -> Result<wire::HostView, Mismatch> {
        let model = self.model;
        let host = &self.live.host;
        let seen = Seen { model, viewer };
        let lines = model.sessions().map(|row| self.live.line(row.key, &seen));
        let lines = lines.filter_map(Result::transpose);
        let mut view = wire::HostView {
            host: convert::host(model.host()),
            server: convert::instance(self.server),
            name: name.to_owned(),
            intake: convert::session(model.intake()),
            opens: None,
            live: host.count,
            sessions: lines
                .map(|line| line.map(Into::into))
                .collect::<Result<_, _>>()?,
            hosts: Vec::new(),
            clients: Vec::new(),
            owed: Vec::new(),
            stops: Vec::new(),
            extra: wire::Extra::new(),
        };
        if viewer.sees_all() {
            view.hosts = host.links.values().cloned().collect();
            view.clients = host.clients.values().cloned().collect();
            view.owed = model.owed().map(same).collect::<Result<_, _>>()?;
            view.stops = model.stops().map(same).collect::<Result<_, _>>()?;
        }
        Ok(view)
    }

    /// The session that someone means who says no more than its name. If that
    /// is empty it is the one that they were `shown` last, else the oldest that a
    /// client shows, or the oldest with anything in it; the one that takes in the
    /// rest is the last choice.
    #[must_use]
    pub fn meant(
        &self,
        name: &str,
        viewer: &Viewer<'_>,
        shown: &[(SessionKey, Stamp)],
    ) -> Option<SessionKey> {
        let seen = Seen {
            model: self.model,
            viewer,
        };
        let sessions = self.model.sessions();
        let mut sessions = sessions.filter_map(|row| seen.session(row.key));
        if !name.is_empty() {
            return sessions.find(|one| one.name == name).map(|one| one.key);
        }
        let is_shown = |key: SessionKey| {
            let mut clients = self.live.host.clients.values();
            let key = convert::session(key);
            viewer.sees_all() && clients.any(|one| one.session == Some(key))
        };
        let last = |key: SessionKey| {
            let at = shown.iter().find(|(session, _)| *session == key);
            Reverse(at.map(|(_, at)| *at))
        };
        let rank = |one: &Session| {
            let is_intake = one.key == self.model.intake();
            let (last, is_shown) = (last(one.key), is_shown(one.key));
            (is_intake, last, !is_shown, one.created, one.key)
        };
        let filled = sessions.filter(|one| !one.tabs.is_empty());
        filled.min_by_key(|one| rank(one)).map(|one| one.key)
    }
}

impl Live {
    /// How many blocks wait for the person, of those that may call them.
    #[must_use]
    pub fn call(&self, model: &Model) -> usize {
        let told = model.blocks().filter(|block| block.is_told());
        told.filter(|block| self.blocks.get(&block.key).is_some_and(Now::waits))
            .count()
    }

    /// How many blocks work now, of those that a person has counted.
    #[must_use]
    pub fn counted_working(&self, model: &Model) -> usize {
        let counted = model.blocks().filter(|block| block.is_counted());
        counted
            .filter(|block| self.blocks.get(&block.key).is_some_and(Now::works))
            .count()
    }

    /// A session in the host's list, counting only what the viewer can see.
    pub(super) fn line(
        &self,
        key: SessionKey,
        seen: &Seen<'_>,
    ) -> Result<Option<wire::SessionLine>, Mismatch> {
        let Some(session) = seen.session(key) else {
            return Ok(None);
        };
        let (mut blocks, mut needs_you, mut unseen) = (0, 0, 0);
        for block in seen.model.blocks_of(key) {
            if !seen.viewer.sees_row(block) {
                continue;
            }
            blocks += 1;
            if !block.is_counted() {
                continue;
            }
            if let Some(now) = self.blocks.get(&block.key) {
                needs_you += u32::from(now.waits());
                unseen += u32::from(seen.viewer.is_person() && now.calls());
            }
        }
        Ok(Some(wire::SessionLine {
            host: convert::host(seen.model.host()),
            session: same(&*session)?,
            blocks,
            needs_you,
            unseen,
            shown_at: None,
        }))
    }

    /// A client connected, or shows something else.
    pub fn client(&mut self, line: wire::ClientLine) -> News {
        let line = wire::Kept::from(line);
        let id = line.client.id;
        if self.host.clients.get(&id) == Some(&line) {
            return News::default();
        }
        self.host.clients.insert(id, line.clone());
        self.own(Change::Client(line))
    }

    /// The block that has the keyboard at a client, as it said last.
    #[must_use]
    pub fn in_front_of(&self, client: u32) -> Option<wire::BlockRef> {
        self.host.clients.get(&client)?.block
    }

    /// A client left for good, and draws nothing any more.
    pub fn client_gone(&mut self, client: u32) -> News {
        self.showing.remove(&client);
        if self.host.clients.remove(&client).is_none() {
            return News::default();
        }
        self.own(Change::ClientGone { client })
    }

    /// A host was linked, or its link changed.
    pub fn link(&mut self, line: wire::HostLine) -> News {
        let line = wire::Kept::from(line);
        let host = HostKey::from_bytes(*line.host.as_bytes());
        if self.host.links.get(&host) == Some(&line) {
            return News::default();
        }
        self.host.links.insert(host, line.clone());
        self.own(Change::Host(line))
    }

    /// A host is no longer linked.
    pub fn link_gone(&mut self, host: HostKey) -> News {
        if self.host.links.remove(&host).is_none() {
            return News::default();
        }
        self.own(Change::HostGone {
            host: convert::host(host),
        })
    }

    pub(super) fn own(&mut self, change: Change) -> News {
        News {
            sessions: Vec::new(),
            host: self.stir_host(vec![HostChange::Own(Box::new(change))]),
        }
    }
}
