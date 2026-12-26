//! What a creator says, checked before it is believed.

use phux_core::block::{
    CreatorGeneration, ExternalId, MAX_SAVED_BYTES, Op, Opaque, Open, Outcome, RunState,
};
use phux_core::{ProcIdentity, Stamp};
use phux_resource::creator::{
    AnswerVerdict, FromCreator, MAX_EVENT_BYTES, Report, RunAt, StartFailed, ToCore, ToCreator,
};
use sha2::{Digest as _, Sha256};

use super::registry::{ConnId, Failed, Registry, base_of, is_open};
use super::{Around, Beside, Keep, News};

/// Everything a message named, to say which one was not taken.
#[derive(Default)]
struct About {
    what: &'static str,
    at: Option<RunAt>,
    external: Option<ExternalId>,
    request: Option<u32>,
}

/// How long to wait before a store that failed is tried again.
const STORE_AGAIN_MS: u64 = 1_000;

/// Said of a run whose block is gone. What crossed that on its way is
/// dropped, and is nobody's fault.
const CROSSED: &str = "its block is gone";

impl<K: Keep, A: Around> Registry<K, A> {
    /// Take a message that cost `cost` bytes of credit.
    pub fn hear(&mut self, id: ConnId, message: ToCore, cost: u64, now: Stamp) {
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.inbox.push_back((message, cost));
            self.pump(id, now);
        }
    }

    /// Go on with what waits. Call it when [`Self::wakes_at`] says so.
    pub fn retry(&mut self, now: Stamp) {
        let ids: Vec<_> = self.conns.keys().copied().collect();
        for id in ids {
            self.pump(id, now);
            self.read_on(id, now);
        }
        self.paces.retain(|_, pace| !pace.is_quiet(now));
        let unfit: Vec<_> = std::mem::take(&mut self.unfit).into_iter().collect();
        if !unfit.is_empty() {
            self.refresh_facts(&unfit, now);
        }
    }

    /// When to call [`Self::retry`], if anything a creator said waits, or
    /// anything it is to be told.
    #[must_use]
    pub fn wakes_at(&self, now: Stamp) -> Option<Stamp> {
        let store_again = Stamp(now.as_millis() + STORE_AGAIN_MS);
        let wakes = self.conns.values().filter_map(|conn| {
            let is_said = conn.said.as_ref().is_some_and(|said| !said.is_empty());
            if !conn.inbox.is_empty() || is_said {
                let rests = self.paces.get(&conn.name);
                let rests = rests.and_then(|pace| pace.rests_until(now));
                return Some(rests.unwrap_or(store_again));
            }
            // The server says when it was read ([`Self::read_on`]). This is
            // for when it could not.
            (!conn.unsent.is_empty()).then_some(store_again)
        });
        wakes.min_by_key(|at| at.as_millis())
    }

    /// Whether to read on from a connection. While what it said waits, more
    /// would only pile up.
    #[must_use]
    pub fn takes_more(&self, id: ConnId) -> bool {
        self.conns
            .get(&id)
            .is_some_and(|conn| conn.inbox.is_empty())
    }

    /// Whether anything a creator said waits to be stored.
    #[must_use]
    pub fn is_stalled(&self) -> bool {
        self.conns.values().any(|conn| !conn.inbox.is_empty())
    }

    /// Take what a creator built into the server said ([`Said::more`]).
    ///
    /// [`Said::more`]: super::Said::more
    pub fn listen(&mut self, id: ConnId, now: Stamp) {
        self.pump(id, now);
    }

    /// Take what a creator said, in order, until the store fails or it has
    /// written as often as it may. The message the store failed on stays the
    /// first.
    ///
    /// One built into the server goes on with what needs no storing: a disk
    /// that fails for a moment must not stop every terminal.
    pub(super) fn pump(&mut self, id: ConnId, now: Stamp) {
        let mut works = true;
        while let Some((message, cost)) = self.next_of(id, works, now) {
            let before = self.writes;
            let taken = self.take(id, &message, now);
            self.count_writes(id, self.writes - before, now);
            match taken {
                Err(Failed::Store(_)) => {
                    if let Some(conn) = self.conns.get_mut(&id) {
                        conn.inbox.push_front((message, cost));
                    }
                    works = false;
                    continue;
                }
                Err(Failed::Not(why)) if why == CROSSED => {}
                Err(failed) => self.refuse(id, about(&message), failed.to_string()),
                Ok(()) => {}
            }
            self.give_back(id, cost);
        }
    }

    /// The next message to take. `works` is false once the store failed.
    fn next_of(&mut self, id: ConnId, works: bool, now: Stamp) -> Option<(ToCore, u64)> {
        let conn = self.conns.get_mut(&id)?;
        let pace = self.paces.get(&conn.name);
        let may_store = works && pace.is_none_or(|pace| pace.rests_until(now).is_none());
        if may_store && let Some(next) = conn.inbox.pop_front() {
            return Some(next);
        }
        let held = conn.inbox.front().map(|(message, _)| message);
        let next = conn.said.as_ref()?.take(may_store, held)?;
        Some((next, 0))
    }

    fn count_writes(&mut self, id: ConnId, writes: u64, now: Stamp) {
        let Some(conn) = self.conns.get(&id).filter(|_| writes > 0) else {
            return;
        };
        let pace = self.paces.entry(conn.name.clone()).or_default();
        pace.wrote(writes, now);
        if pace.is_news(now) {
            let creator = &conn.name;
            tracing::warn!(%creator, "it changes things too often and has to wait");
        }
    }

    /// Refuse what a creator said, in a way it can act on.
    fn refuse(&mut self, id: ConnId, about: About, why: String) {
        let refused = ToCreator::Refused {
            what: about.what.to_owned(),
            why,
            block: about.at.map(|at| at.block),
            run: about.at.map(|at| at.run),
            external: about.external,
            request: about.request,
        };
        self.say(id, refused);
    }

    fn take(&mut self, id: ConnId, message: &ToCore, now: Stamp) -> Result<(), Failed> {
        if let ToCore::Said(FromCreator::CreatorRegister { declaration, proof }) = message {
            return self.register(id, declaration, proof.as_ref(), now);
        }
        if self.registration(id).is_none() {
            return Err(Failed::Not("it spoke before it registered".to_owned()));
        }
        match message {
            ToCore::Said(said) => self.said(id, said, now),
            ToCore::Reported(reported) => self.reported(id, reported.at, &reported.report, now),
        }
    }

    fn said(&mut self, id: ConnId, said: &FromCreator, now: Stamp) -> Result<(), Failed> {
        match said {
            FromCreator::CreatorRegister { .. } => Ok(()),
            FromCreator::RunResumed { at, proc } => {
                self.is_current(id, at.generation)?;
                self.resume(id, *at, *proc, now)
            }
            FromCreator::ListDone { generation } => {
                self.is_current(id, *generation)?;
                self.list_done(id, now)
            }
            FromCreator::BlockAnnounce {
                generation,
                announce,
            } => {
                self.is_current(id, *generation)?;
                self.announce(id, announce, now)
            }
            FromCreator::BlockWithdrawExternal {
                generation,
                external,
                why,
            } => {
                self.is_current(id, *generation)?;
                self.withdraw_external(id, external, why, now)
            }
            FromCreator::BlockStarted { at, proc } => self.started(id, *at, *proc, now),
            FromCreator::BlockFailed { at, failed } => self.failed(id, *at, failed, now),
            FromCreator::BlockWithdraw { at, why } => self.withdraw(id, *at, why, now),
            FromCreator::BlockRebind {
                at,
                bound_to,
                runs_in,
            } => {
                self.about(id, *at)?;
                let op = Op::Rebind {
                    block: at.block,
                    bound_to: *bound_to,
                    runs_in: *runs_in,
                };
                self.report(id, op, Beside::default(), now)
            }
            FromCreator::Unsupported { request, .. } => {
                if let Some(request) = request {
                    self.waits.unsupported(id, *request);
                }
                Ok(())
            }
            FromCreator::AnswerTaken {
                at,
                ask,
                operation,
                verdict,
            } => {
                self.about(id, *at)?;
                if !self.waits.is_asked(id, *operation) {
                    return Err(Failed::Not("it was not sent that answer".to_owned()));
                }
                if *verdict == AnswerVerdict::Taken
                    && let Some(live) = self.live.get_mut(&at.block)
                    && live.settle(ask)
                {
                    self.around.news(News::Live(at.block));
                }
                self.waits.answered(id, *operation, verdict.clone());
                Ok(())
            }
            FromCreator::StartReview { .. }
            | FromCreator::BlockResult { .. }
            | FromCreator::BlockCut { .. }
            | FromCreator::BlockSaved { .. } => {
                if self.waits.hand_over(id, said.clone()) {
                    return Ok(());
                }
                Err(Failed::Not("it was not asked that".to_owned()))
            }
        }
    }

    /// Said again for a run it already holds, it changes nothing but the
    /// process: the first one may not have arrived.
    fn started(
        &mut self,
        id: ConnId,
        at: RunAt,
        proc: Option<ProcIdentity>,
        now: Stamp,
    ) -> Result<(), Failed> {
        self.about(id, at)?;
        let proc = self.believed(id, proc);
        if self.state(at) == Some(RunState::Starting) || self.is_new_proc(at.block, proc) {
            let op = Op::RunStarted {
                block: at.block,
                run: at.run,
                generation: at.generation,
                proc,
            };
            self.report(id, op, Beside::default(), now)?;
        }
        self.waits.started(id, at, Ok(()));
        Ok(())
    }

    fn failed(
        &mut self,
        id: ConnId,
        at: RunAt,
        failed: &StartFailed,
        now: Stamp,
    ) -> Result<(), Failed> {
        self.about(id, at)?;
        if self.state(at) != Some(RunState::Starting) {
            return Err(Failed::Not("it had started".to_owned()));
        }
        let op = Op::RunEnded {
            block: at.block,
            run: at.run,
            outcome: failed.outcome(),
        };
        self.report(id, op, Beside::default(), now)?;
        self.waits.started(id, at, Err(failed.clone()));
        Ok(())
    }

    fn state(&self, at: RunAt) -> Option<RunState> {
        let run = self.model.block(at.block)?.run.as_ref()?;
        (run.id == at.run).then_some(run.state)
    }

    fn is_current(&self, id: ConnId, generation: CreatorGeneration) -> Result<(), Failed> {
        if self.registration(id).map(|at| at.generation) == Some(generation) {
            return Ok(());
        }
        Err(Failed::Not(format!("it names registration {generation}")))
    }

    /// Whether connection `id` may speak about `at` now.
    pub(super) fn about(&self, id: ConnId, at: RunAt) -> Result<(), Failed> {
        self.is_current(id, at.generation)?;
        let own = self.registration(id);
        if own.is_some_and(|own| own.closed.contains(&(at.block, at.run))) {
            return Err(Failed::Not(CROSSED.to_owned()));
        }
        self.is_own(id, at.block)?;
        let run = self.model.block(at.block).and_then(|b| b.run.as_ref());
        let is_held = run.is_some_and(|run| {
            (run.id, run.generation) == (at.run, at.generation) && is_open(run.state)
        });
        if is_held {
            return Ok(());
        }
        Err(Failed::Not("it does not hold that run".to_owned()))
    }

    fn reported(
        &mut self,
        id: ConnId,
        at: RunAt,
        report: &Report,
        now: Stamp,
    ) -> Result<(), Failed> {
        let RunAt { block, run, .. } = at;
        if self.is_told(id, at) {
            match report {
                Report::BlockEnded { outcome } => {
                    return self.settle_stop(at, Some(known(outcome)), now);
                }
                Report::BlockLost => return self.settle_stop(at, None, now),
                _ => {}
            }
        }
        if matches!(report, Report::BlockLost) && self.is_lost(id, at) {
            return Ok(());
        }
        self.about(id, at)?;
        match report {
            Report::BlockEnded { outcome } => {
                let outcome = known(outcome);
                let op = Op::RunEnded {
                    block,
                    run,
                    outcome,
                };
                self.report(id, op, Beside::default(), now)
            }
            Report::BlockLost => {
                let op = Op::RunLost { block, run };
                self.report(id, op, Beside::default(), now)
            }
            Report::BlockKeep { saved } => self.keep(id, at, saved, now),
            Report::BlockStatus(status) => {
                status.check()?;
                let live = self.live.entry(block).or_default();
                if live.status != *status {
                    live.status = status.clone();
                    self.around.news(News::Live(block));
                }
                Ok(())
            }
            Report::BlockAsk(ask) => {
                if !self.flavor(id, at)?.may_ask() {
                    let why =
                        "its flavor says neither that it converses nor that it can be typed into";
                    return Err(Failed::Not(why.to_owned()));
                }
                if self.live.entry(block).or_default().ask(ask)? {
                    self.around.news(News::Live(block));
                }
                Ok(())
            }
            Report::BlockUnask { ask } => {
                if self
                    .live
                    .get_mut(&block)
                    .is_some_and(|live| live.settle(ask))
                {
                    self.around.news(News::Live(block));
                }
                Ok(())
            }
            Report::BlockOutput { output, item } => {
                let name = self.conns.get(&id).map(|conn| conn.name.clone());
                let flavor = self.flavor(id, at)?.clone();
                let name = name.ok_or_else(|| Failed::Not("it is gone".to_owned()))?;
                self.around
                    .output(at, &flavor, output, item.clone(), &name, now)?;
                Ok(())
            }
            Report::BlockEvent { name, body } => {
                if self.flavor(id, at)?.event(name.as_str()).is_none() {
                    return Err(Failed::Not(format!("event {name} is not declared")));
                }
                if body.bytes.len() > MAX_EVENT_BYTES {
                    return Err(Failed::Not(format!("event {name} is too large")));
                }
                self.around.news(News::Event {
                    at,
                    name: name.clone(),
                    body: body.clone(),
                });
                Ok(())
            }
            Report::InputTaken { operation, verdict } => {
                if self.waits.judged(id, *operation, verdict.clone()) {
                    return Ok(());
                }
                Err(Failed::Not("nobody asks about that input".to_owned()))
            }
        }
    }

    /// Whether it said this before, and nothing has changed since.
    fn is_lost(&self, id: ConnId, at: RunAt) -> bool {
        let block = self.model.block(at.block);
        let run = block.and_then(|block| block.run.as_ref());
        let is_it = run.is_some_and(|run| {
            (run.id, run.generation, run.state) == (at.run, at.generation, RunState::Lost)
        });
        is_it && self.is_own(id, at.block).is_ok() && self.is_current(id, at.generation).is_ok()
    }

    fn flavor(&self, id: ConnId, at: RunAt) -> Result<&phux_resource::creator::Flavor, Failed> {
        let block = self.model.block(at.block);
        let own = self.registration(id);
        let flavor = block.and_then(|block| own?.declaration.flavor(base_of(block)));
        flavor.ok_or_else(|| Failed::Not("its flavor is not declared any more".to_owned()))
    }

    fn keep(&mut self, id: ConnId, at: RunAt, saved: &Opaque, now: Stamp) -> Result<(), Failed> {
        if saved.bytes.len() > MAX_SAVED_BYTES {
            let why = format!("it may keep {MAX_SAVED_BYTES} bytes");
            return Err(Failed::Not(why));
        }
        self.check_saved(at.block, saved.bytes.len())?;
        let op = Op::RunSaved {
            block: at.block,
            run: at.run,
            digest: Some(Sha256::digest(&saved.bytes).into()),
        };
        let mut beside = Beside::default();
        beside.saved.insert(at.block, saved.clone());
        self.report(id, op, beside, now)
    }
}

/// An outcome of a kind this build does not know is an end all the same.
pub(super) fn known(outcome: &Open<Outcome>) -> Outcome {
    outcome.known().cloned().unwrap_or(Outcome::Unobserved)
}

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
    let of = |what| About {
        what,
        ..About::default()
    };
    let run = |what, at: &RunAt| About {
        at: Some(*at),
        ..of(what)
    };
    let request = |what, request: &u32| About {
        request: Some(*request),
        ..of(what)
    };
    let external = |what, external: &ExternalId| About {
        external: Some(external.clone()),
        ..of(what)
    };
    match said {
        FromCreator::CreatorRegister { .. } => of("creator_register"),
        FromCreator::ListDone { .. } => of("list_done"),
        FromCreator::Unsupported { .. } => of("unsupported"),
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
