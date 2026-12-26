//! What is true of a session and is not stored.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use phux_core::block::{
    Block, BlockKey, CloseTarget, CreatorName, Gone, Model, Op, Open, Outcome, Withdrawn,
};
use phux_core::{SessionKey, Stamp};
use phux_protocol::v2::Change;

use super::convert;
use super::events::Commit;
use super::host::HostLive;
use super::news::{Gathered, News, of_commit};
use super::now::{Now, Showing};
use super::seen::{names, party, wire_party};

/// Most departed blocks a session remembers of each reach.
///
/// A client is shown the last [`phux_protocol::v2::MAX_LEFT`] it could see.
/// They are counted by reach so that what only the owner sees never pushes
/// out what a guest saw. A viewer that sees only some blocks of one reach
/// can still lose one that way, and is then told to read again.
pub const MAX_REMEMBERED: usize = 256;

/// What a server process knows beside the model. It starts empty.
#[derive(Debug, Clone, Default)]
pub struct Live {
    sessions: BTreeMap<SessionKey, SessionLive>,
    pub(super) blocks: BTreeMap<BlockKey, Now>,
    pub(super) showing: Showing,
    pub(super) host: HostLive,
}

#[derive(Debug, Clone, Default)]
struct SessionLive {
    /// Rises with every change to what is not stored.
    count: u64,
    /// The oldest first.
    left: VecDeque<Departed>,
    /// How many ever left.
    departures: u64,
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
    /// Rises with each that leaves the session.
    pub(super) order: u64,
}

#[derive(Debug, Clone)]
pub(super) enum Departure {
    Gone(Gone, Option<Open<Outcome>>),
    Moved(SessionKey),
}

impl Live {
    /// How many blocks work now, whatever they are.
    #[must_use]
    pub fn working(&self) -> usize {
        self.blocks.values().filter(|now| now.works()).count()
    }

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
        let mut forgotten = Vec::new();
        for (session, departed) in &departed {
            let live = self.sessions.entry(*session).or_default();
            let oldest = live.remember(departed.clone());
            forgotten.extend(oldest.map(|oldest| (*session, oldest)));
        }
        let shifted = shifted(commit);
        let relinked = self.relink(commit, &shifted);
        let nameless = match commit.op {
            Op::Withdraw {
                block,
                why: Withdrawn::NotShared,
            } => self.unname(*block, None),
            _ => Vec::new(),
        };
        let after = commit.after;
        let mut gathered = self.follow_blocks(commit);
        for (key, now) in &self.blocks {
            // Who has the right to type may be a block that is hidden now.
            let lease = now.lease.as_ref();
            let by = lease.and_then(|lease| wire_party(&lease.by));
            if let (Some(block), true) = (
                after.block(*key),
                by.is_some_and(|by| shifted.contains(&by)),
            ) {
                let change = Change::Lease {
                    block: convert::block(*key),
                    lease: lease.cloned(),
                };
                gathered.add(block.session, *key, vec![change], false);
            }
        }
        let sessions = self.stir(gathered);
        let mut entered: BTreeMap<SessionKey, Vec<BlockKey>> = BTreeMap::new();
        for key in &shifted {
            if let (Some(block), Some(_)) = (after.block(*key), self.blocks.get(key)) {
                entered.entry(block.session).or_default().push(*key);
            }
        }
        let entered = entered.into_iter().map(|(session, blocks)| Entered {
            session,
            blocks,
            live: self.raise(session),
        });
        let entered = entered.collect();
        let host = self.stir_host(of_commit(commit));
        self.sessions.retain(|key, _| after.session(*key).is_some());
        Followed {
            departed,
            forgotten,
            relinked,
            nameless,
            news: News { sessions, host },
            entered,
        }
    }

    /// Forget what was known of blocks that are gone, and of runs that are.
    fn follow_blocks(&mut self, commit: &Commit<'_>) -> Gathered {
        let mut gathered = Gathered::default();
        for key in commit.blocks() {
            let Some(block) = commit.after.block(key) else {
                self.blocks.remove(&key);
                for shown in self.showing.values_mut() {
                    shown.remove(&key);
                }
                continue;
            };
            if let Some(now) = self.blocks.get_mut(&key) {
                let run = block.run.as_ref().map(|run| (run.id, run.state));
                // The session's line is told anyway: its row changed.
                gathered.add(block.session, key, now.follow(key, run), false);
            }
        }
        gathered
    }

    /// Find what names a block that some viewer may see now and could not
    /// before, or the other way round. What it is told of those rows then
    /// changes, though they did not.
    fn relink(&mut self, commit: &Commit<'_>, changed: &BTreeSet<BlockKey>) -> Vec<Relinked> {
        let after = commit.after;
        if changed.is_empty() {
            return Vec::new();
        }
        let mut found: BTreeMap<SessionKey, BTreeSet<BlockKey>> = BTreeMap::new();
        for block in after.blocks() {
            if names(block).any(|key| changed.contains(&key)) {
                found.entry(block.session).or_default().insert(block.key);
            }
        }
        for close in after.closes() {
            if party(&close.by).is_some_and(|key| changed.contains(&key)) {
                let session = match close.target {
                    CloseTarget::Session(key) => Some(key),
                    CloseTarget::Tab(key) => after.tab(key).map(|tab| tab.session),
                    CloseTarget::Block(key) => after.block(key).map(|block| block.session),
                };
                found.extend(
                    session
                        .filter(|key| !found.contains_key(key))
                        .map(|key| (key, BTreeSet::new())),
                );
            }
        }
        // Where something was stored too, that number covers both.
        let stored: BTreeSet<_> = commit.sessions().map(|(key, _)| key).collect();
        let found = found.into_iter().map(|(session, blocks)| Relinked {
            session,
            blocks,
            live: (!stored.contains(&session)).then(|| self.raise(session)),
        });
        found.collect()
    }

    pub(super) fn raise(&mut self, session: SessionKey) -> u64 {
        let live = self.sessions.entry(session).or_default();
        live.count += 1;
        live.count
    }

    /// A creator says "not shared" of a block that core has no trace of any
    /// more, and refused for it. The name may still be in what left a
    /// session. Give what this returns to [`Followed::renamed`].
    #[must_use]
    pub fn not_shared(&mut self, block: BlockKey, creator: &CreatorName) -> Followed {
        Followed {
            nameless: self.unname(block, Some(creator)),
            ..Followed::default()
        }
    }

    fn unname(&mut self, block: BlockKey, by: Option<&CreatorName>) -> Vec<Nameless> {
        let mut out = Vec::new();
        for (session, live) in &mut self.sessions {
            let mut lost = BTreeSet::new();
            for departed in &mut live.left {
                let theirs = by.is_none_or(|by| *by == departed.block.made_by.creator);
                let named = !departed.nameless && departed.block.name.is_some();
                if departed.block.key == block && theirs && named {
                    departed.nameless = true;
                    lost.insert(departed.order);
                }
            }
            if !lost.is_empty() {
                live.count += 1;
                out.push(Nameless {
                    session: *session,
                    lost,
                    live: live.count,
                });
            }
        }
        out
    }
}

