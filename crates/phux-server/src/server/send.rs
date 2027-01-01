//! `SEND_INPUT`: input from someone who does not watch the block.
//!
//! What became of each is remembered by its operation, so a sender that did
//! not hear the answer can ask with the same one and nothing goes in twice, not
//! even when another server process took over meanwhile.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use phux_core::block::{BlockKey, RunState};
use phux_core::{OperationId, PrincipalId};
use phux_protocol::v2::RunId;
use phux_protocol::v2::client::SendInput;
use phux_protocol::v2::server::{Done, Failure};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{self, InputVerdict, Tag};
use serde::{Deserialize, Serialize};

use super::host::Server;
use super::same;
use crate::edge::No;

/// How many are remembered.
const KEPT: usize = 512;

/// How many may wait for one block, so that one that takes nothing leaves
/// room for the others.
const WAITING: usize = 32;

/// How long a block has to say what became of it. A program that does not
/// read takes nothing for as long as it likes.
const TAKES_WITHIN: Duration = Duration::from_secs(5);

/// A client, and its number for the request.
type Waiter = (u32, u32);

/// See the [module](self).
#[derive(Debug, Default)]
pub(super) struct Sent(VecDeque<One>);

#[derive(Debug)]
struct One {
    operation: OperationId,
    /// Whose it is. Nobody else hears of it.
    by: PrincipalId,
    block: BlockKey,
    became: Became,
}

impl One {
    const fn is_over(&self) -> bool {
        matches!(self.became, Became::Said(_))
    }
}

#[derive(Debug)]
enum Became {
    /// The block has it and did not say yet. These want to hear.
    Waiting(Vec<Waiter>),
    Said(InputVerdict),
}

/// What is known of one that is over.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Said {
    operation: OperationId,
    by: PrincipalId,
    block: BlockKey,
    verdict: InputVerdict,
}

impl Sent {
    /// Whether one more can be remembered. For that the oldest is forgotten
    /// whose sender has its answer, of whoever has the most there. So nobody
    /// makes it forget what another may still ask about.
    fn makes_room(&mut self) -> bool {
        if self.0.len() < KEPT {
            return true;
        }
        let mut each = HashMap::<&PrincipalId, usize>::new();
        for one in self.0.iter().filter(|one| one.is_over()) {
            *each.entry(&one.by).or_default() += 1;
        }
        let most = each.into_iter().max_by_key(|(_, count)| *count);
        let most = most.map(|(by, _)| by);
        let is_theirs = |one: &One| one.is_over() && Some(&one.by) == most;
        let oldest = self.0.iter().position(is_theirs);
        oldest.and_then(|at| self.0.remove(at)).is_some()
    }

    /// Whether someone waits to hear what became of one.
    pub(super) fn is_waited_for(&self) -> bool {
        let mut all = self.0.iter();
        all.any(|one| matches!(one.became, Became::Waiting(_)))
    }

    /// All of them, for the next server process. It can't tell what became of
    /// one that its block did not say yet.
    pub(super) fn all(&self) -> impl Iterator<Item = Said> + '_ {
        self.0.iter().map(|one| Said {
            operation: one.operation,
            by: one.by.clone(),
            block: one.block,
            verdict: match &one.became {
                Became::Waiting(_) => InputVerdict::Unknown,
                Became::Said(verdict) => verdict.clone(),
            },
        })
    }

    pub(super) fn remember(&mut self, all: Vec<Said>) {
        self.0.extend(all.into_iter().take(KEPT).map(|said| One {
            operation: said.operation,
            by: said.by,
            block: said.block,
            became: Became::Said(said.verdict),
        }));
    }
}

fn no_reader(agent: &str) -> No {
    let why = format!("the agent it was for, {agent}, does not read there now; nothing was typed");
    No::new(ErrorCode::PreconditionFailed, "no_reader", why)
}

