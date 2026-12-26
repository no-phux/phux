//! `SEND_INPUT`: input from someone who does not watch the block.
//!
//! What became of each is remembered by its operation, so a sender that did
//! not hear the answer can ask with the same one and nothing goes in twice.

use std::collections::VecDeque;

use phux_core::OperationId;
use phux_core::block::BlockKey;
use phux_protocol::v2::client::SendInput;
use phux_protocol::v2::server::{Done, Failure};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{self, InputVerdict, Tag};

use super::asks::not_found;
use super::host::Server;
use super::same;
use crate::edge2::No;

/// How many are remembered.
const KEPT: usize = 512;

/// A client, and its number for the request.
type Waiter = (u32, u32);

/// See the [module](self).
#[derive(Debug, Default)]
pub(super) struct Sent(VecDeque<One>);

#[derive(Debug)]
struct One {
    operation: OperationId,
    block: BlockKey,
    became: Became,
}

#[derive(Debug)]
enum Became {
    /// The block has it and did not say yet. These want to hear.
    Waiting(Vec<Waiter>),
    Said(InputVerdict),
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
        let waiter = (client, ask.request_id);
        if self.sent_before(operation, block, waiter)? {
            return Ok(());
        }
        let format = self.takes(block, ask.input.format.as_str())?;
        if let Some(no) = self.held_from(block, client) {
            return Err(no);
        }
        if self.sent.0.len() >= KEPT && !self.forget_one_sent() {
            let why = "too much input waits to be taken";
            return Err(No::new(ErrorCode::ResourceExhausted, "busy", why));
        }
        let input = creator::Input {
            format,
            body: ask.input.bytes.into(),
            act: same::act(ask.act),
            operation: Some(operation),
            quiet_ms: ask.quiet_ms,
        };
        let waiting = self.registry.input(block, input);
        let waiting =
            waiting.map_err(|why| No::new(ErrorCode::InvalidCommand, "not_taken", why.why))?;
        self.sent.0.push_back(One {
            operation,
            block,
            became: Became::Waiting(vec![waiter]),
        });
        let (Some(waiting), Some(host)) = (waiting, self.host()) else {
            self.became(operation, &InputVerdict::Unknown);
            return Ok(());
        };
        tokio::task::spawn_local(async move {
            let verdict = waiting.await.unwrap_or(InputVerdict::Unknown);
            host.with(|server, _| server.became(operation, &verdict));
        });
        Ok(())
    }

    /// Whether this was sent already. Its sender then hears what became of it.
    fn sent_before(
        &mut self,
        operation: OperationId,
        block: BlockKey,
        waiter: Waiter,
    ) -> Result<bool, No> {
        let mut all = self.sent.0.iter_mut();
        let Some(one) = all.find(|one| one.operation == operation) else {
            return Ok(false);
        };
        if one.block != block {
            let why = "other input had this id";
            return Err(No::new(ErrorCode::InvalidCommand, "id_used", why));
        }
        match &mut one.became {
            Became::Waiting(waiting) => waiting.push(waiter),
            Became::Said(verdict) => {
                let verdict = verdict.clone();
                self.say_became(waiter, operation, &verdict);
            }
        }
        Ok(true)
    }

    /// The input format a client named, if the block takes it.
    fn takes(&self, block: BlockKey, format: &str) -> Result<Tag, No> {
        let flavor = self.registry.flavor_of(block);
        let flavor = flavor.ok_or_else(|| not_found("the creator of that block"))?;
        let mut formats = flavor.input.iter();
        let format = formats.find(|one| one.as_str() == format).cloned();
        format.ok_or_else(|| {
            let why = "that block takes no such input";
            No::new(ErrorCode::InvalidCommand, "no_input", why)
        })
    }

    /// Forget the oldest whose sender has its answer.
    fn forget_one_sent(&mut self) -> bool {
        let is_over = |one: &One| matches!(one.became, Became::Said(_));
        let oldest = self.sent.0.iter().position(is_over);
        oldest.and_then(|at| self.sent.0.remove(at)).is_some()
    }

    fn became(&mut self, operation: OperationId, verdict: &InputVerdict) {
        let mut all = self.sent.0.iter_mut();
        let Some(one) = all.find(|one| one.operation == operation) else {
            return;
        };
        let was = std::mem::replace(&mut one.became, Became::Said(verdict.clone()));
        if let Became::Waiting(waiting) = was {
            for waiter in waiting {
                self.say_became(waiter, operation, verdict);
            }
        }
    }

    fn say_became(&self, waiter: Waiter, operation: OperationId, verdict: &InputVerdict) {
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
            InputVerdict::NotTaken => {
                let why = "there was no room for it, or someone had just typed";
                No::new(ErrorCode::PreconditionFailed, "not_taken", why)
            }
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
