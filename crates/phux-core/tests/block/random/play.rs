//! Carrying out a history, one step after another.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

use phux_core::block::{
    Caller, CreatorGeneration, CreatorName, FORGET_IDS_AFTER_MS, Op, Outcome, RunId, StartNow,
    Withdrawn,
};
use phux_core::{Attrs, ProcIdentity};

use super::machine::{Ask, CREATORS, REGISTER};
use super::organize::lifetime;
use super::request::{facts, name};
use super::step::{Act, At, New, On, Pick, Start, Step, Voice, Which, Word};
use super::world::World;

/// Play a history until something is wrong.
pub fn play(history: &[Step], tell: bool) -> World {
    let mut world = World::new(tell);
    for step in history {
        let result = quietly(|| {
            world.step(step);
        });
        // The model checks itself in a debug build. What it finds is a fault
        // like any other, with a seed and a short history. If the judge found
        // one first, that says more.
        if let Err(what) = result
            && world.faults.is_empty()
        {
            world.fault("nothing panics", what);
        }
        if !world.faults.is_empty() {
            return world;
        }
    }
    for at in 0..world.machines.len() {
        world.check_store(at);
    }
    world
}

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
    static LAST: Cell<String> = const { Cell::new(String::new()) };
}

/// Run something that may panic, and say how it did. Shrinking plays a
/// history hundreds of times, so nothing is printed.
fn quietly(run: impl FnOnce()) -> Result<(), String> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let loud = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if QUIET.get() {
                let text = info.to_string();
                LAST.set(text);
            } else {
                loud(info);
            }
        }));
    });
    QUIET.set(true);
    let result = panic::catch_unwind(AssertUnwindSafe(run));
    QUIET.set(false);
    result.map_err(|_| LAST.take())
}

impl World {
    /// `None` when the step names something that is not there to name.
    fn step(&mut self, step: &Step) -> Option<()> {
        let at = usize::from(step.host) % self.machines.len();
        let machine = &self.machines[at];
        let caller = machine.caller(step.who);
        let barred = step.barred.and_then(|(verb, on)| machine.barred(verb, on));
        let op = match &step.act {
            Act::Session { .. } | Act::TabOpen(..) => return self.make(at, step),
            Act::Open(new, place, on, voice) => {
                return self.open(at, step, new, place, *on, *voice);
            }
            Act::ActsFor(..)
            | Act::Rebind(..)
            | Act::Report(..)
            | Act::Facts(..)
            | Act::ForgetIds(..)
            | Act::Withdraw(..)
            | Act::Expire(..) => return self.hear(at, step),
            Act::Retry(..)
            | Act::Forget(_)
            | Act::Restart(..)
            | Act::CreatorGone(..)
            | Act::CreatorBack(..)
            | Act::RegistrationGone(..)
            | Act::Chain(..)
            | Act::Deepen(_)
            | Act::Newer(..)
            | Act::Import(..)
            | Act::Heir(_)
            | Act::Later(_)
            | Act::Mail(_) => return self.upheaval(at, &step.act),
            act => machine.organizing(act).or_else(|| machine.ending(act))?,
        };
        let filled = Vec::new();
        self.send(
            at,
            Ask {
                caller,
                op,
                filled,
                barred,
            },
        )
        .map(drop)
    }

    fn make(&mut self, at: usize, step: &Step) -> Option<()> {
        let machine = &self.machines[at];
        let mut filled = Vec::new();
        let tabs: &[super::step::Tab] = match &step.act {
            Act::Session { tabs, .. } => tabs,
            Act::TabOpen(_, _, tab) => std::slice::from_ref(tab),
            _ => return None,
        };
        // A creator that announces something in it must ask for it itself.
        let news = || tabs.iter().flat_map(|tab| tab.stacks.iter().flatten());
        let announced = news().find(|new| matches!(new.start, Start::Already));
        let caller = announced.map_or_else(
            || machine.caller(step.who),
            |new| {
                let creator = CREATORS[usize::from(new.maker) % CREATORS.len()];
                machine.voice(Voice::Creator, &creator.parse().unwrap(), step.who)
            },
        );
        let mut tabs = tabs
            .iter()
            .map(|tab| machine.new_tab(tab, &caller, &mut filled));
        let op = match &step.act {
            Act::TabOpen(session, index, _) => Op::TabOpen {
                session: machine.a_session(*session)?,
                index: index.map(u16::from),
                tab: tabs.next()?,
            },
            Act::Session {
                name: n,
                ephemeral,
                ensure,
                ..
            } => {
                let (name, lifetime) = (name(*n), lifetime(*ephemeral));
                let (attrs, tabs) = (Attrs::default(), tabs.collect());
                if *ensure {
                    Op::SessionEnsure {
                        name,
                        lifetime,
                        attrs,
                        tabs,
                    }
                } else {
                    Op::SessionCreate {
                        name,
                        lifetime,
                        attrs,
                        tabs,
                    }
                }
            }
            _ => return None,
        };
        let barred = step.barred.and_then(|(verb, on)| machine.barred(verb, on));
        let ask = Ask {
            caller,
            op,
            filled,
            barred,
        };
        self.send(at, ask).map(drop)
    }

