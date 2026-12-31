//! What one viewer may see of the records.
//!
//! A read, the events after it and every refusal come from here, so they
//! can't disagree, and there is one place to get wrong.
//!
//! A block a viewer can't see is left out. What it can see may still name
//! one: what it is bound to, who opened it, who is closing it. Then only
//! *that* there is something is told. Its key becomes [`HIDDEN`], the same
//! for every hidden block, and its name goes.

use std::borrow::Cow;

use phux_core::SessionKey;
use phux_protocol::v2 as wire;
use serde::Serialize;

use super::convert::{Mismatch, same};
use phux_core::block::{
    ActsFor, Attribution, Block, BlockKey, BlockRef, CloseTarget, CreatorName, Evidence, Extra,
    Home, HostKey, Kept, Model, Open, Party, PendingClose, Record, Session, Tab, TabKey, Why,
};

/// Stands for any block the viewer can't see. No block has it.
pub(super) const HIDDEN: BlockKey = BlockKey::from_bytes(*wire::HIDDEN_BLOCK.as_bytes());

const HIDDEN_REF: BlockRef = BlockRef {
    host: HostKey::from_bytes([0; 16]),
    block: HIDDEN,
};

/// Who reads, as far as it decides what they get.
///
/// The answer about one block may depend on its key, its reach, its session,
/// and on what never changes in its row. Only a change to those makes the
/// server look again at what names it. The answer about a session may not
/// change while the viewer is told of events.
#[derive(Clone, Copy)]
pub struct Viewer<'a> {
    sees_session: &'a dyn Fn(SessionKey) -> bool,
    sees_block: &'a dyn Fn(&Block) -> bool,
    /// Nothing is hidden, not even what this build can't read.
    everything: bool,
    /// The block that reads or asks, which always knows of itself.
    own: Option<BlockKey>,
    /// The owner looks at it, on whichever device.
    person: bool,
}

impl std::fmt::Debug for Viewer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Viewer")
            .field("everything", &self.everything)
            .finish_non_exhaustive()
    }
}

impl<'a> Viewer<'a> {
    /// The owner at a client or a device of its own. Nothing is hidden.
    #[must_use]
    pub const fn owner() -> Self {
        Self {
            sees_session: &|_| true,
            sees_block: &|_| true,
            everything: true,
            own: None,
            person: true,
        }
    }

    /// An agent or a script with all of the owner's rights. Nothing is
    /// unseen for it, and its looking clears nothing.
    #[must_use]
    pub const fn program() -> Self {
        Self {
            person: false,
            ..Self::owner()
        }
    }

    /// Someone who may see these sessions, and in them these blocks.
    /// `block` is asked with the row as it is, or as it was when it left.
    #[must_use]
    pub const fn only(
        session: &'a dyn Fn(SessionKey) -> bool,
        block: &'a dyn Fn(&Block) -> bool,
    ) -> Self {
        Self {
            sees_session: session,
            sees_block: block,
            everything: false,
            own: None,
            person: false,
        }
    }

    /// The same, when it is this block that reads or asks and the server
    /// confirmed it. Whatever may be hidden from it, it knows of itself.
    #[must_use]
    pub fn asking_as(self, block: Option<BlockRef>, model: &Model) -> Self {
        let own = block.and_then(|block| at(model, block));
        Self {
            own: own.map(|block| block.key),
            // Whoever it runs for, a block is not a person looking.
            person: self.person && block.is_none(),
            ..self
        }
    }

    /// Whether nothing is hidden from them.
    #[must_use]
    pub const fn sees_all(&self) -> bool {
        self.everything
    }

    /// Whether a person looks here, who alone has marks for what they did not see.
    #[must_use]
    pub const fn is_person(&self) -> bool {
        self.person
    }

    /// Whether they may know of this session.
    #[must_use]
    pub fn sees_session(&self, key: SessionKey) -> bool {
        self.everything || (self.sees_session)(key)
    }

    /// Whether they may know of a block with this row. Ask it before anything
    /// of a block is told in another way than from here, such as its output.
    #[must_use]
    pub fn sees_row(&self, block: &Block) -> bool {
        self.everything
            || self.own == Some(block.key)
            || (self.sees_session(block.session) && (self.sees_block)(block))
    }
}

