//! What a [`Model`] can look up without walking every row.
//!
//! Every write to a row goes through here, so an index can't fall behind the
//! row it was made from. Each is worked out from rows alone: a debug build
//! rebuilds them after every request and compares.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::ids::{Alias, HostKey};
use super::map::Set;
use super::model::{External, Model, shown_with};
use super::names::{CreatorName, ExternalId};
use super::open::Open;
use super::ops::Receipt;
use super::party::{ActsFor, Attribution, Party};
use super::record::Block;
use super::run::{CloseTarget, Owed, PendingClose, PendingStop};
use super::session::{Session, Tab};
use crate::activation::Stamp;
use crate::keys::{BlockKey, OperationId, RunId, SessionKey, TabKey};

const FIRST_BLOCK: BlockKey = BlockKey::from_bytes([0; 16]);

/// Pairs of what is asked about and what answers it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Index {
    /// Sessions by name.
    names: Set<(Arc<str>, SessionKey)>,
    /// Blocks by name, in lowercase.
    called: Set<(Arc<str>, BlockKey)>,
    /// Tabs by session.
    tabs: Set<(SessionKey, TabKey)>,
    /// Tabs by a block they hold.
    spots: Set<(BlockKey, TabKey)>,
    /// Blocks by session, those bound to nothing first.
    members: Set<(SessionKey, bool, BlockKey)>,
    /// Blocks by the one they are bound to.
    children: Set<(BlockKey, BlockKey)>,
    /// Blocks by the one they are shown with.
    guests: Set<(BlockKey, BlockKey)>,
    /// Blocks by one they name as who started them or whom they act for.
    mentions: Set<(BlockKey, BlockKey)>,
    aliases: Set<(Alias, BlockKey)>,
    /// Closes by what they close.
    targets: Set<(CloseTarget, OperationId)>,
    /// Closes by when they were asked for.
    asked: Set<(Stamp, OperationId)>,
    /// Closes by the block that asked for them.
    closers: Set<(BlockKey, OperationId)>,
    /// Creators' own ids by the block they name.
    claims: Set<(BlockKey, (CreatorName, ExternalId))>,
    /// Receipts by age.
    ages: Set<(Stamp, OperationId)>,
    /// Receipts by a block whose name they may hold.
    named_in: Set<(BlockKey, OperationId)>,
}

/// Move an entry from where the old row put it to where the new one does.
fn enter<T: Ord + Clone>(set: &mut Set<T>, old: Option<T>, new: Option<T>) {
    if old == new {
        return;
    }
    if let Some(old) = old {
        set.remove(&old);
    }
    if let Some(new) = new {
        set.insert(new, ());
    }
}

/// The same for a row with several entries.
fn enter_all<T: Ord + Clone>(set: &mut Set<T>, old: &[T], new: &[T]) {
    if old == new {
        return;
    }
    let was: BTreeSet<_> = old.iter().collect();
    let is: BTreeSet<_> = new.iter().collect();
    for entry in was.difference(&is) {
        set.remove(entry);
    }
    for entry in is.difference(&was) {
        set.insert((**entry).clone(), ());
    }
}

/// The block a party is, if it is one.
pub(super) const fn mentioned(who: &Attribution) -> Option<BlockKey> {
    match who.party {
        Open::Known(Party::Block(block)) => Some(block.block),
        _ => None,
    }
}

fn mentions(block: &Block) -> Vec<(BlockKey, BlockKey)> {
    let acts_for = match &block.acts_for {
        Open::Known(ActsFor::One(who)) => mentioned(who),
        _ => None,
    };
    let started_by = mentioned(&block.started_by);
    let named = started_by.into_iter().chain(acts_for);
    named.map(|named| (named, block.key)).collect()
}

impl Index {
    fn session(&mut self, old: Option<&Session>, new: Option<&Session>) {
        let name = |s: &Session| (Arc::from(s.name.as_str()), s.key);
        if old.map(|s| &s.name) != new.map(|s| &s.name) {
            enter(&mut self.names, old.map(name), new.map(name));
        }
    }

    fn tab(&mut self, old: Option<&Tab>, new: Option<&Tab>) {
        let session = |tab: &Tab| (tab.session, tab.key);
        enter(&mut self.tabs, old.map(session), new.map(session));
        let blocks = |tab: Option<&Tab>| -> Vec<_> {
            let tabs = tab.into_iter();
            tabs.flat_map(|tab| tab.blocks().map(|block| (block, tab.key)))
                .collect()
        };
        enter_all(&mut self.spots, &blocks(old), &blocks(new));
    }

