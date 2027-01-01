//! One host's records laid open, with the few questions the owner's promises
//! turn on answered here and not by the model.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Alias, Block, BlockKey, CloseTarget, CreatorName, External, ExternalId, Home, HostKey, Model,
    OnEnd, Open, Owed, PendingClose, PendingStop, RunId, RunState, Session, Tab, TabKey, Why,
};
use phux_core::{OperationId, SessionKey, SessionLifetime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub host: HostKey,
    pub intake: SessionKey,
    pub next_alias: Alias,
    pub sessions: BTreeMap<SessionKey, Session>,
    pub tabs: BTreeMap<TabKey, Tab>,
    pub blocks: BTreeMap<BlockKey, Block>,
    pub closes: BTreeMap<OperationId, PendingClose>,
    pub owed: BTreeMap<(HostKey, BlockKey), Owed>,
    /// Runs that must still end and whose block is gone.
    pub stops: BTreeMap<(BlockKey, RunId), PendingStop>,
    pub externals: BTreeMap<(CreatorName, ExternalId), External>,
    /// Which tab each block is in.
    pub spots: BTreeMap<BlockKey, TabKey>,
}

impl View {
    /// `ids` are the only creators' ids anyone here uses.
    pub fn of(model: &Model, ids: &[(CreatorName, ExternalId)]) -> Self {
        let externals = ids.iter().filter_map(|name| {
            let row = model.external(&name.0, &name.1)?;
            Some((name.clone(), row.clone()))
        });
        let tabs: BTreeMap<_, _> = model.tabs().map(|t| (t.key, t.clone())).collect();
        let spots = tabs.values().flat_map(|tab| {
            let leaves = tab.layout.leaves().into_iter();
            leaves.flat_map(|leaf| leaf.blocks().iter().map(|block| (*block, tab.key)))
        });
        Self {
            host: model.host(),
            intake: model.intake(),
            next_alias: model.next_alias(),
            sessions: model.sessions().map(|s| (s.key, s.clone())).collect(),
            spots: spots.collect(),
            tabs,
            blocks: model.blocks().map(|b| (b.key, b.clone())).collect(),
            closes: model.closes().map(|c| (c.close, c.clone())).collect(),
            owed: model
                .owed()
                .map(|o| ((o.host, o.block), o.clone()))
                .collect(),
            stops: model
                .stops()
                .map(|s| ((s.block, s.run.id), s.clone()))
                .collect(),
            externals: externals.collect(),
        }
    }

    /// The blocks in a tab.
    pub fn inside(&self, tab: TabKey) -> BTreeSet<BlockKey> {
        let spots = self.spots.iter().filter(|(_, at)| **at == tab);
        spots.map(|(block, _)| *block).collect()
    }

    /// Some blocks and everything bound to them, however far down.
    pub fn with_bound(&self, mut all: BTreeSet<BlockKey>) -> BTreeSet<BlockKey> {
        loop {
            let bound = self
                .blocks
                .values()
                .filter(|block| block.bound_to.is_some_and(|parent| all.contains(&parent)));
            let more: Vec<_> = bound
                .map(|block| block.key)
                .filter(|key| !all.contains(key))
                .collect();
            if more.is_empty() {
                return all;
            }
            all.extend(more);
        }
    }

    /// Everything a close of `target` ends.
    pub fn taken_by(&self, target: CloseTarget) -> BTreeSet<BlockKey> {
        let named = match target {
            CloseTarget::Block(key) => self.blocks.contains_key(&key).then_some(key),
            CloseTarget::Tab(key) => return self.with_bound(self.inside(key)),
            CloseTarget::Session(key) => {
                let members = self.blocks.values().filter(|block| block.session == key);
                return self.with_bound(members.map(|block| block.key).collect());
            }
        };
        self.with_bound(named.into_iter().collect())
    }

    pub fn closing(&self) -> BTreeSet<BlockKey> {
        let closes = self.closes.values();
        closes
            .flat_map(|close| self.taken_by(close.target))
            .collect()
    }

    pub fn has(&self, target: CloseTarget) -> bool {
        match target {
            CloseTarget::Block(key) => self.blocks.contains_key(&key),
            CloseTarget::Tab(key) => self.tabs.contains_key(&key),
            CloseTarget::Session(key) => self.sessions.contains_key(&key),
        }
    }

    pub fn session_of(&self, target: CloseTarget) -> Option<SessionKey> {
        match target {
            CloseTarget::Block(key) => self.blocks.get(&key).map(|block| block.session),
            CloseTarget::Tab(key) => self.tabs.get(&key).map(|tab| tab.session),
            CloseTarget::Session(key) => Some(key),
        }
    }

    /// The blocks of a tab nobody is getting rid of.
    pub fn staying(&self, tab: TabKey) -> BTreeSet<BlockKey> {
        let closing = self.closing();
        let mut inside = self.inside(tab);
        inside.retain(|key| !closing.contains(key) && !self.leaves(*key));
        inside
    }

    /// What is bound to one that is leaving goes with it.
    fn leaves(&self, key: BlockKey) -> bool {
        let mut tied = self.parents(key).into_iter();
        tied.any(|key| self.blocks.get(&key).is_some_and(is_leaving))
    }

    /// Whether what is bound to `key` from now on would not stay.
    pub fn goes(&self, key: BlockKey) -> bool {
        self.closing().contains(&key) || self.leaves(key)
    }

    /// Whether an ephemeral session would have ended: only what is bound to
    /// something is left in it, or nothing.
    pub fn is_empty(&self, session: SessionKey) -> bool {
        let mut members = self.blocks.values().filter(|b| b.session == session);
        !members.any(|block| block.bound_to.is_none())
    }

    /// Whether closing `target` leaves an ephemeral session it is in with
    /// nothing that keeps it.
    pub fn empties_ephemeral(&self, target: CloseTarget) -> bool {
        let taken = self.taken_by(target);
        let mut sessions = taken.iter().map(|key| self.blocks[key].session);
        sessions.any(|session| {
            let mut left = self.blocks.values().filter(|b| b.session == session);
            let kept = left.any(|b| b.bound_to.is_none() && !taken.contains(&b.key));
            self.is_ephemeral(session) && !kept
        })
    }

    pub fn is_ephemeral(&self, session: SessionKey) -> bool {
        let session = self.sessions.get(&session);
        session.is_some_and(|session| session.lifetime == SessionLifetime::Ephemeral)
    }

    /// `key` and what it is bound to, up to the top.
    pub fn parents(&self, key: BlockKey) -> BTreeSet<BlockKey> {
        let mut all = BTreeSet::new();
        let mut next = Some(key);
        while let Some(key) = next.filter(|key| !all.contains(key)) {
            all.insert(key);
            next = self.blocks.get(&key).and_then(|block| block.bound_to);
        }
        all
    }
}

fn is_leaving(block: &Block) -> bool {
    let state = block.run.as_ref().map(|run| run.state);
    state == Some(RunState::Stopping) && block.on_end == OnEnd::Remove
}

pub fn is_live(block: &Block) -> bool {
    let state = block.run.as_ref().map(|run| run.state);
    state.is_some_and(|state| !matches!(state, RunState::Ended | RunState::Failed))
}

/// Whether it already lived on another machine, so closing what shows it
/// must not end it.
pub const fn is_guest(block: &Block) -> bool {
    block.borrowed || matches!(block.home, Home::Unmatched { .. })
}

pub fn drawn_with(block: &Block) -> Option<BlockKey> {
    match block.detached.as_ref()?.known.why {
        Open::Known(Why::ShownWith { block }) => Some(block),
        _ => None,
    }
}
