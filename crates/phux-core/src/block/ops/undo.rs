//! Undoing a request that only organized things.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::answer::Refusal;
use super::rows::{Touched, changes};
use super::work::Work;
use crate::activation::SessionLifetime;
use crate::actor::Verb;
use crate::block::layout::{LayoutNode, Stack};
use crate::block::model::Model;
use crate::block::names::TagName;
use crate::block::open::{Kept, Open};
use crate::block::party::Reach;
use crate::block::record::{Block, Chosen, Detached, Notices};
use crate::block::request::Op;
use crate::block::rule::{Record, Rule};
use crate::block::run::CloseTarget;
use crate::block::session::{Session, Tab};
use crate::keys::{BlockKey, OperationId, Revision, SessionKey, TabKey};

/// What a request changed, both ways, kept in its receipt.
///
/// Only the fields it changed. It is undone while each of those is still as
/// it left it, whatever happened to the rest: a rename is undone after a
/// divider moved, and a move after a tab was opened next to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undo {
    changes: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    /// The request ended an ephemeral session.
    SessionEnded(Box<Session>),
    Session(Box<SessionChange>),
    TabMade(Box<Tab>),
    TabGone(Box<Tab>),
    Tab(Box<TabChange>),
    Block(Box<BlockChange>),
}

/// One field, before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Pair<T> {
    before: T,
    after: T,
}

type Field<T> = Option<Pair<T>>;

macro_rules! changed {
    ($(#[$doc:meta])* $name:ident of $key:ty { $($field:ident: $type:ty = $read:expr;)* }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        struct $name {
            key: $key,
            $(
                #[serde(default, skip_serializing_if = "Option::is_none")]
                $field: Field<$type>,
            )*
        }

        impl $name {
            /// The fields that differ, or `None` if none does.
            fn between(
                before: &<$key as Keyed>::Row,
                after: &<$key as Keyed>::Row,
            ) -> Option<Self> {
                let change = Self {
                    key: before.key,
                    $($field: pair($read(before), $read(after)),)*
                };
                let none = true $(&& change.$field.is_none())*;
                (!none).then_some(change)
            }

            /// Whether every field it holds is still as the request left it.
            fn stands(&self, now: &<$key as Keyed>::Row) -> bool {
                true $(&& self.$field.as_ref().is_none_or(|field| field.after == $read(now)))*
            }
        }
    };
}

/// Names the row a key belongs to, for [`changed!`].
trait Keyed {
    type Row;
}

impl Keyed for SessionKey {
    type Row = Session;
}

impl Keyed for TabKey {
    type Row = Tab;
}

impl Keyed for BlockKey {
    type Row = Block;
}

type Place = (SessionKey, Option<Kept<Detached>>);

changed! {
    /// What a request changed about a session. Its tab order is compared
    /// apart: tabs that came or went since are no change to it.
    SessionChange of SessionKey {
        name: String = |s: &Session| s.name.clone();
        lifetime: SessionLifetime = |s: &Session| s.lifetime;
        awaiting: bool = |s: &Session| s.awaiting;
        place: Option<u64> = |s: &Session| s.place;
        project: Option<String> = |s: &Session| s.attrs.project_link.clone();
        notices: Open<Notices> = |s: &Session| s.notices.clone();
        tabs: Vec<TabKey> = |s: &Session| s.tabs.clone();
    }
}

changed! {
    /// What a request changed about a tab.
    TabChange of TabKey {
        session: SessionKey = |t: &Tab| t.session;
        name: Option<String> = |t: &Tab| t.name.clone();
        locked: bool = |t: &Tab| t.locked;
        layout: LayoutNode<Stack> = |t: &Tab| t.layout.clone();
    }
}

changed! {
    /// What a request changed about a block.
    BlockChange of BlockKey {
        place: Place = |b: &Block| (b.session, b.detached.clone());
        name: Option<String> = |b: &Block| b.name.clone();
        tags: BTreeSet<TagName> = |b: &Block| b.tags.clone();
        notices: Open<Notices> = |b: &Block| b.notices.clone();
        reach: Reach = |b: &Block| b.reach;
        chosen: Kept<Chosen> = |b: &Block| b.chosen.clone();
    }
}

fn pair<T: PartialEq>(before: T, after: T) -> Field<T> {
    (before != after).then_some(Pair { before, after })
}

fn set<T>(field: Field<T>, to: &mut T) {
    if let Some(pair) = field {
        *to = pair.before;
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
            | Op::SessionNotices { .. }
            | Op::SessionMove { .. }
            | Op::SessionAccept { .. }
            | Op::TabRename { .. }
            | Op::TabLock { .. }
            | Op::TabMove { .. }
            | Op::Place { .. }
            | Op::Swap { .. }
            | Op::SetDivider { .. }
            | Op::SetFront { .. }
            | Op::BlockRename { .. }
            | Op::BlockTag { .. }
            | Op::BlockNotices { .. }
            | Op::SetReach { .. }
            | Op::Undo { .. }
    )
}

