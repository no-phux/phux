//! What is to be done once, until it is known what became of it.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, SystemTime};

use phux_client_core::blocks::Request;
use phux_client_runtime::connection::phase;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::host::{APPROVE, ApproveAsked};
use phux_protocol::v2::server::{Failed, Failure, HelloOk, ToClient};

use super::hearing::Number;
use super::{Became, Once};
use crate::blocks::link::LinkError;
use crate::blocks::requests::json;
use crate::blocks::same::same;

/// How many inputs may be on their way to one block. The server lets 32 wait.
const ON_THE_WAY: usize = 16;

/// How long input waits for a computer that is away. Whoever typed it has long
/// looked at something else then, and so may the program.
const TYPED_FOR: Duration = Duration::from_mins(2);

/// The same for everything else. The server is sure to remember for two hours
/// what it did, and a day later nobody expects a pane to close.
const ASKED_FOR: Duration = Duration::from_hours(1);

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
    /// The first server process that has it, or may.
    to: Option<wire::InstanceId>,
    /// The number of the request on this connection.
    request: Option<u32>,
}

impl One {
    /// Whether another connection may not take it along, and what became of it.
    fn is_over(&self, hello: &HelloOk) -> Option<Became> {
        // A second time the server only knows that nothing waits any more.
        if matches!(self.what, Once::Decide { .. }) {
            return self.to.map(|_| unknown());
        }
        self.typed_into()?;
        // One that doesn't would type it into whatever is there now.
        let features = hello.features.iter().flatten();
        let minds_the_run = features.into_iter().any(|name| name == wire::FOR_RUN);
        let why = "the connection broke, and another program may be there now";
        (!minds_the_run).then(|| self.given_up(why))
    }

    /// Whether nobody waits for it any more, and what became of it.
    fn is_old(&self) -> Option<Became> {
        let (good_for, why) = match self.typed_into() {
            Some(_) => (TYPED_FOR, "it was typed too long ago for what is there now"),
            None => (ASKED_FOR, "it was asked for too long ago"),
        };
        // A clock that was set back says as little as one that went on.
        let age = self.since.elapsed().unwrap_or_else(|back| back.duration());
        (age > good_for).then(|| self.given_up(why))
    }

    /// The block, if this is input.
    const fn typed_into(&self) -> Option<wire::BlockRef> {
        match &self.what {
            Once::Input { block, .. } => Some(*block),
            _ => None,
        }
    }

    /// Write down that it did not go in, if it is input.
    fn is_refused(&self) {
        if self.typed_into().is_some() {
            phase("input_refused");
        }
    }

    /// What became of it if it is not sent any more.
    fn given_up(&self, why: &str) -> Became {
        self.to
            .map_or_else(|| Became::NotSent(why.to_owned()), |_| unknown())
    }

