//! What people ask for: moving, naming, closing and undoing.

use phux_core::block::{BlockKey, Op, RunId};
use phux_core::{Revision, SessionLifetime};

use super::machine::Machine;
use super::request::{name, part, reach};
use super::step::{Act, Which};

/// How long a close can be undone.
const UNDO_MS: [u32; 4] = [5000, 0, 60_000, 1];

pub const fn lifetime(ephemeral: bool) -> SessionLifetime {
    if ephemeral {
        SessionLifetime::Ephemeral
    } else {
        SessionLifetime::Persistent
    }
}

impl Machine {
    pub fn a_run(&self, block: BlockKey, which: Which) -> RunId {
        let run = self.model.block(block).and_then(|block| block.run.as_ref());
        // The block may be gone and its run not over yet.
        let mut stops = self.model.stops();
        let stop = stops.find(|stop| stop.block == block);
        let run = run.or_else(|| stop.map(|stop| &stop.run));
        let now = run.map_or(0, |run| run.id.get());
        RunId(match which {
            Which::Current => now,
            Which::Earlier => now.saturating_sub(1),
            Which::Next => now + 1,
        })
    }

    pub fn organizing(&self, act: &Act) -> Option<Op> {
        Some(match act {
            Act::SessionRename(session, to) => Op::SessionRename {
                session: self.a_session(*session)?,
                name: name(*to),
            },
            Act::SessionMove(session, before) => Op::SessionMove {
                session: self.a_session(*session)?,
                before: before.and_then(|before| self.a_session(before)),
            },
            Act::Lifetime(session, ephemeral) => Op::SessionSetLifetime {
                session: self.a_session(*session)?,
                lifetime: lifetime(*ephemeral),
            },
            Act::Project(session, project) => Op::SessionSetProject {
                session: self.a_session(*session)?,
                project: project.map(name),
            },
            Act::Accept(session, stale) => {
                let session = self.a_session(*session)?;
                let seen = self.session(session).map(|session| session.revision);
                let seen = seen.unwrap_or_default().get();
                let expected = Revision(seen.saturating_sub(u64::from(*stale)));
                Op::SessionAccept { session, expected }
            }
            Act::TabRename(tab, to) => Op::TabRename {
                tab: self.a_tab(*tab)?,
                name: to.map(name),
            },
            Act::Lock(tab, locked) => Op::TabLock {
                tab: self.a_tab(*tab)?,
                locked: *locked,
            },
            Act::TabMove(tab, to, index) => Op::TabMove {
                tab: self.a_tab(*tab)?,
                to: self.a_session(*to)?,
                index: u16::from(*index),
            },
            Act::Place(block, place) => {
                let block = self.a_block(*block)?;
                let place = self.place(place, Some(block))?;
                Op::Place { block, at: place }
            }
            Act::Swap(a, b) => Op::Swap {
                a: self.a_placed(*a, None)?,
                b: self.a_placed(*b, None)?,
            },
            Act::Divider(a, b, share) => {
                let a = self.a_placed(*a, None)?;
                Op::SetDivider {
                    between: (a, self.a_placed(*b, Some(a))?),
                    share: part(*share),
                }
            }
            Act::Front(block) => Op::SetFront {
                block: self.a_placed(*block, None)?,
            },
            Act::Rename(block, to) => Op::BlockRename {
                block: self.a_block(*block)?,
                name: to.map(name),
                apart: None,
            },
            Act::Reach(block, private) => Op::SetReach {
                block: self.a_block(*block)?,
                reach: reach(*private),
            },
            _ => return None,
        })
    }

    pub fn ending(&self, act: &Act) -> Option<Op> {
        Some(match act {
            Act::Close {
                target,
                undo,
                only_if_empty,
                force,
            } => Op::Close {
                target: self.a_target(*target)?,
                undo_for_ms: UNDO_MS[usize::from(*undo) % UNDO_MS.len()],
                only_if_empty: *only_if_empty,
                force: *force,
            },
            Act::UndoClose(close) => Op::UndoClose {
                close: match close {
                    Some(pick) => Some(pick.of(&self.closes(), &[])?),
                    None => None,
                },
            },
            Act::Stop(block, which, force) => {
                let block = self.a_block(*block)?;
                let run = self.a_run(block, *which);
                let force = *force;
                Op::StopRun { block, run, force }
            }
            Act::RunAgain(block, stale) => {
                let block = self.a_block(*block)?;
                let seen = self.model.block(block).map(|block| block.revision);
                let seen = seen.unwrap_or_default().get();
                Op::RunAgain {
                    block,
                    expected: Revision(seen.saturating_sub(u64::from(*stale))),
                    options_digest: None,
                }
            }
            Act::Undo(pick) => Op::Undo {
                original: self.done[pick.latest(self.done.len())?].command.operation,
            },
            _ => return None,
        })
    }
}