impl Undo {
    /// How to undo what `op` did, or `None` if it can't be. A request that
    /// made or removed a block can't.
    pub(super) fn of(op: &Op, before: &Model, after: &Model, touched: &Touched) -> Option<Self> {
        if !can_undo(op) {
            return None;
        }
        let mut all = Vec::new();
        for (was, is) in changes(&touched.sessions, &before.sessions, &after.sessions) {
            match (was, is) {
                (Some(was), Some(is)) => {
                    let change = SessionChange::between(was, is);
                    all.extend(change.map(|change| Change::Session(Box::new(change))));
                }
                (Some(was), None) => {
                    all.push(Change::SessionEnded(Box::new((**was).clone())));
                }
                (None, _) => {}
            }
        }
        for (was, is) in changes(&touched.tabs, &before.tabs, &after.tabs) {
            match (was, is) {
                (Some(was), Some(is)) => {
                    let change = TabChange::between(was, is);
                    all.extend(change.map(|change| Change::Tab(Box::new(change))));
                }
                (Some(was), None) => all.push(Change::TabGone(Box::new((**was).clone()))),
                (None, Some(is)) => all.push(Change::TabMade(Box::new((**is).clone()))),
                (None, None) => {}
            }
        }
        for (was, is) in changes(&touched.blocks, &before.blocks, &after.blocks) {
            let change = BlockChange::between(was?, is?);
            all.extend(change.map(|change| Change::Block(Box::new(change))));
        }
        Some(Self { changes: all })
    }
}

impl Undo {
    /// Blocks whose name it would change.
    pub(super) fn names_blocks(&self) -> impl Iterator<Item = BlockKey> {
        self.changes.iter().filter_map(|change| match change {
            Change::Block(change) if change.name.is_some() => Some(change.key),
            _ => None,
        })
    }

    /// Drop what it would do to a block's name.
    pub(super) fn forget_name(&mut self, key: BlockKey) {
        for change in &mut self.changes {
            if let Change::Block(change) = change
                && change.key == key
            {
                change.name = None;
            }
        }
    }
}

/// `before`, as far as it can be had again: without the tabs that went
/// since, and with each that came since right after the one it follows now.
fn reorder(before: &[TabKey], after: &[TabKey], now: &[TabKey]) -> Vec<TabKey> {
    let kept = |tab: &&TabKey| now.contains(tab) || !after.contains(tab);
    let mut order: Vec<_> = before.iter().filter(kept).copied().collect();
    for (at, tab) in now.iter().enumerate() {
        if after.contains(tab) || order.contains(tab) {
            continue;
        }
        let mut ahead = now[..at].iter().rev();
        let follows = ahead.find_map(|tab| order.iter().position(|other| other == tab));
        order.insert(follows.map_or(0, |at| at + 1), *tab);
    }
    order
}

/// Whether the tabs both lists have are in the same order.
fn same_order(a: &[TabKey], b: &[TabKey]) -> bool {
    let in_b = a.iter().filter(|tab| b.contains(tab));
    in_b.eq(b.iter().filter(|tab| a.contains(tab)))
}

