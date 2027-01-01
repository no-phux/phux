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
use super::live::{Departed, Followed, Live};
use super::news::told;
use super::seen::{Seen, Viewer};
use super::view::left;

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

    /// Every block whose row was written.
    pub(super) fn put_blocks(&self) -> impl Iterator<Item = BlockKey> {
        self.transition
            .deltas
            .iter()
            .filter_map(|delta| match delta {
                Delta::PutBlock(row) => Some(row.key),
                _ => None,
            })
    }

    /// Those, and every one that is gone.
    pub(super) fn blocks(&self) -> impl Iterator<Item = BlockKey> {
        let deltas = self.transition.deltas.iter();
        deltas.filter_map(|delta| match delta {
            Delta::PutBlock(row) => Some(row.key),
            Delta::DropBlock(key) => Some(*key),
            _ => None,
        })
    }

    /// Each session something stored changed in, and its new `view`. Core
    /// raises that and so writes the session's row, whatever it was.
    pub(super) fn sessions(&self) -> impl Iterator<Item = (SessionKey, u64)> {
        let deltas = self.transition.deltas.iter();
        deltas.filter_map(|delta| match delta {
            Delta::PutSession(row) => Some((row.key, row.view)),
            Delta::DropSession(key) => {
                let last = self.before.session(*key).map_or(0, |row| row.view);
                Some((*key, last.saturating_add(1)))
            }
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
        let touched = Touched::of(self, followed);
        let [was, is] = [self.before, self.after].map(|model| Seen { model, viewer });
        let stored = self.sessions();
        let stored = stored.map(|(session, view)| (session, Number::View(view)));
        let relinked = followed.relinked.iter();
        let relinked = relinked.filter_map(|one| Some((one.session, Number::Live(one.live?))));
        let mut out = Vec::new();
        for (session, number) in stored.chain(relinked) {
            let Some(mut changes) = self.changes(session, &touched, &was, &is)? else {
                continue;
            };
            let mut left = Vec::new();
            for (_, departed) in followed
                .departed
                .iter()
                .filter(|(from, _)| *from == session)
            {
                // Whoever could not see it is not told that it left.
                if was.block(departed.block.key, session).is_some() {
                    left.push(gone(departed, viewer)?);
                }
            }
            // Of a session that is gone nothing more is told, so how its last
            // blocks went comes before that.
            if is.session(session).is_none() {
                std::mem::swap(&mut changes, &mut left);
            }
            changes.append(&mut left);
            let events = group(self.after, Some(session), number, changes, self.operation);
            out.extend(events);
        }
        out.extend(followed.renamed(self.after, live, viewer, self.operation)?);
        let news = &followed.news;
        out.extend(news.events(self.after, live, viewer, self.operation)?);
        for one in &followed.entered {
            if is.session(one.session).is_none() {
                continue;
            }
            let mut changes = Vec::new();
            for key in &one.blocks {
                let new = was.block(*key, one.session).is_none();
                if let Some(now) = live.blocks.get(key).filter(|_| new && is.knows(*key)) {
                    for change in now.all(*key) {
                        changes.extend(told(&change, &is)?);
                    }
                }
            }
            let number = Number::Live(one.live);
            let session = Some(one.session);
            out.extend(group(self.after, session, number, changes, self.operation));
        }
        out.extend(followed.missed(self.after, live, viewer));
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
                (Some(old), Some(new)) if *old == *new => {}
                (_, Some(new)) => out.push(Change::Block(Box::new(same(&*new)?))),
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
        let old = was.closes(key);
        let new = is.closes(key);
        for close in &new {
            if !old.contains(close) {
                out.push(Change::Closing(Box::new(same(close)?)));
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
        for one in &self.nameless {
            if model.session(one.session).is_none() || !viewer.sees_session(one.session) {
                continue;
            }
            let shown = live.left_for(one.session, viewer).into_iter();
            let lost = shown.filter(|departed| one.lost.contains(&departed.order));
            let changes = lost.map(|departed| gone(departed, viewer));
            let changes = changes.collect::<Result<_, _>>()?;
            let number = Number::Live(one.live);
            out.extend(group(model, Some(one.session), number, changes, operation));
        }
        Ok(out)
    }

    /// Tell a viewer to read again when it still lists a block that left and
    /// that is not remembered any more: nothing would tell it to forget its
    /// name.
    fn missed(&self, model: &Model, live: &Live, viewer: &Viewer<'_>) -> Sent {
        let lists = |(session, old): &&(SessionKey, Departed)| {
            let newer = live.left_for(*session, viewer).into_iter();
            let newer = newer.filter(|departed| departed.order > old.order).count();
            let sees = viewer.sees_session(*session) && viewer.sees_row(&old.block);
            sees && newer < wire::MAX_LEFT && model.session(*session).is_some()
        };
        let sessions = self
            .forgotten
            .iter()
            .filter(lists)
            .map(|(session, _)| *session);
        let sessions: BTreeSet<_> = sessions.collect();
        let missed = sessions.into_iter().map(|session| EventSent {
            host: convert::host(model.host()),
            session: Some(convert::session(session)),
            view: None,
            live: None,
            event: Box::new(wire::Event {
                change: Change::Missed.into(),
                extra: wire::Extra::new(),
            }),
            body: None,
            more: None,
            operation: None,
        });
        missed.collect()
    }
}

fn gone(departed: &Departed, viewer: &Viewer<'_>) -> Result<Change, Mismatch> {
    Ok(Change::BlockGone {
        block: convert::block(departed.block.key),
        left: Some(Box::new(left(departed, viewer)?)),
    })
}

/// The number a change has. Never both.
#[derive(Clone, Copy)]
pub(super) enum Number {
    View(u64),
    Live(u64),
}

/// One change to a session, or to the host's lists, as the events that tell of it. A viewer that has
/// nothing to show for it still gets the number.
pub(super) fn group(
    model: &Model,
    session: Option<SessionKey>,
    number: Number,
    mut changes: Vec<Change>,
    operation: Option<OperationId>,
) -> Sent {
    // Nor is it told by which request: that would name something hidden.
    let operation = operation.filter(|_| !changes.is_empty());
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
            session: session.map(convert::session),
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
    tabs: BTreeSet<TabKey>,
    blocks: BTreeSet<BlockKey>,
}

impl Touched {
    fn of(commit: &Commit<'_>, followed: &Followed) -> Self {
        let deltas = commit.transition.deltas.iter();
        let tabs = deltas.filter_map(|delta| match delta {
            Delta::PutTab(row) => Some(row.key),
            Delta::DropTab(key) => Some(*key),
            _ => None,
        });
        let mut tabs: BTreeSet<_> = tabs.collect();
        let mut blocks: BTreeSet<_> = commit.blocks().collect();
        // A tab looks different to someone when a block in it is hidden or
        // shown, without a change to its own row.
        for block in &blocks {
            let within = [commit.before, commit.after].map(|model| model.tab_of(*block));
            tabs.extend(within.into_iter().flatten().map(|tab| tab.key));
        }
        // And so does a block that names one.
        blocks.extend(followed.relinked.iter().flat_map(|one| &one.blocks));
        Self { tabs, blocks }
    }
}
