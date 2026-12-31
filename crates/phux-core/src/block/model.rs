//! [`Model`]: one host's records, and where each block is.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::ids::{Alias, BlockRef, HostKey};
use super::index::Index;
use super::layout::{LayoutNode, Side, Stack};
use super::map::Map;
use super::names::{CreatorName, ExternalId};
use super::neighbors;
use super::open::{Extra, Open};
use super::ops::Receipt;
use super::party::Reach;
use super::record::{Block, Home, Place, Why};
use super::rule::{Broken, Record, Rule};
use super::run::{CloseTarget, Owed, PendingClose, PendingStop};
use super::session::{Session, Tab};
use crate::activation::{SessionLifetime, Stamp};
use crate::keys::{BlockKey, OperationId, Revision, RunId, SessionKey, TabKey};
use crate::session::Attrs;

/// Everything stored about one host's blocks, in no particular order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rows {
    /// This host.
    pub host: HostKey,
    /// The session work with no other home goes to.
    pub intake: SessionKey,
    /// The next number a block gets. Every alias in use is lower.
    pub next_alias: Alias,
    /// Its sessions.
    pub sessions: Vec<Session>,
    /// Their tabs.
    pub tabs: Vec<Tab>,
    /// Their blocks.
    pub blocks: Vec<Block>,
    /// Closes that can still be undone.
    pub closes: Vec<PendingClose>,
    /// Closes other hosts have not confirmed.
    pub owed: Vec<Owed>,
    /// Runs that must end and whose block is gone.
    pub stops: Vec<PendingStop>,
    /// Every creator's own id ever used here, those of closed blocks
    /// included.
    pub externals: Vec<External>,
    /// First answers to requests, for retries and undo.
    pub receipts: Vec<Receipt>,
}

/// How long after its block left a creator's id may be forgotten: 90 days.
pub const FORGET_IDS_AFTER_MS: u64 = 90 * 24 * 60 * 60 * 1000;

/// The block a creator's own id names. It outlives the block, so
/// announcing the same thing again always means the same key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct External {
    /// The creator.
    pub creator: CreatorName,
    /// Its id.
    pub id: ExternalId,
    /// The block, which may be gone.
    pub block: BlockKey,
    /// When a person closed it here. It then stays closed until a person asks
    /// for it back. Absent when it is gone for any other reason: it ended or
    /// was withdrawn, and may be announced again.
    pub closed: Option<Stamp>,
    /// The last run of a block with this id that is gone. The block that
    /// comes back has the same key, so its runs count on from here: a run
    /// number never means two runs.
    #[serde(default)]
    pub last_run: Option<RunId>,
    /// The revision that block had when it went. The one that comes back goes
    /// on from it, so an old expected revision never fits by accident.
    #[serde(default)]
    pub last_revision: Option<Revision>,
    /// When its block left. Absent while it is here, and in older rows.
    #[serde(default)]
    pub left: Option<Stamp>,
    /// Its creator took it back as no longer shared. It must go on meaning the
    /// same thing: forgotten, it would look like something new.
    #[serde(default)]
    pub unshared: bool,
    /// The reach a person chose for it, which outlives the block: closing it
    /// and opening it again must not let its creator show it to more.
    #[serde(default)]
    pub reach: Option<Reach>,
    /// Another host chose its block's key and may ask for that key again.
    #[serde(default)]
    pub given: bool,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Why a block has no spot to look around from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NoPosition {
    /// No such block.
    #[error("unknown block {0}")]
    Unknown(BlockKey),
    /// It is in no tab, and neither is anything it is shown with or runs in.
    #[error("block {0} has no place")]
    NoPlace(BlockKey),
    /// It is closing, so clients no longer draw it.
    #[error("block {0} is closing")]
    Closing(BlockKey),
}

/// One host's records, checked. Pure data: no clock, no I/O.
///
/// Where a block is comes only from here ([`Self::place`]), and which blocks
/// a tab holds only from [`Tab::blocks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub(super) host: HostKey,
    pub(super) intake: SessionKey,
    pub(super) next_alias: Alias,
    pub(super) sessions: Map<SessionKey, Arc<Session>>,
    pub(super) tabs: Map<TabKey, Arc<Tab>>,
    pub(super) blocks: Map<BlockKey, Arc<Block>>,
    pub(super) closes: Map<OperationId, Arc<PendingClose>>,
    pub(super) owed: Map<(HostKey, BlockKey), Arc<Owed>>,
    pub(super) stops: Map<(BlockKey, RunId), Arc<PendingStop>>,
    pub(super) externals: Map<(CreatorName, ExternalId), Arc<External>>,
    /// First answers, by the request that got them.
    pub(super) receipts: Map<OperationId, Arc<Receipt>>,
    pub(super) index: Index,
}

