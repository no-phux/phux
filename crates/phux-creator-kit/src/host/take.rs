//! What a creator says, checked before it is believed.

use phux_core::block::{MAX_SAVED_BYTES, Outcome, RunState};
use phux_resource::creator::{
    AnswerVerdict, FromCreator, LineError, Refused, Report, RunAt, ToCore, ToCreator, Withdrawn,
};

use super::live::cost;
use super::{State, Wait, is_open};

impl State {
    /// Take one line from connection `id`.
    pub(super) fn hear(&mut self, id: u32, line: &str) {
        if !self.conns.contains_key(&id) {
            return;
        }
        let read = match ToCore::from_line(line) {
            Ok(read) => read,
            Err(LineError::Unsupported { what, .. }) => {
                self.notes.push(format!("message {what}"));
                return self.say(id, &ToCreator::Unsupported { what });
            }
            Err(error) => {
                self.faults.push(format!("a line: {error}"));
                return;
            }
        };
        self.notes.extend(read.ignored);
        match read.message {
            ToCore::Said(FromCreator::CreatorRegister { declaration, last }) => {
                self.register(id, &declaration, last);
            }
            message if self.is_registered(id) => match message {
                ToCore::Said(said) => self.said(id, said),
                ToCore::Reported(reported) => self.reported(id, reported.at, reported.report),
            },
            _ => self.faults.push("spoke before it registered".to_owned()),
        }
    }

    fn is_registered(&self, id: u32) -> bool {
        let conn = self.conns.get(&id);
        conn.is_some_and(|conn| conn.generation.is_some())
    }

    fn said(&mut self, id: u32, said: FromCreator) {
        match said {
            FromCreator::CreatorRegister { .. } => {}
            FromCreator::RunResumed { at, proc } => self.resume(id, at, proc),
            FromCreator::ListDone { generation } => self.list_done(id, generation),
            FromCreator::BlockAnnounce {
                generation,
                announce,
            } => {
                let current = self.conns.get(&id).and_then(|conn| conn.generation);
                if current == Some(generation) {
                    self.announce(id, *announce);
                } else {
                    self.faults
                        .push("an announcement from an old registration".to_owned());
                }
            }
            FromCreator::BlockStarted { at, proc } => {
                let started = self.about(id, at, "block_started").and_then(|()| {
                    self.records.set_run(at.block, |run| {
                        run.proc = proc.map(Into::into);
                        if run.state == RunState::Starting {
                            run.state = RunState::Running;
                        }
                    })
                });
                self.check(started);
                let start = Wait::Start(at.block, at.run);
                self.reply(start, FromCreator::BlockStarted { at, proc });
            }
            FromCreator::BlockFailed { at, failed } => {
                let outcome = failed.outcome();
                let starting = self.records.run(at.block).map(|run| run.state);
                if starting == Some(RunState::Starting) {
                    let ended = self.about(id, at, "block_failed");
                    let ended = ended.and_then(|()| self.finish(at, outcome));
                    self.check(ended);
                } else {
                    self.faults
                        .push("failed to start what had started".to_owned());
                }
                let start = Wait::Start(at.block, at.run);
                self.reply(start, FromCreator::BlockFailed { at, failed });
            }
            FromCreator::BlockWithdraw { at, why } => {
                let ours = self.about(id, at, "block_withdraw");
                if self.check(ours) {
                    self.withdraw(at, &why);
                }
            }
            FromCreator::BlockRebind {
                at,
                bound_to,
                runs_in,
            } => {
                let bound = self.about(id, at, "block_rebind").and_then(|()| {
                    self.records.change(at.block, |block| {
                        block.bound_to = bound_to;
                        block.runs_in = runs_in;
                    })
                });
                self.check(bound);
            }
            FromCreator::Unsupported { what, request } => {
                self.unknown.push(what);
                if let Some(request) = request {
                    self.waits.remove(&Wait::Request(request));
                }
            }
            FromCreator::AnswerTaken {
                at,
                ref ask,
                operation,
                ref verdict,
            } => {
                if *verdict == AnswerVerdict::Taken
                    && let Some(live) = self.live.get_mut(&at.block)
                {
                    live.settle(ask);
                }
                self.reply(Wait::Answer(operation), said);
            }
            FromCreator::StartReview { request, .. }
            | FromCreator::BlockResult { request, .. }
            | FromCreator::BlockCut { request, .. }
            | FromCreator::BlockSaved { request, .. } => {
                self.reply(Wait::Request(request), said);
            }
        }
    }

    fn reply(&mut self, wait: Wait, said: FromCreator) {
        match self.waits.remove(&wait) {
            // Whoever asked may have given up.
            Some((_, waiting)) => drop(waiting.send(said)),
            None => self
                .faults
                .push(format!("answered {wait:?} twice, or unasked")),
        }
    }

