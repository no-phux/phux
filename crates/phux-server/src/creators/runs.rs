//! Starting runs, taking them back, stopping them, and who has them.

use phux_core::block::{
    BlockKey, Caller, CreatorGeneration, Op, Outcome, Refusal, RunId, RunState,
};
use phux_core::{ProcIdentity, Stamp};
use phux_resource::creator::{
    Contributed, Gone, GoneWhy, RunAnswer, RunAt, Start, StartFailed, StartHints, ToCreator,
    status_line,
};

use super::ask::Wait;
use super::registry::{ConnId, Failed, Registration, Registry, base_of, creator, how, is_open};
use super::{Around, Beside, Keep, Opening, ProofHash};

/// Runs of one connection that are remembered as closed here.
const CLOSED: usize = 4096;

impl<K: Keep, A: Around> Registry<K, A> {
    /// Ask a creator to start a run that is committed.
    pub(super) fn send_start(&mut self, key: BlockKey, run: RunId, now: Stamp) {
        let Some((id, at)) = self.owner(key) else {
            return;
        };
        let opening = self.openings.remove(&key);
        match self.start_of(id, at, opening.unwrap_or_default()) {
            Ok(start) => {
                let generation = at.generation;
                let start = Box::new(start);
                self.say(id, ToCreator::BlockStart { generation, start });
            }
            Err(why) => {
                // Without what was asked for, nothing can start.
                let failed = StartFailed {
                    stage: "options".to_owned(),
                    errno: None,
                    why,
                };
                let outcome = failed.outcome();
                let op = Op::RunEnded {
                    block: key,
                    run,
                    outcome,
                    why: status_line(&failed.why),
                };
                drop(self.change(&Caller::server(), op, &[], Beside::default(), now));
                self.waits.started(id, at, Err(failed));
            }
        }
    }

    fn start_of(&mut self, id: ConnId, at: RunAt, opening: Opening) -> Result<Start, String> {
        let gone = "how to start it is not on record";
        let payload = self.keep.payload(at.block);
        let payload = payload.map_err(|error| error.to_string())?.ok_or(gone)?;
        // What a run before left was looked at when it was asked for.
        let payload = self.around.starts_with(at.block, false, payload);
        let access = self.around.access(at.block, at.run);
        let block = self.model.block(at.block).ok_or(gone)?;
        let made_by = &block.made_by;
        let declared = self.registration(id).map(|of| &of.declaration);
        let flavor = declared.and_then(|declared| declared.flavor(base_of(block)));
        let uses_keys = flavor.is_some_and(|flavor| flavor.uses_ssh_keys);
        Ok(Start {
            block: self.here(at.block),
            alias: Some(block.alias),
            run: at.run,
            flavor: base_of(block).clone(),
            contributed: made_by.from.clone().map(|from| Contributed {
                flavor: made_by.flavor.clone(),
                from,
            }),
            options: payload.options,
            saved: payload.saved,
            size: opening.size,
            hints: StartHints {
                as_made: self.around.begins_as_made(at.block),
                ..opening.hints
            },
            access,
            ssh_keys: self.ssh_agent.clone().filter(|_| uses_keys),
        })
    }

    /// A creator still has a run. Whatever it comes to, it is told: one that
    /// heard nothing would go on with something nobody can see.
    pub(super) fn resume(
        &mut self,
        id: ConnId,
        at: RunAt,
        proc: Option<ProcIdentity>,
        now: Stamp,
    ) -> Result<(), Failed> {
        let resumed = self.answering(Some(at.block), |this| this.resumed(id, at, proc, now));
        if let Err(Failed::Store(_)) = &resumed {
            return resumed.map(|_| ());
        }
        let answer = resumed.as_ref().map_or(RunAnswer::Over, Clone::clone);
        let is_kept = matches!(answer, RunAnswer::Kept { .. });
        self.say(id, ToCreator::RunAnswered { at, answer });
        if is_kept {
            self.around.news(super::News::Resumed(at));
        }
        self.answered(at.block);
        self.deliver_stops(id);
        resumed.map(|_| ())
    }

