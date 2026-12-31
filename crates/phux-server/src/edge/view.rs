//! One session in one read, as one viewer may see it.

use std::borrow::Cow;
use std::collections::BTreeSet;

use phux_core::block::{BlockKey, Model, PendingClose, Session, Tab, TabKey};
use phux_core::{InstanceId, SessionKey};
use phux_protocol::v2 as wire;
use serde::Serialize;

use super::convert::{self, Mismatch, same};
use super::live::{Departed, Departure, Live};
use super::now::Now;
use super::seen::{Row, Seen, Viewer};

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

/// What a [`wire::SessionView`] says, in the rows as they are kept.
///
/// A session may have hundreds of blocks, and the thread that reads them has
/// keys to pass on meanwhile. So they are written out from here, and never
/// copied into the types of the wire.
#[derive(Debug, Serialize)]
pub struct OneSession<'a> {
    host: wire::HostKey,
    server: wire::InstanceId,
    view: u64,
    live: u64,
    session: Cow<'a, Session>,
    tabs: Vec<Cow<'a, Tab>>,
    blocks: Vec<OneBlock<'a>>,
    closes: Vec<Cow<'a, PendingClose>>,
    left: Vec<wire::Kept<wire::Left>>,
    /// Where the person was last in it, which the records do not know.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_shown: Option<wire::Shown>,
}

/// The same for a [`wire::BlockView`].
#[derive(Debug, Serialize)]
struct OneBlock<'a> {
    block: Row<'a>,
    #[serde(flatten)]
    now: NowSeen<'a>,
}

/// What is true of a block now, as far as the viewer may know.
#[derive(Debug, Default, Serialize)]
struct NowSeen<'a> {
    down: Option<&'a wire::Kept<wire::Down>>,
    status: Option<&'a wire::Kept<wire::Status>>,
    size: Option<&'a wire::Kept<wire::SizeOwner>>,
    lease: Option<Cow<'a, wire::Kept<wire::InputLease>>>,
    asks: &'a [wire::Ask],
    unseen: Option<&'a wire::Kept<wire::Unseen>>,
    finished: Option<wire::Stamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    typed: Option<&'a wire::Kept<wire::LastTyped>>,
}

impl OneSession<'_> {
    /// Whether the viewer is shown this tab in it.
    #[must_use]
    pub fn has_tab(&self, key: TabKey) -> bool {
        self.tabs.iter().any(|tab| tab.key == key)
    }

    /// Whether the viewer is shown this block in it.
    #[must_use]
    pub fn has_block(&self, key: BlockKey) -> bool {
        self.blocks.iter().any(|one| one.block.key == key)
    }

    /// It as it is sent.
    ///
    /// # Errors
    ///
    /// [`wire::Fault`] when it is over the limit of a record.
    pub fn written(&self) -> Result<wire::Written<wire::SessionView>, wire::Fault> {
        wire::Written::of_same(self)
    }
}

impl<'a> Moment<'a> {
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
        viewer: &'a Viewer<'a>,
    ) -> Result<Option<OneSession<'a>>, Mismatch> {
        let seen = Seen {
            model: self.model,
            viewer,
        };
        let Some(session) = seen.session(key) else {
            return Ok(None);
        };
        let tabs = session.tabs.iter().filter_map(|tab| seen.tab(*tab, key));
        // Core has those bound to nothing first.
        let blocks = self.model.blocks_of(key).map(|block| block.key);
        let blocks: BTreeSet<_> = blocks.collect();
        let blocks = blocks
            .into_iter()
            .filter_map(|block| seen.block(block, key));
        Ok(Some(OneSession {
            host: convert::host(self.model.host()),
            server: convert::instance(self.server),
            view: session.view,
            live: self.live.count(key),
            tabs: tabs.collect(),
            session,
            blocks: blocks
                .map(|block| self.block(block, &seen))
                .collect::<Result<_, _>>()?,
            closes: seen.closes(key),
            left: self.left(key, viewer)?,
            last_shown: None,
        }))
    }

    /// A block's row as the viewer sees it, with what is true of it now.
    fn block(&self, block: Row<'a>, seen: &Seen<'_>) -> Result<OneBlock<'a>, Mismatch> {
        let now = self.live.blocks.get(&block.key);
        let now = now.map(|now| now_seen(now, seen)).transpose()?;
        Ok(OneBlock {
            block,
            now: now.unwrap_or_default(),
        })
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

fn now_seen<'a>(now: &'a Now, seen: &Seen<'_>) -> Result<NowSeen<'a>, Mismatch> {
    let lease = now.lease.as_ref().map(|lease| seen.lease(lease));
    Ok(NowSeen {
        down: now.down.as_ref(),
        status: now.status.as_ref(),
        size: now.size.as_ref(),
        lease: lease.transpose()?,
        asks: &now.asks,
        unseen: now.unseen.as_ref().filter(|_| seen.viewer.is_person()),
        finished: now.finished.map(convert::stamp),
        typed: now.typed.as_ref().filter(|_| seen.viewer.sees_all()),
    })
}

impl Live {
    /// What left a session, as far as a read shows it, the oldest first.
    pub(super) fn left_for(&self, key: SessionKey, viewer: &Viewer<'_>) -> Vec<&Departed> {
        let newest = self.left(key).rev();
        let seen = newest.filter(|departed| viewer.sees_row(&departed.block));
        let mut shown: Vec<_> = seen.take(wire::MAX_LEFT).collect();
        shown.reverse();
        shown
    }
}

pub(super) fn left(
    departed: &Departed,
    viewer: &Viewer<'_>,
) -> Result<wire::Kept<wire::Left>, Mismatch> {
    use phux_core::block::Gone;
    let block = &departed.block;
    let why = match &departed.why {
        Departure::Moved(to) => wire::LeftWhy::Moved {
            to: viewer.sees_session(*to).then(|| convert::session(*to)),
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
