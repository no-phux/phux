//! What happens long after something ended: its id is forgotten or not, its
//! creator speaks of it again, or an old request comes once more.

use phux_core::block::{
    Caller, FORGET_IDS_AFTER_MS, Home, NewBlock, Op, Outcome, StartNow, Withdrawn,
};

use super::machine::Ask;
use super::request::reach;
use super::step::{Again, Pick, Voice, Who};
use super::world::World;

/// Something a creator has its own id for ends, and is spoken of again.
#[derive(Debug, Clone, Copy)]
pub struct Later {
    pub block: Pick,
    /// A person says first who may see it: only the owner, or all.
    pub chosen: Option<bool>,
    pub wait: Wait,
    /// The first request for it comes again. Else its creator announces it,
    /// to the owner only or to all.
    pub again: Result<(), bool>,
}

/// How long until it is spoken of again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    No,
    /// 90 days, and what can be forgotten is, so many at a time.
    Long(u32),
    /// Not quite 90 days.
    Almost,
    /// 90 days, and a server that still keeps every answer.
    Answers,
}

impl World {
    pub fn later(&mut self, at: usize, later: Later) -> Option<()> {
        let machine = &self.machines[at];
        let named = machine.model.blocks();
        let named = named.filter(|block| block.home == Home::Here && block.external.is_some());
        let named: Vec<_> = named.collect();
        let block = (*named.get(later.block.latest(named.len())?)?).clone();
        let creator = block.made_by.creator.clone();
        let opened = machine.done.iter().position(|done| {
            let new = matches!(done.command.op, Op::Open { .. });
            new && done
                .applied
                .reply
                .blocks
                .iter()
                .any(|new| new.block == block.key)
        });
        if let Some(private) = later.chosen {
            let reach = reach(private);
            let op = Op::SetReach {
                block: block.key,
                reach,
            };
            let owner = self.machines[at].caller(Who::Owner);
            self.plainly(at, owner, op);
        }
        let ended = Withdrawn::Ended {
            outcome: Outcome::Finished { ok: true }.into(),
        };
        let op = Op::Withdraw {
            block: block.key,
            why: ended,
        };
        self.plainly(at, Caller::server(), op);
        if later.wait != Wait::No {
            // The next request comes one later than now.
            let almost = if later.wait == Wait::Almost { 2 } else { 0 };
            self.now += FORGET_IDS_AFTER_MS - almost;
            if later.wait != Wait::Answers {
                let machine = &mut self.machines[at];
                for operation in
                    machine
                        .model
                        .prune_receipts(phux_core::Stamp(self.now), 0, phux_core::Stamp(0))
                {
                    machine.store.forget(operation);
                }
            }
            let wait = later.wait;
            self.say(|| format!("host {at}: 90 days pass: {wait:?}"));
            let at_most = if let Wait::Long(most) = wait {
                most
            } else {
                99
            };
            self.plainly(at, Caller::server(), Op::ForgetIds { at_most });
        }
        let private = match later.again {
            Ok(()) => {
                self.retry(at, opened?, Again::Same);
                return Some(());
            }
            Err(private) => private,
        };
        let machine = &self.machines[at];
        let caller = machine.voice(Voice::Creator, &creator, Who::Owner);
        let (like, filled) = machine.new_block(&super::step::PLAIN, &caller);
        let new = NewBlock {
            made_by: block.made_by.known.clone(),
            external: block.external,
            reach: reach(private),
            start: StartNow::AlreadyRunning,
            bound_to: None,
            ..like
        };
        let op = Op::Open {
            block: Box::new(new),
            at: machine.place(&super::step::At::Off(None, 0), None)?,
            on: None,
        };
        let ask = Ask {
            caller,
            op,
            filled: vec![filled],
            barred: None,
        };
        self.send(at, ask);
        Some(())
    }

    fn plainly(&mut self, at: usize, caller: Caller, op: Op) {
        let ask = Ask {
            caller,
            op,
            filled: Vec::new(),
            barred: None,
        };
        self.send(at, ask);
    }
}