    /// Record a refusal as a fault, and say whether there was none.
    fn check(&mut self, result: Result<(), Refused>) -> bool {
        if let Err(refused) = result {
            if refused.why != CLOSED {
                self.faults.push(refused.why);
            }
            return false;
        }
        true
    }

    /// Whether connection `id` may speak about `at` now.
    fn about(&mut self, id: u32, at: RunAt, what: &str) -> Result<(), Refused> {
        if self.closed.contains(&(at.block, at.run)) {
            self.late += 1;
            return Err(Refused::new(CLOSED));
        }
        if let Some(outcome) = self.ended.get(&(at.block, at.run)) {
            let why = format!("said {what} after the end ({outcome:?})");
            return Err(Refused::new(why));
        }
        let ours = self.check_generation(id, at);
        ours.map_err(|refused| Refused::new(format!("{what} {refused}")))?;
        let run = self.records.run(at.block);
        let current = run.is_some_and(|run| {
            (run.id, run.generation) == (at.run, at.generation) && is_open(run.state)
        });
        if !current {
            let why = format!("said {what} about a run it does not hold");
            self.say(
                id,
                &ToCreator::Refused {
                    what: what.to_owned(),
                    why: why.clone(),
                },
            );
            return Err(Refused::new(why));
        }
        Ok(())
    }

    fn reported(&mut self, id: u32, at: RunAt, report: Report) {
        self.spend(id, &report);
        let what = name(&report);
        let ours = self.about(id, at, what);
        if !self.check(ours) {
            return;
        }
        let result = self.believe(id, at, report);
        if let Err(why) = result {
            self.faults.push(format!("{what}: {why}"));
        }
    }

    /// Output costs credit whether or not it is believed.
    fn spend(&mut self, id: u32, report: &Report) {
        let Report::BlockOutput { item, .. } = report else {
            return;
        };
        let cost = cost(item);
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        let Some(left) = conn.credit.checked_sub(cost) else {
            self.faults
                .push(format!("sent {cost} bytes with {} of credit", conn.credit));
            return;
        };
        conn.credit = left;
        self.give_back(id, cost);
    }

    fn believe(&mut self, id: u32, at: RunAt, report: Report) -> Result<(), String> {
        let now = self.records.now();
        let conn = self.conns.get(&id).ok_or("gone")?;
        let declaration = conn.declaration.as_ref().ok_or("not registered")?;
        let live = self.live.entry(at.block).or_default();
        match report {
            Report::BlockEnded { outcome } => {
                return self.finish(at, outcome).map_err(|refused| refused.why);
            }
            Report::BlockLost => {
                let lost = self
                    .records
                    .set_run(at.block, |run| run.state = RunState::Lost);
                return lost.map_err(|refused| refused.why);
            }
            Report::BlockStatus(status) => {
                status.check().map_err(|refused| refused.why)?;
                live.status = status;
            }
            Report::BlockOutput { output, item } => {
                let block = self.records.model().block(at.block);
                let flavor = block.and_then(|b| declaration.flavor(&b.made_by.flavor));
                let flavor = flavor.ok_or("its flavor is not declared")?;
                live.add(flavor, &output, item, &conn.name, now)?;
            }
            Report::BlockKeep { saved } => {
                if saved.bytes.len() > MAX_SAVED_BYTES {
                    return Err("keeps too much".to_owned());
                }
                self.kept.insert(at.block, saved);
            }
            Report::BlockEvent { name, body } => {
                if declaration.event(name.as_str()).is_none() {
                    return Err(format!("event {name} is not declared"));
                }
                live.events.push((name, body));
            }
            Report::BlockAsk(ask) => live.ask(*ask)?,
            Report::BlockUnask { ask } => live.settle(&ask),
            Report::InputTaken { operation, verdict } => {
                if live.inputs.insert(operation, verdict).is_some() {
                    return Err(format!("judged input {operation} twice"));
                }
            }
        }
        Ok(())
    }

    /// The run is over, and so is the block: this host keeps none that ended.
    fn finish(&mut self, at: RunAt, outcome: Outcome) -> Result<(), Refused> {
        self.records.end(at.block, outcome.clone())?;
        self.ended.insert((at.block, at.run), outcome.clone());
        self.withdraw(at, &Withdrawn::Ended { outcome });
        Ok(())
    }
}

/// Said when a run was closed here and its creator may not know yet.
const CLOSED: &str = "closed here";

const fn name(report: &Report) -> &'static str {
    match report {
        Report::BlockEnded { .. } => "block_ended",
        Report::BlockLost => "block_lost",
        Report::BlockStatus(_) => "block_status",
        Report::BlockOutput { .. } => "block_output",
        Report::BlockKeep { .. } => "block_keep",
        Report::BlockEvent { .. } => "block_event",
        Report::BlockAsk(_) => "block_ask",
        Report::BlockUnask { .. } => "block_unask",
        Report::InputTaken { .. } => "input_taken",
    }
}