/// A block's row as a viewer sees it. A read has hundreds in hand, and a
/// [`Block`] is large: this stays small, however much is written in one.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(super) enum Row<'a> {
    /// As it is kept.
    Whole(&'a Block),
    /// Without what the viewer may not know.
    Cut(Box<Block>),
}

impl std::ops::Deref for Row<'_> {
    type Target = Block;

    fn deref(&self) -> &Block {
        match self {
            Self::Whole(block) => block,
            Self::Cut(block) => block,
        }
    }
}

/// The records of one model as a viewer sees them.
#[derive(Clone, Copy)]
pub(super) struct Seen<'a> {
    pub(super) model: &'a Model,
    pub(super) viewer: &'a Viewer<'a>,
}

impl<'a> Seen<'a> {
    /// A session, with only the tabs that show the viewer something.
    pub(super) fn session(&self, key: SessionKey) -> Option<Cow<'a, Session>> {
        let session = self.model.session(key)?;
        if !self.viewer.sees_session(key) {
            return None;
        }
        if self.viewer.everything {
            return Some(Cow::Borrowed(session));
        }
        let mut session = session.clone();
        session.tabs.retain(|tab| self.tab(*tab, key).is_some());
        session.extra = Extra::new();
        Some(Cow::Owned(session))
    }

    /// A tab of `session`, with only the blocks the viewer may see.
    pub(super) fn tab(&self, key: TabKey, session: SessionKey) -> Option<Cow<'a, Tab>> {
        let tab = self.model.tab(key).filter(|tab| tab.session == session)?;
        if self.viewer.everything {
            return Some(Cow::Borrowed(tab));
        }
        let layout = tab.layout.retain(|block| self.knows(block))?;
        Some(Cow::Owned(Tab {
            layout,
            extra: Extra::new(),
            ..tab.clone()
        }))
    }

    /// A block of `session`, naming nothing the viewer can't see.
    pub(super) fn block(&self, key: BlockKey, session: SessionKey) -> Option<Row<'a>> {
        let block = self.model.block(key)?;
        if block.session != session || !self.viewer.sees_row(block) {
            return None;
        }
        if self.viewer.everything {
            return Some(Row::Whole(block));
        }
        let mut block = Box::new(block.clone());
        self.blank_links(&mut block);
        Some(Row::Cut(block))
    }

    /// The closes of what the viewer may see in `session`, by their ids.
    pub(super) fn closes(&self, session: SessionKey) -> Vec<Cow<'a, PendingClose>> {
        let all = self.model.closes().filter(|close| match close.target {
            CloseTarget::Session(key) => key == session,
            CloseTarget::Tab(key) => self.tab(key, session).is_some(),
            CloseTarget::Block(key) => self.block(key, session).is_some(),
        });
        let shown = all.map(|close| {
            if self.viewer.everything {
                return Cow::Borrowed(close);
            }
            Cow::Owned(PendingClose {
                by: self.who(&close.by, None).into(),
                extra: Extra::new(),
                ..close.clone()
            })
        });
        shown.collect()
    }

    /// Whether a block is here and the viewer may know of it.
    pub(super) fn knows(&self, key: BlockKey) -> bool {
        let block = self.model.block(key);
        block.is_some_and(|block| self.viewer.sees_row(block))
    }

    /// A block by its reference, if it is here and the viewer may know of it.
    pub(super) fn by_reference(&self, wanted: BlockRef) -> Option<&'a Block> {
        let block = at(self.model, wanted)?;
        self.viewer.sees_row(block).then_some(block)
    }

    /// Whether the viewer may not know of a record. One that is not there is
    /// no secret.
    pub(super) fn hides(&self, record: &Record) -> bool {
        let model = self.model;
        match record {
            Record::Session(key) => {
                model.session(*key).is_some() && !self.viewer.sees_session(*key)
            }
            Record::Tab(key) => model.tab(*key).is_some_and(|tab| {
                !self.viewer.sees_session(tab.session) || self.tab(*key, tab.session).is_none()
            }),
            Record::Block(key) => model.block(*key).is_some() && !self.knows(*key),
            _ => false,
        }
    }

    /// Every part of a block's row that can name another block. A new one in
    /// core belongs here and in [`names`].
    fn blank_links(&self, block: &mut Block) {
        // What a newer build wrote may name anything.
        block.extra = Extra::new();
        if let Some(to) = &mut block.bound_to
            && !self.knows(*to)
        {
            *to = HIDDEN;
        }
        if let Some(within) = &mut block.runs_in
            && self.by_reference(*within).is_none()
        {
            *within = HIDDEN_REF;
        }
        let own = &block.made_by.creator;
        block.started_by = self.who(&block.started_by, Some(own)).into();
        block.acts_for = match &block.acts_for {
            Open::Known(ActsFor::One(who)) => {
                ActsFor::One(Box::new(self.who(who, Some(own)).into()))
            }
            Open::Known(other) => other.clone(),
            Open::Unknown(_) => ActsFor::Unknown,
        }
        .into();
        if let Some(detached) = &mut block.detached {
            detached.extra = Extra::new();
            let hidden = match &detached.why {
                Open::Known(Why::ShownWith { block }) => !self.knows(*block),
                Open::Known(_) => false,
                Open::Unknown(_) => true,
            };
            if hidden {
                detached.why = Why::ShownWith { block: HIDDEN }.into();
            }
        }
    }

    /// Who may type into a block, by name only if the viewer may know it.
    pub(super) fn lease<'l>(
        &self,
        lease: &'l wire::Kept<wire::InputLease>,
    ) -> Result<Cow<'l, wire::Kept<wire::InputLease>>, Mismatch> {
        if self.viewer.everything {
            return Ok(Cow::Borrowed(lease));
        }
        let mut lease = lease.clone();
        let by: Kept<Attribution> = same(&lease.by)?;
        lease.by = same(&Kept::from(self.who(&by, None)))?;
        Ok(Cow::Owned(lease))
    }

    /// Who someone is, as far as the viewer may know. A creator is named only
    /// on its `own` blocks: a viewer that sees none of them need not know
    /// that there is one. A linked host is never named.
    fn who(&self, who: &Kept<Attribution>, own: Option<&CreatorName>) -> Attribution {
        let nobody = |party: Party| Attribution {
            party: party.into(),
            evidence: Evidence::Unconfirmed.into(),
            label: None,
        };
        let party = match &who.party {
            Open::Known(Party::Block(block)) if self.by_reference(*block).is_none() => {
                return nobody(Party::Block(HIDDEN_REF));
            }
            Open::Known(Party::Outside { creator, .. }) if own != Some(creator) => {
                return nobody(Party::Unknown);
            }
            Open::Known(party) => party.clone(),
            Open::Unknown(_) => return nobody(Party::Unknown),
        };
        let evidence = match &who.evidence {
            Open::Known(Evidence::Vouched { by }) if own != Some(by) => Evidence::Unconfirmed,
            Open::Known(Evidence::Relayed { .. }) | Open::Unknown(_) => Evidence::Unconfirmed,
            Open::Known(evidence) => evidence.clone(),
        };
        Attribution {
            party: party.into(),
            evidence: evidence.into(),
            label: who.label.clone(),
        }
    }
}

