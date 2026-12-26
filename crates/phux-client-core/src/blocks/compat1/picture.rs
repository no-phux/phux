//! A whole session as it is now, and what changed since the last one.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    BlockKey, CloseTarget, Extra, LayoutNode, PendingClose, Stack, Tab, TabKey,
};
use phux_core::{OperationId, Revision, SessionKey, Stamp};
use phux_protocol::ids::{ResourceId, ResourceKind};
use phux_protocol::wire::frame::{ArrangementDoc, EntryTarget};

use super::describe;
use super::facts::unknown;
use super::keys::{derived, instance, session_key};
use super::tabs::{Group, Layout};
use super::{Compat1, HeldBlock, HeldClose};
use crate::blocks::live::{Happened, Live};
use crate::blocks::port::{BlockRead, Change, Left, LeftWhy, Read};
use crate::blocks::{HostRead, MOST_LEFT, SessionLine};

impl Compat1 {
    /// The session a pane is in: a child is where its parent is.
    pub(super) fn session_of(&self, key: BlockKey) -> Option<SessionKey> {
        let old = self.resources.get(&key)?;
        let parent = self.parent_of(key).filter(|_| bound(old.kind));
        let old = parent
            .and_then(|key| self.resources.get(&key))
            .or(Some(old));
        old.map(|old| session_key(old.session))
    }

    fn parent_of(&self, key: BlockKey) -> Option<BlockKey> {
        let handle = self.resources.get(&key)?.live.as_ref()?;
        let parent = self.facts.get(handle)?.parent.as_ref()?;
        self.block_of(parent)
    }

    /// Whether a tab of `session` can show a block.
    pub(super) fn shows(&self, layout: &Layout, block: BlockKey) -> bool {
        let Some(entry) = layout.entry(block) else {
            return false;
        };
        match entry.target {
            EntryTarget::Member(_) => {
                let old = self.resources.get(&block);
                old.is_some_and(|old| old.kind != ResourceKind::Process)
                    && self.session_of(block) == Some(layout.session)
            }
            EntryTarget::Satellite { .. } => true,
            _ => false,
        }
    }

    /// A tab as a client sees it, if anything of it can be shown.
    pub(super) fn seen(&self, layout: &Layout, group: &Group) -> Option<LayoutNode<Stack>> {
        group.layout.retain(|block| self.shows(layout, block))
    }

    /// The layout of a session, if it was read.
    pub(super) fn layout(&self, session: SessionKey) -> Option<Layout> {
        let old = self.sessions.get(&session)?;
        let Some(key) = old.arrangement else {
            return Some(Layout::read(session, &ArrangementDoc::default()));
        };
        let value = self.arrangements.get(&key)?;
        Some(Layout::read(session, &value.document))
    }

    /// The session as it is now. `None` while its layout was not read.
    pub(super) fn picture(&self, session: SessionKey) -> Option<Read> {
        let host = self.authority?;
        let old = self.sessions.get(&session)?;
        let layout = self.layout(session)?;
        let tabs: Vec<_> = layout
            .groups
            .iter()
            .filter_map(|group| {
                Some(Tab {
                    key: group.key(session),
                    session,
                    name: group.name.as_deref().and_then(describe::name),
                    locked: group.locked,
                    layout: self.seen(&layout, group)?,
                    needs: BTreeSet::new(),
                    // 1.x counts changes to all of them together.
                    revision: Revision::FIRST,
                    extra: Extra::new(),
                })
            })
            .collect();
        let placed: BTreeSet<_> = tabs.iter().flat_map(Tab::blocks).collect();
        let order: Vec<TabKey> = tabs.iter().map(|tab| tab.key).collect();
        let here = self.members(session).filter_map(|key| {
            let mut block = describe::block(
                self.resources.get(&key)?,
                session,
                self.parent_of(key),
                host,
            );
            if placed.contains(&key) {
                block.detached = None;
            }
            Some(block)
        });
        let remote = layout
            .remote()
            .filter(|(key, _)| placed.contains(key))
            .filter_map(|(key, entry)| describe::remote(key, session, entry));
        let blocks = here.chain(remote).map(|block| BlockRead {
            live: self.live(block.key, &layout),
            block,
        });
        let blocks: Vec<_> = blocks.collect();
        Some(Read {
            host,
            server: instance(self.server.as_ref()?.instance),
            view: 0,
            live: 0,
            session: describe::session(old, order),
            tabs,
            blocks,
            closes: self.closes(session),
            left: Vec::new(),
        })
    }

