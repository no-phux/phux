//! Writing rows during a request, and remembering which.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use super::answer::{Gone, Refusal};
use super::work::Work;
use crate::block::map::Map;
use crate::block::model::{External, Model};
use crate::block::names::{CreatorName, ExternalId};
use crate::block::record::{Block, Home};
use crate::block::rule::Record;
use crate::block::run::{Owed, PendingClose, PendingStop};
use crate::block::session::{Session, Tab};
use crate::keys::{BlockKey, OperationId, RunId, SessionKey, TabKey};

/// The keys of every row a request wrote or removed. All that can differ
/// from before, so all that is compared, checked and told.
#[derive(Debug, Clone, Default)]
pub(in crate::block) struct Touched {
    pub(in crate::block) sessions: BTreeSet<SessionKey>,
    pub(in crate::block) tabs: BTreeSet<TabKey>,
    pub(in crate::block) blocks: BTreeSet<BlockKey>,
    pub(in crate::block) closes: BTreeSet<OperationId>,
    pub(in crate::block) owed: BTreeSet<(crate::block::HostKey, BlockKey)>,
    pub(in crate::block) stops: BTreeSet<(BlockKey, RunId)>,
    pub(in crate::block) externals: BTreeSet<(CreatorName, ExternalId)>,
}

/// A row as it was and as it is.
pub(in crate::block) type Change<'a, V> = (Option<&'a Arc<V>>, Option<&'a Arc<V>>);

/// Every touched row that differs.
pub(in crate::block) fn changes<'a, K: Ord, V: PartialEq>(
    touched: &'a BTreeSet<K>,
    before: &'a Map<K, Arc<V>>,
    after: &'a Map<K, Arc<V>>,
) -> impl Iterator<Item = Change<'a, V>> {
    let both = touched.iter().map(|key| (before.get(key), after.get(key)));
    both.filter(|(was, is)| match (was, is) {
        (Some(was), Some(is)) => !Arc::ptr_eq(was, is) && was != is,
        (None, None) => false,
        _ => true,
    })
}

/// A row that can be written back.
pub(super) trait Row: Clone {
    fn write(row: Arc<Self>, model: &mut Model, touched: &mut Touched);
}

macro_rules! row {
    ($($row:ty: $put:ident, $touched:ident, $key:expr;)*) => {$(
        impl Row for $row {
            fn write(row: Arc<Self>, model: &mut Model, touched: &mut Touched) {
                touched.$touched.insert($key(&*row));
                model.$put(row);
            }
        }
    )*};
}

row! {
    Session: put_session, sessions, |row: &Self| row.key;
    Tab: put_tab, tabs, |row: &Self| row.key;
    Block: put_block, blocks, |row: &Self| row.key;
    PendingClose: put_close, closes, |row: &Self| row.close;
    Owed: put_owed, owed, |row: &Self| (row.host, row.block);
    PendingStop: put_stop, stops, |row: &Self| (row.block, row.run.id);
}

impl Row for External {
    fn write(row: Arc<Self>, model: &mut Model, touched: &mut Touched) {
        let key = (row.creator.clone(), row.id.clone());
        touched.externals.insert(key);
        model.put_external(&row);
    }
}

/// A row being changed. It is written back, and its indexes with it, when
/// this goes out of scope.
pub(super) struct Editing<'w, V: Row> {
    row: Arc<V>,
    model: &'w mut Model,
    touched: &'w mut Touched,
}

impl<V: Row> Drop for Editing<'_, V> {
    fn drop(&mut self) {
        V::write(Arc::clone(&self.row), self.model, self.touched);
    }
}

impl<V: Row> Deref for Editing<'_, V> {
    type Target = V;

    fn deref(&self) -> &V {
        &self.row
    }
}

impl<V: Row> DerefMut for Editing<'_, V> {
    fn deref_mut(&mut self) -> &mut V {
        Arc::make_mut(&mut self.row)
    }
}

