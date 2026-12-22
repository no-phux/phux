//! Undoing a request that only organized things.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::answer::Refusal;
use super::work::Work;
use crate::activation::SessionLifetime;
use crate::block::model::Model;
use crate::block::open::Kept;
use crate::block::party::Reach;
use crate::block::record::{Block, Detached};
use crate::block::request::Op;
use crate::block::rule::Record;
use crate::block::run::CloseTarget;
use crate::block::session::{Session, Tab};
use crate::keys::{BlockKey, OperationId, SessionKey, TabKey};

/// What a request changed, both ways, kept in its receipt.
///
/// It is undone only while everything it touched is still as it left it, and
/// then exactly: a tab comes back whole, dividers and unknown fields too. Runs
/// are not part of it, so a program that ended since does not stand in the
/// way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undo {
    changes: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    Session {
        /// The whole record, in case the request ended it.
        before: Box<Session>,
        after: Option<SessionPart>,
    },
    Tab {
        key: TabKey,
        before: Option<Box<Tab>>,
        after: Option<Box<Tab>>,
    },
    Block {
        key: BlockKey,
        before: BlockPart,
        after: BlockPart,
    },
}

/// The part of a session requests that can be undone may change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SessionPart {
    name: String,
    lifetime: SessionLifetime,
    awaiting: bool,
    tabs: Vec<TabKey>,
    project: Option<String>,
}

/// The same for a block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct BlockPart {
    session: SessionKey,
    name: Option<String>,
    reach: Reach,
    detached: Option<Kept<Detached>>,
}

impl SessionPart {
    fn of(session: &Session) -> Self {
        Self {
            name: session.name.clone(),
            lifetime: session.lifetime,
            awaiting: session.awaiting,
            tabs: session.tabs.clone(),
            project: session.attrs.project_link.clone(),
        }
    }

    fn give(self, session: &mut Session) {
        session.name = self.name;
        session.lifetime = self.lifetime;
        session.awaiting = self.awaiting;
        session.tabs = self.tabs;
        session.attrs.project_link = self.project;
    }
}

impl BlockPart {
    fn of(block: &Block) -> Self {
        Self {
            session: block.session,
            name: block.name.clone(),
            reach: block.reach,
            detached: block.detached.clone(),
        }
    }

    fn give(self, block: &mut Block) {
        block.session = self.session;
        block.name = self.name;
        block.reach = self.reach;
        block.detached = self.detached;
    }
}

/// Whether a request can be undone. What opens is closed, what closes has an
/// undo of its own, and what ran has run.
const fn can_undo(op: &Op) -> bool {
    matches!(
        op,
        Op::SessionRename { .. }
            | Op::SessionSetLifetime { .. }
            | Op::SessionSetProject { .. }
            | Op::SessionAccept { .. }
            | Op::TabRename { .. }
            | Op::TabLock { .. }
            | Op::TabMove { .. }
            | Op::Place { .. }
            | Op::Swap { .. }
            | Op::SetDivider { .. }
            | Op::SetFront { .. }
            | Op::BlockRename { .. }
            | Op::SetReach { .. }
            | Op::Undo { .. }
    )
}

fn same_tab(a: Option<&Tab>, b: Option<&Tab>) -> bool {
    let unversioned = |tab: &Tab| Tab {
        revision: crate::keys::Revision::ZERO,
        ..tab.clone()
    };
    a.map(unversioned) == b.map(unversioned)
}

impl Undo {
    /// How to undo what `op` did, or `None` if it can't be. A request that
    /// made or removed a block can't.
    pub(super) fn of(op: &Op, before: &Model, after: &Model) -> Option<Self> {
        if !can_undo(op) || !before.blocks.keys().eq(after.blocks.keys()) {
            return None;
        }
        let mut changes = Vec::new();
        for was in before.sessions() {
            let is = after.session(was.key).map(SessionPart::of);
            if is.as_ref() != Some(&SessionPart::of(was)) {
                let before = Box::new(was.clone());
                changes.push(Change::Session { before, after: is });
            }
        }
        let tabs: BTreeSet<_> = before.tabs.keys().chain(after.tabs.keys()).collect();
        for key in tabs {
            let (was, is) = (before.tab(*key), after.tab(*key));
            if !same_tab(was, is) {
                changes.push(Change::Tab {
                    key: *key,
                    before: was.cloned().map(Box::new),
                    after: is.cloned().map(Box::new),
                });
            }
        }
        for (was, is) in before.blocks().zip(after.blocks()) {
            let (key, before, after) = (was.key, BlockPart::of(was), BlockPart::of(is));
            if before != after {
                changes.push(Change::Block { key, before, after });
            }
        }
        Some(Self { changes })
    }
}

impl Work<'_> {
    pub(super) fn undo(&mut self, original: OperationId) -> Result<(), Refusal> {
        let receipt = self.before.receipt(original);
        let undo = receipt.and_then(|receipt| receipt.undo.clone());
        for change in undo.ok_or(Refusal::NothingToUndo)?.changes {
            match change {
                Change::Session { before, after } => self.undo_session(*before, after.as_ref())?,
                Change::Tab { key, before, after } => {
                    self.undo_tab(key, before.map(|tab| *tab), after.as_deref())?;
                }
                Change::Block { key, before, after } => {
                    self.may_edit(Record::Block(key))?;
                    let block = self.model.block(key).map(BlockPart::of);
                    if block != Some(after) {
                        return Err(Refusal::ChangedSince(Record::Block(key)));
                    }
                    before.give(self.block_mut(key)?);
                }
            }
        }
        Ok(())
    }

    fn undo_session(
        &mut self,
        before: Session,
        after: Option<&SessionPart>,
    ) -> Result<(), Refusal> {
        let key = before.key;
        self.may_edit(Record::Session(key))?;
        let now = self.model.session(key).map(SessionPart::of);
        if now.as_ref() != after {
            return Err(Refusal::ChangedSince(Record::Session(key)));
        }
        self.not_closing(CloseTarget::Session(key))?;
        if now.is_some() {
            SessionPart::of(&before).give(self.session_mut(key)?);
            return Ok(());
        }
        // Its revision goes on from the one readers last saw.
        let revision = before.revision.next();
        let session = Session { revision, ..before };
        self.model.sessions.insert(key, Arc::new(session));
        Ok(())
    }

    fn undo_tab(
        &mut self,
        key: TabKey,
        before: Option<Tab>,
        after: Option<&Tab>,
    ) -> Result<(), Refusal> {
        self.may_edit(Record::Tab(key))?;
        let now = self.model.tab(key);
        if !same_tab(now, after) {
            return Err(Refusal::ChangedSince(Record::Tab(key)));
        }
        self.not_closing(CloseTarget::Tab(key))?;
        let revision = now.map(|tab| tab.revision);
        let Some(before) = before else {
            self.model.tabs.remove(&key);
            return Ok(());
        };
        let revision = revision.unwrap_or_else(|| before.revision.next());
        let tab = Tab { revision, ..before };
        self.model.tabs.insert(key, Arc::new(tab));
        Ok(())
    }
}
