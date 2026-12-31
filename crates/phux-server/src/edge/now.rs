//! What is true of a block now: who reports it calls one of these, and
//! gives the [`News`] it returns to everyone who listens.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::Stamp;
use phux_core::block::{BlockKey, Model, RunId, RunState};
use phux_protocol::v2 as wire;
use phux_protocol::v2::{Activity, Change, Open, UnseenWhat};

use super::convert;
use super::live::Live;
use super::news::{Gathered, News};
use super::seen::Viewer;
use super::whole::whole_of;

/// Everything about one block that is not stored.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Now {
    /// The run the rest is about.
    run: Option<RunId>,
    pub(super) down: Option<wire::Kept<wire::Down>>,
    pub(super) status: Option<wire::Kept<wire::Status>>,
    pub(super) size: Option<wire::Kept<wire::SizeOwner>>,
    pub(super) lease: Option<wire::Kept<wire::InputLease>>,
    pub(super) asks: Vec<wire::Ask>,
    pub(super) unseen: Option<wire::Kept<wire::Unseen>>,
    pub(super) finished: Option<Stamp>,
    pub(super) typed: Option<wire::Kept<wire::LastTyped>>,
}

impl Now {
    /// Whether it waits for a person.
    pub(super) fn waits(&self) -> bool {
        let status = self.status.as_ref();
        let says = status.is_some_and(|now| now.activity == Open::Known(Activity::NeedsYou));
        says || !self.asks.is_empty()
    }

    pub(super) fn works(&self) -> bool {
        let status = self.status.as_ref();
        status.is_some_and(|now| now.activity == Open::Known(Activity::Working))
    }

    /// Whether what is unseen counts in a list. Plain output does not.
    pub(super) fn calls(&self) -> bool {
        let unseen = self.unseen.as_ref();
        unseen.is_some_and(|unseen| unseen.what != Open::Known(UnseenWhat::Output))
    }

    /// Everything there is to say to someone who has only the row.
    pub(super) fn all(&self, key: BlockKey) -> Vec<Change> {
        let block = convert::block(key);
        let down = self.down.clone();
        let down = down.map(|down| Change::Down {
            block,
            down: Some(down),
        });
        let status = self.status.clone();
        let status = status.map(|status| Change::Status { block, status });
        let size = self.size.clone().map(|size| Change::Size { block, size });
        let lease = self.lease.clone().map(|lease| Change::Lease {
            block,
            lease: Some(lease),
        });
        let asks = self.asks.iter().map(|ask| Change::Ask {
            block,
            ask: Box::new(ask.clone()),
        });
        let unseen = self.unseen.clone().map(|unseen| Change::Unseen {
            block,
            unseen: Some(unseen),
        });
        let finished = self.finished.map(|at| Change::Finished {
            block,
            at: convert::stamp(at),
        });
        let typed = self.typed.clone();
        let typed = typed.map(|typed| Change::Typed { block, typed });
        let first = [down, status, size, lease, typed].into_iter().flatten();
        let last = [unseen, finished].into_iter().flatten();
        first.chain(asks).chain(last).collect()
    }

    /// Take in the block's row. Another run starts with nothing said, and a
    /// run that is over asks nothing any more.
    pub(super) fn follow(&mut self, key: BlockKey, run: Option<(RunId, RunState)>) -> Vec<Change> {
        let block = convert::block(key);
        let mut out = Vec::new();
        let id = run.map(|(id, _)| id);
        let over = run.is_none_or(|(_, state)| matches!(state, RunState::Ended | RunState::Failed));
        if over || self.run != id {
            let asks = self.asks.drain(..);
            out.extend(asks.map(|ask| Change::AskOver { block, ask: ask.id }));
        }
        let blank = wire::Kept::from(wire::Status::default());
        if self.run != id && self.status.as_ref().is_some_and(|status| *status != blank) {
            self.status = Some(blank.clone());
            out.push(Change::Status {
                block,
                status: blank,
            });
        }
        self.run = id;
        out
    }

