//! What one commit changed for one viewer.
//!
//! Every event is worked out by comparing what the viewer saw with what it
//! would see now ([`Seen`]), for the records the commit touched. So a block
//! that becomes hidden and one that is gone need no rule of their own, and a
//! client that applies the events has what a new read would give it.

use std::collections::BTreeSet;

use phux_core::block::{BlockKey, Delta, Event, Gone, Model, Op, TabKey, Transition};
use phux_core::{OperationId, SessionKey, Stamp};
use phux_protocol::v2 as wire;
use phux_protocol::v2::Change;
use phux_protocol::v2::server::EventSent;

use super::convert::{self, Mismatch, same};
use super::live::{Followed, Live};
use super::view::{Seen, Viewer, left};

/// One request that was carried out and stored.
#[derive(Debug, Clone, Copy)]
pub struct Commit<'a> {
    /// The records before it.
    pub before: &'a Model,
    /// And after.
    pub after: &'a Model,
    /// What was asked.
    pub op: &'a Op,
    /// The caller's name for it, unless it was a report.
    pub operation: Option<OperationId>,
    /// What was written.
    pub transition: &'a Transition,
    /// When.
    pub at: Stamp,
}

/// Events for one viewer, in the order they are sent.
pub type Sent = Vec<EventSent>;

impl Commit<'_> {
    /// Every block that is gone, in the order core lists them.
    pub(super) fn gone(&self) -> impl Iterator<Item = (BlockKey, Gone)> {
        self.transition
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Left(key, gone) => Some((*key, *gone)),
                _ => None,
            })
    }

    pub(super) fn put_blocks(&self) -> impl Iterator<Item = BlockKey> {
        self.transition
            .deltas
            .iter()
            .filter_map(|delta| match delta {
                Delta::PutBlock(row) => Some(row.key),
                _ => None,
            })
    }

    /// Everything this changed for `viewer`, one group of events for each
    /// session. What is stored comes first.
    ///
    /// `live` has followed this commit already, and `followed` is what that
    /// gave ([`Live::follow`]).
    ///
    /// # Errors
    ///
    /// [`Mismatch`], which only a bug causes.
    pub fn events(
        &self,
        live: &Live,
        followed: &Followed,
        viewer: &Viewer<'_>,
    ) -> Result<Sent, Mismatch> {
        let touched = Touched::of(self);
        let [was, is] = [self.before, self.after].map(|model| Seen { model, viewer });
        let mut out = Vec::new();
        for (session, view) in &touched.sessions {
            if let Some(mut changes) = self.changes(*session, &touched, &was, &is)? {
                let departed = followed.departed.iter().filter(|(from, _)| from == session);
                for (_, departed) in departed {
                    // Whoever could not see it is not told that it left. And
                    // when the session is gone, that said it all.
                    let saw = was.block(departed.block.key, *session).is_some();
                    if saw && is.session(*session).is_some() {
                        changes.push(Change::BlockGone {
                            block: convert::block(departed.block.key),
                            left: Some(Box::new(left(departed, viewer)?)),
                        });
                    }
                }
                let number = Number::View(*view);
                out.extend(group(self.after, *session, number, changes, self.operation));
            }
        }
        out.extend(followed.renamed(self.after, live, viewer, self.operation)?);
        Ok(out)
    }

    /// What changed in one session. `None` when the viewer neither saw it nor
    /// does now.
    fn changes(
        &self,
        key: SessionKey,
        touched: &Touched,
        was: &Seen<'_>,
        is: &Seen<'_>,
    ) -> Result<Option<Vec<Change>>, Mismatch> {
        let (old, new) = (was.session(key), is.session(key));
        let Some(new) = new else {
            return Ok(old.map(|_| vec![Change::SessionGone]));
        };
        let mut out = Vec::new();
        // Its `view` is the number every event has.
        let same_row = old.as_deref().is_some_and(|old| {
            let mut old = old.clone();
            old.view = new.view;
            old == *new
        });
        if !same_row {
            out.push(Change::Session(Box::new(same(&*new)?)));
        }
        self.block_changes(key, touched, was, is, &mut out)?;
        for tab in &touched.tabs {
            match (was.tab(*tab, key), is.tab(*tab, key)) {
                (Some(old), Some(new)) if old == new => {}
                (_, Some(new)) => out.push(Change::Tab(Box::new(same(&*new)?))),
                (Some(_), None) => out.push(Change::TabGone {
                    tab: convert::tab(*tab),
                }),
                (None, None) => {}
            }
        }
        self.close_changes(key, was, is, &mut out)?;
        Ok(Some(out))
    }

    fn block_changes(
        &self,
        key: SessionKey,
        touched: &Touched,
        was: &Seen<'_>,
        is: &Seen<'_>,
        out: &mut Vec<Change>,
    ) -> Result<(), Mismatch> {
        for block in &touched.blocks {
            match (was.block(*block, key), is.block(*block, key)) {
                (Some(old), Some(new)) if old == new => {}
                (_, Some(new)) => out.push(Change::Block(Box::new(same(new)?))),
                // It is still in the session, and only hidden now.
                (Some(_), None) if self.stays(*block, key) => out.push(Change::BlockGone {
                    block: convert::block(*block),
                    left: None,
                }),
                (_, None) => {}
            }
        }
        Ok(())
    }

    fn stays(&self, block: BlockKey, session: SessionKey) -> bool {
        let now = self.after.block(block);
        now.is_some_and(|block| block.session == session)
    }

    fn close_changes(
        &self,
        key: SessionKey,
        was: &Seen<'_>,
        is: &Seen<'_>,
        out: &mut Vec<Change>,
    ) -> Result<(), Mismatch> {
        let old: Vec<_> = was.closes(key).collect();
        let new: Vec<_> = is.closes(key).collect();
        for close in &new {
            if !old.contains(close) {
                out.push(Change::Closing(Box::new(same(*close)?)));
            }
        }
        for close in old {
            if new.iter().any(|new| new.close == close.close) {
                continue;
            }
            let landed = Event::CloseLanded(close.close);
            out.push(Change::ClosingOver {
                close: convert::operation(close.close),
                undone: !self.transition.events.contains(&landed),
            });
        }
        Ok(())
    }
}