    fn open(
        &mut self,
        at: usize,
        step: &Step,
        new: &New,
        place: &At,
        on: On,
        voice: Voice,
    ) -> Option<()> {
        let hosts = self.machines.len();
        let elsewhere = |host: u8| (at + 1 + usize::from(host) % (hosts - 1)) % hosts;
        let machine = &self.machines[at];
        let creator: CreatorName = CREATORS[usize::from(new.maker) % CREATORS.len()]
            .parse()
            .unwrap();
        let caller = match (new.start, on) {
            (Start::Already, On::Here) => machine.voice(voice, &creator, step.who),
            _ => machine.caller(step.who),
        };
        let (mut block, filled) = machine.new_block(new, &caller);
        let on = match on {
            On::Here => None,
            On::There(host) => {
                block.start = StartNow::Yes;
                Some(elsewhere(host))
            }
            On::Borrowed(host, pick) => {
                let host = elsewhere(host);
                // From a list that may be old: the block may be gone.
                let gone = &self.machines[host].gone_blocks;
                block.key = Some(pick.of(&self.at_home(host), gone)?);
                block.borrow = true;
                block.start = StartNow::Later;
                Some(host)
            }
        };
        if on.is_some() && block.key.is_none() {
            block.key = Some(self.fresh_block());
        }
        let machine = &self.machines[at];
        let belongs = block.bound_to.or_else(|| block.runs_in.map(|to| to.block));
        let op = Op::Open {
            at: machine.place(place, belongs)?,
            block: Box::new(block),
            on: on.map(|at| self.machines[at].host()),
        };
        let barred = step.barred.and_then(|(verb, on)| machine.barred(verb, on));
        let filled = vec![filled];
        let ask = Ask {
            caller,
            op,
            filled,
            barred,
        };
        self.send(at, ask).map(drop)
    }

    /// What has to happen for a rare request to mean something.
    fn lead_up(&mut self, at: usize, step: &Step) -> Option<()> {
        // A start is asked for again because its creator is a new one. Often:
        // by chance the two hardly ever meet.
        if let Act::Report(block, Word::Again, Which::Current, _) = &step.act {
            let machine = &mut self.machines[at];
            let block = machine.to_ask_for(*block, Word::Again)?;
            let maker = machine.maker_of(block);
            let nth = CREATORS.iter().position(|name| *name == maker.as_str());
            if let Some(nth) = nth.filter(|nth| *nth < REGISTER) {
                machine.register(nth, false);
                self.say(|| format!("host {at}: {maker} registers anew"));
            }
            // What the server itself runs is only refused, so mostly the
            // creator now says that it runs elsewhere.
            if !self.now.is_multiple_of(4) {
                let ask = Ask {
                    caller: Caller::server(),
                    op: Op::SetFacts {
                        block,
                        facts: facts(1),
                    },
                    filled: Vec::new(),
                    barred: None,
                };
                self.send(at, ask);
            }
        }
        // It proves that beside whoever has the run.
        if let Act::Report(block, Word::Proved, Which::Current, _) = &step.act {
            let machine = &mut self.machines[at];
            let block = machine.to_ask_for(*block, Word::Proved)?;
            let maker = machine.maker_of(block);
            let nth = CREATORS.iter().position(|name| *name == maker.as_str());
            if let Some(nth) = nth.filter(|nth| *nth < REGISTER) {
                machine.register(nth, true);
                self.say(|| format!("host {at}: {maker} registers with a proof"));
            }
        }
        if let Act::ForgetIds(true, _) = &step.act {
            self.now += FORGET_IDS_AFTER_MS;
            self.upheaval(at, &Act::Forget(0));
        }
        Some(())
    }