    fn block(&mut self, old: Option<&Block>, new: Option<&Block>) {
        let name = |b: Option<&Block>| {
            let name = b?.name.as_ref()?.to_ascii_lowercase();
            Some((Arc::from(name), b?.key))
        };
        if old.map(|b| &b.name) != new.map(|b| &b.name) {
            enter(&mut self.called, name(old), name(new));
        }
        let member = |b: &Block| (b.session, b.bound_to.is_some(), b.key);
        enter(&mut self.members, old.map(member), new.map(member));
        let child = |b: &Block| Some((b.bound_to?, b.key));
        enter(&mut self.children, old.and_then(child), new.and_then(child));
        let guest = |b: &Block| Some((shown_with(b)?, b.key));
        enter(&mut self.guests, old.and_then(guest), new.and_then(guest));
        let alias = |b: &Block| (b.alias, b.key);
        enter(&mut self.aliases, old.map(alias), new.map(alias));
        let named = |b: Option<&Block>| b.map_or_default(mentions);
        enter_all(&mut self.mentions, &named(old), &named(new));
    }

    fn close(&mut self, old: Option<&PendingClose>, new: Option<&PendingClose>) {
        let target = |c: &PendingClose| (c.target, c.close);
        enter(&mut self.targets, old.map(target), new.map(target));
        let asked = |c: &PendingClose| (c.asked, c.close);
        enter(&mut self.asked, old.map(asked), new.map(asked));
        let closer = |c: &PendingClose| Some((mentioned(&c.by)?, c.close));
        enter(
            &mut self.closers,
            old.and_then(closer),
            new.and_then(closer),
        );
    }

    fn external(&mut self, old: Option<&External>, new: Option<&External>) {
        let claim = |e: &External| (e.block, (e.creator.clone(), e.id.clone()));
        enter(&mut self.claims, old.map(claim), new.map(claim));
    }

    fn receipt(&mut self, old: Option<&Receipt>, new: Option<&Receipt>) {
        let age = |r: &Receipt| (r.at, r.operation);
        enter(&mut self.ages, old.map(age), new.map(age));
        let names = |r: Option<&Receipt>| -> Vec<_> {
            let named = r.map_or_default(Receipt::names_blocks);
            let named = named.into_iter();
            r.map_or_else(Vec::new, |r| named.map(|b| (b, r.operation)).collect())
        };
        enter_all(&mut self.named_in, &names(old), &names(new));
    }

    /// The indexes of a model's rows, worked out from nothing.
    pub(super) fn of(model: &Model) -> Self {
        let mut index = Self::default();
        for row in model.sessions() {
            index.session(None, Some(row));
        }
        for row in model.tabs() {
            index.tab(None, Some(row));
        }
        for row in model.blocks() {
            index.block(None, Some(row));
        }
        for row in model.closes() {
            index.close(None, Some(row));
        }
        for row in model.externals.values() {
            index.external(None, Some(row));
        }
        for row in model.receipts.values() {
            index.receipt(None, Some(row));
        }
        index
    }
}