impl Followed {
    /// What `viewer` is told of blocks that left before and lost their names
    /// now. [`Commit::events`] has these too.
    ///
    /// # Errors
    ///
    /// [`Mismatch`], which only a bug causes.
    pub fn renamed(
        &self,
        model: &Model,
        live: &Live,
        viewer: &Viewer<'_>,
        operation: Option<OperationId>,
    ) -> Result<Sent, Mismatch> {
        let mut out = Vec::new();
        for of_one in self.nameless.chunk_by(|a, b| a.0 == b.0) {
            let session = of_one[0].0;
            if model.session(session).is_none() || !(viewer.sees_session)(session) {
                continue;
            }
            let mut changes = Vec::new();
            for departed in live.left_for(session, viewer) {
                if departed.nameless && of_one.contains(&(session, departed.at)) {
                    changes.push(Change::BlockGone {
                        block: convert::block(departed.block.key),
                        left: Some(Box::new(left(departed, viewer)?)),
                    });
                }
            }
            let number = Number::Live(live.count(session));
            out.extend(group(model, session, number, changes, operation));
        }
        Ok(out)
    }
}

/// The number a change has. Never both.
#[derive(Clone, Copy)]
enum Number {
    View(u64),
    Live(u64),
}

/// One change to a session, as the events that tell of it. A viewer that has
/// nothing to show for it still gets the number.
fn group(
    model: &Model,
    session: SessionKey,
    number: Number,
    mut changes: Vec<Change>,
    operation: Option<OperationId>,
) -> Sent {
    if changes.is_empty() {
        changes.push(Change::Other);
    }
    let last = changes.len() - 1;
    let (view, live) = match number {
        Number::View(view) => (Some(view), None),
        Number::Live(live) => (None, Some(live)),
    };
    let sent = changes
        .into_iter()
        .enumerate()
        .map(|(n, change)| EventSent {
            host: convert::host(model.host()),
            session: Some(convert::session(session)),
            view,
            live,
            event: Box::new(wire::Event {
                change: change.into(),
                extra: wire::Extra::new(),
            }),
            body: None,
            more: (n < last).then_some(true),
            operation: operation.map(convert::operation),
        });
    sent.collect()
}

/// The records a viewer may see differently after a commit.
struct Touched {
    /// Each session something changed in, and its new `view`.
    sessions: Vec<(SessionKey, u64)>,
    tabs: BTreeSet<TabKey>,
    blocks: BTreeSet<BlockKey>,
}

impl Touched {
    fn of(commit: &Commit<'_>) -> Self {
        let mut out = Self {
            sessions: Vec::new(),
            tabs: BTreeSet::new(),
            blocks: BTreeSet::new(),
        };
        for delta in &commit.transition.deltas {
            match delta {
                // Core raises the view of every session it changed anything
                // in, and that writes its row.
                Delta::PutSession(row) => out.sessions.push((row.key, row.view)),
                Delta::DropSession(key) => {
                    let last = commit.before.session(*key).map_or(0, |row| row.view);
                    out.sessions.push((*key, last.saturating_add(1)));
                }
                Delta::PutTab(row) => out.tabs.extend([row.key]),
                Delta::DropTab(key) => out.tabs.extend([*key]),
                Delta::PutBlock(row) => out.blocks.extend([row.key]),
                Delta::DropBlock(key) => out.blocks.extend([*key]),
                _ => {}
            }
        }
        // A tab looks different to someone when a block in it is hidden or
        // shown, without a change to its own row.
        for block in &out.blocks {
            let tabs = [commit.before, commit.after].map(|model| model.tab_of(*block));
            out.tabs
                .extend(tabs.into_iter().flatten().map(|tab| tab.key));
        }
        out
    }
}
