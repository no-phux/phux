//! [`SessionView`]: one session as its server has it.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Block, BlockKey, BlockRef, CloseTarget, Home, HostKey, LayoutNode, MAX_BOUND_DEPTH, NoPosition,
    Open, PendingClose, Place, Session, Side, Stack, Tab, TabKey, Why, neighbors,
};
use phux_core::{InstanceId, OperationId};

use super::ask::Ask;
use super::live::Live;
use super::mirror::Followed;
use super::news::{Before, Notes};
use super::port::{At, BlockRead, Change, Left, Read, Update};

mod change;

const FIRST_TAB: TabKey = TabKey::from_bytes([0; 16]);
const LAST_TAB: TabKey = TabKey::from_bytes([0xff; 16]);
const FIRST_BLOCK: BlockKey = BlockKey::from_bytes([0; 16]);
const LAST_BLOCK: BlockKey = BlockKey::from_bytes([0xff; 16]);
const FIRST_CLOSE: OperationId = OperationId::from_bytes([0; 16]);

/// Most blocks in [`SessionView::left`]. When another leaves, the oldest is
/// dropped.
pub const MOST_LEFT: usize = 32;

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
    left: Vec<Left>,
    /// Popups, by the client they float over. Worked out from `blocks`.
    popups: BTreeSet<(u32, BlockKey)>,
    /// Blocks by the tab that holds them. Worked out from `tabs`.
    spots: BTreeSet<(BlockKey, TabKey)>,
    /// Blocks drawn in another's spot, by that one. Worked out from `blocks`.
    guests: BTreeSet<(BlockKey, BlockKey)>,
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

/// What a close would take along ([`SessionView::takes_along`]), in no
/// particular order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TakenAlong {
    /// These end.
    pub ends: Vec<BlockKey>,
    /// These only leave the screen. They live on another host and go on
    /// there.
    pub stays: Vec<BlockKey>,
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
            left: read.left,
            popups: BTreeSet::new(),
            spots: BTreeSet::new(),
            guests: BTreeSet::new(),
            targets: BTreeSet::new(),
        };
        view.session.view = view.view;
        for tab in read.tabs {
            view.set_tab(tab.key, Some(tab));
        }
        for block in read.blocks {
            view.set_block(block.block.key, Some(block));
        }
        for close in read.closes {
            view.set_close(close.close, Some(close));
        }
        view
    }

    /// Take in what changed, all of it or nothing.
    pub fn apply(&mut self, update: Update) -> Step {
        self.take_in(update, &mut Notes::default())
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

    /// Everything a close would take along, so that a person can be asked
    /// first. Blocks hidden in a stack count.
    #[must_use]
    pub fn takes_along(&self, target: CloseTarget) -> TakenAlong {
        let within = |key: BlockKey| match target {
            CloseTarget::Block(block) => block == key,
            CloseTarget::Tab(tab) => self.spots.contains(&(key, tab)),
            CloseTarget::Session(session) => session == self.session.key,
        };
        let mut out = TakenAlong::default();
        for block in self.blocks() {
            if !self.with_parents(block.key).any(within) {
                continue;
            }
            let elsewhere = block.borrowed || matches!(block.home, Home::Unmatched { .. });
            if elsewhere && target != CloseTarget::Block(block.key) {
                out.stays.push(block.key);
            } else {
                out.ends.push(block.key);
            }
        }
        out
    }

    /// The blocks that can be drawn in `key`'s spot instead of it, such as
    /// the conversation of a terminal. None that is closing.
    #[must_use]
    pub fn guests_of(&self, key: BlockKey) -> Vec<BlockKey> {
        let guests = self.guests.range((key, FIRST_BLOCK)..=(key, LAST_BLOCK));
        let guests = guests.map(|(_, guest)| *guest);
        guests
            .filter(|guest| self.closing(*guest).is_none())
            .collect()
    }

    /// The block that this one is a part of, or itself. One that no tab may
    /// hold and that is bound to another waits for a person as that one: a pane
    /// and the session of the agent in it are one to them.
    #[must_use]
    pub fn whole_of(&self, key: BlockKey) -> BlockKey {
        let of = |key: &BlockKey| {
            let part = self.block(*key).filter(|block| !block.facts.placeable)?;
            part.bound_to.filter(|whole| self.block(*whole).is_some())
        };
        let all = std::iter::successors(Some(key), of);
        all.take(MAX_BOUND_DEPTH).last().unwrap_or(key)
    }

    /// The client a block floats over ([`super::Port::client`]), if it is a
    /// popup. It closes with that client.
    #[must_use]
    pub fn popup_of(&self, key: BlockKey) -> Option<u32> {
        popup(self.block(key)?)
    }

    /// The popups of one client that are not closing, the oldest first.
    #[must_use]
    pub fn popups_of(&self, client: u32) -> Vec<BlockKey> {
        let all = self
            .popups
            .range((client, FIRST_BLOCK)..=(client, LAST_BLOCK));
        let all = all.map(|(_, key)| *key);
        let mut open: Vec<_> = all.filter(|key| self.closing(*key).is_none()).collect();
        open.sort_by_key(|key| self.block(*key).map(|block| block.alias));
        open
    }

    /// The blocks that left it last, the oldest first.
    #[must_use]
    pub fn left(&self) -> &[Left] {
        &self.left
    }

    /// The block in a tab whose spot `key` is drawn in, when it has none of
    /// its own.
    #[must_use]
    pub fn drawn_in(&self, key: BlockKey) -> Option<BlockKey> {
        let host = shown_with(self.block(key)?)?;
        self.tab_of(host).is_some().then_some(host)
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
            next.extend(shown_with(block));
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

    pub(super) fn row(&self, key: BlockKey) -> Option<&BlockRead> {
        self.blocks.get(&key)
    }

    pub(super) fn still_has(&self, target: CloseTarget) -> bool {
        match target {
            CloseTarget::Block(key) => self.blocks.contains_key(&key),
            CloseTarget::Tab(key) => self.tabs.contains_key(&key),
            CloseTarget::Session(key) => key == self.session.key,
        }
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

impl Followed for SessionView {
    type Read = Read;
    type Update = Update;
    type Notes = Notes;

    fn from_read(read: Read) -> Self {
        Self::new(read)
    }

    fn take(&mut self, update: Update, notes: &mut Notes) -> Step {
        self.take_in(update, notes)
    }

    fn note_since(&self, old: Option<&Self>, notes: &mut Notes) {
        let row = |key: &BlockKey| old.and_then(|old| old.blocks.get(key));
        let gone = old.into_iter().flat_map(|old| old.blocks.keys());
        let before = Before {
            blocks: gone
                .chain(self.blocks.keys())
                .map(|key| (*key, row(key)))
                .collect(),
            closes: old
                .into_iter()
                .flat_map(|old| old.closes.values())
                .map(|close| (close.close, close.target))
                .collect(),
            left: old.map_or(&[], |old| &old.left),
        };
        notes.compare(&before, self, old.is_none());
    }

    fn is_ahead_of(&self, read: &Read) -> bool {
        self.server == read.server && (read.view < self.view || read.live < self.live)
    }
}

/// The client a block is a popup of.
fn popup(block: &Block) -> Option<u32> {
    match &block.detached.as_ref()?.why {
        Open::Known(Why::Popup { client }) => client.parse().ok(),
        _ => None,
    }
}

/// The block whose spot a detached one is drawn in.
fn shown_with(block: &Block) -> Option<BlockKey> {
    match block.detached.as_ref()?.why {
        Open::Known(Why::ShownWith { block }) => Some(block),
        _ => None,
    }
}
