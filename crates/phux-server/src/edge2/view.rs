//! One session in one read, as one viewer may see it.

use std::collections::BTreeSet;

use phux_core::block::{Block, Model};
use phux_core::{InstanceId, SessionKey};
use phux_protocol::v2 as wire;

use super::convert::{self, Mismatch, same};
use super::live::{Departed, Departure, Live};
use super::seen::{Seen, Viewer};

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
        let blocks = self.model.blocks_of(key).map(|block| block.key);
        let blocks: BTreeSet<_> = blocks.collect();
        let blocks = blocks
            .into_iter()
            .filter_map(|block| seen.block(block, key));
        Ok(Some(wire::SessionView {
            host: convert::host(self.model.host()),
            server: convert::instance(self.server),
            view: session.view,
            live: self.live.count(key),
            session: same(&*session)?,
            tabs: tabs.map(|tab| same(&*tab)).collect::<Result<_, _>>()?,
            blocks: blocks
                .map(|block| self.block(&block, &seen))
                .collect::<Result<_, _>>()?,
            closes: seen
                .closes(key)
                .iter()
                .map(same)
                .collect::<Result<_, _>>()?,
            left: self.left(key, viewer)?,
            last_shown: None,
            extra: wire::Extra::new(),
        }))
    }

    /// A block's row as the viewer sees it, with what is true of it now.
    fn block(&self, row: &Block, seen: &Seen<'_>) -> Result<wire::BlockView, Mismatch> {
        let now = self.live.blocks.get(&row.key).cloned().unwrap_or_default();
        let lease = now.lease.map(|lease| seen.lease(&lease)).transpose()?;
        Ok(wire::BlockView {
            block: same(row)?,
            down: now.down,
            status: now.status,
            size: now.size,
            lease,
            asks: now.asks,
            unseen: now.unseen.filter(|_| seen.viewer.is_person()),
            finished: now.finished.map(convert::stamp),
            extra: wire::Extra::new(),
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
