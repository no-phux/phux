//! The one way a record changes: apply, store, remember, and only then act on
//! it.

use std::collections::BTreeMap;

use phux_core::block::{
    Applied, BlockKey, Caller, Command, CreatorName, Delta, Effect, Event, Filled, Given, Op,
    Reply, RunId, Transition, apply,
};
use phux_core::{OperationId, PrincipalId, Stamp};
use phux_resource::creator::ToCreator;

use super::live::why;
use super::registry::{Failed, Registry, how, store};
use super::request::May;
use super::{Around, Beside, Committed, Keep, Lines, News, Opening, ProofHash};

impl<K: Keep, A: Around> Registry<K, A> {
    /// Apply one operation of the registry's own.
    pub(super) fn change(
        &mut self,
        caller: &Caller,
        op: Op,
        filled: &[Filled],
        beside: Beside,
        now: Stamp,
    ) -> Result<Applied, Failed> {
        self.change_beside(caller, op, filled, now, |_| beside)
    }

    /// [`Self::change`], where what goes beside it depends on its answer.
    pub(super) fn change_beside(
        &mut self,
        caller: &Caller,
        op: Op,
        filled: &[Filled],
        now: Stamp,
        beside: impl FnOnce(&Applied) -> Beside,
    ) -> Result<Applied, Failed> {
        let operation = OperationId::from_bytes(self.keys.fresh());
        let command = Command { operation, op };
        let may: May<'_> = &|_, _| true;
        self.carry_out(caller, &command, filled, may, now, |applied| {
            (beside(applied), BTreeMap::new())
        })
    }

    /// The one way a record changes: apply, store, remember, and only then
    /// act on it.
    pub(super) fn carry_out(
        &mut self,
        caller: &Caller,
        command: &Command,
        filled: &[Filled],
        may: May<'_>,
        now: Stamp,
        beside: impl FnOnce(&mut Applied) -> (Beside, BTreeMap<BlockKey, Opening>),
    ) -> Result<Applied, Failed> {
        let speaks = caller.creator.is_some();
        let given = Given {
            server: self.server,
            creators: if speaks { &self.up } else { &self.ready },
            filled,
            may,
            line1: false,
        };
        let mut applied = apply(
            &self.model,
            command,
            &given,
            caller,
            now,
            self.keys.source(),
        )
        .map_err(Failed::Refused)?;
        if applied.replayed {
            return Ok(applied);
        }
        let (beside, openings) = beside(&mut applied);
        // What a creator or the server says has no name anyone waits for.
        let is_asked = !speaks && caller.actor.principal != PrincipalId::System;
        let cause = (&command.op, is_asked.then_some(command.operation));
        self.settle(cause, &applied, beside, openings, now)?;
        Ok(applied)
    }

    /// Apply several operations of the server's own in one commit. For each
    /// the first of its choices that core takes is carried out; which had
    /// none comes back.
    pub(super) fn change_all(&mut self, all: &[Vec<Op>], now: Stamp) -> Result<Vec<usize>, Failed> {
        let caller = Caller::server();
        let mut model = self.model.clone();
        let mut sum = Applied {
            operation: OperationId::from_bytes(self.keys.fresh()),
            transition: Transition::default(),
            effects: Vec::new(),
            reply: Reply::default(),
            replayed: false,
        };
        let mut refused = Vec::new();
        let mut first = None;
        for (n, choices) in all.iter().enumerate() {
            let taken = choices.iter().find_map(|op| {
                let command = Command {
                    operation: OperationId::from_bytes(self.keys.fresh()),
                    op: op.clone(),
                };
                let given = Given {
                    server: self.server,
                    creators: &self.ready,
                    filled: &[],
                    may: &|_, _| true,
                    line1: false,
                };
                let applied = apply(&model, &command, &given, &caller, now, self.keys.source());
                Some((op, applied.ok()?))
            });
            let Some((op, applied)) = taken else {
                refused.push(n);
                continue;
            };
            first.get_or_insert(op);
            model.commit(&applied.transition);
            sum.transition.deltas.extend(applied.transition.deltas);
            sum.transition.events.extend(applied.transition.events);
            sum.effects.extend(applied.effects);
        }
        if let Some(op) = first.filter(|_| !sum.transition.deltas.is_empty()) {
            self.settle((op, None), &sum, Beside::default(), BTreeMap::new(), now)?;
        }
        Ok(refused)
    }

    /// Store what was applied, remember it, and only then act on it. It comes
    /// with what was asked, and the name a client gave that.
    pub(super) fn settle(
        &mut self,
        (op, operation): (&Op, Option<OperationId>),
        applied: &Applied,
        mut beside: Beside,
        openings: BTreeMap<BlockKey, Opening>,
        now: Stamp,
    ) -> Result<(), Failed> {
        beside.homes = self.new_homes(applied);
        self.keep
            .commit(&applied.transition, &beside, now)
            .map_err(|error| store(&error))?;
        self.writes += 1;
        self.note(applied, &beside);
        let said = self.new_whys(applied);
        self.model.commit(&applied.transition);
        self.openings.extend(openings);
        self.homes.extend(beside.homes.iter().copied());
        self.around.news(News::Committed(Box::new(Committed {
            op: op.clone(),
            operation,
            transition: applied.transition.clone(),
            at: now,
        })));
        for block in said {
            self.around.news(News::Live(block));
        }
        for block in beside.forget.keys() {
            self.live.remove(block);
            self.around.news(News::Forget(*block));
        }
        self.act(applied, now);
        Ok(())
    }