    fn members(&self, session: SessionKey) -> impl Iterator<Item = BlockKey> {
        let all = self.resources.keys().copied();
        all.filter(move |key| self.session_of(*key) == Some(session))
    }

    fn live(&self, block: BlockKey, layout: &Layout) -> Live {
        let handle = self.handle_in(layout, block);
        let facts = handle.and_then(|handle| self.facts.get(&handle));
        facts.map_or_else(Live::default, |facts| {
            facts.live(&|client| self.client_name(client))
        })
    }

    fn client_name(&self, id: u32) -> String {
        let mut clients = self.clients.iter().map(|line| &line.client);
        let named = clients.find(|client| client.id == id);
        named.map_or_default(|client| client.name.clone())
    }

    /// What 1.x calls a block of this layout.
    pub(super) fn handle_in(&self, layout: &Layout, block: BlockKey) -> Option<ResourceId> {
        if let Some(old) = self.resources.get(&block) {
            return old.live.clone();
        }
        match &layout.entry(block)?.target {
            EntryTarget::Satellite { host, id } => Some(ResourceId::Satellite {
                host: host.clone(),
                id: *id,
            }),
            _ => None,
        }
    }

    /// The closes this client asked for that can still be undone. 1.x tells
    /// nobody about those of others.
    fn closes(&self, session: SessionKey) -> Vec<PendingClose> {
        let ours = self.held.iter().filter(|held| held.session == session);
        ours.flat_map(HeldClose::pending).collect()
    }

    /// The lists of the host.
    pub(super) fn lists(&self) -> Option<HostRead> {
        let host = self.authority?;
        let server = self.server.as_ref()?;
        let lines = self.sessions.values().map(|old| {
            let key = session_key(old.key);
            let picture = self.picture(key);
            let blocks = picture.as_ref().map_or(&[][..], |read| &read.blocks);
            let count = |which: &dyn Fn(&Live) -> bool| {
                let some = blocks.iter().filter(|row| which(&row.live)).count();
                u32::try_from(some).unwrap_or(u32::MAX)
            };
            let known = u32::try_from(blocks.len()).unwrap_or(u32::MAX);
            SessionLine {
                host,
                blocks: if picture.is_some() {
                    known
                } else {
                    old.members
                },
                needs_you: count(&Live::needs_you),
                unseen: count(&calls),
                shown_at: None,
                session: picture
                    .as_ref()
                    .map_or_else(|| describe::session(old, Vec::new()), |r| r.session.clone()),
            }
        });
        Some(HostRead {
            host,
            server: instance(server.instance),
            name: server.name.clone(),
            intake: self.intake?,
            live: 0,
            sessions: lines.collect(),
            // 1.x knows other hosts by name only.
            hosts: Vec::new(),
            clients: self.clients.clone(),
        })
    }

    /// Why a block is no longer in a session, if anything says so.
    pub(super) fn why_left(&self, old: &BlockRead, from: SessionKey) -> Option<Left> {
        let key = old.block.key;
        let now = self.session_of(key).filter(|to| *to != from);
        let why = match now {
            Some(to) => LeftWhy::Moved { to: Some(to) },
            None if old.block.borrowed => LeftWhy::Unshown,
            None => self.over.get(&key)?.clone(),
        };
        Some(Left {
            block: key,
            name: old.block.name.clone(),
            made_by: old.block.made_by.known.clone(),
            converses: old.block.facts.converses,
            at: self.now,
            why: why.into(),
        })
    }
}

/// Whether something is worth coming back for.
fn calls(live: &Live) -> bool {
    let what = live.unseen.as_ref().and_then(|unseen| unseen.what.known());
    matches!(what, Some(Happened::Bell | Happened::Finished))
}

const fn bound(kind: ResourceKind) -> bool {
    !matches!(kind, ResourceKind::Terminal | ResourceKind::Process)
}

impl HeldClose {
    fn pending(&self) -> Vec<PendingClose> {
        let row = |close, target| PendingClose {
            close,
            by: unknown().into(),
            target,
            asked: self.asked,
            until: self.until,
            force: false,
            extra: Extra::new(),
        };
        if let CloseTarget::Session(_) = self.target {
            return vec![row(self.close, self.target)];
        }
        // 1.x takes a tab away at once, so what was in it closes by itself.
        let blocks = self.blocks.iter();
        let one = |block: &HeldBlock| row(self.id_of(block.number), CloseTarget::Block(block.key));
        blocks.map(one).collect()
    }
}

