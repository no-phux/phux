//! What people ask for: moving, naming, closing and undoing.

use phux_core::block::{
    ArrangedTab, Axis, BlockKey, Home, LayoutNode, Op, RemoteEntry, RunId, Stack, Tab, TabKey,
};
use phux_core::{Revision, SessionKey, SessionLifetime};

use super::machine::Machine;
use super::request::{name, part, reach};
use super::step::{Act, Pick, Which};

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
            Act::Arrange {
                session,
                turn,
                without,
                apart,
                stale,
                entry,
            } => {
                let session = self.a_session(*session)?;
                self.arrange(session, *turn, *without, *apart, *stale, *entry)?
            }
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

    /// What a client of 1.x sends after its user changed something: every
    /// tab of the session, whole.
    fn arrange(
        &self,
        session: SessionKey,
        turn: u8,
        without: Option<Pick>,
        apart: Option<Pick>,
        stale: bool,
        entry: Option<u8>,
    ) -> Option<Op> {
        let order = &self.model.session(session)?.tabs;
        let old: Vec<_> = order
            .iter()
            .filter_map(|key| self.model.tab(*key))
            .collect();
        let seen = old.iter().map(|tab| {
            let version = tab.revision.get().saturating_sub(u64::from(stale));
            (tab.key, Revision(version))
        });
        let seen = seen.collect();
        let all: Vec<_> = old.iter().flat_map(|tab| Tab::blocks(tab)).collect();
        let without = without.and_then(|pick| pick.of(&all, &[]));
        let apart = apart.and_then(|pick| pick.of(&all, &[]));
        let stays = |block| Some(block) != without && Some(block) != apart;
        let kept = |tab: &&Tab| {
            Some(ArrangedTab {
                key: tab.key,
                name: tab.name.clone(),
                layout: plain(&tab.layout.retain(stays)?),
            })
        };
        let mut tabs: Vec<_> = old.iter().filter_map(kept).collect();
        if let Some(block) = apart {
            // The client chooses the key; it is the only tab with this one.
            tabs.push(ArrangedTab {
                key: TabKey::from_bytes(legacy_key(self.nth(), *b"1x")),
                name: Some("apart".to_owned()),
                layout: LayoutNode::Leaf(block.into()),
            });
        }
        let len = tabs.len().max(1);
        tabs.rotate_left(usize::from(turn) % len);
        // Every unmatched block still in it, which is all 1.x knows of one.
        let left = tabs.iter().flat_map(|tab| tab.layout.leaves());
        let left = left.flat_map(|stack| stack.blocks().to_vec());
        let mut remote: Vec<_> = left.filter_map(|key| self.entry(key)).collect();
        if let Some(n) = entry {
            // An entry has the same key every time it is written down. Three
            // exist, so one may be here, elsewhere, or have been here once.
            let key = BlockKey::from_bytes(legacy_key(u16::from(n % 3) + 1, *b"1r"));
            let there = remote.iter_mut().find(|entry| entry.key == key);
            if let Some(there) = there {
                // The old client points it at something else.
                there.old_id += 1;
            } else {
                remote.push(RemoteEntry {
                    key,
                    made_by: super::upheaval::plain_flavor(),
                    host_name: "attic".to_owned(),
                    old_id: u32::from(n),
                });
                // In a tab of its own, or behind what is there already.
                let behind = tabs.first_mut().filter(|_| n >= 3);
                if let Some(tab) = behind {
                    let whole = LayoutNode::Leaf(key.into());
                    let old = tab.layout.clone();
                    tab.layout = LayoutNode::split(Axis::Row, part(4000), old, whole);
                } else {
                    tabs.push(ArrangedTab {
                        key: TabKey::from_bytes(legacy_key(self.nth(), *b"1e")),
                        name: None,
                        layout: LayoutNode::Leaf(key.into()),
                    });
                }
            }
        }
        Some(Op::SessionArrange {
            session,
            seen,
            tabs,
            remote,
        })
    }

    /// What a 1.x layout says about a block that is not here.
    fn entry(&self, key: BlockKey) -> Option<RemoteEntry> {
        let block = self.model.block(key)?;
        let Home::Unmatched { host_name, old_id } = &block.home else {
            return None;
        };
        Some(RemoteEntry {
            key,
            made_by: block.made_by.known.clone(),
            host_name: host_name.clone(),
            old_id: *old_id,
        })
    }

    fn nth(&self) -> u16 {
        u16::try_from(self.done.len()).unwrap()
    }
}

/// A key a 1.x client made up.
fn legacy_key(nth: u16, kind: [u8; 2]) -> [u8; 16] {
    let mut key = super::world::numbered(nth);
    key[..2].copy_from_slice(&kind);
    key
}

/// A layout without what the client did not understand.
fn plain(node: &LayoutNode<Stack>) -> LayoutNode<Stack> {
    match node {
        LayoutNode::Leaf(stack) => {
            let blocks = stack.blocks().to_vec();
            let front = blocks.iter().position(|b| *b == stack.default_front());
            let front = u16::try_from(front.unwrap_or(0)).unwrap();
            LayoutNode::Leaf(Stack::new(blocks, front).unwrap())
        }
        LayoutNode::Split(split) => {
            let (first, second) = (plain(&split.first), plain(&split.second));
            LayoutNode::split(split.axis, split.share, first, second)
        }
    }
}