    /// What it means that it did not work. A server that took over from one
    /// that crashed doesn't know whether that one did it.
    fn did_not(&self, server: wire::InstanceId, became: Became) -> Became {
        if self.to.is_none_or(|to| to == server) {
            return became;
        }
        unknown()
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
            Once::Call {
                block,
                method,
                args,
            } => self.call(number, wire::Target::Block(*block), method, args.clone()),
            Once::Decide { id, approve } => {
                let asked = ApproveAsked {
                    id: id.clone(),
                    approve: *approve,
                };
                self.call(number, wire::Target::Host, APPROVE, json(&asked)?)
            }
        })
    }

    fn call(&self, number: u32, to: wire::Target, method: &str, args: wire::Opaque) -> FromClient {
        let call = ask::BlockCall {
            request_id: number,
            caller: None,
            to: Box::new(to),
            method: method.to_owned(),
            args,
            operation: self.operation,
            confirm: None,
            within_ms: None,
            asked_by: None,
        };
        call.into()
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

/// Whether it was typed for a program that is no longer there.
fn is_other_run(no: &Failed) -> bool {
    let refusal = no.refusal.as_ref();
    refusal.is_some_and(|refusal| refusal.reason == "other_run")
}

/// Why what waited behind it does not go in either. Where nobody can tell what
/// became of it, its reason is none for what surely stayed here.
fn why_behind(first: &Became) -> String {
    match first {
        Became::Refused(no) => no.message.clone(),
        Became::NotTaken(why) | Became::NotSent(why) => why.clone(),
        Became::Done(_) | Became::Unknown(_) => {
            "what was typed before it may not have gone in".to_owned()
        }
    }
}

fn unknown() -> Became {
    Became::Unknown("the connection broke before it was known whether it arrived".to_owned())
}

#[cfg(test)]
mod tests;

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

    #[cfg(test)]
    pub(super) fn typed_at(&mut self, since: SystemTime) {
        self.0.iter_mut().for_each(|one| one.since = since);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Another connection is there: everything is to be asked for again on it,
    /// but for what is over with the one before.
    pub(super) fn again(&mut self, hello: &HelloOk) -> Vec<Settled> {
        self.breaks();
        self.gives_up(BTreeMap::new(), |one| {
            one.is_old().or_else(|| one.is_over(hello))
        })
    }

    /// No connection is there: what nobody waits for any more is over.
    pub(super) fn runs_out(&mut self) -> Vec<Settled> {
        self.breaks();
        self.gives_up(BTreeMap::new(), One::is_old)
    }

    /// No connection is to come: everything is over.
    pub(super) fn ends(&mut self, why: &str) -> Vec<Settled> {
        self.gives_up(BTreeMap::new(), |one| Some(one.given_up(why)))
    }

    /// Nobody answers on the connection before any more.
    fn breaks(&mut self) {
        for one in &mut self.0 {
            one.request = None;
        }
    }

    /// Forget each one that something became of, and what is still to go into
    /// the same block after it, or into one that is `stopped`: without what was
    /// before, it may mean something else. That has the reason of the first,
    /// which is the one that helps.
    fn gives_up(
        &mut self,
        mut stopped: BTreeMap<wire::BlockRef, String>,
        what: impl Fn(&One) -> Option<Became>,
    ) -> Vec<Settled> {
        let mut over = Vec::new();
        self.0.retain(|one| {
            let into = one.typed_into();
            let behind = into.filter(|_| one.request.is_none());
            let behind = behind.and_then(|block| stopped.get(&block));
            let became = what(one).or_else(|| behind.map(|why| one.given_up(why)));
            let Some(became) = became else {
                return true;
            };
            if let Some(block) = into {
                stopped.entry(block).or_insert_with(|| why_behind(&became));
            }
            one.is_refused();
            over.push((one.operation, became));
            false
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
                if one.to.is_none() && one.typed_into().is_some() {
                    phase("input_injected");
                }
                one.request = Some(number);
                one.to.get_or_insert(server);
            }
        }
        Ok(due)
    }

    /// What this server says that became of one, and with it of what waits
    /// behind it.
    pub(super) fn hear(&mut self, message: &ToClient, server: wire::InstanceId) -> Vec<Settled> {
        let Some((one, became)) = self.settle(message) else {
            return Vec::new();
        };
        if matches!(became, Became::Done(_)) {
            return vec![(one.operation, became)];
        }
        one.is_refused();
        let stopped = one.typed_into().map(|block| (block, why_behind(&became)));
        let stopped = stopped.into_iter().collect();
        let mut over = vec![(one.operation, one.did_not(server, became))];
        over.extend(self.gives_up(stopped, |_| None));
        over
    }

    /// Take the one that the message is about, and what it says of it.
    fn settle(&mut self, message: &ToClient) -> Option<(One, Became)> {
        let (number, became) = match message {
            ToClient::Done(done) => (done.request_id, Became::Done(None)),
            ToClient::BlockResult(done) => (done.request_id, Became::Done(None)),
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
                    _ if is_other_run(no) => Became::NotSent(no.message.clone()),
                    _ => Became::Refused(Box::new(no.clone())),
                };
                (no.request_id?, became)
            }
            _ => return None,
        };
        let is_it = |one: &One| one.request == Some(number);
        let one = self.0.remove(self.0.iter().position(is_it)?)?;
        Some((one, became))
    }
}