/// What turns `old` into `new`: what is stored, then the rest.
pub(super) fn changes(old: &Read, new: &Read, left: Vec<Left>) -> (Vec<Change>, Vec<Change>) {
    let (mut stored, mut now) = (Vec::new(), Vec::new());
    if old.session != new.session {
        stored.push(Change::Session(Box::new(new.session.clone())));
    }
    for tab in &old.tabs {
        if new.tabs.iter().all(|other| other.key != tab.key) {
            stored.push(Change::TabGone(tab.key));
        }
    }
    for tab in new.tabs.iter().filter(|tab| !old.tabs.contains(tab)) {
        stored.push(Change::Tab(Box::new(tab.clone())));
    }
    let new_keys: BTreeSet<_> = new.blocks.iter().map(|row| row.block.key).collect();
    for row in &old.blocks {
        if !new_keys.contains(&row.block.key) {
            stored.push(Change::BlockGone(row.block.key));
        }
    }
    stored.extend(left.into_iter().map(|left| Change::Left(Box::new(left))));
    let was: BTreeMap<_, _> = old.blocks.iter().map(|row| (row.block.key, row)).collect();
    let fresh = Live::default();
    for row in &new.blocks {
        let old = was.get(&row.block.key);
        if old.is_none_or(|old| old.block != row.block) {
            stored.push(Change::Block(Box::new(row.block.clone())));
        }
        let old = old.map_or(&fresh, |old| &old.live);
        live_changes(row.block.key, old, &row.live, &mut now);
    }
    for close in &old.closes {
        if new.closes.iter().all(|other| other.close != close.close) {
            stored.push(Change::ClosingOver(close.close));
        }
    }
    for close in new
        .closes
        .iter()
        .filter(|close| !old.closes.contains(close))
    {
        stored.push(Change::Closing(Box::new(close.clone())));
    }
    (stored, now)
}

fn live_changes(key: BlockKey, old: &Live, new: &Live, out: &mut Vec<Change>) {
    if old.down != new.down {
        out.push(Change::Down(key, new.down.clone()));
    }
    if old.status != new.status {
        out.push(Change::Status(key, new.status.clone()));
    }
    if old.size != new.size {
        out.push(Change::Size(key, new.size.clone()));
    }
    if old.lease != new.lease {
        out.push(Change::Lease(key, new.lease.clone()));
    }
    for ask in &old.asks {
        if new.asks.iter().all(|other| other.id != ask.id) {
            out.push(Change::AskOver(key, ask.id.clone()));
        }
    }
    for ask in new.asks.iter().filter(|ask| !old.asks.contains(ask)) {
        out.push(Change::Ask(key, Box::new(ask.clone())));
    }
    if let Some(at) = new.finished.filter(|at| Some(*at) != old.finished) {
        out.push(Change::Finished(key, at));
    }
    if old.unseen != new.unseen {
        out.push(Change::Unseen(key, new.unseen.clone()));
    }
}

/// Add what left, and keep only the last.
pub(super) fn keep_left(all: &mut Vec<Left>, new: &[Left]) {
    for left in new {
        all.retain(|old| !old.is_same(left));
        all.push(left.clone());
    }
    let extra = all.len().saturating_sub(MOST_LEFT);
    all.drain(..extra);
}

/// How long after its time a close may still land.
const SLACK_MS: u64 = 5_000;

impl HeldClose {
    /// Note what became of it. False when it is over.
    pub(super) fn settle(&mut self, now: Stamp, place: impl Fn(BlockKey) -> Option<bool>) -> bool {
        if now.0 > self.until.0.saturating_add(SLACK_MS) {
            return false;
        }
        if matches!(self.target, CloseTarget::Session(_)) {
            return true;
        }
        // One that is in a tab again is wanted.
        self.blocks.retain_mut(|block| match place(block.key) {
            None => false,
            Some(true) => !block.away,
            Some(false) => {
                block.away = true;
                true
            }
        });
        !self.blocks.is_empty()
    }

    /// The names of it.
    pub(super) fn is(&self, close: OperationId) -> bool {
        close == self.close || (0..self.count).any(|at| self.id_of(at) == close)
    }

    fn id_of(&self, number: u16) -> OperationId {
        if number == 0 {
            return self.close;
        }
        let from = [self.close.as_bytes().as_slice(), &number.to_be_bytes()];
        OperationId::from_bytes(derived("close", &from))
    }
}