impl Model {
    /// A new host: an empty intake session and nothing else.
    #[must_use]
    pub fn new(host: HostKey, intake: SessionKey, now: Stamp) -> Self {
        let session = Session {
            key: intake,
            name: crate::org::INTAKE_NAME.to_owned(),
            lifetime: SessionLifetime::Persistent,
            awaiting: false,
            place: None,
            notices: Open::default(),
            tabs: Vec::new(),
            view: 0,
            attrs: Attrs::default().into(),
            created: now,
            needs: BTreeSet::new(),
            revision: Revision::FIRST,
            extra: Extra::new(),
        };
        let mut model = Self {
            host,
            intake,
            next_alias: Alias(1),
            sessions: Map::default(),
            tabs: Map::default(),
            blocks: Map::default(),
            closes: Map::default(),
            owed: Map::default(),
            stops: Map::default(),
            externals: Map::default(),
            receipts: Map::default(),
            index: Index::default(),
        };
        model.put_session(Arc::new(session));
        model
    }

    /// The model `rows` describe, checked by the same rules as a change to
    /// it ([`Self::check`]).
    ///
    /// # Errors
    ///
    /// Every broken record, never only the first: the caller repairs each or
    /// sets it aside, and ignores none.
    pub fn load(rows: Rows) -> Result<Self, Vec<Broken>> {
        let mut twice = Twice::default();
        let mut model = Self {
            host: rows.host,
            intake: rows.intake,
            next_alias: rows.next_alias,
            sessions: twice.index(rows.sessions, |s| s.key, Record::Session),
            tabs: twice.index(rows.tabs, |t| t.key, Record::Tab),
            blocks: twice.index(rows.blocks, |b| b.key, Record::Block),
            closes: twice.index(rows.closes, |c| c.close, Record::Close),
            owed: twice.index(
                rows.owed,
                |o| (o.host, o.block),
                |(host, block)| Record::Owed { host, block },
            ),
            stops: twice.index(
                rows.stops,
                |s| (s.block, s.run.id),
                |(block, run)| Record::Stop { block, run },
            ),
            externals: twice.index(
                rows.externals,
                |e| (e.creator.clone(), e.id.clone()),
                |(creator, id)| Record::External { creator, id },
            ),
            receipts: twice.index(rows.receipts, |r| r.operation, Record::Receipt),
            index: Index::default(),
        };
        model.index = Index::of(&model);
        let mut broken = twice.broken;
        broken.extend(model.check());
        if broken.is_empty() {
            Ok(model)
        } else {
            Err(broken)
        }
    }

    /// Everything here, for a store to write.
    #[must_use]
    pub fn into_rows(self) -> Rows {
        Rows {
            host: self.host,
            intake: self.intake,
            next_alias: self.next_alias,
            sessions: plain(&self.sessions),
            tabs: plain(&self.tabs),
            blocks: plain(&self.blocks),
            closes: plain(&self.closes),
            owed: plain(&self.owed),
            stops: plain(&self.stops),
            externals: plain(&self.externals),
            receipts: plain(&self.receipts),
        }
    }

    /// This host.
    #[must_use]
    pub const fn host(&self) -> HostKey {
        self.host
    }

    /// The persistent session work with no other home goes to. It can't be
    /// closed.
    #[must_use]
    pub const fn intake(&self) -> SessionKey {
        self.intake
    }

    /// The next number a block gets.
    #[must_use]
    pub const fn next_alias(&self) -> Alias {
        self.next_alias
    }

    /// One session.
    #[must_use]
    pub fn session(&self, key: SessionKey) -> Option<&Session> {
        self.sessions.get(&key).map(Arc::as_ref)
    }

