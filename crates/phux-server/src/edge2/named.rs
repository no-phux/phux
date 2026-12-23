//! Every record a request names.
//!
//! What a sender can't see does not exist for it. That is checked here,
//! once, when a request is read, and in the same words for what is hidden
//! and for what was never there.

use phux_core::block::{
    BlockKey, BlockRef, CloseTarget, LayoutNode, NewBlock, NewStack, NewTab, Op, Party, PlaceAt,
    Record, Role, Why,
};

use super::seen::Seen;

/// One thing a request names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Named {
    Record(Record),
    /// A block on the host it says.
    Block(BlockRef),
}

impl From<BlockKey> for Named {
    fn from(key: BlockKey) -> Self {
        Self::Record(Record::Block(key))
    }
}

/// The first thing `op` names that the sender can't see.
///
/// A key that a request gives to a new block is not one: that has to be
/// free, and only a host link may choose it.
pub(super) fn missing(op: &Op, seen: &Seen<'_>) -> Option<Record> {
    if seen.viewer.sees_all() {
        // Core says what is not there.
        return None;
    }
    let lacks = |named: &Named| match named {
        Named::Record(record) => !seen.has(record),
        Named::Block(block) => seen.by_reference(*block).is_none(),
    };
    let missing = every(op).into_iter().find(lacks)?;
    Some(match missing {
        Named::Record(record) => record,
        Named::Block(block) => Record::Block(block.block),
    })
}

fn every(op: &Op) -> Vec<Named> {
    let session = |key| Named::Record(Record::Session(key));
    let tab = |key| Named::Record(Record::Tab(key));
    match op {
        Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => {
            tabs.iter().flat_map(in_tab).collect()
        }
        Op::SessionRename { session: key, .. }
        | Op::SessionSetLifetime { session: key, .. }
        | Op::SessionSetProject { session: key, .. }
        | Op::SessionAccept { session: key, .. } => vec![session(*key)],
        Op::TabOpen {
            session: key, tab, ..
        } => std::iter::once(session(*key)).chain(in_tab(tab)).collect(),
        Op::TabRename { tab: key, .. } | Op::TabLock { tab: key, .. } => vec![tab(*key)],
        Op::TabMove { tab: key, to, .. } => vec![tab(*key), session(*to)],
        Op::Open { block, at, .. } => {
            let mut named = in_block(block);
            named.extend(place(at));
            named
        }
        Op::Place { block, at } => std::iter::once((*block).into()).chain(place(at)).collect(),
        Op::Swap { a, b }
        | Op::SetDivider {
            between: (a, b), ..
        } => {
            vec![(*a).into(), (*b).into()]
        }
        Op::SetFront { block }
        | Op::BlockRename { block, .. }
        | Op::SetReach { block, .. }
        | Op::StopRun { block, .. }
        | Op::RunAgain { block, .. } => vec![(*block).into()],
        Op::SetActsFor { block, acts_for } => {
            let mut named = vec![(*block).into()];
            named.extend(role(acts_for));
            named
        }
        Op::Rebind {
            block,
            bound_to,
            runs_in,
        } => {
            let mut named = vec![(*block).into()];
            named.extend(bound_to.map(Named::from));
            named.extend(runs_in.map(Named::Block));
            named
        }
        Op::Close { target, .. } => vec![match target {
            CloseTarget::Session(key) => session(*key),
            CloseTarget::Tab(key) => tab(*key),
            CloseTarget::Block(key) => (*key).into(),
        }],
        Op::UndoClose { close } => {
            let close = close.map(|close| Named::Record(Record::Close(close)));
            close.into_iter().collect()
        }
        Op::Undo { original } => vec![Named::Record(Record::Receipt(*original))],
        // No client can send these: they have no form on the wire.
        _ => Vec::new(),
    }
}

fn in_tab(tab: &NewTab) -> Vec<Named> {
    let layout: &LayoutNode<NewStack> = &tab.layout;
    let stacks = layout.leaves().into_iter();
    let blocks = stacks.flat_map(|stack| &stack.blocks);
    blocks.flat_map(in_block).collect()
}

fn in_block(new: &NewBlock) -> Vec<Named> {
    let bound_to = new.bound_to.map(Named::from);
    let runs_in = new.runs_in.map(Named::Block);
    let acts_for = new.acts_for.as_ref().and_then(role);
    [bound_to, runs_in, acts_for]
        .into_iter()
        .flatten()
        .collect()
}

const fn role(role: &Role) -> Option<Named> {
    match role {
        Role::One(claim) => match &claim.party {
            Party::Block(block) => Some(Named::Block(*block)),
            _ => None,
        },
        Role::Unknown | Role::Shared => None,
    }
}

fn place(at: &PlaceAt) -> Vec<Named> {
    match at {
        PlaceAt::NewTab { session, .. } => vec![Named::Record(Record::Session(*session))],
        PlaceAt::Beside { block, .. } | PlaceAt::InsteadOf { block } => vec![(*block).into()],
        PlaceAt::Stack { with } => vec![(*with).into()],
        PlaceAt::Edge { tab, .. } => vec![Named::Record(Record::Tab(*tab))],
        PlaceAt::Detached { session, why } => {
            let mut named = vec![Named::Record(Record::Session(*session))];
            if let Why::ShownWith { block } = why {
                named.push((*block).into());
            }
            named
        }
    }
}

impl Seen<'_> {
    /// Whether a record is here and the viewer may know of it.
    pub(super) fn has(&self, record: &Record) -> bool {
        let model = self.model;
        match record {
            Record::Host => true,
            Record::Session(key) => model.session(*key).is_some() && self.viewer.sees_session(*key),
            Record::Tab(key) => model.tab(*key).is_some_and(|tab| {
                self.viewer.sees_session(tab.session) && self.tab(*key, tab.session).is_some()
            }),
            Record::Block(key) => self.knows(*key),
            Record::Close(id) => {
                let mut closes = model.closes();
                closes.any(|close| close.close == *id && self.has(&target(close.target)))
            }
            // One that named nothing this viewer can't see.
            Record::Receipt(id) => {
                let receipt = model.receipt(*id);
                receipt.is_some_and(|receipt| missing(&receipt.op, self).is_none())
            }
            _ => false,
        }
    }
}

const fn target(target: CloseTarget) -> Record {
    match target {
        CloseTarget::Session(key) => Record::Session(key),
        CloseTarget::Tab(key) => Record::Tab(key),
        CloseTarget::Block(key) => Record::Block(key),
    }
}