    fn ask(&mut self, key: BlockKey, ask: wire::Ask, out: &mut Vec<Change>) {
        let had = self.asks.iter_mut().find(|had| had.id == ask.id);
        if had.as_deref() == Some(&ask) {
            return;
        }
        match had {
            Some(had) => *had = ask.clone(),
            None => self.asks.push(ask.clone()),
        }
        out.push(Change::Ask {
            block: convert::block(key),
            ask: Box::new(ask),
        });
    }

    /// Something happened that nobody saw. A weaker thing never takes the
    /// place of a stronger one.
    fn mark(&mut self, key: BlockKey, what: UnseenWhat, at: Stamp, out: &mut Vec<Change>) {
        let had = self.unseen.as_ref().map(|unseen| &unseen.what);
        let weaker = match had {
            None => false,
            Some(Open::Known(had)) => strength(what) < strength(*had),
            Some(Open::Unknown(_)) => true,
        };
        if weaker {
            return;
        }
        let unseen = wire::Unseen {
            what: what.into(),
            since: convert::stamp(at),
        };
        self.look(key, Some(unseen.into()), out);
    }

    fn look(
        &mut self,
        key: BlockKey,
        unseen: Option<wire::Kept<wire::Unseen>>,
        out: &mut Vec<Change>,
    ) {
        if self.unseen != unseen {
            self.unseen.clone_from(&unseen);
            let block = convert::block(key);
            out.push(Change::Unseen { block, unseen });
        }
    }
}

const fn strength(what: UnseenWhat) -> u8 {
    match what {
        UnseenWhat::Output => 0,
        UnseenWhat::Bell => 1,
        UnseenWhat::Finished => 2,
    }
}

impl Live {
    /// Change what is known of one block and say what that was. A block that
    /// is not here has nothing.
    fn change(
        &mut self,
        model: &Model,
        key: BlockKey,
        gathered: &mut Gathered,
        edit: impl FnOnce(&mut Now, &mut Vec<Change>),
    ) {
        let Some(block) = model.block(key) else {
            return;
        };
        let now = self.blocks.entry(key).or_insert_with(|| Now {
            run: block.run.as_ref().map(|run| run.id),
            ..Now::default()
        });
        let counted = (now.waits(), now.calls());
        let mut changes = Vec::new();
        edit(now, &mut changes);
        let recount = counted != (now.waits(), now.calls());
        gathered.add(block.session, key, changes, recount);
    }

    fn change_one(
        &mut self,
        model: &Model,
        key: BlockKey,
        edit: impl FnOnce(&mut Now, &mut Vec<Change>),
    ) -> News {
        let mut gathered = Gathered::default();
        self.change(model, key, &mut gathered, edit);
        self.publish(gathered)
    }

    /// Its creator says what it is doing.
    ///
    /// One that was working or waiting for a person and is now done has
    /// finished. What a creator says first of a run, also after a restart of
    /// the server, is not that: nobody here saw it work.
    pub fn status(
        &mut self,
        model: &Model,
        block: BlockKey,
        status: wire::Kept<wire::Status>,
        at: Stamp,
    ) -> News {
        let mut finished = false;
        let mut gathered = Gathered::default();
        self.change(model, block, &mut gathered, |now, out| {
            if now.status.as_ref() == Some(&status) {
                return;
            }
            let had = now.status.as_ref().map(|status| &status.activity);
            let busy = matches!(
                had,
                Some(Open::Known(Activity::Working | Activity::NeedsYou))
            );
            finished = busy && status.activity == Open::Known(Activity::Done);
            now.status = Some(status.clone());
            let key = convert::block(block);
            out.push(Change::Status { block: key, status });
            if finished {
                now.finished = Some(at);
                let at_wire = convert::stamp(at);
                out.push(Change::Finished {
                    block: key,
                    at: at_wire,
                });
            }
        });
        let whole = whole(model, block);
        if finished && !self.is_shown(whole) {
            self.change(model, whole, &mut gathered, |now, out| {
                now.mark(whole, UnseenWhat::Finished, at, out);
            });
        }
        self.publish(gathered)
    }

