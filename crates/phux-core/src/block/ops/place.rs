//! Where a block goes, and what has to go with it.

use std::collections::BTreeSet;

use super::answer::{Gone, Refusal};
use super::work::Work;
use crate::actor::Verb;
use crate::block::layout::LayoutNode;
use crate::block::model::shown_with;
use crate::block::record::{Detached, Home, Why};
use crate::block::request::PlaceAt;
use crate::block::rule::Record;
use crate::block::run::CloseTarget;
use crate::keys::{BlockKey, SessionKey, TabKey};

/// The session a place is in, and the tab if that exists already.
type Target = (SessionKey, Option<TabKey>);

impl Work<'_> {
    /// Put a block somewhere else. If it is closing, that close is undone:
    /// someone still wants it.
    pub(super) fn place(&mut self, key: BlockKey, at: &PlaceAt) -> Result<(), Refusal> {
        let from = self.block(key)?.session;
        self.may_edit(Record::Block(key))?;
        self.keep_open(key);
        let (to, tab) = self.target(at)?;
        if anchor(at) == Some(key) {
            return Err(Refusal::Invalid("a block can't be placed by itself"));
        }
        if let Some(tab) = tab {
            self.may_edit(Record::Tab(tab))?;
        }
        let source = self
            .model
            .tab_of(key)
            .map(|tab| (tab.key, tab.blocks().count()));
        if let Some((source, _)) = source {
            self.may_edit(Record::Tab(source))?;
        }
        // Along the edge of a tab it already fills.
        if source.is_some_and(|(source, count)| count == 1 && tab == Some(source)) {
            return self.not_closing(CloseTarget::Block(key));
        }
        if from != to {
            self.may(Verb::Organize, Record::Session(to))?;
            let moving = self.followers(&[key], false)?;
            self.go_to(to, &moving)?;
        }
        self.take_out(key)?;
        self.put(key, at)?;
        self.not_closing(CloseTarget::Block(key))
    }

    /// Undo the closes that name a block or one it is bound to.
    fn keep_open(&mut self, key: BlockKey) {
        let chain = self.model.chain(key, |block| block.bound_to);
        let closes = chain.flat_map(|block| self.model.closes_of(CloseTarget::Block(block.key)));
        let closes: Vec<_> = closes.collect();
        for close in closes {
            self.drop_close(close);
        }
    }

    /// Where a place is, if something may be put there now.
    pub(super) fn target(&self, at: &PlaceAt) -> Result<Target, Refusal> {
        let by = |key: BlockKey| -> Result<Target, Refusal> {
            let tab = self.tab_with(key)?;
            Ok((self.tab(tab)?.session, Some(tab)))
        };
        let (session, tab) = match at {
            PlaceAt::NewTab { session, .. } => {
                self.understood(&Record::Session(*session))?;
                (*session, None)
            }
            PlaceAt::Detached { session, .. } => (*session, None),
            PlaceAt::Beside { block, .. } | PlaceAt::Stack { with: block } => by(*block)?,
            PlaceAt::Edge { tab, .. } => (self.tab(*tab)?.session, Some(*tab)),
            PlaceAt::InsteadOf { block } => {
                let old = self.block(*block)?;
                if !matches!(old.home, Home::Unmatched { .. }) {
                    return Err(Refusal::Invalid(
                        "only an unmatched block gives up its spot",
                    ));
                }
                let tab = self.model.tab_of(*block).map(|tab| tab.key);
                (old.session, tab)
            }
        };
        self.session(session)?;
        self.not_closing(tab.map_or(CloseTarget::Session(session), CloseTarget::Tab))?;
        if let Some(tab) = tab {
            self.understood(&Record::Tab(tab))?;
        }
        Ok((session, tab))
    }

    /// Put a block that is in no tab where `at` says. It is in that session
    /// already.
    pub(super) fn put(&mut self, key: BlockKey, at: &PlaceAt) -> Result<(), Refusal> {
        self.block_mut(key)?.detached = None;
        match at {
            PlaceAt::NewTab {
                session,
                index,
                name,
            } => {
                let layout = LayoutNode::Leaf(key.into());
                self.make_tab(*session, *index, name.clone(), layout)?;
                Ok(())
            }
            PlaceAt::Beside { block, side, share } => {
                let tab = self.tab_with(*block)?;
                let mut tab = self.tab_mut(tab)?;
                Ok(tab.layout.insert_beside(key, *block, *side, *share)?)
            }
            PlaceAt::Stack { with } => {
                let tab = self.tab_with(*with)?;
                Ok(self.tab_mut(tab)?.layout.stack_with(key, *with)?)
            }
            PlaceAt::Edge { tab, side, share } => {
                Ok(self.tab_mut(*tab)?.layout.insert_edge(key, *side, *share)?)
            }
            PlaceAt::InsteadOf { block } => self.take_over(key, *block),
            PlaceAt::Detached { why, .. } => {
                let since = self.now;
                let why = why.clone().into();
                self.detach(key, Detached { why, since })
            }
        }
    }

    /// Give `key` the exact place of `old`, in a tab or not, and drop `old`.
    fn take_over(&mut self, key: BlockKey, old: BlockKey) -> Result<(), Refusal> {
        self.may(Verb::Organize, Record::Block(old))?;
        if let Some(tab) = self.model.tab_of(old).map(|tab| tab.key) {
            self.tab_mut(tab)?.layout.replace(old, key)?;
        } else {
            let old = self.block(old)?;
            // It can't be drawn in itself.
            let detached = if shown_with(old) == Some(key) {
                let (why, since) = (Why::NotPlaced.into(), self.now);
                Some(Detached { why, since }.into())
            } else {
                old.detached.clone()
            };
            self.block_mut(key)?.detached = detached;
        }
        self.drop_block(old, Gone::Replaced)
    }

    /// Exchange two blocks' spots.
    pub(super) fn swap(&mut self, a: BlockKey, b: BlockKey) -> Result<(), Refusal> {
        let (in_a, in_b) = (self.tab_with(a)?, self.tab_with(b)?);
        for (block, tab) in [(a, in_a), (b, in_b)] {
            self.may_edit(Record::Block(block))?;
            self.may_edit(Record::Tab(tab))?;
            self.not_closing(CloseTarget::Block(block))?;
        }
        if in_a == in_b {
            return Ok(self.tab_mut(in_a)?.layout.swap(a, b)?);
        }
        let (of_a, of_b) = (self.block(a)?.session, self.block(b)?.session);
        self.tab_mut(in_a)?.layout.replace(a, b)?;
        self.tab_mut(in_b)?.layout.replace(b, a)?;
        if of_a == of_b {
            return Ok(());
        }
        self.may(Verb::Organize, Record::Session(of_a))?;
        self.may(Verb::Organize, Record::Session(of_b))?;
        let (with_a, with_b) = (self.followers(&[a], false)?, self.followers(&[b], false)?);
        self.go_to(of_b, &with_a)?;
        self.go_to(of_a, &with_b)
    }

    /// `blocks` and everything that has to change session with them: what is
    /// bound to one, and what is drawn in the spot of one. With `parents`,
    /// also what one is bound to.
    ///
    /// Refused, naming the block, when a bound pair would be split because
    /// its other half has a spot of its own.
    pub(super) fn followers(
        &self,
        blocks: &[BlockKey],
        parents: bool,
    ) -> Result<Vec<BlockKey>, Refusal> {
        let mut all = blocks.to_vec();
        let mut seen: BTreeSet<_> = blocks.iter().copied().collect();
        let mut at = 0;
        while let Some(key) = all.get(at).copied() {
            at += 1;
            let mut tied: BTreeSet<_> = self.model.children_of(key).collect();
            tied.extend(self.block(key)?.bound_to.filter(|_| parents));
            tied.extend(self.model.guests_of(key).filter(|guest| {
                let guest = self.model.block(*guest);
                guest.is_some_and(|guest| guest.bound_to.is_none())
            }));
            for other in tied {
                if !seen.insert(other) {
                    continue;
                }
                if self.block(other)?.detached.is_none() {
                    return Err(Refusal::Bound {
                        block: other,
                        to: key,
                    });
                }
                all.push(other);
            }
        }
        for key in &all {
            let parent = self.block(*key)?.bound_to;
            if let Some(parent) = parent.filter(|parent| !seen.contains(parent)) {
                return Err(Refusal::Bound {
                    block: *key,
                    to: parent,
                });
            }
        }
        Ok(all)
    }

    /// Change the session of every block in `blocks`.
    pub(super) fn go_to(
        &mut self,
        session: SessionKey,
        blocks: &[BlockKey],
    ) -> Result<(), Refusal> {
        for key in blocks {
            self.may(Verb::Organize, Record::Block(*key))?;
            self.block_mut(*key)?.session = session;
        }
        Ok(())
    }
}

const fn anchor(at: &PlaceAt) -> Option<BlockKey> {
    match at {
        PlaceAt::Beside { block, .. }
        | PlaceAt::Stack { with: block }
        | PlaceAt::InsteadOf { block } => Some(*block),
        PlaceAt::NewTab { .. } | PlaceAt::Edge { .. } | PlaceAt::Detached { .. } => None,
    }
}