macro_rules! rows {
    ($($(#[$doc:meta])* $put:ident $drop:ident: $row:ty, $key:ty = $keyed:expr, $rows:ident $(=> $index:ident)?;)*) => {
        /// Every write to a row, and the only ones.
        impl Model {
            $(
                $(#[$doc])*
                pub(super) fn $put(&mut self, row: Arc<$row>) {
                    let key: $key = $keyed(&*row);
                    let old = self.$rows.insert(key, Arc::clone(&row));
                    $(self.index.$index(old.as_deref(), Some(&row));)?
                    drop(old);
                }

                /// Take the row out.
                pub(super) fn $drop(&mut self, key: &$key) -> Option<Arc<$row>> {
                    let old = self.$rows.remove(key);
                    $(self.index.$index(old.as_deref(), None);)?
                    old
                }
            )*
        }
    };
}

rows! {
    /// Write a session.
    put_session drop_session: Session, SessionKey = |row: &Session| row.key, sessions => session;
    /// Write a tab.
    put_tab drop_tab: Tab, TabKey = |row: &Tab| row.key, tabs => tab;
    /// Write a block.
    put_block drop_block: Block, BlockKey = |row: &Block| row.key, blocks => block;
    /// Write a close that can still be undone.
    put_close drop_close: PendingClose, OperationId = |row: &PendingClose| row.close, closes => close;
    /// Write a close another host is owed.
    put_owed drop_owed: Owed, (HostKey, BlockKey) = |row: &Owed| (row.host, row.block), owed;
    /// Write a stop whose block is gone.
    put_stop drop_stop: PendingStop, (BlockKey, RunId) = |row: &PendingStop| (row.block, row.run.id), stops;
    /// Write a first answer.
    put_receipt drop_receipt: Receipt, OperationId = |row: &Receipt| row.operation, receipts => receipt;
}

impl Model {
    /// Write what a creator's own id names.
    pub(super) fn put_external(&mut self, row: &Arc<External>) {
        let key = (row.creator.clone(), row.id.clone());
        let old = self.externals.insert(key, Arc::clone(row));
        self.index.external(old.as_deref(), Some(row));
    }

    /// Forget an id. Its key is never given out again, but nothing knows any
    /// more what it was.
    pub(super) fn drop_external(&mut self, key: &(CreatorName, ExternalId)) {
        let old = self.externals.remove(key);
        self.index.external(old.as_deref(), None);
    }
}

/// The second halves of the pairs whose first is `of`.
fn paired<A: Ord + Copy, B: Clone>(
    set: &Set<(A, B)>,
    of: A,
) -> impl Iterator<Item = B> + use<'_, A, B> {
    let pairs = set.starting(move |(key, _)| *key < of);
    pairs
        .take_while(move |((key, _), ())| *key == of)
        .map(|((_, other), ())| other.clone())
}

impl Model {
    /// Sessions with this name. More than one breaks a rule.
    pub(super) fn sessions_named(&self, name: &str) -> impl Iterator<Item = SessionKey> {
        let pairs = self.index.names.starting(move |(key, _)| **key < *name);
        pairs
            .take_while(move |((key, _), ())| **key == *name)
            .map(|((_, session), ())| *session)
    }

    /// Whether a block that is not `own` has this name, in any case.
    pub(super) fn is_another_called(&self, name: &str, own: BlockKey) -> bool {
        let name = name.to_ascii_lowercase();
        let pairs = self.index.called.starting(|(key, _)| **key < *name);
        pairs
            .take_while(|((key, _), ())| **key == *name)
            .any(|((_, block), ())| *block != own)
    }

    pub(super) fn tabs_of(&self, session: SessionKey) -> impl Iterator<Item = TabKey> + '_ {
        paired(&self.index.tabs, session)
    }

    /// Tabs that hold a block. More than one breaks a rule.
    pub(super) fn tabs_with(&self, block: BlockKey) -> impl Iterator<Item = TabKey> + '_ {
        paired(&self.index.spots, block)
    }

    /// Blocks of a session, those bound to nothing first.
    pub(super) fn members_of(
        &self,
        session: SessionKey,
    ) -> impl Iterator<Item = (bool, BlockKey)> + '_ {
        let first = (session, false, FIRST_BLOCK);
        let members = self.index.members.starting(move |key| *key < first);
        members
            .take_while(move |((key, ..), ())| *key == session)
            .map(|((_, bound, block), ())| (*bound, *block))
    }

    pub(super) fn children_of(&self, block: BlockKey) -> impl Iterator<Item = BlockKey> + '_ {
        paired(&self.index.children, block)
    }

    pub(super) fn guests_of(&self, block: BlockKey) -> impl Iterator<Item = BlockKey> + '_ {
        paired(&self.index.guests, block)
    }

    /// Blocks that say this one started them, or that they act for it.
    pub(super) fn blocks_naming(&self, block: BlockKey) -> impl Iterator<Item = BlockKey> + '_ {
        paired(&self.index.mentions, block)
    }

    pub(super) fn blocks_numbered(&self, alias: Alias) -> impl Iterator<Item = BlockKey> + '_ {
        paired(&self.index.aliases, alias)
    }

    /// Closes of exactly this, not of something it is in.
    pub(super) fn closes_of(&self, target: CloseTarget) -> impl Iterator<Item = OperationId> + '_ {
        paired(&self.index.targets, target)
    }

    /// Closes a block asked for.
    pub(super) fn closes_by(&self, block: BlockKey) -> impl Iterator<Item = OperationId> + '_ {
        paired(&self.index.closers, block)
    }

    /// A close that covers a block: its own, its tab's or its session's, or
    /// one that covers a block it is bound to.
    pub(super) fn closed_with(&self, block: BlockKey) -> Option<OperationId> {
        let mut chain = self.chain(block, |block| block.bound_to);
        chain.find_map(|block| {
            let own = [
                CloseTarget::Block(block.key),
                CloseTarget::Session(block.session),
            ];
            let tabs = self.tabs_with(block.key).map(CloseTarget::Tab);
            let mut covers = own.into_iter().chain(tabs);
            covers.find_map(|target| self.closes_of(target).next())
        })
    }

    /// Every close, the one asked for last first.
    pub(super) fn newest_closes(&self) -> impl Iterator<Item = &PendingClose> {
        let newest = self.index.asked.backwards();
        newest.filter_map(|((_, close), ())| self.closes.get(close).map(Arc::as_ref))
    }

    pub(super) fn claims_on(
        &self,
        block: BlockKey,
    ) -> impl Iterator<Item = (CreatorName, ExternalId)> + '_ {
        paired(&self.index.claims, block)
    }

    /// Stops pending for runs a block had.
    pub(super) fn stops_of(&self, block: BlockKey) -> impl Iterator<Item = &PendingStop> {
        let stops = self.stops.starting(move |(key, _)| *key < block);
        stops
            .take_while(move |((key, _), _)| *key == block)
            .map(|(_, stop)| stop.as_ref())
    }

    /// Receipts, oldest first.
    pub(super) fn receipts_by_age(&self) -> impl Iterator<Item = (Stamp, OperationId)> + '_ {
        self.index.ages.iter().map(|(age, ())| *age)
    }

    /// Receipts that may hold a block's name.
    pub(super) fn receipts_naming(
        &self,
        block: BlockKey,
    ) -> impl Iterator<Item = OperationId> + '_ {
        paired(&self.index.named_in, block)
    }
}
