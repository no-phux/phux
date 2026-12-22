//! The whole layout of a session at once, for clients that know no smaller
//! request.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::answer::Refusal;
use super::work::Work;
use crate::actor::Verb;
use crate::block::layout::{LayoutNode, Stack};
use crate::block::open::Extra;
use crate::block::record::{Detached, Why};
use crate::block::request::ArrangedTab;
use crate::block::rule::Record;
use crate::block::run::CloseTarget;
use crate::block::session::Tab;
use crate::keys::{BlockKey, Revision, SessionKey, TabKey};

impl Work<'_> {
    /// Make `tabs` the session's only tabs. Blocks they leave out stay in the
    /// session, in no tab. A tab that keeps its key keeps its lock and
    /// everything this build does not know about it.
    pub(super) fn arrange(
        &mut self,
        session: SessionKey,
        seen: &[(TabKey, Revision)],
        tabs: &[ArrangedTab],
    ) -> Result<(), Refusal> {
        if !self.given.line1 {
            return Err(Refusal::Invalid("only for clients older than 2.0"));
        }
        self.may_edit(Record::Session(session))?;
        self.not_closing(CloseTarget::Session(session))?;
        let old = self.session(session)?.tabs.clone();
        let mut now = Vec::with_capacity(old.len());
        for key in &old {
            now.push((*key, self.tab(*key)?.revision));
        }
        if now != seen {
            return Err(Refusal::ChangedSince(Record::Session(session)));
        }
        let was: BTreeSet<_> = self.placed(&old)?;
        let keys: Vec<_> = tabs.iter().map(|tab| tab.key).collect();
        for key in old.iter().filter(|key| !keys.contains(key)) {
            self.may_edit(Record::Tab(*key))?;
            self.not_closing(CloseTarget::Tab(*key))?;
            self.model.tabs.remove(key);
        }
        for tab in tabs {
            self.arrange_tab(session, tab)?;
        }
        self.session_mut(session)?.tabs.clone_from(&keys);
        let is = self.placed(&keys)?;
        for key in is.symmetric_difference(&was) {
            self.may(Verb::Organize, Record::Block(*key))?;
            let (why, since) = (Why::NotPlaced.into(), self.now);
            let gone = !is.contains(key);
            self.block_mut(*key)?.detached = gone.then(|| Detached { why, since }.into());
        }
        Ok(())
    }

    fn placed(&self, tabs: &[TabKey]) -> Result<BTreeSet<BlockKey>, Refusal> {
        let mut all = BTreeSet::new();
        for key in tabs {
            all.extend(self.tab(*key)?.blocks());
        }
        Ok(all)
    }

    fn arrange_tab(&mut self, session: SessionKey, new: &ArrangedTab) -> Result<(), Refusal> {
        let Some(old) = self.model.tab(new.key) else {
            let tab = Tab {
                key: new.key,
                session,
                name: new.name.clone(),
                locked: false,
                layout: new.layout.clone(),
                needs: BTreeSet::new(),
                revision: Revision::FIRST,
                extra: Extra::new(),
            };
            self.model.tabs.insert(new.key, Arc::new(tab));
            return Ok(());
        };
        if old.session != session {
            return Err(Refusal::Invalid("another session has a tab with this id"));
        }
        let same = same_layout(&old.layout, &new.layout);
        if same && old.name == new.name {
            return Ok(());
        }
        self.may_edit(Record::Tab(new.key))?;
        if !same {
            self.not_closing(CloseTarget::Tab(new.key))?;
        }
        let tab = self.tab_mut(new.key)?;
        tab.name.clone_from(&new.name);
        if !same {
            tab.layout.clone_from(&new.layout);
        }
        Ok(())
    }
}

/// Whether two layouts say the same, whatever a newer build added to one:
/// the client that sent the other could not have kept it.
fn same_layout(a: &LayoutNode<Stack>, b: &LayoutNode<Stack>) -> bool {
    match (a, b) {
        (LayoutNode::Leaf(a), LayoutNode::Leaf(b)) => {
            a.blocks() == b.blocks() && a.default_front() == b.default_front()
        }
        (LayoutNode::Split(a), LayoutNode::Split(b)) => {
            (a.axis, a.share) == (b.axis, b.share)
                && same_layout(&a.first, &b.first)
                && same_layout(&a.second, &b.second)
        }
        _ => false,
    }
}
