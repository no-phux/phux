//! Methods that only read, asked of a block or of a creator.

use std::time::Duration;

use phux_core::block::{BlockKey, CreatorName, Opaque};
use phux_protocol::kinds::Verbs;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::BlockRead;
use phux_protocol::v2::server::{BlockResult, Failure};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{CallFailed, MethodSpec, Tag};
use tokio::sync::oneshot::Receiver;

use super::asks::{Answer, not_yet};
use super::host::{Server, owner};
use crate::creators::Method;
use crate::edge2::No;

/// Most answers one client waits for at a time.
const MOST_READS: usize = 8;

type Answered = Result<Opaque, CallFailed>;

enum Whom {
    Block(BlockKey),
    Creator(CreatorName),
}

fn creator(name: &wire::CreatorName) -> Result<CreatorName, No> {
    let name: Result<CreatorName, _> = name.as_str().parse();
    name.map_err(|why| No::new(ErrorCode::InvalidCommand, "wrong_name", why.to_string()))
}

impl Server {
    pub(super) fn block_read(&mut self, client: u32, ask: &BlockRead) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let whom = match &*ask.to {
            wire::Target::Block(at) => Whom::Block(self.seen_block(one, *at)?.key),
            wire::Target::Creator(name) => Whom::Creator(creator(name)?),
            wire::Target::Host => return Err(not_yet("methods of a host")),
        };
        let spec = self.method_of(&whom, &ask.method)?;
        may_use(spec, one.may)?;
        if one.reads >= MOST_READS || one.out.is_full() {
            let why = "this client waits for too many answers";
            return Err(No::new(ErrorCode::ResourceExhausted, "busy", why));
        }
        let within = Duration::from_millis(spec.timeout_ms.into());
        let method = Method {
            name: spec.name.clone(),
            args: args_of(&ask.args)?,
            from: owner().attribution(),
            operation: None,
        };
        let answer = match &whom {
            Whom::Block(block) => self.registry.call(*block, method),
            Whom::Creator(name) => self.registry.call_creator(name, method),
        };
        self.await_result((client, ask.request_id), within, answer.map_err(no_result)?);
        Ok(())
    }

    fn method_of(&self, whom: &Whom, name: &str) -> Result<&MethodSpec, No> {
        let spec = match whom {
            Whom::Block(block) => {
                let flavor = self.registry.flavor_of(*block);
                flavor.and_then(|flavor| flavor.method(name))
            }
            Whom::Creator(creator) => {
                let declared = self.registry.declared_by(creator);
                declared.and_then(|declared| declared.method(name))
            }
        };
        spec.ok_or_else(|| {
            let why = format!("this server does not know {name} here");
            No::new(ErrorCode::Unsupported, "no_method", why)
        })
    }

    fn await_result(
        &mut self,
        (client, request_id): (u32, u32),
        within: Duration,
        answer: Receiver<Answered>,
    ) {
        let (Some(host), Some(one)) = (self.host(), self.clients.get_mut(&client)) else {
            return;
        };
        one.reads += 1;
        tokio::task::spawn_local(async move {
            let answer = tokio::time::timeout(within, answer).await;
            let answer = match answer {
                Ok(Ok(answer)) => answer,
                Ok(Err(_)) => Err(failed("what runs it went away")),
                Err(_) => Err(failed("it took too long")),
            };
            host.with(|server, _| server.say_result((client, request_id), answer));
        });
    }

    fn say_result(&mut self, (client, request_id): (u32, u32), answer: Answered) {
        let Some(one) = self.clients.get_mut(&client) else {
            return;
        };
        one.reads -= 1;
        match answer {
            Ok(result) => one.out.say(BlockResult {
                request_id,
                result: wire::Opaque::new(&result.format, result.bytes),
                operation: None,
            }),
            Err(why) => one.out.say(no_result(why).failed(Some(request_id), None)),
        }
    }
}

/// Refuse a method to who lacks what it was declared to take.
pub(super) fn may_use(spec: &MethodSpec, may: Verbs) -> Answer {
    if spec.needs().iter().all(|verb| may.contains(verb)) {
        return Ok(());
    }
    let why = format!("you may not use {} here", spec.name);
    Err(No::new(ErrorCode::PermissionDenied, "not_allowed", why))
}

fn failed(why: &str) -> CallFailed {
    CallFailed::Failed {
        why: why.to_owned(),
    }
}

fn args_of(args: &wire::Opaque) -> Result<Opaque, No> {
    let format = Tag::new(args.format.as_str());
    let format = format
        .map_err(|why| No::new(ErrorCode::InvalidCommand, "wrong_format", why.to_string()))?;
    Ok(Opaque {
        format: format.as_str().into(),
        bytes: args.bytes.clone(),
    })
}

fn no_result(why: CallFailed) -> No {
    let (outcome, why) = match why {
        CallFailed::Refused { why } => (Failure::Refused, why),
        CallFailed::Failed { why } => (Failure::Failed, why),
        CallFailed::Unknown { why } => (Failure::Unknown, why),
    };
    No {
        outcome,
        ..No::new(ErrorCode::InvalidCommand, "no_result", why)
    }
}