impl Work<'_> {
    /// Write a whole row.
    pub(super) fn write<V: Row>(&mut self, row: V) {
        V::write(Arc::new(row), &mut self.model, &mut self.touched);
    }

    const fn editing<V: Row>(&mut self, row: Arc<V>) -> Editing<'_, V> {
        Editing {
            row,
            model: &mut self.model,
            touched: &mut self.touched,
        }
    }

    pub(super) fn session(&self, key: SessionKey) -> Result<&Session, Refusal> {
        let missing = Refusal::NotFound(Record::Session(key));
        self.model.session(key).ok_or(missing)
    }

    pub(super) fn session_mut(&mut self, key: SessionKey) -> Result<Editing<'_, Session>, Refusal> {
        let missing = Refusal::NotFound(Record::Session(key));
        let row = self.model.sessions.get(&key).cloned();
        Ok(self.editing(row.ok_or(missing)?))
    }

    pub(super) fn tab(&self, key: TabKey) -> Result<&Tab, Refusal> {
        let missing = Refusal::NotFound(Record::Tab(key));
        self.model.tab(key).ok_or(missing)
    }

    pub(super) fn tab_mut(&mut self, key: TabKey) -> Result<Editing<'_, Tab>, Refusal> {
        let missing = Refusal::NotFound(Record::Tab(key));
        let row = self.model.tabs.get(&key).cloned();
        Ok(self.editing(row.ok_or(missing)?))
    }

    pub(super) fn block(&self, key: BlockKey) -> Result<&Block, Refusal> {
        let missing = Refusal::NotFound(Record::Block(key));
        self.model.block(key).ok_or(missing)
    }

    pub(super) fn block_mut(&mut self, key: BlockKey) -> Result<Editing<'_, Block>, Refusal> {
        let missing = Refusal::NotFound(Record::Block(key));
        let row = self.model.blocks.get(&key).cloned();
        Ok(self.editing(row.ok_or(missing)?))
    }

    pub(super) fn close_mut(&mut self, key: OperationId) -> Option<Editing<'_, PendingClose>> {
        let row = self.model.closes.get(&key).cloned();
        row.map(|row| self.editing(row))
    }

    /// The record of the creator's own id for a block of this host.
    pub(super) fn external_mut(&mut self, block: &Block) -> Option<Editing<'_, External>> {
        if block.home != Home::Here {
            return None;
        }
        let name = (block.made_by.creator.clone(), block.external.clone()?);
        let row = self.model.externals.get(&name).cloned();
        row.map(|row| self.editing(row))
    }

    /// Mark what names a block as no longer shared.
    pub(super) fn mark_unshared(&mut self, block: BlockKey, theirs: impl Fn(&CreatorName) -> bool) {
        let claims = self.model.claims_on(block);
        let claims: Vec<_> = claims.filter(|(creator, _)| theirs(creator)).collect();
        for claim in claims {
            if let Some(row) = self.model.externals.get(&claim).cloned() {
                self.editing(row).unshared = true;
            }
        }
    }

    pub(super) fn drop_external(&mut self, key: (CreatorName, ExternalId)) {
        self.model.drop_external(&key);
        self.touched.externals.insert(key);
    }

    pub(super) fn drop_session(&mut self, key: SessionKey) {
        self.touched.sessions.insert(key);
        self.model.drop_session(&key);
    }

    /// Remove a tab's row. Its session still orders it.
    pub(super) fn drop_tab_row(&mut self, key: TabKey) {
        self.touched.tabs.insert(key);
        self.model.drop_tab(&key);
    }

    pub(super) fn drop_close(&mut self, key: OperationId) -> Option<Arc<PendingClose>> {
        self.touched.closes.insert(key);
        self.model.drop_close(&key)
    }

    pub(super) fn drop_owed(&mut self, key: (crate::block::HostKey, BlockKey)) {
        self.touched.owed.insert(key);
        self.model.drop_owed(&key);
    }

    pub(super) fn drop_stop(&mut self, key: (BlockKey, RunId)) {
        self.touched.stops.insert(key);
        self.model.drop_stop(&key);
    }

    /// Remove a block's record and its spot. What it leaves off at is
    /// remembered for the day its creator brings it back.
    pub(super) fn drop_block(&mut self, key: BlockKey, why: Gone) -> Result<(), Refusal> {
        self.take_out(key)?;
        self.touched.blocks.insert(key);
        let missing = Refusal::NotFound(Record::Block(key));
        let block = self.model.drop_block(&key).ok_or(missing)?;
        let now = self.now;
        if let Some(mut external) = self.external_mut(&block) {
            let run = block.run.as_ref().map(|run| run.id);
            external.last_run = run.max(external.last_run);
            external.last_revision = Some(block.revision);
            external.left = Some(now);
            external.reach = block.chosen.reach.then_some(block.reach);
        }
        self.gone.insert(key, why);
        Ok(())
    }
}

/// Why each removed block went.
pub(super) type Left = BTreeMap<BlockKey, Gone>;