    /// Every session, by key.
    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.sessions.values().map(Arc::as_ref)
    }

    /// One tab.
    #[must_use]
    pub fn tab(&self, key: TabKey) -> Option<&Tab> {
        self.tabs.get(&key).map(Arc::as_ref)
    }

    /// Every tab, by key. A session's own order is [`Session::tabs`].
    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.values().map(Arc::as_ref)
    }

    /// One block.
    #[must_use]
    pub fn block(&self, key: BlockKey) -> Option<&Block> {
        self.blocks.get(&key).map(Arc::as_ref)
    }

    /// Every block, by key.
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.blocks.values().map(Arc::as_ref)
    }

    /// Every block of a session, in a tab or not.
    pub fn blocks_of(&self, session: SessionKey) -> impl Iterator<Item = &Block> {
        let members = self.members_of(session);
        members.filter_map(|(_, block)| self.block(block))
    }

    /// Every close that can still be undone.
    pub fn closes(&self) -> impl Iterator<Item = &PendingClose> {
        self.closes.values().map(Arc::as_ref)
    }

    /// Every run that must end and whose block is gone. The server delivers
    /// each again when it starts and when the creator registers
    /// ([`PendingStop::effect`]), until the end is reported.
    pub fn stops(&self) -> impl Iterator<Item = &PendingStop> {
        self.stops.values().map(Arc::as_ref)
    }

    /// Every close another host has not confirmed. They belong to the host,
    /// not to a session: the block is no longer in one.
    pub fn owed(&self) -> impl Iterator<Item = &Owed> {
        self.owed.values().map(Arc::as_ref)
    }

    /// What a creator's own id names, if it was ever used here.
    #[must_use]
    pub fn external(&self, creator: &CreatorName, id: &ExternalId) -> Option<&External> {
        let name = (creator.clone(), id.clone());
        self.externals.get(&name).map(Arc::as_ref)
    }

    /// The first answer to a request, while it is kept.
    #[must_use]
    pub fn receipt(&self, operation: OperationId) -> Option<&Receipt> {
        self.receipts.get(&operation).map(Arc::as_ref)
    }

    /// Forget receipts older than `before`, then the oldest beyond
    /// `keep_at_most`, but for their number none from `young` on
    /// ([`super::YOUNG_MS`]): whoever sent one may still send it again.
    /// Returns the requests forgotten: a retry of one is a new request from
    /// then on.
    pub fn prune_receipts(
        &mut self,
        before: Stamp,
        keep_at_most: usize,
        young: Stamp,
    ) -> Vec<OperationId> {
        let over = self.receipts.len().saturating_sub(keep_at_most);
        let oldest = self.receipts_by_age().enumerate();
        let pruned: Vec<_> = oldest
            .take_while(|(n, (at, _))| *at < before || (*n < over && *at < young))
            .map(|(_, (_, operation))| operation)
            .collect();
        for operation in &pruned {
            self.drop_receipt(operation);
        }
        pruned
    }

    /// The tab that holds a block, in front of its stack or not.
    #[must_use]
    pub fn tab_of(&self, key: BlockKey) -> Option<&Tab> {
        self.tab(self.tabs_with(key).next()?)
    }

    /// Where a block is.
    #[must_use]
    pub fn place(&self, key: BlockKey) -> Option<Place> {
        if let Some(detached) = &self.block(key)?.detached {
            return Some(Place::Detached(detached.known.clone()));
        }
        self.tab_of(key).map(|tab| Place::Tab(tab.key))
    }

    /// `key` and every block that lives and dies with it, `key` first.
    ///
    /// Only [`Block::bound_to`] counts. Who started a block, who it acts for
    /// and what it runs in never tie it to another's life.
    #[must_use]
    pub fn with_bound(&self, key: BlockKey) -> Vec<BlockKey> {
        let (mut all, mut seen) = (vec![key], BTreeSet::from([key]));
        let mut at = 0;
        while let Some(parent) = all.get(at).copied() {
            all.extend(self.children_of(parent).filter(|child| seen.insert(*child)));
            at += 1;
        }
        all
    }

    /// Every block a close takes with it: what it names, what is in what it
    /// names, and what is bound to any of those. Never what one of them
    /// started.
    #[must_use]
    pub fn closed_by(&self, target: CloseTarget) -> Vec<BlockKey> {
        let named: Vec<_> = match target {
            CloseTarget::Block(key) => self.block(key).map(|block| block.key).into_iter().collect(),
            CloseTarget::Tab(key) => self.tab(key).into_iter().flat_map(Tab::blocks).collect(),
            CloseTarget::Session(key) => self.members_of(key).map(|(_, block)| block).collect(),
        };
        let (mut all, mut seen) = (Vec::new(), BTreeSet::new());
        for key in named {
            if seen.contains(&key) {
                continue;
            }
            let bound = self.with_bound(key).into_iter();
            all.extend(bound.filter(|key| seen.insert(*key)));
        }
        all
    }

    /// Whether a pending close covers a block: its own, its tab's or its
    /// session's, or one that covers a block it is bound to.
    #[must_use]
    pub fn is_closing(&self, key: BlockKey) -> bool {
        self.closed_with(key).is_some()
    }

    /// A tab as clients draw it: closing blocks collapsed, their spots kept
    /// in the stored layout for an undo. `None` for an unknown tab or when
    /// everything in it is closing.
    #[must_use]
    pub fn drawn(&self, tab: TabKey) -> Option<LayoutNode<Stack>> {
        self.tab(tab)?
            .layout
            .retain(|block| !self.is_closing(block))
    }

    /// The tab and block whose spot stands for `key`: its own, else that of
    /// the block it is shown with, else of the one it runs in.
    #[must_use]
    pub fn position(&self, key: BlockKey) -> Option<(TabKey, BlockKey)> {
        let mut seen = BTreeSet::new();
        let mut next = vec![key];
        while let Some(key) = next.pop() {
            if !seen.insert(key) {
                continue;
            }
            if let Some(tab) = self.tab_of(key) {
                return Some((tab.key, key));
            }
            let Some(block) = self.block(key) else {
                continue;
            };
            next.extend(block.runs_in.and_then(|other| self.local(other)));
            next.extend(shown_with(block));
        }
        None
    }

    /// Every stack touching one side of where `key` is, in order along it.
    /// Closing blocks are ignored. More than one block in the answer means
    /// the direction names no single one.
    ///
    /// # Errors
    ///
    /// [`NoPosition`] when `key` has nowhere to look from.
    pub fn neighbors(&self, key: BlockKey, side: Side) -> Result<Vec<Stack>, NoPosition> {
        if self.block(key).is_none() {
            return Err(NoPosition::Unknown(key));
        }
        let (tab, stands_for) = self.position(key).ok_or(NoPosition::NoPlace(key))?;
        let drawn = self.drawn(tab).ok_or(NoPosition::Closing(stands_for))?;
        let found = neighbors(&drawn, stands_for, side).ok_or(NoPosition::Closing(stands_for))?;
        Ok(found.into_iter().cloned().collect())
    }

    /// The record here that a reference names: one with its key whose home
    /// is the host it names. Another host's block has one while it is shown
    /// here.
    pub(super) fn local(&self, block: BlockRef) -> Option<BlockKey> {
        let home = match self.block(block.block)?.home {
            Home::Here => self.host,
            Home::On(host) => host,
            Home::Unmatched { .. } => return None,
        };
        (home == block.host).then_some(block.block)
    }

    /// The block `key` names, the one `next` leads to from there, and so on.
    /// Ends at a missing block or before the first repeat.
    pub(super) fn chain<'a>(
        &'a self,
        key: BlockKey,
        next: impl Fn(&Block) -> Option<BlockKey> + 'a,
    ) -> impl Iterator<Item = &'a Block> {
        let mut seen = BTreeSet::new();
        std::iter::successors(self.block(key), move |block| self.block(next(block)?))
            .take_while(move |block| seen.insert(block.key))
    }
}

/// The block whose spot a detached one is drawn in.
pub(super) fn shown_with(block: &Block) -> Option<BlockKey> {
    match block.detached.as_ref()?.why {
        Open::Known(Why::ShownWith { block }) => Some(block),
        _ => None,
    }
}

fn plain<K, V: Clone>(rows: &Map<K, Arc<V>>) -> Vec<V> {
    rows.values().map(|row| (**row).clone()).collect()
}

/// Rows indexed by key, and those that share one.
#[derive(Default)]
struct Twice {
    broken: Vec<Broken>,
}

impl Twice {
    fn index<K: Ord + Clone, V>(
        &mut self,
        rows: Vec<V>,
        key: impl Fn(&V) -> K,
        record: impl Fn(K) -> Record,
    ) -> Map<K, Arc<V>> {
        let mut index = Map::default();
        for row in rows {
            let key = key(&row);
            if index.insert(key.clone(), Arc::new(row)).is_some() {
                self.broken.push(Broken {
                    record: record(key),
                    rule: Rule::StoredTwice,
                });
            }
        }
        index
    }
}