    /// The blocks that say something else of why they could not be started.
    fn new_whys(&self, applied: &Applied) -> Vec<BlockKey> {
        let deltas = applied.transition.deltas.iter();
        let blocks = deltas.filter_map(|delta| match delta {
            Delta::PutBlock(block) => Some(block),
            _ => None,
        });
        let new = blocks.filter(|new| {
            let old = self.model.block(new.key);
            old.and_then(why) != why(new)
        });
        new.map(|block| block.key).collect()
    }

    /// The lines of each run that begins or changes hands in this commit.
    fn new_homes(&self, applied: &Applied) -> Vec<((BlockKey, RunId), Lines)> {
        let held = applied.transition.deltas.iter().filter_map(|delta| {
            let (block, creator, run) = match delta {
                Delta::PutBlock(block) => {
                    let run = &block.run.as_ref()?.known;
                    (block.key, &block.made_by.creator, run)
                }
                Delta::PutStop(stop) => (stop.block, &stop.creator, &stop.run.known),
                _ => return None,
            };
            let holder = self.conn_of(creator, run.generation)?;
            let line = self.registration(holder)?.line;
            let key = (block, run.id);
            let old = self.homes.get(&key);
            // While somebody can still prove where it began, it is theirs.
            let began = old.map(|old| old.began);
            let kept = began.filter(|began| *began == line || self.is_provable(creator, began));
            let lines = Lines {
                began: kept.unwrap_or(line),
                last: line,
            };
            (old != Some(&lines)).then_some((key, lines))
        });
        held.collect()
    }

    /// Whether anyone could still show a line's proof. When that can't be
    /// read, someone might.
    pub(super) fn is_provable(&self, creator: &CreatorName, line: &ProofHash) -> bool {
        self.keep.knows_proof(creator, line).unwrap_or(true)
    }

    /// Count what a commit adds, before the model has it.
    fn note(&mut self, applied: &Applied, beside: &Beside) {
        for delta in &applied.transition.deltas {
            match delta {
                Delta::PutExternal(row) if self.model.external(&row.creator, &row.id).is_none() => {
                    *self.ids.entry(row.creator.clone()).or_default() += 1;
                }
                Delta::PutSaved(block, _) => {
                    let saved = beside.saved.get(block);
                    let bytes = saved.map_or(0, |saved| saved.bytes.len() as u64);
                    self.saved.insert(*block, bytes);
                }
                Delta::DropSaved(block) | Delta::DropBlock(block) => {
                    self.saved.remove(block);
                }
                Delta::DropStop(block, run) => {
                    self.homes.remove(&(*block, *run));
                    self.told.remove(&(*block, *run));
                }
                Delta::PastRun(block, run) => {
                    self.homes.remove(&(*block, run.id));
                }
                _ => {}
            }
        }
    }

    /// Do something that ends in an answer about a block. Whoever takes a run
    /// back hears that it is theirs before it hears that it is to stop it, so
    /// a stop waits for [`Self::answered`].
    pub(super) fn answering<R>(
        &mut self,
        block: Option<BlockKey>,
        work: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.answering = block;
        let done = work(self);
        self.answering = None;
        done
    }

    /// What a stop of this block waited for was said.
    pub(super) fn answered(&mut self, block: BlockKey) {
        if self.is_unasked(block) {
            return;
        }
        if let Some(stop) = self.late_stops.remove(&block) {
            self.send_stop(&stop);
        }
    }

    fn send_stop(&mut self, stop: &Effect) {
        let Effect::Stop { block, force, .. } = stop else {
            return;
        };
        let how = how(*force);
        let is_here = block.host == self.model.host();
        if !(is_here && self.tell(block.block, |at| ToCreator::BlockStop { at, how })) {
            self.around.news(News::Effect(stop.clone()));
        }
    }

    /// Everything that follows from a commit.
    fn act(&mut self, applied: &Applied, now: Stamp) {
        for event in &applied.transition.events {
            if let Event::Left(block, _) = event {
                self.live.remove(block);
                self.unfit.remove(block);
                self.openings.remove(block);
                self.late_stops.remove(block);
                let model = &self.model;
                self.homes.retain(|(key, run), _| {
                    let mut stops = model.stops();
                    key != block || stops.any(|stop| (stop.block, stop.run.id) == (*key, *run))
                });
            }
        }
        for effect in &applied.effects {
            match effect {
                Effect::Start { block, run, .. } if block.host == self.model.host() => {
                    self.ask_to_start(block.block, *run, now);
                }
                // One whose block is gone is said below, and again after
                // every registration.
                Effect::Stop { block, run, .. } if self.is_pending(block.block, *run) => {
                    self.around.news(News::Effect(effect.clone()));
                }
                // It follows the answer, or the start.
                Effect::Stop { block, .. }
                    if self.answering == Some(block.block) || self.is_unasked(block.block) =>
                {
                    self.late_stops.insert(block.block, effect.clone());
                }
                Effect::Stop { .. } => self.send_stop(effect),
                other => self.around.news(News::Effect(other.clone())),
            }
        }
        let deltas = &applied.transition.deltas;
        if deltas
            .iter()
            .any(|delta| matches!(delta, Delta::PutStop(_)))
        {
            let ids: Vec<_> = self.conns.keys().copied().collect();
            for id in ids {
                self.deliver_stops(id);
            }
        }
        for event in &applied.transition.events {
            if let Event::Left(block, _) = event
                && !self.model.stops().any(|stop| stop.block == *block)
            {
                for conn in self.conns.values() {
                    conn.peer.let_go(*block);
                }
            }
        }
        let changed: Vec<_> = deltas
            .iter()
            .filter_map(|delta| match delta {
                Delta::PutBlock(block) if self.unfit.contains(&block.key) => Some(block.key),
                _ => None,
            })
            .collect();
        if !changed.is_empty() {
            self.refresh_facts(&changed, now);
        }
        self.tell_released();
    }
}
