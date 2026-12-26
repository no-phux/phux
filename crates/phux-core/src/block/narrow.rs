//! Checks only what a request can have broken.
//!
//! [`Model::check`] is the truth: it knows no index and trusts no request.
//! This finds the same faults from the rows that were touched and the rows
//! that point at them, on the understanding that the model was sound before.
//! A debug build runs both after every request and stops if they differ.

use std::collections::BTreeSet;

use super::check::{Found, Loops, is_ephemeral, place_rules};
use super::ids::HostKey;
use super::model::{Model, shown_with};
use super::ops::{Touched, changes};
use super::record::{Block, Home};
use super::rule::{Broken, Record, Rule};
use super::run::CloseTarget;
use super::session::Tab;
use crate::keys::{BlockKey, OperationId, RunId, SessionKey, TabKey};

/// The rows to look at again.
#[derive(Default)]
struct Suspects {
    /// Sessions whose own row or tabs changed.
    sessions: BTreeSet<SessionKey>,
    /// Sessions that lost or gained a block.
    homes: BTreeSet<SessionKey>,
    tabs: BTreeSet<TabKey>,
    blocks: BTreeSet<BlockKey>,
    /// Blocks whose way to another changed: a new loop goes through one.
    linked: BTreeSet<BlockKey>,
    /// Blocks a tab holds more than once.
    twice: BTreeSet<BlockKey>,
    /// Blocks that may be in another spot, though their row is the same.
    moved: BTreeSet<BlockKey>,
    closes: BTreeSet<OperationId>,
    stops: BTreeSet<(BlockKey, RunId)>,
    owed: BTreeSet<(HostKey, BlockKey)>,
}

/// What other blocks rely on in the one they are bound to or shown with.
fn relied_on(block: &Block) -> (SessionKey, &Home, bool) {
    (block.session, &block.home, block.facts.can_be_bound_to)
}

/// What a loop could go through.
fn links(block: &Block) -> impl PartialEq + use<'_> {
    (
        block.bound_to,
        shown_with(block),
        &block.acts_for,
        &block.home,
    )
}

/// The blocks a changed tab gained or lost, and those it holds twice.
fn moved(was: Option<&Tab>, is: Option<&Tab>, all: &mut Suspects) {
    let before: BTreeSet<_> = was.into_iter().flat_map(Tab::blocks).collect();
    let mut after = BTreeSet::new();
    let held = is.into_iter().flat_map(Tab::blocks);
    let twice: Vec<_> = held.filter(|block| !after.insert(*block)).collect();
    all.moved.extend(before.symmetric_difference(&after));
    all.moved.extend(&twice);
    all.twice.extend(twice);
}

impl Model {
    /// Every fault among the rows a request touched and those that depend on
    /// them, given that `before` had none.
    pub(super) fn check_touched(&self, before: &Self, touched: &Touched) -> Vec<Broken> {
        let (suspects, loops) = self.suspects(before, touched);
        let spots = |key| self.spots_of(key, &suspects.twice);
        let mut out = Found::default();
        self.check_host(&mut out);
        for session in suspects
            .sessions
            .iter()
            .filter_map(|key| self.session(*key))
        {
            self.check_session(session, self.is_kept(session.key), &mut out);
            self.check_name_alone(session.key, &session.name, &mut out);
            let ordered: BTreeSet<_> = session.tabs.iter().collect();
            for tab in self.tabs_of(session.key) {
                let missing = !ordered.contains(&tab);
                out.when(missing, &Record::Tab(tab), Rule::NotOrdered);
            }
        }
        for key in suspects.homes.difference(&suspects.sessions) {
            let empty = self.session(*key).is_some_and(is_ephemeral) && !self.is_kept(*key);
            out.when(empty, &Record::Session(*key), Rule::EphemeralEmpty);
        }
        for tab in suspects.tabs.iter().filter_map(|key| self.tab(*key)) {
            self.check_tab(tab, &mut out);
        }
        for block in suspects.blocks.iter().filter_map(|key| self.block(*key)) {
            self.check_block(block, &spots(block.key), &loops, &mut out);
            self.check_number_alone(block, &mut out);
        }
        for block in suspects.moved.difference(&suspects.blocks) {
            if let Some(block) = self.block(*block) {
                let rules = place_rules(block, &spots(block.key));
                out.all(&Record::Block(block.key), rules);
            }
        }
        for close in suspects
            .closes
            .iter()
            .filter_map(|key| self.closes.get(key))
        {
            self.check_close(close, &mut out);
        }
        for stop in suspects.stops.iter().filter_map(|key| self.stops.get(key)) {
            self.check_stop(stop, &mut out);
        }
        for owed in suspects.owed.iter().filter_map(|key| self.owed.get(key)) {
            self.check_owed(owed, &mut out);
        }
        let claims = suspects.blocks.iter().flat_map(|key| self.claims_on(*key));
        let claims: BTreeSet<_> = claims.chain(touched.externals.iter().cloned()).collect();
        for external in claims.iter().filter_map(|key| self.externals.get(key)) {
            self.check_external(external, &mut out);
        }
        out.once()
    }

