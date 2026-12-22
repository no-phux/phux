//! What is true of a session and is not stored.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use phux_core::block::{Block, BlockKey, CreatorName, Gone, Op, Open, Outcome, Withdrawn};
use phux_core::{SessionKey, Stamp};

use super::events::Commit;

/// Most departed blocks a session remembers.
///
/// A client is shown the last [`phux_protocol::v2::MAX_LEFT`] it could see.
/// The rest is so that blocks a viewer never saw don't push out those it did.
pub const MAX_REMEMBERED: usize = 256;

/// What a server process knows beside the model. It starts empty.
#[derive(Debug, Clone, Default)]
pub struct Live {
    sessions: BTreeMap<SessionKey, SessionLive>,
}

#[derive(Debug, Clone, Default)]
struct SessionLive {
    /// Rises with every change to what is not stored.
    count: u64,
    /// The oldest first.
    left: VecDeque<Departed>,
}

/// A block that left a session.
#[derive(Debug, Clone)]
pub(super) struct Departed {
    /// Its row as it was, which decides who could see it.
    pub(super) block: Arc<Block>,
    pub(super) at: Stamp,
    pub(super) why: Departure,
    /// Its creator no longer shares it, so nothing may say its name.
    pub(super) nameless: bool,
}

#[derive(Debug, Clone)]
pub(super) enum Departure {
    Gone(Gone, Option<Open<Outcome>>),
    Moved(SessionKey),
}

impl Live {
    /// The session's `live` number.
    pub(super) fn count(&self, session: SessionKey) -> u64 {
        self.sessions.get(&session).map_or(0, |live| live.count)
    }

    /// What left the session, the oldest first.
    pub(super) fn left(&self, session: SessionKey) -> impl DoubleEndedIterator<Item = &Departed> {
        let live = self.sessions.get(&session);
        live.into_iter().flat_map(|live| &live.left)
    }

    /// Take in what a commit did. Call it once for each, and give what it
    /// returns to [`Commit::events`].
    #[must_use]
    pub fn follow(&mut self, commit: &Commit<'_>) -> Followed {
        let departed = departures(commit);
        for (session, departed) in &departed {
            let left = &mut self.sessions.entry(*session).or_default().left;
            left.push_back(departed.clone());
            if left.len() > MAX_REMEMBERED {
                left.pop_front();
            }
        }
        let after = commit.after;
        self.sessions.retain(|key, _| after.session(*key).is_some());
        let nameless = match commit.op {
            Op::Withdraw {
                block,
                why: Withdrawn::NotShared,
            } => self.unname(*block, None),
            _ => Vec::new(),
        };
        Followed { departed, nameless }
    }

    /// A creator says "not shared" of a block that core has no trace of any
    /// more, and refused for it. The name may still be in what left a
    /// session. Give what this returns to [`Followed::renamed`].
    #[must_use]
    pub fn not_shared(&mut self, block: BlockKey, creator: &CreatorName) -> Followed {
        Followed {
            departed: Vec::new(),
            nameless: self.unname(block, Some(creator)),
        }
    }

    fn unname(&mut self, block: BlockKey, by: Option<&CreatorName>) -> Vec<(SessionKey, Stamp)> {
        let mut out = Vec::new();
        for (session, live) in &mut self.sessions {
            let before = out.len();
            for departed in &mut live.left {
                let theirs = by.is_none_or(|by| *by == departed.block.made_by.creator);
                let named = !departed.nameless && departed.block.name.is_some();
                if departed.block.key == block && theirs && named {
                    departed.nameless = true;
                    out.push((*session, departed.at));
                }
            }
            live.count += u64::from(out.len() > before);
        }
        out.dedup();
        out
    }
}

/// What a commit did to what is not stored.
#[derive(Debug, Clone, Default)]
pub struct Followed {
    /// Every block that is no longer in the session it was in, in the order
    /// it is remembered and told.
    pub(super) departed: Vec<(SessionKey, Departed)>,
    /// What left before and lost its name now: from which session, and
    /// when.
    pub(super) nameless: Vec<(SessionKey, Stamp)>,
}

fn departures(commit: &Commit<'_>) -> Vec<(SessionKey, Departed)> {
    let mut out = Vec::new();
    let mut leave = |key: BlockKey, why: Departure, nameless| {
        if let Some(block) = commit.before.block(key) {
            let departed = Departed {
                block: Arc::new(block.clone()),
                at: commit.at,
                why,
                nameless,
            };
            out.push((block.session, departed));
        }
    };
    for (key, gone) in commit.gone() {
        let nameless = matches!(
            commit.op,
            Op::Withdraw { block, why: Withdrawn::NotShared } if *block == key
        );
        leave(
            key,
            Departure::Gone(gone, outcome(commit, key, gone)),
            nameless,
        );
    }
    for key in commit.put_blocks() {
        let to = commit.after.block(key).map(|block| block.session);
        let from = commit.before.block(key).map(|block| block.session);
        if let (Some(from), Some(to)) = (from, to)
            && from != to
        {
            leave(key, Departure::Moved(to), false);
        }
    }
    out
}

/// How a block's run ended, for one that went because it did.
fn outcome(commit: &Commit<'_>, key: BlockKey, gone: Gone) -> Option<Open<Outcome>> {
    if gone != Gone::Ended {
        return None;
    }
    let said = match commit.op {
        Op::RunEnded { block, outcome, .. } if *block == key => Some(outcome.clone().into()),
        Op::Withdraw {
            block,
            why: Withdrawn::Ended { outcome },
        } if *block == key => Some(outcome.clone()),
        _ => None,
    };
    let before = commit
        .before
        .block(key)
        .and_then(|block| block.run.as_ref());
    // One that went with the block it was bound to was asked to stop, and
    // nobody has said how that went.
    said.or_else(|| before?.outcome.clone())
        .or_else(|| Some(Outcome::Unobserved.into()))
}