    fn resumed(
        &mut self,
        id: ConnId,
        at: RunAt,
        proc: Option<ProcIdentity>,
        now: Stamp,
    ) -> Result<RunAnswer, Failed> {
        if self.is_pending(at.block, at.run) {
            return Ok(RunAnswer::ClosedHere);
        }
        let Some(block) = self.model.block(at.block) else {
            return Ok(RunAnswer::Over);
        };
        self.is_own(id, at.block)?;
        let Some(run) = block.run.as_ref().filter(|run| run.id == at.run) else {
            return Ok(RunAnswer::Over);
        };
        if !run.state.may_be_running() {
            let conn = self.conns.get_mut(&id);
            if let Some(own) = conn.and_then(|conn| conn.registered.as_mut()) {
                own.shows.insert(at.block, at.run);
            }
            return Ok(RunAnswer::Over);
        }
        let is_known = run.generation == at.generation
            && is_open(run.state)
            && run.state != RunState::Starting;
        if let Some(generation) = self.kept_from(id, at.block, now)? {
            return Ok(RunAnswer::HeldElsewhere { generation });
        }
        let proc = self.believed(id, proc);
        if !is_known || self.is_new_proc(at.block, proc) {
            let op = Op::RunResumed {
                block: at.block,
                run: at.run,
                generation: at.generation,
                proc,
            };
            self.report(id, op, Beside::default(), now)?;
        }
        Ok(RunAnswer::Kept {
            logs: self.around.logs(at.block, at.run),
        })
    }

    /// Apply what a creator says as its own registration.
    pub(super) fn report(
        &mut self,
        id: ConnId,
        op: Op,
        beside: Beside,
        now: Stamp,
    ) -> Result<(), Failed> {
        let speaker = self.conns.get(&id).and_then(|conn| {
            let at = conn.registered.as_ref()?;
            Some(creator(&conn.name, at.generation))
        });
        let speaker = speaker.ok_or_else(|| Failed::Not("it is not registered".to_owned()))?;
        self.change(&speaker, op, &[], beside, now).map(|_| ())
    }

    /// The process a creator names, if it can be believed. From a program of
    /// its own that is a claim, and a stale number could name anyone's shell,
    /// so it counts only once this server has seen the process itself.
    pub(super) fn believed(&self, id: ConnId, proc: Option<ProcIdentity>) -> Option<ProcIdentity> {
        let conn = self.conns.get(&id)?;
        proc.filter(|proc| conn.credit.is_none() || self.around.has_seen(proc))
    }

    pub(super) fn is_new_proc(&self, block: BlockKey, proc: Option<ProcIdentity>) -> bool {
        let run = self.model.block(block).and_then(|block| block.run.as_ref());
        let known = run.and_then(|run| run.proc.as_ref()).map(|proc| proc.known);
        proc.is_some() && proc != known
    }

    pub(super) fn is_own(&self, id: ConnId, block: BlockKey) -> Result<(), Failed> {
        let name = self.conns.get(&id).map(|conn| &conn.name);
        let block = self.model.block(block);
        let block = block.ok_or_else(|| Failed::Not("no such block".to_owned()))?;
        if name == Some(&block.made_by.creator) {
            return Ok(());
        }
        Err(Failed::Not("it is not its own".to_owned()))
    }