    fn suspects(&self, before: &Self, touched: &Touched) -> (Suspects, Loops) {
        let mut all = Suspects {
            sessions: touched.sessions.clone(),
            tabs: touched.tabs.clone(),
            blocks: touched.blocks.clone(),
            closes: touched.closes.clone(),
            stops: touched.stops.clone(),
            owed: touched.owed.clone(),
            ..Suspects::default()
        };
        for (was, is) in changes(&touched.sessions, &before.sessions, &self.sessions) {
            if let (Some(gone), None) = (was, is) {
                all.tabs.extend(self.tabs_of(gone.key));
                let members = self.members_of(gone.key);
                all.blocks.extend(members.map(|(_, block)| block));
                all.closes
                    .extend(self.closes_of(CloseTarget::Session(gone.key)));
            }
        }
        for (was, is) in changes(&touched.tabs, &before.tabs, &self.tabs) {
            if was.map(|tab| tab.session) != is.map(|tab| tab.session) {
                let either = was.into_iter().chain(is);
                all.sessions.extend(either.map(|tab| tab.session));
            }
            if let (Some(gone), None) = (was, is) {
                all.closes
                    .extend(self.closes_of(CloseTarget::Tab(gone.key)));
            }
            moved(was.map(AsRef::as_ref), is.map(AsRef::as_ref), &mut all);
        }
        for (was, is) in changes(&touched.blocks, &before.blocks, &self.blocks) {
            self.suspect_block(was.map(AsRef::as_ref), is.map(AsRef::as_ref), &mut all);
        }
        let loops = self.loops_through(&all.linked);
        all.blocks.extend(loops.blocks());
        for name in &touched.externals {
            // The block it names, and the one it named and may no longer.
            let is = self.externals.get(name);
            let was = before.externals.get(name);
            all.blocks
                .extend(was.into_iter().chain(is).map(|row| row.block));
        }
        (all, loops)
    }

    fn suspect_block(&self, was: Option<&Block>, is: Option<&Block>, all: &mut Suspects) {
        let either = || was.into_iter().chain(is);
        all.homes.extend(either().map(|block| block.session));
        let Some(key) = either().map(|block| block.key).next() else {
            return;
        };
        all.stops
            .extend(self.stops_of(key).map(|stop| (key, stop.run.id)));
        all.owed
            .extend(either().filter_map(|block| match block.home {
                Home::On(host) => Some((host, key)),
                _ => None,
            }));
        if was.map(links) != is.map(links) {
            all.linked.insert(key);
        }
        // How deep it is bound is how deep everything bound to it is.
        if was.map(|b| b.bound_to) != is.map(|b| b.bound_to) && is.is_some() {
            all.blocks.extend(self.with_bound(key));
        }
        if was.map(relied_on) == is.map(relied_on) {
            return;
        }
        all.tabs.extend(self.tabs_with(key));
        all.blocks.extend(self.children_of(key));
        all.blocks.extend(self.guests_of(key));
        all.closes.extend(self.closes_of(CloseTarget::Block(key)));
    }

    /// Whether a block that is not bound to another keeps a session.
    pub(super) fn is_kept(&self, session: SessionKey) -> bool {
        let first = self.members_of(session).next();
        first.is_some_and(|(bound, _)| !bound)
    }

    /// What a close names, if it is still there.
    pub(super) fn has(&self, target: CloseTarget) -> bool {
        match target {
            CloseTarget::Session(key) => self.session(key).is_some(),
            CloseTarget::Tab(key) => self.tab(key).is_some(),
            CloseTarget::Block(key) => self.block(key).is_some(),
        }
    }

    /// Every spot a block is in, the one its session orders first first.
    /// `twice` has the blocks one tab holds more than once.
    fn spots_of(&self, block: BlockKey, twice: &BTreeSet<BlockKey>) -> Vec<TabKey> {
        let mut tabs: Vec<_> = self.tabs_with(block).collect();
        if tabs.len() > 1 {
            tabs.sort_by_key(|key| {
                let session = self.tab(*key).and_then(|tab| self.session(tab.session));
                let at = session.and_then(|s| s.tabs.iter().position(|tab| tab == key));
                (
                    at.is_none(),
                    at.and_then(|_| session.map(|s| s.key)),
                    at,
                    *key,
                )
            });
        }
        if twice.contains(&block) {
            tabs.extend(tabs.first().copied());
        }
        tabs
    }

    fn check_name_alone(&self, key: SessionKey, name: &str, out: &mut Found) {
        let mut named = self.sessions_named(name);
        let first = named.next().unwrap_or(key);
        for other in named {
            out.add(Record::Session(other), Rule::NameTaken(first));
        }
    }

    fn check_number_alone(&self, block: &Block, out: &mut Found) {
        let mut numbered = self.blocks_numbered(block.alias);
        let first = numbered.next().unwrap_or(block.key);
        for other in numbered {
            out.add(Record::Block(other), Rule::AliasTaken(first));
        }
    }

    /// Whether a debug build holds this change to all the records and not only
    /// to those it touched. That costs as much as there are records, so of many
    /// changes to a large model only some are.
    #[cfg(debug_assertions)]
    pub(super) const fn is_held_to_whole(&self) -> bool {
        let records = self.blocks.len() + self.receipts.len();
        records <= 128 || records.is_multiple_of(64)
    }

    /// The narrow check, the full one and the indexes must agree. Panics if
    /// they don't: whichever is wrong, the next request would build on it.
    #[cfg(debug_assertions)]
    pub(super) fn assert_checked(&self, narrow: &[Broken]) {
        super::map::uncounted(|| {
            let full = self.check();
            let missed = full.iter().find(|broken| !narrow.contains(broken));
            assert_eq!(missed, None, "the narrow check missed it");
            let extra = narrow.iter().find(|broken| !full.contains(broken));
            assert_eq!(extra, None, "only the narrow check found it");
            assert!(
                self.index == super::index::Index::of(self),
                "an index fell behind its rows"
            );
        });
    }
}

#[cfg(test)]
#[path = "narrow_tests.rs"]
mod tests;