impl SessionLive {
    /// Add one that left, and forget the oldest of its reach if there are
    /// too many of those.
    fn remember(&mut self, mut departed: Departed) -> Option<Departed> {
        self.departures += 1;
        departed.order = self.departures;
        let reach = departed.block.reach;
        self.left.push_back(departed);
        let mut alike = self.left.iter().enumerate();
        let mut alike = alike.by_ref().filter(|(_, one)| one.block.reach == reach);
        let oldest = alike.next().map(|(at, _)| at)?;
        if alike.count() < MAX_REMEMBERED {
            return None;
        }
        self.left.remove(oldest)
    }
}

/// What a commit did to what is not stored.
#[derive(Debug, Clone, Default)]
pub struct Followed {
    /// Every block that is no longer in the session it was in, in the order
    /// it is remembered and told.
    pub(super) departed: Vec<(SessionKey, Departed)>,
    /// What is no longer remembered.
    pub(super) forgotten: Vec<(SessionKey, Departed)>,
    /// Rows that name a block whose visibility may have changed.
    pub(super) relinked: Vec<Relinked>,
    /// What left before and lost its name now.
    pub(super) nameless: Vec<Nameless>,
    /// What else changed because of it.
    pub(super) news: News,
    /// Blocks that some viewer may have now and did not before. It gets
    /// their rows first, and then what is true of them.
    pub(super) entered: Vec<Entered>,
}

#[derive(Debug, Clone)]
pub(super) struct Entered {
    pub(super) session: SessionKey,
    pub(super) blocks: Vec<BlockKey>,
    pub(super) live: u64,
}

#[derive(Debug, Clone)]
pub(super) struct Relinked {
    pub(super) session: SessionKey,
    pub(super) blocks: BTreeSet<BlockKey>,
    /// The session's new number, unless its `view` rose anyway.
    pub(super) live: Option<u64>,
}

#[derive(Debug, Clone)]
pub(super) struct Nameless {
    pub(super) session: SessionKey,
    /// The [`Departed::order`] of each.
    pub(super) lost: BTreeSet<u64>,
    pub(super) live: u64,
}

/// Every block that some viewer may see now and could not before, or the
/// other way round.
fn shifted(commit: &Commit<'_>) -> BTreeSet<BlockKey> {
    let decides = |model: &Model, key| {
        let block: Option<&Block> = model.block(key);
        block.map(|block| (block.reach, block.session))
    };
    let [before, after] = [commit.before, commit.after];
    let blocks = commit.blocks();
    let shifted = blocks.filter(|key| decides(before, *key) != decides(after, *key));
    shifted.collect()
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
                order: 0,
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
