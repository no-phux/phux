//! What happens to a host without anyone asking: its server restarts, its
//! creators come and go, other builds touch its store, and other hosts write.

use phux_core::InstanceId;
use phux_core::block::{
    BlockKey, Caller, CloseTarget, CreatorName, Fate, HostKey, Op, Outcome, PlaceAt, Why,
};

use super::judge;
use super::machine::{Ask, CREATORS, REGISTER};
use super::request::{facts, relayed};
use super::step::{Act, At, Pick};
use super::world::{Mail, World};

impl World {
    pub fn upheaval(&mut self, at: usize, act: &Act) -> Option<()> {
        match act {
            Act::Retry(pick, again) => {
                let nth = pick.latest(self.machines[at].done.len())?;
                self.retry(at, nth, *again);
            }
            Act::Forget(keep) => {
                let machine = &mut self.machines[at];
                let old = phux_core::Stamp(self.now.saturating_sub(100_000));
                let late = phux_core::Stamp(u64::MAX);
                for operation in machine.model.prune_receipts(old, usize::from(*keep), late) {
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
            Act::RegistrationGone(creator, newest) => {
                let name = CREATORS[usize::from(*creator) % REGISTER];
                let live = &mut self.machines[at].creators;
                let live = live.get_mut(&name.parse::<CreatorName>().unwrap())?;
                let gone = if *newest {
                    live.pop_last()
                } else {
                    live.pop_first()
                };
                self.say(|| format!("host {at}: registration {gone:?} of {name} goes"));
            }
            Act::Chain(under, count) => {
                let keys: Vec<_> = (0..*count).map(|_| self.fresh_block()).collect();
                self.machines[at].chain(&keys, Some(*under));
                self.say(|| {
                    format!("host {at}: {count} blocks in a row under {under:?}: {keys:?}")
                });
            }
            Act::Deepen(moved) => {
                let machine = &self.machines[at];
                let view = machine.view();
                let depth = |key: &BlockKey| view.parents(*key).len();
                let end = view.blocks.keys().copied().max_by_key(depth)?;
                let caller = Caller::server();
                let mut filled = Vec::new();
                let op = if let Some(block) = moved.and_then(|pick| machine.a_block(pick)) {
                    Op::Rebind {
                        block,
                        bound_to: Some(end),
                        runs_in: None,
                    }
                } else {
                    let (new, more) = machine.new_block(&super::step::PLAIN, &caller);
                    filled.push(more);
                    let block = Box::new(phux_core::block::NewBlock {
                        bound_to: Some(end),
                        ..new
                    });
                    let at = machine.place(&At::Off(None, 0), Some(end))?;
                    Op::Open {
                        block,
                        at,
                        on: None,
                    }
                };
                let barred = None;
                self.send(
                    at,
                    Ask {
                        caller,
                        op,
                        filled,
                        barred,
                    },
                );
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
            Act::Heir(heir) => self.heir(at, *heir)?,
            Act::Later(later) => self.later(at, *later)?,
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
        for creator in (0..REGISTER).filter(|n| back & (1 << n) != 0) {
            self.machines[at].register(creator, false);
        }
        self.look(at, there);
    }

    /// A new server looks at the runs it finds.
    pub fn look(&mut self, at: usize, there: bool) {
        let machine = &self.machines[at];
        let server = machine.server;
        let fates: Vec<_> = machine.model.after_restart(server).collect();
        judge::history::fates(&machine.view(), server, &fates, &mut self.faults);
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
                    why: None,
                },
                Fate::Ask(_) if !there => Op::RunEnded {
                    block,
                    run,
                    outcome,
                    why: None,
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
                    why: None,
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
