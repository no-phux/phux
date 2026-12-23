//! One session in one read, as one viewer may see it.

use std::borrow::Cow;
use std::collections::BTreeMap;

use phux_core::block::{Block, BlockKey, CloseTarget, Model, PendingClose, Session, Tab};
use phux_core::{InstanceId, SessionKey};
use phux_protocol::v2 as wire;

use super::convert::{self, Mismatch, same};
use super::live::{Departed, Departure, Live};

/// Who reads, as far as it decides what they get.
#[derive(Clone, Copy)]
pub struct Viewer<'a> {
    /// Whether they may see that a session exists.
    pub sees_session: &'a dyn Fn(SessionKey) -> bool,
    /// Whether they may see that a block exists. Asked with the row as it is,
    /// or as it was when it left.
    pub sees_block: &'a dyn Fn(&Block) -> bool,
}

impl std::fmt::Debug for Viewer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Viewer")
    }
}

impl Viewer<'_> {
    /// The owner, from whom nothing is hidden.
    #[must_use]
    pub const fn owner() -> Self {
        Self {
            sees_session: &|_| true,
            sees_block: &|_| true,
        }
    }

    fn sees(&self, model: &Model, key: BlockKey) -> bool {
        model.block(key).is_some_and(self.sees_block)
    }
}

/// A host at one moment.
#[derive(Debug, Clone, Copy)]
pub struct Moment<'a> {
    /// Its records.
    pub model: &'a Model,
    /// What is true beside them.
    pub live: &'a Live,
    /// The server process.
    pub server: InstanceId,
}

impl Moment<'_> {
    /// All of a session a viewer may see. `None` when that is not even that
    /// it exists.
    ///
    /// Tabs come in the session's order, and blocks and closes in the order
    /// of their keys.
    ///
    /// # Errors
    ///
    /// [`Mismatch`], which only a bug causes.
    pub fn session(
        &self,
        key: SessionKey,
        viewer: &Viewer<'_>,
    ) -> Result<Option<wire::SessionView>, Mismatch> {
        let seen = Seen {
            model: self.model,
            viewer,
        };
        let Some(session) = seen.session(key) else {
            return Ok(None);
        };
        let tabs = session.tabs.iter().filter_map(|tab| seen.tab(*tab, key));
        // Core has those bound to nothing first.
        let blocks = self.model.blocks_of(key).map(|block| (block.key, block));
        let mut blocks: BTreeMap<_, _> = blocks.collect();
        blocks.retain(|_, block| (viewer.sees_block)(block));
        Ok(Some(wire::SessionView {
            host: convert::host(self.model.host()),
            server: convert::instance(self.server),
            view: session.view,
            live: self.live.count(key),
            session: same(&*session)?,
            tabs: tabs.map(|tab| same(&*tab)).collect::<Result<_, _>>()?,
            blocks: blocks
                .into_values()
                .map(block_view)
                .collect::<Result<_, _>>()?,
            closes: seen.closes(key).map(same).collect::<Result<_, _>>()?,
            left: self.left(key, viewer)?,
            extra: wire::Extra::new(),
        }))
    }

    /// The last blocks that left, of those the viewer could see then.
    fn left(
        &self,
        key: SessionKey,
        viewer: &Viewer<'_>,
    ) -> Result<Vec<wire::Kept<wire::Left>>, Mismatch> {
        let shown = self.live.left_for(key, viewer);
        shown.into_iter().map(|one| left(one, viewer)).collect()
    }
}

impl Live {
    /// What left a session, as far as a read shows it, the oldest first.
    pub(super) fn left_for(&self, key: SessionKey, viewer: &Viewer<'_>) -> Vec<&Departed> {
        let newest = self.left(key).rev();
        let seen = newest.filter(|departed| (viewer.sees_block)(&departed.block));
        let mut shown: Vec<_> = seen.take(wire::MAX_LEFT).collect();
        shown.reverse();
        shown
    }
}

fn block_view(block: &Block) -> Result<wire::BlockView, Mismatch> {
    Ok(wire::BlockView {
        block: same(block)?,
        down: None,
        status: None,
        size: None,
        lease: None,
        asks: Vec::new(),
        unseen: None,
        finished: None,
        extra: wire::Extra::new(),
    })
}

pub(super) fn left(
    departed: &Departed,
    viewer: &Viewer<'_>,
) -> Result<wire::Kept<wire::Left>, Mismatch> {
    use phux_core::block::Gone;
    let block = &departed.block;
    let why = match &departed.why {
        Departure::Moved(to) => wire::LeftWhy::Moved {
            to: (viewer.sees_session)(*to).then(|| convert::session(*to)),
        },
        Departure::Gone(Gone::Closed, _) => wire::LeftWhy::Closed,
        Departure::Gone(Gone::Unshown, _) => wire::LeftWhy::Unshown,
        Departure::Gone(Gone::Withdrawn, _) => wire::LeftWhy::Withdrawn,
        Departure::Gone(Gone::Replaced, _) => wire::LeftWhy::Replaced,
        Departure::Gone(Gone::Ended, outcome) => wire::LeftWhy::Ended {
            outcome: match outcome {
                Some(outcome) => same(outcome)?,
                None => wire::Outcome::Unobserved.into(),
            },
        },
    };
    let name = block.name.clone().filter(|_| !departed.nameless);
    Ok(wire::Left {
        block: convert::block(block.key),
        name,
        made_by: same(&block.made_by)?,
        converses: block.facts.converses,
        at: convert::stamp(departed.at),
        why: why.into(),
    }
    .into())
}

/// The records of one model as a viewer sees them. A read and the events
/// after it both come from here, so they can't disagree.
#[derive(Clone, Copy)]
pub(super) struct Seen<'a> {
    pub(super) model: &'a Model,
    pub(super) viewer: &'a Viewer<'a>,
}

impl<'a> Seen<'a> {
    /// A session, with only the tabs that show the viewer something.
    pub(super) fn session(&self, key: SessionKey) -> Option<Cow<'a, Session>> {
        let session = self.model.session(key)?;
        if !(self.viewer.sees_session)(key) {
            return None;
        }
        let shown = |tab: &_| self.tab(*tab, key).is_some();
        if session.tabs.iter().all(shown) {
            return Some(Cow::Borrowed(session));
        }
        let mut session = session.clone();
        session.tabs.retain(shown);
        Some(Cow::Owned(session))
    }

    /// A tab of `session`, with only the blocks the viewer may see.
    pub(super) fn tab(
        &self,
        key: phux_core::block::TabKey,
        session: SessionKey,
    ) -> Option<Cow<'a, Tab>> {
        let tab = self.model.tab(key).filter(|tab| tab.session == session)?;
        let sees = |block| self.viewer.sees(self.model, block);
        if tab.blocks().all(sees) {
            return Some(Cow::Borrowed(tab));
        }
        let layout = tab.layout.retain(sees)?;
        Some(Cow::Owned(Tab {
            layout,
            ..tab.clone()
        }))
    }

    /// A block of `session`.
    pub(super) fn block(&self, key: BlockKey, session: SessionKey) -> Option<&'a Block> {
        let block = self.model.block(key)?;
        (block.session == session && (self.viewer.sees_block)(block)).then_some(block)
    }

    /// The closes of what the viewer may see in `session`.
    pub(super) fn closes(self, session: SessionKey) -> impl Iterator<Item = &'a PendingClose> {
        self.model.closes().filter(move |close| match close.target {
            CloseTarget::Session(key) => key == session,
            CloseTarget::Tab(key) => self.tab(key, session).is_some(),
            CloseTarget::Block(key) => self.block(key, session).is_some(),
        })
    }
}