    /// The registration that keeps a run from connection `id`, if one does.
    ///
    /// Another live one does, unless the run began in this one's own line.
    /// Then that other took it while its owner was away. It loses it now, and
    /// is told. So does the line a run began in while it is still saying what
    /// it has: it may be about to name this one.
    pub(super) fn kept_from(
        &mut self,
        id: ConnId,
        key: BlockKey,
        now: Stamp,
    ) -> Result<Option<CreatorGeneration>, Failed> {
        let Some(at) = self.registration(id) else {
            return Ok(None);
        };
        let (line, generation) = (at.line, at.generation);
        let Some((holder, held)) = self.owner(key).filter(|(holder, _)| *holder != id) else {
            let run = self.model.block(key).and_then(|block| block.run.as_ref());
            let lines = run.and_then(|run| self.homes.get(&(key, run.id)));
            // Nobody comes before the line it began in, and only that one
            // before the line that had it last.
            let coming = self.is_coming(key).filter(|(_, other)| {
                let comes_first = lines.is_some_and(|lines| {
                    lines.began != line && (lines.began == other.line || lines.last != line)
                });
                other.line != line && comes_first
            });
            let coming = coming.map(|(_, other)| other.generation);
            if coming.is_some() {
                self.wait_for(id, key);
            }
            return Ok(coming);
        };
        let began = self.homes.get(&(key, held.run)).map(|lines| lines.began);
        if began != Some(line) {
            self.wait_for(id, key);
            return Ok(Some(held.generation));
        }
        let (block, run) = (held.block, held.run);
        let block_state = self.model.block(block).and_then(|block| block.run.as_ref());
        let is_starting = block_state.is_some_and(|run| run.state == RunState::Starting);
        // The holder was asked to start it and has not said that it did. Its
        // owner says that it has it.
        let op = if is_starting {
            Op::RunStarted {
                block,
                run,
                generation: held.generation,
                proc: None,
            }
        } else {
            Op::HandOver {
                block,
                run,
                generation,
            }
        };
        let changed = self.change(&Caller::server(), op, &[], Beside::default(), now);
        match changed {
            Ok(_) if is_starting => return self.kept_from(id, key, now),
            Ok(_) => {}
            // It registered after this one, and core moves no run back to an
            // older registration.
            Err(Failed::Refused(Refusal::NotTheOwner)) => {
                self.wait_for(id, key);
                return Ok(Some(held.generation));
            }
            Err(failed) => return Err(failed),
        }
        self.wait_for(holder, key);
        let answer = RunAnswer::HeldElsewhere { generation };
        self.say(holder, ToCreator::RunAnswered { at: held, answer });
        Ok(None)
    }

    /// A registration with a claim on a run that is still saying what it has,
    /// the one of the line it began in before the one that had it last.
    fn is_coming(&self, key: BlockKey) -> Option<(ConnId, &Registration)> {
        let run = self.model.block(key)?.run.as_ref()?.id;
        let lines = self.homes.get(&(key, run))?;
        let up = self.conns.iter().filter_map(|(id, conn)| {
            let at = conn.registered.as_ref()?;
            Some((*id, at))
        });
        let up = up.filter(|(_, at)| !at.listed && lines.has(&at.line));
        up.max_by_key(|(_, at)| at.line == lines.began)
    }

    /// Remember that `id` was refused a run, to tell it when that changes.
    fn wait_for(&mut self, id: ConnId, key: BlockKey) {
        let Some(block) = self.model.block(key) else {
            return;
        };
        let run = block.run.as_ref().map_or(RunId::ZERO, |run| run.id);
        let about = (run, block.external.clone());
        if let Some(at) = self.registration_mut(id) {
            at.waiting.insert(key, about);
        }
    }

    /// Tell everyone who was refused a run that nobody has any more. While
    /// the line it began in is still saying what it has, it is not free.
    pub(super) fn tell_released(&mut self) {
        let mut free = Vec::new();
        for (id, conn) in &self.conns {
            let Some(at) = &conn.registered else {
                continue;
            };
            for (block, (run, external)) in &at.waiting {
                if self.owner(*block).is_none() && self.is_coming(*block).is_none() {
                    free.push((*id, *block, *run, external.clone()));
                }
            }
        }
        for (id, block, refused, external) in free {
            if !self.has_room(id) {
                self.send_later(id);
                continue;
            }
            if let Some(at) = self.registration_mut(id) {
                at.waiting.remove(&block);
            }
            let run = self.model.block(block).and_then(|block| block.run.as_ref());
            let run = run.map_or(refused, |run| run.id);
            self.say(
                id,
                ToCreator::BlockReleased {
                    block,
                    run,
                    external,
                },
            );
        }
    }