    /// It put something out. `None` when that is nothing to tell: it is
    /// looked at, or something in it is unseen already.
    pub fn put_out(&mut self, model: &Model, block: BlockKey, at: Stamp) -> Option<News> {
        let block = whole(model, block);
        let now = self.blocks.get(&block);
        if now.is_some_and(|now| now.unseen.is_some()) || self.is_shown(block) {
            return None;
        }
        Some(self.change_one(model, block, |now, out| {
            now.mark(block, UnseenWhat::Output, at, out);
        }))
    }

    /// It asked for attention.
    pub fn happened(
        &mut self,
        model: &Model,
        block: BlockKey,
        what: UnseenWhat,
        at: Stamp,
    ) -> News {
        let block = whole(model, block);
        if self.is_shown(block) {
            return News::default();
        }
        self.change_one(model, block, |now, out| now.mark(block, what, at, out))
    }

    /// A person wants to come back to these. Also one that is looked at now is
    /// marked, until it is shown again.
    pub fn mark_unseen(
        &mut self,
        model: &Model,
        viewer: &Viewer<'_>,
        blocks: &[BlockKey],
        at: Stamp,
    ) -> News {
        let mut gathered = Gathered::default();
        for block in blocks.iter().filter(|_| viewer.is_person()) {
            let key = whole(model, *block);
            self.change(model, key, &mut gathered, |now, out| {
                now.mark(key, UnseenWhat::Output, at, out);
            });
        }
        self.publish(gathered)
    }

    /// It asks something, or changed a question.
    pub fn ask(&mut self, model: &Model, block: BlockKey, ask: wire::Ask) -> News {
        self.change_one(model, block, |now, out| now.ask(block, ask, out))
    }

    /// These are all its questions now.
    pub fn asks(&mut self, model: &Model, block: BlockKey, asks: Vec<wire::Ask>) -> News {
        self.change_one(model, block, |now, out| {
            let is_open = |had: &wire::Ask| asks.iter().any(|ask| ask.id == had.id);
            let (open, over) = std::mem::take(&mut now.asks).into_iter().partition(is_open);
            now.asks = open;
            let over: Vec<wire::Ask> = over;
            out.extend(over.into_iter().map(|ask| Change::AskOver {
                block: convert::block(block),
                ask: ask.id,
            }));
            for ask in asks {
                now.ask(block, ask, out);
            }
        })
    }

    /// A question no longer waits.
    pub fn ask_over(&mut self, model: &Model, block: BlockKey, ask: &wire::AskId) -> News {
        self.change_one(model, block, |now, out| {
            let before = now.asks.len();
            now.asks.retain(|had| had.id != *ask);
            if now.asks.len() < before {
                out.push(Change::AskOver {
                    block: convert::block(block),
                    ask: ask.clone(),
                });
            }
        })
    }

    /// Who sizes it, or its size, is this now.
    pub fn size(
        &mut self,
        model: &Model,
        block: BlockKey,
        size: wire::Kept<wire::SizeOwner>,
    ) -> News {
        self.change_one(model, block, |now, out| {
            if now.size.as_ref() != Some(&size) {
                now.size = Some(size.clone());
                let block = convert::block(block);
                out.push(Change::Size { block, size });
            }
        })
    }

    /// Who alone may type into it is this now, or anyone.
    pub fn lease(
        &mut self,
        model: &Model,
        block: BlockKey,
        lease: Option<wire::Kept<wire::InputLease>>,
    ) -> News {
        self.change_one(model, block, |now, out| {
            if now.lease != lease {
                now.lease.clone_from(&lease);
                let block = convert::block(block);
                out.push(Change::Lease { block, lease });
            }
        })
    }

