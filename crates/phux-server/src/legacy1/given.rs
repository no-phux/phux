//! What the model is told beside a request when 1.x is asking. The only place
//! that says a caller speaks 1.x.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use phux_core::block::{
    Applied, Attribution, Caller, Command, CreatorGeneration, CreatorName, Evidence, Facts, Filled,
    Given, Model, Op, Party, Refusal, apply,
};
use phux_core::{FreshKeys, InstanceId, OperationId, ResourceKind, Stamp};

use super::take::{KINDS, creator};

/// The one registration every 1.x creator has. A creator that registers for
/// real gets a later one.
pub(super) const GENERATION: CreatorGeneration = CreatorGeneration::ZERO;

/// The keys a request is to use, because 1.x already chose them.
struct Chosen(VecDeque<[u8; 16]>, u64);

impl FreshKeys for Chosen {
    fn fresh(&mut self) -> [u8; 16] {
        self.0.pop_front().unwrap_or_else(|| {
            // Asked for more than 1.x made. The comparison finds it.
            self.1 += 1;
            super::take::derived("not chosen", &[&self.1.to_be_bytes()])
        })
    }
}

/// Asks the model for things as 1.x: every creator is there, every caller is
/// allowed, since 1.x already said so.
pub(super) struct Asker {
    server: InstanceId,
    now: Stamp,
    creators: BTreeMap<CreatorName, BTreeSet<CreatorGeneration>>,
    asked: u64,
}

impl Asker {
    pub(super) fn new(server: InstanceId, now: Stamp) -> Self {
        let live = |kind: ResourceKind| (creator(kind), [GENERATION].into());
        Self {
            server,
            now,
            creators: KINDS.into_iter().map(live).collect(),
            asked: 0,
        }
    }

    /// Carry out `op` on `model`. `facts` are those of the block it makes, if
    /// it makes one, and `keys` those the model would otherwise make up.
    pub(super) fn ask(
        &mut self,
        model: &mut Model,
        op: Op,
        facts: Option<Facts>,
        keys: &[[u8; 16]],
    ) -> Result<(), Box<(Op, Refusal)>> {
        self.asked += 1;
        let id = super::take::derived("request", &[&self.asked.to_be_bytes()]);
        let command = Command {
            operation: OperationId::from_bytes(id),
            op,
        };
        let filled: Vec<_> = facts.map(filled).into_iter().collect();
        let given = Given {
            server: self.server,
            creators: &self.creators,
            filled: &filled,
            may: &|_, _| true,
            line1: true,
        };
        let mut keys = Chosen(keys.iter().copied().collect(), 0);
        match apply(
            model,
            &command,
            &given,
            &Caller::server(),
            self.now,
            &mut keys,
        ) {
            Ok(Applied { transition, .. }) => {
                model.commit(&transition);
                // 1.x keeps its own, and answers a retry from them.
                model.prune_receipts(Stamp(u64::MAX), 0, Stamp(0));
                Ok(())
            }
            Err(why) => Err(Box::new((command.op, why))),
        }
    }
}

fn filled(facts: Facts) -> Filled {
    Filled {
        facts,
        started_by: unknown(),
    }
}

/// Nobody said, and nothing guesses.
pub(super) fn unknown() -> Attribution {
    Attribution {
        party: Party::Unknown.into(),
        evidence: Evidence::Imported.into(),
        label: None,
    }
}
