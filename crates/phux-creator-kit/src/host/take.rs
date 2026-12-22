//! What a creator says, checked before it is believed.

use phux_core::block::{MAX_SAVED_BYTES, Opaque, Open, Outcome, RunState};
use phux_resource::creator::{
    AnswerVerdict, Answered, FromCreator, Item, LineError, MAX_EVENT_BYTES, Refused, Report, RunAt,
    ToCore, ToCreator, Withdrawn,
};

use super::records::base_of;
use super::{StartTrouble, State, Wait, is_open};

impl State {
    /// Take one line from connection `id`.
    pub(super) fn hear(&mut self, id: u32, line: &str) {
        if !self.conns.contains_key(&id) {
            return;
        }
        if self.is_deaf(id) {
            self.start_trouble = None;
            return self.gone(id);
        }
        let cost = line.len() as u64;
        if self.is_registered(id) && !self.pay(id, cost) {
            return;
        }
        self.read(id, line);
        self.give_back(id, cost);
    }

    /// Whether the connection broke after a start, so that nothing arrives.
    fn is_deaf(&self, id: u32) -> bool {
        self.start_trouble == Some(StartTrouble::Unanswered)
            && self
                .waits
                .iter()
                .any(|(wait, (conn, _))| matches!(wait, Wait::Start(..)) && *conn == id)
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
            self.refuse(id, vec![why]);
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
                self.faults.push(format!("a line: {error}"));
                return;
            }
        };
        self.notes.extend(read.ignored);
        if self.gives_access_away(line, &read.message) {
            self.faults.push("it gave away a run's access".to_owned());
        }
        match read.message {
            ToCore::Said(FromCreator::CreatorRegister { declaration, proof }) => {
                self.register(id, &declaration, proof.as_ref());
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

    /// Whether anything a creator says holds what a run was given to come in
    /// by. It belongs in that run's program and nowhere else.
    fn gives_access_away(&self, line: &str, message: &ToCore) -> bool {
        let bodies: [Option<&[u8]>; 2] = match message {
            ToCore::Said(FromCreator::BlockSaved {
                answer: Answered::Ok(Some(saved)),
                ..
            }) => [Some(&saved.0.bytes), None],
            ToCore::Said(FromCreator::BlockResult {
                answer: Answered::Ok(result),
                ..
            }) => [Some(&result.0.bytes), None],
            ToCore::Reported(reported) => match &reported.report {
                Report::BlockKeep { saved } => [Some(&saved.bytes), None],
                Report::BlockOutput { item, .. } => [Some(body_of(item)), None],
                _ => [None, None],
            },
            ToCore::Said(_) => [None, None],
        };
        let mut texts = bodies.into_iter().flatten().chain([line.as_bytes()]);
        texts.any(|text| {
            let given = self
                .starts
                .values()
                .filter_map(|start| start.access.as_ref());
            let mut secrets = given.flat_map(|access| {
                let token = access.token.as_ref();
                let token = token.and_then(|token| serde_json::to_string(token).ok());
                let token = token.map(|token| token.trim_matches('"').to_owned());
                [access.socket.to_str().map(str::to_owned), token]
            });
            secrets.any(|secret| secret.is_some_and(|secret| holds(text, secret.as_bytes())))
        })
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
                if self.is_current(id, generation, "an announcement") {
                    self.announce(id, *announce);
                }
            }
            FromCreator::BlockWithdrawExternal {
                generation,
                external,
                why,
            } => {
                if self.is_current(id, generation, "a withdrawal") {
                    self.withdraw_external(id, &external, &why);
                }
            }
            FromCreator::BlockStarted { at, proc } => self.started(id, at, proc),
            FromCreator::BlockFailed { at, failed } => {
                let starting = self.records.run(at.block).map(|run| run.state);
                let ours = self.about(id, at, "block_failed");
                if !self.check(ours) {
                    return;
                }
                if starting != Some(RunState::Starting) {
                    self.faults
                        .push("failed to start what had started".to_owned());
                    return;
                }
                let ended = self.finish(at, failed.outcome().into());
                self.check(ended);
                let start = Wait::Start(at.block, at.run);
                self.answered(id, start, FromCreator::BlockFailed { at, failed });
            }
            FromCreator::BlockWithdraw { at, why } => {
                if self.settle_stop(id, at, "block_withdraw") {
                    return;
                }
                let ours = self.about(id, at, "block_withdraw");
                if self.check(ours) {
                    self.withdraw(at.block, &why);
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
                let wait = request.map(Wait::Request);
                if let Some(wait) = wait.filter(|wait| self.asked_of(id, *wait)) {
                    self.waits.remove(&wait);
                }
            }
            FromCreator::AnswerTaken {
                at,
                ref ask,
                operation,
                ref verdict,
            } => {
                let ours = self.about(id, at, "answer_taken");
                if !self.check(ours) || !self.asked_of(id, Wait::Answer(operation)) {
                    self.faults
                        .push("judged an answer it was not sent".to_owned());
                    return;
                }
                if *verdict == AnswerVerdict::Taken
                    && let Some(live) = self.live.get_mut(&at.block)
                {
                    live.settle(ask);
                }
                self.answered(id, Wait::Answer(operation), said);
            }
            FromCreator::StartReview { request, .. }
            | FromCreator::BlockResult { request, .. }
            | FromCreator::BlockCut { request, .. }
            | FromCreator::BlockSaved { request, .. } => {
                self.answered(id, Wait::Request(request), said);
            }
        }
    }

    /// Said again for a run it already holds, it changes nothing but the
    /// process: the first one may not have arrived.
    fn started(&mut self, id: u32, at: RunAt, proc: Option<phux_core::ProcIdentity>) {
        let started = self.about(id, at, "block_started").and_then(|()| {
            let state = self.records.run(at.block).map(|run| run.state);
            if state == Some(RunState::Starting) {
                self.take_back(at.block, at.generation)?;
            }
            self.set_proc(id, at, proc)
        });
        if !self.check(started) {
            return;
        }
        let start = Wait::Start(at.block, at.run);
        if self.asked_of(id, start) {
            self.answered(id, start, FromCreator::BlockStarted { at, proc });
        }
    }

    fn is_current(
        &mut self,
        id: u32,
        generation: phux_core::block::CreatorGeneration,
        what: &str,
    ) -> bool {
        let current = self.conns.get(&id).and_then(|conn| conn.generation);
        if current != Some(generation) {
            self.faults.push(format!("{what} from an old registration"));
        }
        current == Some(generation)
    }

    /// Whether `wait` was asked of this connection. A number is easy to
    /// guess, so nobody else can answer it.
    fn asked_of(&self, id: u32, wait: Wait) -> bool {
        self.waits.get(&wait).is_some_and(|(conn, _)| *conn == id)
    }

    fn answered(&mut self, id: u32, wait: Wait, said: FromCreator) {
        if !self.asked_of(id, wait) {
            self.faults
                .push(format!("answered {wait:?}, which it was not asked"));
            return;
        }
        if let Some((_, waiting)) = self.waits.remove(&wait) {
            // Whoever asked may have given up.
            drop(waiting.send(said));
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
        let what = name(&report);
        let ends = matches!(report, Report::BlockEnded { .. } | Report::BlockLost);
        if ends && self.settle_stop(id, at, what) {
            if let Report::BlockEnded { outcome } = report {
                self.ended.insert((at.block, at.run), known(outcome));
            }
            return;
        }
        let ours = self.about(id, at, what);
        if !self.check(ours) {
            return;
        }
        let result = self.believe(id, at, report);
        if let Err(why) = result {
            self.faults.push(format!("{what}: {why}"));
        }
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

fn body_of(item: &Item) -> &[u8] {
    match item {
        Item::Chunk { body, .. } => body,
        Item::Cut { cut, .. } => &cut.body,
        Item::Record(record) => &record.body,
        Item::Snapshot(value) => &value.body,
    }
}

fn holds(text: &[u8], secret: &[u8]) -> bool {
    text.windows(secret.len()).any(|window| window == secret)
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
