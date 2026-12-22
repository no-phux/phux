//! [`SessionView`]: one session as its server has it.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Block, BlockKey, BlockRef, CloseTarget, Detached, Home, HostKey, LayoutNode, MAX_BOUND_DEPTH,
    NoPosition, Open, PendingClose, Place, Session, Side, Stack, Tab, TabKey, Why, neighbors,
};
use phux_core::{InstanceId, OperationId};

use super::live::{Ask, Live};
use super::port::{At, BlockRead, Change, Read, Update};

mod change;

const FIRST_TAB: TabKey = TabKey::from_bytes([0; 16]);
const LAST_TAB: TabKey = TabKey::from_bytes([0xff; 16]);
const FIRST_CLOSE: OperationId = OperationId::from_bytes([0; 16]);

/// One session as its server has it: a [`Read`], and every [`Update`] since.
///
/// It can't be edited. Whatever a client wants different it asks the server
/// for, and sees here when it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionView {
    host: HostKey,
    server: InstanceId,
    view: u64,
    live: u64,
    session: Session,
    tabs: BTreeMap<TabKey, Tab>,
    blocks: BTreeMap<BlockKey, BlockRead>,
    closes: BTreeMap<OperationId, PendingClose>,
    /// Blocks by the tab that holds them. Worked out from `tabs`.
    spots: BTreeSet<(BlockKey, TabKey)>,
    /// Closes by what they close. Worked out from `closes`.
    targets: BTreeSet<(CloseTarget, OperationId)>,
}

/// What an [`Update`] did to a [`SessionView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Step {
    /// It is in.
    Done,
    /// It was in already. Nothing changed.
    Old,
    /// It does not follow from what is here. Nothing changed; the session
    /// must be read again.
    ReadAgain,
    /// The session is gone. Nothing else changed, for whoever still shows it.
    Gone,
}

/// What is on one side of a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Beside {
    /// Nothing.
    Nothing,
    /// Exactly this block.
    One(BlockKey),
    /// Several, in several spots or in one stack. Which is meant can only be
    /// asked.
    Several(Vec<BlockKey>),
}

impl SessionView {
    /// The session as it was read.
    ///
    /// Anything in it is shown, whatever is wrong with it: a block that is
    /// in no tab without saying why is listed with the detached ones.
    #[must_use]
    pub fn new(read: Read) -> Self {
        let mut view = Self {
            host: read.host,
            server: read.server,
            view: read.view,
            live: read.live,
            session: read.session,
            tabs: BTreeMap::new(),
            blocks: BTreeMap::new(),
            closes: BTreeMap::new(),
            spots: BTreeSet::new(),
            targets: BTreeSet::new(),
        };
        view.session.view = view.view;
        for tab in read.tabs {
            view.set_tab(tab.key, Some(tab));
        }
        for block in read.blocks {
            view.blocks.insert(block.block.key, block);
        }
        for close in read.closes {
            view.set_close(close.close, Some(close));
        }
        view
    }

    /// Take in what changed, all of it or nothing.
    pub fn apply(&mut self, update: Update) -> Step {
        self.take_in(update)
    }

    /// The host the session is on.
    #[must_use]
    pub const fn host(&self) -> HostKey {
        self.host
    }

    /// That host's server process.
    #[must_use]
    pub const fn server(&self) -> InstanceId {
        self.server
    }

    /// How many stored changes are in.
    #[must_use]
    pub const fn view(&self) -> u64 {
        self.view
    }

    /// How many other changes are in, counted by the server process.
    #[must_use]
    pub const fn live(&self) -> u64 {
        self.live
    }

    /// The session's own record.
    #[must_use]
    pub const fn session(&self) -> &Session {
        &self.session
    }

    /// Its tabs, in order.
    pub fn tabs(&self) -> impl DoubleEndedIterator<Item = &Tab> {
        self.session.tabs.iter().filter_map(|key| self.tab(*key))
    }

    /// One tab. A missing name is missing: show a title worked out from its
    /// blocks, and never send that back.
    #[must_use]
    pub fn tab(&self, key: TabKey) -> Option<&Tab> {
        self.tabs.get(&key)
    }