impl Server {
    /// Carry out `SEND_INPUT`. The answer follows once the block said what
    /// became of it.
    pub(super) fn send_input(&mut self, client: u32, ask: SendInput) -> Result<(), No> {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let block = self.seen_block(one, ask.block)?.key;
        let operation = OperationId::from_bytes(*ask.operation.as_bytes());
        let by = one.caller.actor.principal.clone();
        let waiter = (client, ask.request_id);
        if self.sent_before((operation, &by, block), waiter)? {
            return Ok(());
        }
        self.is_still(block, ask.run)?;
        let format = self.takes(block, ask.input.format.as_str())?;
        let for_reader = match ask.for_reader {
            Some(agent) => self.for_reader(block, agent)?,
            None => None,
        };
        if let Some(no) = self.held_from(block, client) {
            return Err(no);
        }
        if self.waiting_for(block) >= WAITING || !self.sent.makes_room() {
            let why = "too much input waits to be taken";
            return Err(No::new(ErrorCode::ResourceExhausted, "busy", why));
        }
        let input = creator::Input {
            format,
            body: ask.input.bytes.into(),
            act: same::act(ask.act),
            operation: Some(operation),
            quiet_ms: ask.quiet_ms,
            for_reader,
        };
        let waiting = self.registry.input(block, input);
        let waiting =
            waiting.map_err(|why| No::new(ErrorCode::PreconditionFailed, "away", why.why))?;
        self.sent.0.push_back(One {
            operation,
            by,
            block,
            became: Became::Waiting(vec![waiter]),
        });
        let (Some(waiting), Some(host)) = (waiting, self.host()) else {
            self.became(operation, &InputVerdict::Unknown);
            return Ok(());
        };
        tokio::task::spawn_local(async move {
            let said = tokio::time::timeout(TAKES_WITHIN, waiting).await;
            // Late, or its creator went away with it.
            let verdict = said.ok().and_then(Result::ok);
            let verdict = verdict.unwrap_or(InputVerdict::Unknown);
            host.with(|server, _| server.became(operation, &verdict));
        });
        Ok(())
    }

    /// Whether this was sent already. Its sender then hears what became of it.
    fn sent_before(
        &mut self,
        (operation, by, block): (OperationId, &PrincipalId, BlockKey),
        waiter: Waiter,
    ) -> Result<bool, No> {
        let mut all = self.sent.0.iter_mut();
        let Some(one) = all.find(|one| one.operation == operation) else {
            return Ok(false);
        };
        if (&one.by, one.block) != (by, block) {
            let why = "other input had this id";
            return Err(No::new(ErrorCode::InvalidCommand, "id_used", why));
        }
        match &mut one.became {
            Became::Waiting(waiting) => waiting.push(waiter),
            Became::Said(verdict) => {
                let verdict = verdict.clone();
                self.say_became(waiter, (operation, block), &verdict);
            }
        }
        Ok(true)
    }

    /// Refuse what was typed for another run than the one that is there, as by a
    /// client that was away meanwhile.
    fn is_still(&self, block: BlockKey, meant: Option<RunId>) -> Result<(), No> {
        let Some(meant) = meant else {
            return Ok(());
        };
        let run = self.known.block(block).and_then(|block| block.run.as_ref());
        if run.is_some_and(|run| run.id.0 == meant.0) {
            return Ok(());
        }
        let why = "another program is there now; nothing was typed";
        Err(No::new(ErrorCode::PreconditionFailed, "other_run", why))
    }

    /// The input format a client named, if the block takes it.
    fn takes(&self, block: BlockKey, format: &str) -> Result<Tag, No> {
        let flavor = self.registry.flavor_of(block);
        let flavor = flavor.ok_or_else(|| self.nothing_of(block))?;
        let mut formats = flavor.input.iter();
        let format = formats.find(|one| one.as_str() == format).cloned();
        format.ok_or_else(|| {
            let why = "that block takes no such input";
            No::new(ErrorCode::InvalidCommand, "no_input", why)
        })
    }

