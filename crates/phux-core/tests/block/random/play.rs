//! Carrying out a history, one step after another.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

use phux_core::block::{
    Caller, CloseTarget, CreatorGeneration, CreatorName, Fate, HostKey, Op, Outcome, PlaceAt,
    RunId, StartNow, Why,
};
use phux_core::{Attrs, InstanceId, ProcIdentity};

use super::judge;
use super::machine::{Ask, CREATORS, REGISTER};
use super::organize::lifetime;
use super::request::{facts, name, relayed};
use super::step::{Act, At, New, On, Pick, Start, Step, Voice, Word};
use super::world::{Mail, World};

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
            | Act::Withdraw(..)
            | Act::Expire(..) => return self.hear(at, step),
            Act::Retry(..)
            | Act::Forget(_)
            | Act::Restart(..)
            | Act::CreatorGone(..)
            | Act::CreatorBack(..)
            | Act::Newer(..)
            | Act::Import(..)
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

    /// Requests only a creator or the server makes.
    fn hear(&mut self, at: usize, step: &Step) -> Option<()> {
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
            Act::Withdraw(block, voice) => {
                let block = machine.a_block(*block)?;
                let caller = machine.voice(*voice, &machine.maker_of(block), step.who);
                (caller, Op::Withdraw { block })
            }
            Act::Report(block, word, which, voice) => {
                let block = machine.a_block(*block)?;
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

    fn upheaval(&mut self, at: usize, act: &Act) -> Option<()> {
        match act {
            Act::Retry(pick, again) => {
                let nth = pick.latest(self.machines[at].done.len())?;
                self.retry(at, nth, *again);
            }
            Act::Forget(keep) => {
                let machine = &mut self.machines[at];
                let old = phux_core::Stamp(self.now.saturating_sub(100_000));
                for operation in machine.model.prune_receipts(old, usize::from(*keep)) {
                    machine.store.forget(operation);
                }
                self.say(|| format!("host {at}: keeps at most {keep} receipts"));
            }
            Act::Restart(back, there) => self.restart(at, *back, *there),
            Act::CreatorGone(creator, died) => self.creator_gone(at, *creator, *died),
            Act::CreatorBack(creator, beside) => {
                let creator = usize::from(*creator) % REGISTER;
                self.machines[at].register(creator, *beside);
                self.say(|| {
                    let name = CREATORS[creator];
                    format!("host {at}: {name} registers again, others stay: {beside}")
                });
            }
            Act::Newer(what, which) => {
                self.say(|| format!("host {at}: a newer build writes {what} into row {which:?}"));
                if let Err(broken) = self.machines[at].newer_build(*what, *which) {
                    self.fault("what a newer build wrote can be read", broken);
                }
            }
            Act::Import(into, placed) => {
                let (block, tab) = (self.fresh_block(), self.fresh_tab());
                self.machines[at].import(block, tab, *into, *placed);
                self.say(|| format!("host {at}: imports {block:?} in {tab:?} ({placed})"));
            }
            Act::Mail(pick) => self.carry(*pick)?,
            _ => return None,
        }
        Some(())
    }

    fn restart(&mut self, at: usize, back: u8, there: bool) {
        self.check_store(at);
        let server = InstanceId::from_bytes(self.fresh());
        self.say(|| format!("host {at}: restarts as {server:?}"));
        let machine = &mut self.machines[at];
        if let Ok(model) = machine.store.load() {
            machine.model = model;
        }
        machine.server = server;
        machine.creators.clear();
        let fates: Vec<_> = machine.model.after_restart(server).collect();
        judge::history::fates(&machine.view(), server, &fates, &mut self.faults);
        for creator in (0..REGISTER).filter(|n| back & (1 << n) != 0) {
            self.machines[at].register(creator, false);
        }
        for (block, run, fate) in fates {
            let outcome = Outcome::Unobserved;
            // One that is there and has no block is told to stop again.
            let has_block = self.machines[at].model.block(block).is_some();
            let op = match fate {
                Fate::Stays => continue,
                Fate::Ask(_) if there && !has_block => continue,
                Fate::Ended => Op::RunEnded {
                    block,
                    run,
                    outcome,
                },
                Fate::Ask(_) if !there => Op::RunEnded {
                    block,
                    run,
                    outcome,
                },
                Fate::Ask(_) | Fate::Lost => Op::RunLost { block, run },
            };
            self.by_server(at, op);
        }
    }

    fn by_server(&mut self, at: usize, op: Op) {
        let ask = Ask {
            caller: Caller::server(),
            op,
            filled: Vec::new(),
            barred: None,
        };
        self.send(at, ask);
    }

    fn creator_gone(&mut self, at: usize, creator: u8, died: bool) {
        let name: CreatorName = CREATORS[usize::from(creator) % REGISTER].parse().unwrap();
        self.say(|| format!("host {at}: {name} is gone (its program too: {died})"));
        self.machines[at].creators.remove(&name);
        if !died {
            return;
        }
        let ended: Vec<_> = self.machines[at].model.ended_with(&name).collect();
        for (block, run) in ended {
            let outcome = Outcome::Unobserved;
            self.by_server(
                at,
                Op::RunEnded {
                    block,
                    run,
                    outcome,
                },
            );
        }
    }

    /// Deliver one message between hosts.
    fn carry(&mut self, pick: Pick) -> Option<()> {
        if self.mail.is_empty() {
            return None;
        }
        let (to, mail) = self.mail.remove(usize::from(pick.0) % self.mail.len());
        let facts = facts(0);
        let from = |world: &Self, host: HostKey| world.host_number(host);
        match mail {
            Mail::Open(by, block) => {
                let caller = relayed(by);
                let started_by = caller.attribution();
                let session = self.machines[to].model.intake();
                let why = Why::ShownOn { host: by };
                let op = Op::Open {
                    block,
                    at: PlaceAt::Detached { session, why },
                    on: None,
                };
                let filled = vec![phux_core::block::Filled { facts, started_by }];
                self.send(
                    to,
                    Ask {
                        caller,
                        op,
                        filled,
                        barred: None,
                    },
                );
            }
            Mail::Close(by, block, close, force) => {
                let target = CloseTarget::Block(block);
                let op = Op::Close {
                    target,
                    undo_for_ms: 0,
                    only_if_empty: false,
                    force,
                };
                let filled = Vec::new();
                self.send(
                    to,
                    Ask {
                        caller: relayed(by),
                        op,
                        filled,
                        barred: None,
                    },
                );
                if self.machines[to].model.block(block).is_none() {
                    let (back, here) = (from(self, by), self.machines[to].host());
                    self.mail.push((back, Mail::Closed(here, block, close)));
                }
            }
            Mail::Closed(host, block, close) => {
                self.by_server(to, Op::OwedSettled { host, block, close });
            }
        }
        Some(())
    }
}

fn report(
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
    let outcome = |n| match n {
        0 => Outcome::Exited { code: 0 },
        1 => Outcome::Finished { ok: true },
        2 => Outcome::NotStarted {
            stage: "exec".to_owned(),
            errno: Some(2),
        },
        _ => Outcome::Unobserved,
    };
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
        },
        Word::Lost => Op::RunLost { block, run },
        Word::Saved(some) => Op::RunSaved {
            block,
            run,
            digest: some.then_some([9; 32]),
        },
    }
}
