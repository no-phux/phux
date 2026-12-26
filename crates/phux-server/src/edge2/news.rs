//! Changes to what is not stored, and to the host's lists, as each viewer
//! is told of them.

use std::collections::BTreeMap;
use std::sync::Arc;

use phux_core::block::{BlockKey, Delta, Model, Owed, PendingStop, TabKey};
use phux_core::{OperationId, SessionKey};
use phux_protocol::v2 as wire;
use phux_protocol::v2::Change;

use super::convert::{self, Mismatch, same};
use super::events::{Commit, Number, Sent, group};
use super::live::Live;
use super::seen::{Seen, Viewer};

/// What changed beside the records. Tell every client that listens, once.
#[derive(Debug, Clone, Default)]
#[must_use = "every client that listens has to be told"]
pub struct News {
    pub(super) sessions: Vec<Stirred>,
    pub(super) host: Option<HostStirred>,
}

/// What changed in one session, under one number.
#[derive(Debug, Clone)]
pub(super) struct Stirred {
    session: SessionKey,
    live: u64,
    /// Each with the block it is about, if it is about one.
    changes: Vec<(Option<BlockKey>, Change)>,
    /// What comes beside a [`Change::Custom`], which is then the only one.
    body: Option<wire::Opaque>,
}

/// What changed in the host's lists, under one number.
#[derive(Debug, Clone)]
pub(super) struct HostStirred {
    pub(super) live: u64,
    pub(super) changes: Vec<HostChange>,
}

#[derive(Debug, Clone)]
pub(super) enum HostChange {
    /// A session's line, as it is when this is told.
    Line(SessionKey),
    LineGone(SessionKey),
    Owed(Arc<Owed>),
    Ending(Arc<PendingStop>),
    /// Something only those hear of from whom nothing is hidden.
    Own(Box<Change>),
}

/// Changes on their way to becoming [`News`].
#[derive(Debug, Default)]
pub(super) struct Gathered(BTreeMap<SessionKey, Changed>);

#[derive(Debug, Default)]
struct Changed {
    changes: Vec<(Option<BlockKey>, Change)>,
    /// The session's line counts differently now.
    recount: bool,
}

impl Gathered {
    pub(super) fn add(
        &mut self,
        session: SessionKey,
        block: BlockKey,
        changes: Vec<Change>,
        recount: bool,
    ) {
        if changes.is_empty() {
            return;
        }
        let of = self.0.entry(session).or_default();
        of.recount |= recount;
        of.changes
            .extend(changes.into_iter().map(|change| (Some(block), change)));
    }
}

impl Live {
    /// A creator says something of its own about a block. It happens once and
    /// is kept nowhere.
    pub fn custom(
        &mut self,
        model: &Model,
        block: BlockKey,
        name: &str,
        body: wire::Opaque,
    ) -> News {
        let Some(session) = model.block(block).map(|block| block.session) else {
            return News::default();
        };
        let change = Change::Custom {
            block: convert::block(block),
            name: name.to_owned(),
        };
        self.one(session, Some(block), change, Some(body))
    }

    /// A value kept for a plugin changed, or went when it has no revision. It
    /// does not say the value. Whoever listens is the owner and may read it; a
    /// listener who may not has to be left out here once there are any.
    pub fn data(
        &mut self,
        model: &Model,
        at: wire::DataAt,
        key: String,
        revision: Option<u64>,
    ) -> News {
        let (session, block) = match at {
            wire::DataAt::Host => (None, None),
            wire::DataAt::Session(key) => (Some(SessionKey::from_bytes(*key.as_bytes())), None),
            wire::DataAt::Tab(key) => {
                let tab = model.tab(TabKey::from_bytes(*key.as_bytes()));
                (tab.map(|tab| tab.session), None)
            }
            wire::DataAt::Block(key) => {
                let key = BlockKey::from_bytes(*key.as_bytes());
                (model.block(key).map(|block| block.session), Some(key))
            }
        };
        let change = Change::Data { at, key, revision };
        match session {
            Some(session) => self.one(session, block, change, None),
            None if at == wire::DataAt::Host => self.own(change),
            None => News::default(),
        }
    }

    /// One change in a session.
    fn one(
        &mut self,
        session: SessionKey,
        block: Option<BlockKey>,
        change: Change,
        body: Option<wire::Opaque>,
    ) -> News {
        let stirred = Stirred {
            session,
            live: self.raise(session),
            changes: vec![(block, change)],
            body,
        };
        News {
            sessions: vec![stirred],
            host: None,
        }
    }

    /// Number what changed.
    pub(super) fn publish(&mut self, gathered: Gathered) -> News {
        let recounted = gathered.0.iter().filter(|(_, changed)| changed.recount);
        let lines = recounted.map(|(session, _)| HostChange::Line(*session));
        let host = self.stir_host(lines.collect());
        News {
            sessions: self.stir(gathered),
            host,
        }
    }