    /// What the creator of `block` must look at itself before it takes input
    /// for `agent`. Nothing, when the block is that agent.
    fn for_reader(&self, block: BlockKey, agent: String) -> Result<Option<String>, No> {
        let flavor = self.registry.flavor_of(block);
        let flavor = flavor.ok_or_else(|| self.nothing_of(block))?;
        if flavor.knows_reader {
            return Ok(Some(agent));
        }
        if !flavor.facts.converses {
            let why = "nobody can say there which agent reads it, so nothing was sent";
            return Err(No::new(ErrorCode::Unsupported, "not_supported", why));
        }
        let detail = self.registry.status(block).detail;
        let is = detail
            .as_ref()
            .and_then(|detail| detail.get("agent")?.as_str());
        if is == Some(agent.as_str()) {
            Ok(None)
        } else {
            Err(no_reader(&agent))
        }
    }

    fn waiting_for(&self, block: BlockKey) -> usize {
        let waits = |one: &&One| one.block == block && matches!(one.became, Became::Waiting(_));
        self.sent.0.iter().filter(waits).count()
    }

    fn became(&mut self, operation: OperationId, verdict: &InputVerdict) {
        let mut all = self.sent.0.iter_mut();
        let Some(one) = all.find(|one| one.operation == operation) else {
            return;
        };
        let block = one.block;
        let was = std::mem::replace(&mut one.became, Became::Said(verdict.clone()));
        if let Became::Waiting(waiting) = was {
            for waiter in waiting {
                self.say_became(waiter, (operation, block), verdict);
            }
        }
    }

    /// Why a block took nothing. One that has ended never will, so nobody is to
    /// try again until it is started.
    fn not_taken(&self, block: BlockKey) -> No {
        let run = self.known.block(block).and_then(|block| block.run.as_ref());
        let (reason, why) = if run.is_some_and(|run| run.state == RunState::Ended) {
            ("ended", "what ran there has ended, so nothing was typed")
        } else {
            let why = "there was no room for it, or someone had just typed";
            ("not_taken", why)
        };
        No::new(ErrorCode::PreconditionFailed, reason, why)
    }

    fn say_became(
        &self,
        waiter: Waiter,
        (operation, block): (OperationId, BlockKey),
        verdict: &InputVerdict,
    ) {
        let (client, request_id) = waiter;
        let operation = Some(phux_protocol::v2::OperationId::from_bytes(
            *operation.as_bytes(),
        ));
        let no = match verdict {
            InputVerdict::Taken => {
                return self.say(
                    client,
                    Done {
                        request_id,
                        operation,
                    },
                );
            }
            InputVerdict::Refused { why } => No::new(ErrorCode::InvalidCommand, "refused", why),
            InputVerdict::NotTaken => self.not_taken(block),
            InputVerdict::NoReader { name } => no_reader(name),
            InputVerdict::Unknown => No {
                outcome: Failure::Unknown,
                ..No::new(
                    ErrorCode::InternalError,
                    "unknown",
                    "nobody can tell whether it arrived",
                )
            },
        };
        self.say(client, no.failed(Some(request_id), operation));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_makes_it_forget_what_another_sent() {
        let phone = PrincipalId::Credential("phone".to_owned());
        let one = |n: u16, by: &PrincipalId| {
            let mut id = [0; 16];
            id[..2].copy_from_slice(&n.to_be_bytes());
            One {
                operation: OperationId::from_bytes(id),
                by: by.clone(),
                block: BlockKey::from_bytes([1; 16]),
                became: Became::Said(InputVerdict::Taken),
            }
        };
        let mut sent = Sent::default();
        sent.0.push_back(one(0, &phone));
        for n in 1..=1000 {
            assert!(sent.makes_room());
            sent.0.push_back(one(n, &PrincipalId::Owner));
        }
        assert_eq!(sent.0.len(), KEPT);
        assert_eq!(sent.0[0].by, phone);
        for one in &mut sent.0 {
            one.became = Became::Waiting(Vec::new());
        }
        assert!(!sent.makes_room(), "each of them is still waited for");
    }
}