/// The record a reference names: one with its key, on the host it names.
pub(super) fn at(model: &Model, wanted: BlockRef) -> Option<&Block> {
    let block = model.block(wanted.block)?;
    let home = match block.home {
        Home::Here => model.host(),
        Home::On(host) => host,
        Home::Unmatched { .. } => return None,
    };
    (home == wanted.host).then_some(block)
}

/// Every other block a row names.
pub(super) fn names(block: &Block) -> impl Iterator<Item = BlockKey> {
    let acts_for = match &block.acts_for {
        Open::Known(ActsFor::One(who)) => party(who),
        _ => None,
    };
    let shown_with = block.detached.as_ref().and_then(|detached| {
        let Open::Known(Why::ShownWith { block }) = &detached.why else {
            return None;
        };
        Some(*block)
    });
    let runs_in = block.runs_in.map(|within| within.block);
    let links = [
        block.bound_to,
        runs_in,
        party(&block.started_by),
        acts_for,
        shown_with,
    ];
    links.into_iter().flatten()
}

/// The same for someone the wire names.
pub(super) const fn wire_party(who: &wire::Attribution) -> Option<BlockKey> {
    match &who.party {
        wire::Open::Known(wire::Party::Block(block)) => {
            Some(BlockKey::from_bytes(*block.block.as_bytes()))
        }
        _ => None,
    }
}

/// The block someone is, if it is one.
pub(super) const fn party(who: &Attribution) -> Option<BlockKey> {
    match &who.party {
        Open::Known(Party::Block(block)) => Some(block.block),
        _ => None,
    }
}