    /// Requests only a creator or the server makes.
    fn hear(&mut self, at: usize, step: &Step) -> Option<()> {
        self.lead_up(at, step)?;
        let machine = &self.machines[at];
        let (caller, op) = match &step.act {
            Act::Expire(pick, early) => {
                let close = pick.of(&machine.closes(), &[])?;
                let until = machine.model.closes().find(|row| row.close == close)?.until;
                self.now = self
                    .now
                    .max(until.0.saturating_sub(if *early { 2 } else { 0 }));
                (Caller::server(), Op::CloseExpired { close })
            }
            Act::ForgetIds(_, at_most) => {
                let at_most = (*at_most).into();
                (Caller::server(), Op::ForgetIds { at_most })
            }
            Act::Facts(block, n) => {
                let (block, facts) = (machine.a_block(*block)?, facts(*n));
                (Caller::server(), Op::SetFacts { block, facts })
            }
            Act::ActsFor(block, acts, voice) => {
                let block = machine.a_block(*block)?;
                let creator = machine.maker_of(block);
                let acts_for = machine.acts(*acts, creator.as_str());
                let acts_for = acts_for.unwrap_or(phux_core::block::Role::Shared);
                let caller = machine.voice(*voice, &creator, step.who);
                (caller, Op::SetActsFor { block, acts_for })
            }
            Act::Rebind(block, bound_to, runs_in, voice) => {
                let block = machine.a_block(*block)?;
                let to = |pick: &Option<Pick>| pick.and_then(|pick| machine.a_block(pick));
                let op = Op::Rebind {
                    block,
                    bound_to: to(bound_to),
                    runs_in: to(runs_in).map(|key| machine.reference(key)),
                };
                (
                    machine.voice(*voice, &machine.maker_of(block), step.who),
                    op,
                )
            }
            Act::Withdraw(block, why, voice) => {
                let block = machine.a_block(*block)?;
                let caller = machine.voice(*voice, &machine.maker_of(block), step.who);
                (
                    caller,
                    Op::Withdraw {
                        block,
                        why: withdrawn(*why),
                    },
                )
            }
            Act::Report(block, word, which, voice) => {
                let block = machine.to_ask_for(*block, *word)?;
                let creator = machine.maker_of(block);
                let caller = machine.voice(*voice, &creator, step.who);
                let here = machine.creators.get(&creator);
                let here = here.and_then(|live| live.last().copied());
                let generation = caller.creator.as_ref().map(|by| by.generation);
                let generation = generation.or(here).unwrap_or_default();
                let run = machine.a_run(block, *which);
                (caller, report(block, run, *word, generation, self.now))
            }
            _ => return None,
        };
        let ask = Ask {
            caller,
            op,
            filled: Vec::new(),
            barred: None,
        };
        self.send(at, ask).map(drop)
    }
}

fn outcome(n: u8) -> Outcome {
    match n {
        0 => Outcome::Exited { code: 0 },
        1 => Outcome::Finished { ok: true },
        2 => Outcome::NotStarted {
            stage: "exec".to_owned(),
            errno: Some(2),
        },
        _ => Outcome::Unobserved,
    }
}

pub fn withdrawn(n: u8) -> Withdrawn {
    match n {
        0 | 1 => Withdrawn::Ended {
            outcome: outcome(n * 2).into(),
        },
        2 => Withdrawn::Archived,
        _ => Withdrawn::NotShared,
    }
}

pub fn report(
    block: phux_core::block::BlockKey,
    run: RunId,
    word: Word,
    generation: CreatorGeneration,
    now: u64,
) -> Op {
    // Every other run is a process someone could look for.
    let proc = now.is_multiple_of(2).then_some(ProcIdentity {
        pid: 77,
        pgid: 77,
        start_raw: now,
        boot_id: [1; 16],
    });
    match word {
        Word::Started => Op::RunStarted {
            block,
            run,
            generation,
            proc,
        },
        Word::Resumed => Op::RunResumed {
            block,
            run,
            generation,
            proc,
        },
        Word::Ended(n) => Op::RunEnded {
            block,
            run,
            outcome: outcome(n),
            why: None,
        },
        Word::Proved => Op::HandOver {
            block,
            run,
            generation,
        },
        Word::Again => Op::StartAgain {
            block,
            run,
            generation,
        },
        Word::Lost => Op::RunLost { block, run },
        Word::Saved(some) => Op::RunSaved {
            block,
            run,
            digest: some.then_some([9; 32]),
        },
    }
}