    /// The number of the client that typed into it last.
    #[must_use]
    pub fn last_typed(&self, block: BlockKey) -> Option<u32> {
        Some(self.blocks.get(&block)?.typed.as_ref()?.client.id)
    }

    /// This client types into it now.
    pub fn typed(
        &mut self,
        model: &Model,
        block: BlockKey,
        typed: wire::Kept<wire::LastTyped>,
    ) -> News {
        self.change_one(model, block, |now, out| {
            if now.typed.as_ref() != Some(&typed) {
                now.typed = Some(typed.clone());
                let block = convert::block(block);
                out.push(Change::Typed { block, typed });
            }
        })
    }

    /// These can't be used, or can again. Usually all that one creator or
    /// one host has.
    pub fn down(
        &mut self,
        model: &Model,
        blocks: impl IntoIterator<Item = BlockKey>,
        down: Option<&wire::Kept<wire::Down>>,
    ) -> News {
        let mut gathered = Gathered::default();
        for key in blocks {
            self.change(model, key, &mut gathered, |now, out| {
                if now.down.as_ref() != down {
                    now.down = down.cloned();
                    let block = convert::block(key);
                    let down = down.cloned();
                    out.push(Change::Down { block, down });
                }
            });
        }
        self.publish(gathered)
    }

    /// A client draws exactly these blocks now. A person's client has seen
    /// them, and goes on seeing them until it says something else. Who sees a
    /// part of a block, such as the conversation of a pane, sees that block.
    ///
    /// What it drew before is no new look: it may be marked by
    /// [`Self::mark_unseen`] since.
    pub fn showing(
        &mut self,
        model: &Model,
        client: u32,
        viewer: &Viewer<'_>,
        mut visible: BTreeSet<BlockKey>,
    ) -> News {
        if !viewer.is_person() {
            return News::default();
        }
        let wholes: Vec<_> = visible.iter().map(|key| whole(model, *key)).collect();
        visible.extend(wholes);
        let mut gathered = Gathered::default();
        let before = self.showing.remove(&client).unwrap_or_default();
        for key in visible.difference(&before) {
            if self.blocks.contains_key(key) {
                self.change(model, *key, &mut gathered, |now, out| {
                    now.look(*key, None, out);
                });
            }
        }
        self.showing.insert(client, visible);
        self.publish(gathered)
    }

    /// A client says how far a person has seen some blocks. A time later
    /// than `at`, which is now, counts as now. A block of another host is
    /// that host's to clear, and skipped here.
    pub fn seen(
        &mut self,
        model: &Model,
        viewer: &Viewer<'_>,
        looked: &wire::Looked,
        at: Stamp,
    ) -> News {
        if !viewer.is_person() {
            return News::default();
        }
        let now_at = convert::stamp(at);
        let mut gathered = Gathered::default();
        for one in &looked.blocks {
            let key = whole(model, BlockKey::from_bytes(*one.block.block.as_bytes()));
            let here = one.block.host == convert::host(model.host());
            if !here || !self.blocks.contains_key(&key) {
                continue;
            }
            let up_to = one.up_to.min(now_at);
            self.change(model, key, &mut gathered, |now, out| {
                if now.unseen.as_ref().is_some_and(|had| had.since <= up_to) {
                    now.look(key, None, out);
                }
            });
        }
        self.publish(gathered)
    }

    fn is_shown(&self, block: BlockKey) -> bool {
        self.showing.values().any(|shown| shown.contains(&block))
    }
}

/// The block that is marked when something happens in this one. A part of a
/// block has no marks of its own.
fn whole(model: &Model, block: BlockKey) -> BlockKey {
    let of = model.block(block).map(|block| whole_of(model, block));
    of.map_or(block, |whole| whole.key)
}

/// What every client that a person looks at draws, by the client's number.
pub(super) type Showing = BTreeMap<u32, BTreeSet<BlockKey>>;