    /// Every block, in no particular order.
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.blocks.values().map(|row| &row.block)
    }

    /// One block. `None` also for one in a tab whose record this client may
    /// not see; its spot stays.
    #[must_use]
    pub fn block(&self, key: BlockKey) -> Option<&Block> {
        self.blocks.get(&key).map(|row| &row.block)
    }

    /// What is true of a block now.
    #[must_use]
    pub fn live_of(&self, key: BlockKey) -> Option<&Live> {
        self.blocks.get(&key).map(|row| &row.live)
    }

    /// The tab that holds a block, in front of its stack or not.
    #[must_use]
    pub fn tab_of(&self, key: BlockKey) -> Option<TabKey> {
        self.tabs_with(key).next()
    }

    /// Where a block is.
    #[must_use]
    pub fn place(&self, key: BlockKey) -> Option<Place> {
        if let Some(tab) = self.tab_of(key) {
            return Some(Place::Tab(tab));
        }
        let detached = self.block(key)?.detached.as_ref()?;
        Some(Place::Detached(detached.known.clone()))
    }

    /// Every block no tab holds, the longest known first. Each belongs in a
    /// list: an agent without a terminal is one of these.
    #[must_use]
    pub fn detached(&self) -> Vec<&Block> {
        let loose = self.blocks().filter(|b| self.tab_of(b.key).is_none());
        let mut loose: Vec<_> = loose.collect();
        loose.sort_unstable_by_key(|block| block.alias);
        loose
    }

    /// Every close that can still be undone.
    pub fn closes(&self) -> impl Iterator<Item = &PendingClose> {
        self.closes.values()
    }

    /// The pending close that takes a block along: its own, its tab's, its
    /// session's, or one of a block it is bound to.
    #[must_use]
    pub fn closing(&self, key: BlockKey) -> Option<&PendingClose> {
        self.with_parents(key).find_map(|key| {
            let own = [
                CloseTarget::Block(key),
                CloseTarget::Session(self.session.key),
            ];
            let tabs = self.tabs_with(key).map(CloseTarget::Tab);
            let mut targets = own.into_iter().chain(tabs);
            targets.find_map(|target| self.close_of(target))
        })
    }

    /// Everything a close would take along, in no particular order, so that a
    /// person can be asked first. Blocks hidden in a stack count.
    #[must_use]
    pub fn takes_along(&self, target: CloseTarget) -> Vec<BlockKey> {
        let within = |key: BlockKey| match target {
            CloseTarget::Block(block) => block == key,
            CloseTarget::Tab(tab) => self.spots.contains(&(key, tab)),
            CloseTarget::Session(session) => session == self.session.key,
        };
        let all = self.blocks.keys().copied();
        all.filter(|key| self.with_parents(*key).any(within))
            .collect()
    }

    /// A tab as it is drawn: without what is closing, whose spots stay in the
    /// record for an undo. `None` for an unknown tab, or when all of it is
    /// closing.
    #[must_use]
    pub fn drawn(&self, tab: TabKey) -> Option<LayoutNode<Stack>> {
        let tab = self.tab(tab)?;
        if self.closes.is_empty() {
            return Some(tab.layout.clone());
        }
        tab.layout.retain(|block| self.closing(block).is_none())
    }

    /// The block in a tab whose spot stands for `key`: its own, else that of
    /// the block it is shown with, else of the one it runs in. Only within this
    /// session: what it runs in may be in another, which the server can tell.
    #[must_use]
    pub fn position(&self, key: BlockKey) -> Option<(TabKey, BlockKey)> {
        let mut seen = BTreeSet::new();
        let mut next = vec![key];
        while let Some(key) = next.pop() {
            if !seen.insert(key) {
                continue;
            }
            if let Some(tab) = self.tab_of(key) {
                return Some((tab, key));
            }
            let Some(block) = self.block(key) else {
                continue;
            };
            next.extend(block.runs_in.and_then(|other| self.local(other)));
            if let Some(detached) = block.detached.as_deref()
                && let Detached {
                    why: Open::Known(Why::ShownWith { block }),
                    ..
                } = detached
            {
                next.push(*block);
            }
        }
        None
    }

    /// What is right, left, above or below a block, for a request that names
    /// a direction. Every device gets the same answer, so it never guesses
    /// and never looks at what this client shows.
    ///
    /// Moving the keyboard is a different question: [`super::Own::look`].
    ///
    /// # Errors
    ///
    /// [`NoPosition`] when the block has nowhere to look from.
    pub fn beside(&self, key: BlockKey, side: Side) -> Result<Beside, NoPosition> {
        let position = self.position(key);
        if position.is_none() && self.block(key).is_none() {
            return Err(NoPosition::Unknown(key));
        }
        let (tab, spot) = position.ok_or(NoPosition::NoPlace(key))?;
        let drawn = self.drawn(tab).ok_or(NoPosition::Closing(spot))?;
        let stacks = neighbors(&drawn, spot, side).ok_or(NoPosition::Closing(spot))?;
        let found: Vec<_> = stacks
            .iter()
            .flat_map(|stack| stack.blocks())
            .copied()
            .collect();
        Ok(match found[..] {
            [] => Beside::Nothing,
            [one] => Beside::One(one),
            _ => Beside::Several(found),
        })
    }

    /// The block here that a reference names: one with its key that runs on
    /// the host it names.
    #[must_use]
    pub fn local(&self, block: BlockRef) -> Option<BlockKey> {
        let home = match self.block(block.block)?.home {
            Home::Here => self.host,
            Home::On(host) => host,
            Home::Unmatched { .. } => return None,
        };
        (home == block.host).then_some(block.block)
    }

    fn tabs_with(&self, key: BlockKey) -> impl Iterator<Item = TabKey> {
        let spots = self.spots.range((key, FIRST_TAB)..=(key, LAST_TAB));
        spots.map(|(_, tab)| *tab)
    }

    fn close_of(&self, target: CloseTarget) -> Option<&PendingClose> {
        let (found, close) = self.targets.range((target, FIRST_CLOSE)..).next()?;
        (*found == target).then(|| self.closes.get(close)).flatten()
    }

    /// `key`, then what it is bound to, and so on.
    fn with_parents(&self, key: BlockKey) -> impl Iterator<Item = BlockKey> {
        std::iter::successors(Some(key), |key| self.block(*key)?.bound_to).take(MAX_BOUND_DEPTH)
    }
}
