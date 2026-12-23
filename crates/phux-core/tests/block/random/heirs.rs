//! A run is given to a registration that proved it is its own, at the worst
//! moments, and the one that had it goes on talking.

use phux_core::InstanceId;
use phux_core::block::{BlockKey, Caller, Op, Registered, RunId};

use super::machine::{Ask, CREATORS, REGISTER};
use super::play::{report, withdrawn};
use super::step::{Pick, Word};
use super::world::World;

/// What goes on around it.
#[derive(Debug, Clone, Copy)]
pub struct Heir {
    /// The run, on a block or without one.
    pub run: Pick,
    /// Someone asks to stop it first.
    pub stopped: bool,
    /// A new server has not looked at its runs yet.
    pub restarted: bool,
    /// The heir goes again before the other one speaks.
    pub gone: bool,
    /// Something is wrong with the request itself.
    pub wrong: Option<Wrong>,
    /// What the one that had it says then, or that it takes the block back.
    pub says: Result<Word, u8>,
}

/// Why a run must not be handed over.
#[derive(Debug, Clone, Copy)]
pub enum Wrong {
    /// To the one that has it.
    Same,
    /// To one that is not here.
    Away,
    /// The heir asks, not the server.
    Asks,
}

impl World {
    pub fn heir(&mut self, at: usize, heir: Heir) -> Option<()> {
        let machine = &self.machines[at];
        let going = machine.model.blocks().filter_map(|block| {
            let run = block.run.as_ref()?;
            let creator = &block.made_by.creator;
            run.state
                .may_be_running()
                .then(|| (block.key, run.id, run.generation, creator.clone()))
        });
        let stops = machine.model.stops();
        let stops = stops.map(|stop| {
            let run = &stop.run;
            (stop.block, run.id, run.generation, stop.creator.clone())
        });
        let runs: Vec<_> = going.chain(stops).collect();
        let nth = heir.run.latest(runs.len())?;
        let (block, run, had, creator) = runs[nth].clone();
        let maker = CREATORS
            .iter()
            .position(|name| *name == creator.as_str())
            .filter(|maker| *maker < REGISTER)?;

        if heir.stopped {
            let force = false;
            self.ask(at, Caller::server(), Op::StopRun { block, run, force });
        }
        if heir.restarted {
            let server = InstanceId::from_bytes(self.fresh());
            self.machines[at].server = server;
            self.say(|| format!("host {at}: {server:?} has not looked at its runs yet"));
        }
        self.machines[at].register(maker, true);
        let live = self.machines[at].creators.get(&creator)?;
        let generation = *live.last()?;
        self.say(|| format!("host {at}: {creator} proves as {generation:?} what {had:?} has"));
        let speaks = |generation| {
            let mut caller = Caller::server();
            caller.actor = phux_core::Actor::owner();
            caller.creator = Some(Registered {
                name: creator.clone(),
                generation,
            });
            caller
        };
        let given = Op::HandOver {
            block,
            run,
            generation: match heir.wrong {
                Some(Wrong::Same) => had,
                Some(Wrong::Away) => generation.next(),
                Some(Wrong::Asks) | None => generation,
            },
        };
        let by = match heir.wrong {
            Some(Wrong::Asks) => speaks(generation),
            _ => Caller::server(),
        };
        self.ask(at, by, given);

        if heir.gone {
            let live = self.machines[at].creators.get_mut(&creator)?;
            live.remove(&generation);
            self.say(|| format!("host {at}: {generation:?} goes again"));
        }
        let op = self.word(heir.says, block, run, had);
        self.ask(at, speaks(had), op);
        if heir.restarted {
            self.look(at, true);
        }
        Some(())
    }

    fn word(
        &self,
        says: Result<Word, u8>,
        block: BlockKey,
        run: RunId,
        had: phux_core::block::CreatorGeneration,
    ) -> Op {
        match says {
            Ok(word) => report(block, run, word, had, self.now),
            Err(why) => Op::Withdraw {
                block,
                why: withdrawn(why),
            },
        }
    }

    fn ask(&mut self, at: usize, caller: Caller, op: Op) {
        let ask = Ask {
            caller,
            op,
            filled: Vec::new(),
            barred: None,
        };
        self.send(at, ask);
    }
}
