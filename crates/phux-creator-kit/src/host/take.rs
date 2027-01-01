//! What a creator says, checked before it is believed.

use phux_core::ProcIdentity;
use phux_core::block::{
    CreatorGeneration, ExternalId, MAX_SAVED_BYTES, Opaque, Open, Outcome, RunState, Withdrawn,
};
use phux_resource::creator::{
    AnswerVerdict, FromCreator, LineError, MAX_EVENT_BYTES, Refused, RefusedCode, Report, RunAt,
    ToCore, ToCreator,
};

use super::records::base_of;
use super::{State, Wait, is_open};

/// Everything a message named, to say which one was not taken.
#[derive(Default)]
struct About {
    what: &'static str,
    at: Option<RunAt>,
    external: Option<ExternalId>,
    request: Option<u32>,
}

impl State {
    /// Take one line from connection `id`.
    pub(super) fn hear(&mut self, id: u32, line: &str) {
        if !self.conns.contains_key(&id) {
            return;
        }
        let cost = line.len() as u64;
        if self.is_registered(id) && !self.pay(id, cost) {
            return;
        }
        self.read(id, line);
        self.give_back(id, cost);
    }

    /// Every message costs its whole length. One that is not paid for is not
    /// taken, and ends the connection: a creator that does not count would
    /// not stop either.
    fn pay(&mut self, id: u32, cost: u64) -> bool {
        let Some(conn) = self.conns.get_mut(&id) else {
            return false;
        };
        let Some(left) = conn.credit.checked_sub(cost) else {
            let why = format!("sent {cost} bytes with {} of credit", conn.credit);
            self.refuse(id, RefusedCode::Credit, vec![why]);
            return false;
        };
        conn.credit = left;
        true
    }

    fn read(&mut self, id: u32, line: &str) {
        let read = match ToCore::from_line(line) {
            Ok(read) => read,
            Err(LineError::Unsupported { what, .. }) => {
                self.notes.push(format!("message {what}"));
                return self.say(id, &ToCreator::Unsupported { what });
            }
            Err(error) => {
                return self.turn_down(id, About::default(), format!("a line: {error}"));
            }
        };
        self.notes.extend(read.ignored);
        if let ToCore::Said(FromCreator::CreatorRegister { declaration, proof }) = read.message {
            return self.register(id, &declaration, proof.as_ref());
        }
        if !self.is_registered(id) {
            let why = "spoke before it registered".to_owned();
            return self.turn_down(id, About::default(), why);
        }
        let about = about(&read.message);
        let taken = match read.message {
            ToCore::Said(said) => self.said(id, said),
            ToCore::Reported(reported) => self.reported(id, reported.at, reported.report),
        };
        match taken {
            Err(refused) if refused.why != CLOSED => self.turn_down(id, about, refused.why),
            _ => {}
        }
    }

    /// Refuse what a creator said, in a way it can act on.
    fn turn_down(&mut self, id: u32, about: About, why: String) {
        self.faults.push(format!("{}: {why}", about.what));
        let refused = ToCreator::Refused {
            what: about.what.to_owned(),
            why,
            block: about.at.map(|at| at.block),
            run: about.at.map(|at| at.run),
            external: about.external,
            request: about.request,
        };
        self.say(id, &refused);
    }

    fn is_registered(&self, id: u32) -> bool {
        let conn = self.conns.get(&id);
        conn.is_some_and(|conn| conn.generation.is_some())
    }