impl Work<'_> {
    pub(super) fn undo(&mut self, original: OperationId) -> Result<(), Refusal> {
        let receipt = self.before.receipt(original);
        let undo = receipt.and_then(|receipt| receipt.undo.clone());
        for change in undo.ok_or(Refusal::NothingToUndo)?.changes {
            match change {
                Change::SessionEnded(session) => self.undo_end(*session)?,
                Change::Session(change) => self.undo_session(*change)?,
                Change::TabMade(tab) => self.undo_make(&tab)?,
                Change::TabGone(tab) => self.undo_drop(*tab)?,
                Change::Tab(change) => self.undo_tab(*change)?,
                Change::Block(change) => self.undo_block(*change)?,
            }
        }
        Ok(())
    }

    fn undo_end(&mut self, session: Session) -> Result<(), Refusal> {
        let record = Record::Session(session.key);
        self.may(Verb::Organize, record.clone())?;
        if self.model.session(session.key).is_some() {
            return Err(Refusal::ChangedSince(record));
        }
        // Its revision goes on from the one readers last saw.
        let revision = session.revision.next();
        let session = Session {
            revision,
            ..session
        };
        self.write(session);
        Ok(())
    }

    fn undo_session(&mut self, mut change: SessionChange) -> Result<(), Refusal> {
        let (key, record) = (change.key, Record::Session(change.key));
        self.may_edit(record.clone())?;
        if change.place.is_some() {
            self.may(Verb::Organize, Record::Host)?;
        }
        self.not_closing(CloseTarget::Session(key))?;
        let session = self.session(key)?;
        if let Some(tabs) = change.tabs.take() {
            let now = &session.tabs;
            if !same_order(&tabs.after, now) {
                return Err(Refusal::ChangedSince(record));
            }
            let order = reorder(&tabs.before, &tabs.after, now);
            self.session_mut(key)?.tabs = order;
        }
        if !change.stands(self.session(key)?) {
            return Err(Refusal::ChangedSince(record));
        }
        let mut session = self.session_mut(key)?;
        set(change.name, &mut session.name);
        set(change.lifetime, &mut session.lifetime);
        set(change.awaiting, &mut session.awaiting);
        set(change.place, &mut session.place);
        set(change.notices, &mut session.notices);
        set(change.project, &mut session.attrs.project_link);
        Ok(())
    }

    fn undo_make(&mut self, made: &Tab) -> Result<(), Refusal> {
        let record = Record::Tab(made.key);
        self.may_edit(record.clone())?;
        self.not_closing(CloseTarget::Tab(made.key))?;
        let revision = Revision::ZERO;
        let is = self.model.tab(made.key).cloned();
        let is = is.map(|tab| Tab { revision, ..tab });
        let was = Tab {
            revision,
            ..made.clone()
        };
        if is.as_ref() != Some(&was) {
            return Err(Refusal::ChangedSince(record));
        }
        self.drop_tab_row(made.key);
        Ok(())
    }

    fn undo_drop(&mut self, tab: Tab) -> Result<(), Refusal> {
        self.may(Verb::Organize, Record::Tab(tab.key))?;
        self.session(tab.session)?;
        self.not_closing(CloseTarget::Session(tab.session))?;
        let revision = tab.revision.next();
        let tab = Tab { revision, ..tab };
        self.write(tab);
        Ok(())
    }

    fn undo_tab(&mut self, change: TabChange) -> Result<(), Refusal> {
        let (key, record) = (change.key, Record::Tab(change.key));
        self.may_edit(record.clone())?;
        self.not_closing(CloseTarget::Tab(key))?;
        if !change.stands(self.tab(key)?) {
            return Err(Refusal::ChangedSince(record));
        }
        let mut tab = self.tab_mut(key)?;
        set(change.session, &mut tab.session);
        set(change.name, &mut tab.name);
        set(change.locked, &mut tab.locked);
        set(change.layout, &mut tab.layout);
        Ok(())
    }

    fn undo_block(&mut self, change: BlockChange) -> Result<(), Refusal> {
        let (key, record) = (change.key, Record::Block(change.key));
        self.may_edit(record.clone())?;
        if !change.stands(self.block(key)?) {
            return Err(Refusal::ChangedSince(record));
        }
        if let Some(Pair { before, .. }) = &change.place {
            // It goes back to a session that may be closing, or gone, though
            // nothing about that session itself is being undone.
            let session = Record::Session(before.0);
            if self.model.session(before.0).is_none() {
                return Err(Refusal::ChangedSince(session));
            }
            self.may(Verb::Organize, session)?;
            self.not_closing(CloseTarget::Session(before.0))?;
        }
        if change.notices.is_some() {
            let session = self.block(key)?.session;
            self.may(Verb::Organize, Record::Session(session))?;
        }
        let mut block = self.block_mut(key)?;
        if let Some(Pair { before, .. }) = change.place {
            (block.session, block.detached) = before;
        }
        set(change.name, &mut block.name);
        set(change.tags, &mut block.tags);
        set(change.notices, &mut block.notices);
        set(change.reach, &mut block.reach);
        set(change.chosen, &mut block.chosen);
        Ok(())
    }

    /// An undo that would break a rule was overtaken: something it does not
    /// touch changed so that the old state no longer fits.
    pub(super) fn overtaken(&self, op: &Op, why: Refusal) -> Refusal {
        let (Op::Undo { .. }, Refusal::Breaks(broken)) = (op, &why) else {
            return why;
        };
        match (&broken.record, &broken.rule) {
            // Of the two that share the name, the one that had it already.
            (Record::Session(one), Rule::NameTaken(other)) => {
                let was = self.before.session(*other).map(|session| &session.name);
                let ours = was != self.model.session(*other).map(|session| &session.name);
                Refusal::NameTaken(if ours { *one } else { *other })
            }
            (record, _) => Refusal::ChangedSince(record.clone()),
        }
    }
}
