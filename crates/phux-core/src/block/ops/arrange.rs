//! The whole layout of a session at once, for clients that know no smaller
//! request.

use std::collections::BTreeSet;

use super::answer::{Delta, Gone, Refusal};
use super::work::Work;
use crate::actor::Verb;
use crate::block::facts::Facts;
use crate::block::layout::{LayoutNode, Stack};
use crate::block::open::{Extra, Kept};
use crate::block::party::{ActsFor, Attribution, Evidence, Party, Reach};
use crate::block::record::{Block, Detached, Home, OnEnd, Why};
use crate::block::request::{ArrangedTab, RemoteEntry};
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
        remote: &[RemoteEntry],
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
        let was: BTreeSet<_> = self.placed(&old);
        let keys: Vec<_> = tabs.iter().map(|tab| tab.key).collect();
        for key in old.iter().filter(|key| !keys.contains(key)) {
            self.may_edit(Record::Tab(*key))?;
            self.not_closing(CloseTarget::Tab(*key))?;
            self.drop_tab_row(*key);
        }
        for tab in tabs {
            self.arrange_tab(session, tab)?;
        }
        self.session_mut(session)?.tabs.clone_from(&keys);
        self.match_entries(session, &keys, remote)?;
        let is = self.placed(&keys);
        for key in is.symmetric_difference(&was) {
            if self.model.block(*key).is_none() {
                continue;
            }
            self.may(Verb::Organize, Record::Block(*key))?;
            let (why, since) = (Why::NotPlaced.into(), self.now);
            let gone = !is.contains(key);
            self.block_mut(*key)?.detached = gone.then(|| Detached { why, since }.into());
        }
        Ok(())
    }

    /// Make the session's unmatched blocks the ones in `remote`: a 1.x layout
    /// is the only place they exist.
    fn match_entries(
        &mut self,
        session: SessionKey,
        tabs: &[TabKey],
        remote: &[RemoteEntry],
    ) -> Result<(), Refusal> {
        let listed: BTreeSet<_> = remote.iter().map(|entry| entry.key).collect();
        let members = self.model.blocks_of(session);
        let left_out = members.filter(|block| {
            matches!(block.home, Home::Unmatched { .. }) && !listed.contains(&block.key)
        });
        let left_out: Vec<_> = left_out.map(|block| block.key).collect();
        let placed = self.placed(tabs);
        let all_shown = listed.iter().all(|key| placed.contains(key));
        if !all_shown || left_out.iter().any(|key| placed.contains(key)) {
            return Err(Refusal::Invalid(
                "the remote entries listed are not the ones in the layout",
            ));
        }
        for key in left_out {
            self.may(Verb::Organize, Record::Block(key))?;
            self.drop_block(key, Gone::Unshown)?;
        }
        for entry in remote {
            self.match_entry(session, entry)?;
        }
        Ok(())
    }

    fn match_entry(&mut self, session: SessionKey, entry: &RemoteEntry) -> Result<(), Refusal> {
        let home = Home::Unmatched {
            host_name: entry.host_name.clone(),
            old_id: entry.old_id,
        };
        if let Some(block) = self.model.block(entry.key) {
            // The entry an old client points at something else is still the
            // same entry.
            let ours = matches!(block.home, Home::Unmatched { .. }) && block.session == session;
            if !ours {
                return Err(Refusal::AlreadyHere(entry.key));
            }
            let mut block = self.block_mut(entry.key)?;
            block.home = home;
            return Ok(());
        }
        let alias = self.take_number()?;
        let unknown = Attribution {
            party: Party::Unknown.into(),
            evidence: Evidence::Imported.into(),
            label: None,
        };
        self.beside.push(Delta::DropTombstone(entry.key));
        self.write(Block {
            key: entry.key,
            alias,
            session,
            home,
            borrowed: true,
            facts: Facts::UNSEEN.into(),
            made_by: entry.made_by.clone().into(),
            name: None,
            tags: BTreeSet::new(),
            detached: None,
            bound_to: None,
            runs_in: None,
            started_by: unknown.into(),
            chosen: Kept::default(),
            acts_for: ActsFor::Unknown.into(),
            reach: Reach::Granted,
            created: self.now,
            on_end: OnEnd::Keep,
            run: None,
            external: None,
            needs: BTreeSet::new(),
            revision: Revision::FIRST,
            extra: Extra::new(),
        });
        Ok(())
    }

    fn placed(&self, tabs: &[TabKey]) -> BTreeSet<BlockKey> {
        let tabs = tabs.iter().filter_map(|key| self.model.tab(*key));
        tabs.flat_map(Tab::blocks).collect()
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
            self.write(tab);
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
        let mut tab = self.tab_mut(new.key)?;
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