    fn said(&mut self, id: u32, said: FromCreator) -> Result<(), Refused> {
        match said {
            FromCreator::CreatorRegister { .. } => Ok(()),
            FromCreator::RunResumed { at, proc } => {
                self.is_current(id, at.generation)?;
                self.resume(id, at, proc)
            }
            FromCreator::ListDone { generation } => {
                self.is_current(id, generation)?;
                self.list_done(id, generation);
                Ok(())
            }
            FromCreator::BlockAnnounce {
                generation,
                announce,
            } => {
                self.is_current(id, generation)?;
                self.announce(id, *announce);
                Ok(())
            }
            FromCreator::BlockWithdrawExternal {
                generation,
                external,
                why,
            } => {
                self.is_current(id, generation)?;
                self.withdraw_external(id, &external, &why)
            }
            FromCreator::BlockStarted { at, proc } => self.started(id, at, proc),
            FromCreator::BlockFailed { at, failed } => {
                self.about(id, at)?;
                let run = self.records.run(at.block).map(|run| run.state);
                if run != Some(RunState::Starting) {
                    return Err(Refused::new("it had started"));
                }
                self.finish(at, failed.outcome().into())?;
                let wait = Wait::Start(at.block, at.run);
                self.answered(id, wait, FromCreator::BlockFailed { at, failed })
            }
            FromCreator::BlockWithdraw { at, why } => {
                if self.settle_stop(id, at) {
                    if why == Withdrawn::NotShared {
                        self.forget(at.block);
                    }
                } else {
                    self.about(id, at)?;
                    self.withdraw(at.block, &why);
                }
                Ok(())
            }
            FromCreator::BlockRebind {
                at,
                bound_to,
                runs_in,
            } => {
                self.about(id, at)?;
                self.records.change(at.block, |block| {
                    block.bound_to = bound_to;
                    block.runs_in = runs_in;
                })
            }
            FromCreator::Unsupported { request, .. } => {
                let wait = request.map(Wait::Request);
                if let Some(wait) = wait.filter(|wait| self.asked_of(id, *wait)) {
                    self.waits.remove(&wait);
                }
                Ok(())
            }
            FromCreator::AnswerTaken {
                at,
                ref ask,
                operation,
                ref verdict,
            } => {
                let holds = self.about(id, at);
                let wait = Wait::Answer(operation);
                if !self.asked_of(id, wait) {
                    holds?;
                    return Err(Refused::new("it was not sent that answer"));
                }
                self.is_current(id, at.generation)?;
                if holds.is_ok()
                    && *verdict == AnswerVerdict::Taken
                    && let Some(live) = self.live.get_mut(&at.block)
                {
                    live.settle(ask);
                }
                self.answered(id, wait, said)
            }
            FromCreator::StartReview { request, .. }
            | FromCreator::BlockResult { request, .. }
            | FromCreator::BlockCut { request, .. }
            | FromCreator::BlockSaved { request, .. } => {
                self.answered(id, Wait::Request(request), said)
            }
        }
    }

    /// Said again for a run it already holds, it changes nothing but the
    /// process: the first one may not have arrived.
    fn started(&mut self, id: u32, at: RunAt, proc: Option<ProcIdentity>) -> Result<(), Refused> {
        self.about(id, at)?;
        let state = self.records.run(at.block).map(|run| run.state);
        if state == Some(RunState::Starting) {
            self.take_back(at.block, at.generation)?;
        }
        self.set_proc(id, at, proc)?;
        let wait = Wait::Start(at.block, at.run);
        if self.asked_of(id, wait) {
            self.answered(id, wait, FromCreator::BlockStarted { at, proc })?;
        }
        Ok(())
    }

    fn is_current(&self, id: u32, generation: CreatorGeneration) -> Result<(), Refused> {
        let current = self.conns.get(&id).and_then(|conn| conn.generation);
        if current == Some(generation) {
            return Ok(());
        }
        Err(Refused::new(format!("names registration {generation}")))
    }

    /// Whether `wait` was asked of this connection. A number is easy to
    /// guess, so nobody else can answer it.
    fn asked_of(&self, id: u32, wait: Wait) -> bool {
        self.waits.get(&wait).is_some_and(|(conn, _)| *conn == id)
    }

    fn answered(&mut self, id: u32, wait: Wait, said: FromCreator) -> Result<(), Refused> {
        if !self.asked_of(id, wait) {
            return Err(Refused::new(format!("it was not asked {wait:?}")));
        }
        if let Some((_, waiting)) = self.waits.remove(&wait) {
            // Whoever asked may have given up.
            drop(waiting.send(said));
        }
        Ok(())
    }

    /// Whether connection `id` may speak about `at` now.
    fn about(&self, id: u32, at: RunAt) -> Result<(), Refused> {
        if self.closed.contains(&(at.block, at.run)) {
            return Err(Refused::new(CLOSED));
        }
        if let Some(outcome) = self.ended.get(&(at.block, at.run)) {
            return Err(Refused::new(format!("it had ended ({outcome:?})")));
        }
        self.check_generation(id, at)?;
        let run = self.records.run(at.block);
        let current = run.is_some_and(|run| {
            (run.id, run.generation) == (at.run, at.generation) && is_open(run.state)
        });
        if !current {
            return Err(Refused::new("it does not hold that run"));
        }
        Ok(())
    }

    fn reported(&mut self, id: u32, at: RunAt, report: Report) -> Result<(), Refused> {
        let ends = matches!(report, Report::BlockEnded { .. } | Report::BlockLost);
        if ends && self.settle_stop(id, at) {
            if let Report::BlockEnded { outcome } = report {
                self.ended.insert((at.block, at.run), known(outcome));
            }
            return Ok(());
        }
        // A program can end of what was typed into it, before this is said.
        if let Report::InputTaken { operation, verdict } = &report
            && self.is_current(id, at.generation).is_ok()
            && let Some((of, judged)) = self.inputs.get_mut(operation)
            && *of == id
            && judged.is_none()
        {
            *judged = Some(verdict.clone());
            return Ok(());
        }
        self.about(id, at)?;
        self.believe(id, at, report).map_err(Refused::new)
    }