    pub(super) fn stir(&mut self, gathered: Gathered) -> Vec<Stirred> {
        let stirred = gathered.0.into_iter().map(|(session, changed)| Stirred {
            session,
            live: self.raise(session),
            changes: changed.changes,
            body: None,
        });
        stirred.collect()
    }

    pub(super) fn stir_host(&mut self, changes: Vec<HostChange>) -> Option<HostStirred> {
        if changes.is_empty() {
            return None;
        }
        self.host.count += 1;
        Some(HostStirred {
            live: self.host.count,
            changes,
        })
    }
}

/// What a commit changed in the host's lists.
pub(super) fn of_commit(commit: &Commit<'_>) -> Vec<HostChange> {
    let mut out = Vec::new();
    for (session, _) in commit.sessions() {
        out.push(if commit.after.session(session).is_some() {
            HostChange::Line(session)
        } else {
            HostChange::LineGone(session)
        });
    }
    let own = commit.transition.deltas.iter().filter_map(|delta| {
        Some(match delta {
            Delta::PutOwed(row) => HostChange::Owed(Arc::clone(row)),
            Delta::DropOwed(host, block) => {
                let mut owed = commit.before.owed();
                let owed = owed.find(|owed| owed.host == *host && owed.block == *block)?;
                HostChange::Own(Box::new(Change::OwedSettled {
                    host: convert::host(*host),
                    block: convert::block(*block),
                    close: convert::operation(owed.close),
                }))
            }
            Delta::PutStop(row) => HostChange::Ending(Arc::clone(row)),
            Delta::DropStop(block, run) => HostChange::Own(Box::new(Change::EndingOver {
                block: convert::block(*block),
                run: wire::RunId(run.0),
            })),
            _ => return None,
        })
    });
    out.extend(own);
    out
}

impl News {
    /// What `viewer` is told of it. Those about the host's lists name no
    /// session.
    ///
    /// Tell it before the next change: a session's line is told as it is in
    /// `model` and `live`.
    ///
    /// # Errors
    ///
    /// [`Mismatch`], which only a bug causes.
    pub fn events(
        &self,
        model: &Model,
        live: &Live,
        viewer: &Viewer<'_>,
        operation: Option<OperationId>,
    ) -> Result<Sent, Mismatch> {
        let seen = Seen { model, viewer };
        let mut out = Vec::new();
        for one in &self.sessions {
            if model.session(one.session).is_none() || !viewer.sees_session(one.session) {
                continue;
            }
            let mut changes = Vec::new();
            for (block, change) in &one.changes {
                if block.is_none_or(|block| seen.knows(block)) {
                    changes.extend(told(change, &seen)?);
                }
            }
            let number = Number::Live(one.live);
            let shows = !changes.is_empty();
            let mut told = group(model, Some(one.session), number, changes, operation);
            // Who is not told what it is about gets nothing of it.
            if let (true, [event]) = (shows, &mut told[..]) {
                event.body.clone_from(&one.body);
            }
            out.extend(told);
        }
        if let Some(host) = &self.host {
            let mut changes = Vec::new();
            for change in &host.changes {
                changes.extend(match change {
                    HostChange::Line(key) => {
                        let row = live.line(*key, &seen)?;
                        row.map(|row| Change::Line(Box::new(row.into())))
                    }
                    HostChange::LineGone(key) => {
                        let gone = wire::SessionOn {
                            host: convert::host(model.host()),
                            session: convert::session(*key),
                        };
                        viewer.sees_session(*key).then_some(Change::LineGone(gone))
                    }
                    // The rest is only for who sees everything.
                    _ if !viewer.sees_all() => None,
                    HostChange::Owed(row) => Some(Change::Owed(same(&**row)?)),
                    HostChange::Ending(row) => Some(Change::Ending(Box::new(same(&**row)?))),
                    HostChange::Own(change) => Some((**change).clone()),
                });
            }
            let number = Number::Live(host.live);
            // A line can change because of something hidden in the session.
            let operation = operation.filter(|_| viewer.sees_all());
            out.extend(group(model, None, number, changes, operation));
        }
        Ok(out)
    }
}

/// A change to a block the viewer can see, naming nothing it can't. `None`
/// for what is another person's.
pub(super) fn told(change: &Change, seen: &Seen<'_>) -> Result<Option<Change>, Mismatch> {
    Ok(match change {
        Change::Unseen { .. } if !seen.viewer.is_person() => None,
        Change::Lease {
            block,
            lease: Some(lease),
        } => Some(Change::Lease {
            block: *block,
            lease: Some(seen.lease(lease)?),
        }),
        other => Some(other.clone()),
    })
}
