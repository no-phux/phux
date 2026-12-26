//! What is to be done once, until it is known what became of it.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, SystemTime};

use phux_client_core::blocks::Request;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::{Failure, ToClient};

use super::hearing::Number;
use super::{Became, Once};
use crate::blocks::link::LinkError;
use crate::blocks::same::same;

/// How many inputs may be on their way to one block. The server lets 32 wait.
const ON_THE_WAY: usize = 16;

/// How long input waits for a computer that is away. Whoever typed it has long
/// looked at something else then, and so may the program.
const TYPED_FOR: Duration = Duration::from_mins(2);

/// See the [module](self).
#[derive(Debug, Default)]
pub(super) struct Owed(VecDeque<One>);

/// What became of it, by its name.
pub(super) type Settled = (wire::OperationId, Became);

#[derive(Debug)]
struct One {
    operation: wire::OperationId,
    what: Once,
    /// A clock that goes on while the device sleeps.
    since: SystemTime,
    /// The server process that has it, or may.
    to: Option<wire::InstanceId>,
    /// The number of the request on this connection.
    request: Option<u32>,
}

impl One {
    /// Whether another connection may not take it along, and what became of it.
    fn is_over(&self, server: wire::InstanceId) -> Option<Became> {
        let is_old = self.since.elapsed().is_ok_and(|age| age > TYPED_FOR);
        match (&self.what, self.to) {
            (Once::Input { .. }, None) if is_old => Some(Became::NotSent(
                "it was typed too long ago for what is there now".to_owned(),
            )),
            // Another process may not know that it was typed.
            (Once::Input { .. }, Some(to)) if is_old || to != server => Some(unknown()),
            (Once::Answer { .. }, Some(_)) => Some(unknown()),
            _ => None,
        }
    }

    fn message(&self, number: u32) -> Result<FromClient, LinkError> {
        Ok(match &self.what {
            Once::Change(request) => change(self.operation, request, number)?,
            Once::Input {
                block,
                run,
                act,
                input,
            } => ask::SendInput {
                request_id: number,
                caller: None,
                operation: self.operation,
                block: *block,
                act: *act,
                input: input.clone(),
                quiet_ms: None,
                for_reader: None,
                run: Some(*run),
                asked_by: None,
            }
            .into(),
            Once::Answer {
                block,
                ask,
                revision,
                reply,
            } => ask::AskAnswer {
                request_id: number,
                caller: None,
                block: *block,
                ask: ask.clone(),
                revision: *revision,
                operation: self.operation,
                reply: Box::new(wire::Private(wire::Open::Known(reply.clone()))),
                asked_by: None,
            }
            .into(),
        })
    }
}

/// `APPLY`, as every client sends it.
pub(in crate::blocks) fn change(
    operation: wire::OperationId,
    request: &Request,
    number: u32,
) -> Result<FromClient, LinkError> {
    let options = request.options().iter();
    let options = options.map(|one| wire::Opaque::new(&one.format, one.bytes.clone()));
    let options: Vec<_> = options.collect();
    let apply = ask::Apply {
        request_id: number,
        caller: None,
        operation,
        op: Box::new(same(request.op())?),
        options: (!options.is_empty()).then_some(options),
        asked_by: None,
    };
    Ok(apply.into())
}

fn unknown() -> Became {
    Became::Unknown("the connection broke before it was known whether it arrived".to_owned())
}

impl Owed {
    pub(super) fn add(&mut self, operation: wire::OperationId, what: Once) {
        self.0.push_back(One {
            operation,
            what,
            since: SystemTime::now(),
            to: None,
            request: None,
        });
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Another connection is there: everything is to be asked for again on it,
    /// but for what is over with the one before.
    pub(super) fn again(&mut self, server: wire::InstanceId) -> Vec<Settled> {
        let mut over = Vec::new();
        self.0.retain_mut(|one| {
            one.request = None;
            let became = one.is_over(server);
            let stays = became.is_none();
            over.extend(became.map(|became| (one.operation, became)));
            stays
        });
        over
    }

    /// What to send now, in the order in which it was asked for.
    pub(super) fn due(
        &mut self,
        server: wire::InstanceId,
        number: Number<'_>,
    ) -> Result<Vec<FromClient>, LinkError> {
        let mut on_the_way: BTreeMap<_, usize> = BTreeMap::new();
        let mut due = Vec::new();
        for one in &mut self.0 {
            if let Once::Input { block, .. } = &one.what {
                let ahead = on_the_way.entry(*block).or_default();
                *ahead += 1;
                if *ahead > ON_THE_WAY {
                    continue;
                }
            }
            if one.request.is_none() {
                let number = number();
                due.push(one.message(number)?);
                (one.request, one.to) = (Some(number), Some(server));
            }
        }
        Ok(due)
    }

    /// What came of one of them, if this says it.
    pub(super) fn hear(&mut self, message: &ToClient) -> Option<Settled> {
        let (number, became) = match message {
            ToClient::Done(done) => (done.request_id, Became::Done(None)),
            ToClient::AppliedOk(done) => {
                let applied = Became::Done(Some(done.applied.clone()));
                (done.request_id, applied)
            }
            ToClient::Answered(said) => {
                let why = || said.why.clone().unwrap_or_default();
                let became = match said.verdict {
                    wire::Verdict::Taken => Became::Done(None),
                    wire::Verdict::Refused => Became::NotTaken(why()),
                    wire::Verdict::TooLate => Became::NotTaken(
                        "someone answered first, or the question is another one now".to_owned(),
                    ),
                    _ => Became::Unknown(why()),
                };
                (said.request_id, became)
            }
            ToClient::Failed(no) => {
                let became = match no.outcome {
                    Some(Failure::Unknown) => Became::Unknown(no.message.clone()),
                    _ => Became::Refused(Box::new(no.clone())),
                };
                (no.request_id?, became)
            }
            _ => return None,
        };
        let is_it = |one: &One| one.request == Some(number);
        let one = self.0.remove(self.0.iter().position(is_it)?)?;
        Some((one.operation, became))
    }
}