    /// Tell a registration what it must end. Each stop goes to whoever holds
    /// the run, and to nobody else: only that one can end it. While it is
    /// away, the stop goes to a line with a claim on the run, and to any other
    /// registration while those are away too.
    pub(super) fn deliver_stops(&mut self, id: ConnId) {
        let Some(conn) = self.conns.get(&id) else {
            return;
        };
        let Some(at) = &conn.registered else {
            return;
        };
        let is_up = |line: ProofHash| {
            let mut all = self
                .conns
                .values()
                .filter_map(|conn| conn.registered.as_ref());
            all.any(|at| at.line == line)
        };
        let mut due = Vec::new();
        for stop in self.model.stops().filter(|stop| stop.creator == conn.name) {
            let key = (stop.block, stop.run.id);
            let lines = self.homes.get(&key);
            let is_claimed = lines.is_none_or(|lines| {
                lines.has(&at.line) || !(is_up(lines.began) || is_up(lines.last))
            });
            let holder = self.conn_of(&stop.creator, stop.run.generation);
            let is_theirs = holder.map_or(is_claimed, |holder| holder == id);
            if is_theirs && !self.told.contains_key(&key) {
                let why = stop
                    .bound_to
                    .map_or(GoneWhy::Closed, |block| GoneWhy::With { block });
                let how = how(stop.force);
                due.push((key, Gone { why, how }));
            }
        }
        let generation = at.generation;
        for ((block, run), gone) in due {
            if !self.has_room(id) {
                self.send_later(id);
                return;
            }
            self.told.insert((block, run), id);
            if let Some(at) = self.registration_mut(id) {
                at.closed.insert((block, run));
                if at.closed.len() > CLOSED {
                    at.closed.pop_first();
                }
            }
            let at = RunAt {
                block,
                run,
                generation,
            };
            self.say(id, ToCreator::BlockClosed { at, gone });
        }
    }

    /// Whether what a creator says is about a stop it was told of.
    pub(super) fn is_told(&self, id: ConnId, at: RunAt) -> bool {
        let is_current = self.registration(id).map(|own| own.generation) == Some(at.generation);
        is_current && self.told.get(&(at.block, at.run)) == Some(&id)
    }

    /// The creator said what became of a run whose block is gone. Core let it
    /// speak for that run by telling it, so the server says it.
    pub(super) fn settle_stop(
        &mut self,
        at: RunAt,
        outcome: Option<Outcome>,
        now: Stamp,
    ) -> Result<(), Failed> {
        let RunAt { block, run, .. } = at;
        let op = outcome.map_or(Op::RunLost { block, run }, |outcome| Op::RunEnded {
            block,
            run,
            outcome,
            why: None,
        });
        self.change(&Caller::server(), op, &[], Beside::default(), now)?;
        if let Some(stop) = self
            .model
            .stops()
            .find(|stop| (stop.block, stop.run.id) == (block, run))
        {
            // Its creator knows nothing of it, and its process is known: the
            // server looks for that itself. The creator is told again only
            // when it registers again.
            let effect = stop.effect(self.model.host());
            self.around.news(super::News::Effect(effect));
        }
        Ok(())
    }

    /// Wait for a run to have started, or not.
    pub fn when_started(
        &mut self,
        block: BlockKey,
        run: RunId,
    ) -> tokio::sync::oneshot::Receiver<Result<(), StartFailed>> {
        let (send, recv) = tokio::sync::oneshot::channel();
        let state = self.model.block(block).and_then(|block| {
            let now = block.run.as_ref()?;
            (now.id == run).then_some(now.state)
        });
        if state == Some(RunState::Running) {
            drop(send.send(Ok(())));
        } else if let Some((id, _)) = self.owner(block) {
            self.waits.add(id, Wait::Start(block, run, send));
        }
        recv
    }
}