    fn believe(&mut self, id: u32, at: RunAt, report: Report) -> Result<(), String> {
        let now = self.records.now();
        let conn = self.conns.get(&id).ok_or("gone")?;
        let declaration = conn.declaration.as_ref().ok_or("not registered")?;
        let block = self.records.model().block(at.block).ok_or("no block")?;
        let (base, _) = base_of(block);
        let flavor = declaration.flavor(&base).ok_or("its flavor is gone")?;
        let live = self.live.entry(at.block).or_default();
        match report {
            Report::BlockEnded { outcome } => {
                return self.finish(at, outcome).map_err(|refused| refused.why);
            }
            Report::BlockLost => {
                let lost = self
                    .records
                    .set_run(at.block, |run| run.state = RunState::Lost);
                self.release(at.block);
                return lost.map_err(|refused| refused.why);
            }
            Report::BlockStatus(status) => {
                status.check().map_err(|refused| refused.why)?;
                live.status = status;
            }
            Report::BlockOutput { output, item } => {
                live.add(flavor, &output, item, &conn.name, now)?;
            }
            Report::BlockKeep { saved } => {
                self.keep(at.block, saved)?;
            }
            Report::BlockEvent { name, body } => {
                if flavor.event(name.as_str()).is_none() {
                    return Err(format!("event {name} is not declared"));
                }
                if body.bytes.len() > MAX_EVENT_BYTES {
                    return Err(format!("event {name} is too large"));
                }
                live.events.push((name, body.bytes.len()));
            }
            Report::BlockAsk(ask) => {
                if !flavor.may_ask() {
                    let why = "its flavor neither converses, nor can be typed into, nor needs a \
                               block to be bound to";
                    return Err(why.to_owned());
                }
                live.ask(*ask)?;
            }
            Report::BlockUnask { ask } => live.settle(&ask),
            Report::InputTaken { .. } => {
                return Err("nobody asks about that input".to_owned());
            }
        }
        Ok(())
    }

    fn keep(&mut self, block: phux_core::block::BlockKey, saved: Opaque) -> Result<(), String> {
        if saved.bytes.len() > MAX_SAVED_BYTES {
            return Err("keeps too much".to_owned());
        }
        self.kept.insert(block, saved);
        Ok(())
    }

    /// The run is over, and so is the block: this host keeps none that ended.
    fn finish(&mut self, at: RunAt, outcome: Open<Outcome>) -> Result<(), Refused> {
        let known = known(outcome.clone());
        self.records.end(at.block, known.clone())?;
        self.ended.insert((at.block, at.run), known);
        self.withdraw(at.block, &Withdrawn::Ended { outcome });
        Ok(())
    }
}

/// An outcome of a kind this build does not know is an end all the same.
pub(super) fn known(outcome: Open<Outcome>) -> Outcome {
    match outcome {
        Open::Known(outcome) => outcome,
        Open::Unknown(_) => Outcome::Unobserved,
    }
}

/// Said of a run whose block is gone. What crossed that on its way is
/// dropped, and is nobody's fault.
const CLOSED: &str = "its block is gone";

fn about(message: &ToCore) -> About {
    let said = match message {
        ToCore::Reported(reported) => {
            return About {
                what: name(&reported.report),
                at: Some(reported.at),
                ..About::default()
            };
        }
        ToCore::Said(said) => said,
    };
    let run = |what, at: &RunAt| About {
        what,
        at: Some(*at),
        ..About::default()
    };
    let request = |what, request: &u32| About {
        what,
        request: Some(*request),
        ..About::default()
    };
    let external = |what, external: &ExternalId| About {
        what,
        external: Some(external.clone()),
        ..About::default()
    };
    match said {
        FromCreator::CreatorRegister { .. } => About::default(),
        FromCreator::ListDone { .. } => About {
            what: "list_done",
            ..About::default()
        },
        FromCreator::Unsupported { .. } => About {
            what: "unsupported",
            ..About::default()
        },
        FromCreator::RunResumed { at, .. } => run("run_resumed", at),
        FromCreator::BlockStarted { at, .. } => run("block_started", at),
        FromCreator::BlockFailed { at, .. } => run("block_failed", at),
        FromCreator::BlockWithdraw { at, .. } => run("block_withdraw", at),
        FromCreator::BlockRebind { at, .. } => run("block_rebind", at),
        FromCreator::AnswerTaken { at, .. } => run("answer_taken", at),
        FromCreator::BlockAnnounce { announce, .. } => {
            external("block_announce", &announce.external)
        }
        FromCreator::BlockWithdrawExternal { external: id, .. } => {
            external("block_withdraw_external", id)
        }
        FromCreator::StartReview { request: n, .. } => request("start_review", n),
        FromCreator::BlockResult { request: n, .. } => request("block_result", n),
        FromCreator::BlockCut { request: n, .. } => request("block_cut", n),
        FromCreator::BlockSaved { request: n, .. } => request("block_saved", n),
    }
}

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
