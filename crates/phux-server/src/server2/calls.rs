//! Methods a creator declares for its blocks: `BLOCK_READ` and `BLOCK_CALL`.
//!
//! What was declared is checked here, before the creator hears of it: that
//! there is such a method, whether it only reads, whether it has to be
//! confirmed, and whether someone else alone may type now.

use std::time::Duration;

use phux_core::OperationId;
use phux_core::block::{BlockKey, Opaque};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{BlockCall, BlockRead, Target};
use phux_protocol::v2::server::{BlockResult, Failure};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{CallFailed, Effect, MethodSpec};

use super::asks::{not_found, not_yet};
use super::host::{Server, owner};
use crate::creators::Method;
use crate::edge2::No;

/// What a creator gets beyond the time its method has, to say itself that it
/// took too long.
const SLACK: Duration = Duration::from_millis(500);

/// One use of a method, as it was asked for.
#[derive(Debug)]
pub(super) struct Use {
    request_id: u32,
    to: Target,
    method: String,
    args: wire::Opaque,
    /// None for one that only reads.
    operation: Option<wire::OperationId>,
    is_confirmed: bool,
    within_ms: Option<u32>,
}

impl From<BlockRead> for Use {
    fn from(ask: BlockRead) -> Self {
        Self {
            request_id: ask.request_id,
            to: *ask.to,
            method: ask.method,
            args: ask.args,
            operation: None,
            is_confirmed: false,
            within_ms: None,
        }
    }
}

impl From<BlockCall> for Use {
    fn from(ask: BlockCall) -> Self {
        Self {
            request_id: ask.request_id,
            to: *ask.to,
            method: ask.method,
            args: ask.args,
            operation: Some(ask.operation),
            is_confirmed: ask.confirm == Some(true),
            within_ms: ask.within_ms,
        }
    }
}

/// Whether it may be asked for in this way.
fn fits(spec: &MethodSpec, ask: &Use) -> Result<(), No> {
    let name = &spec.name;
    let no = |reason, why| Err(No::new(ErrorCode::InvalidCommand, reason, why));
    match (spec.effect, ask.operation) {
        (Effect::Read, Some(_)) => no("only_reads", format!("{name} is read, not called")),
        (Effect::Write | Effect::Dangerous, None) => {
            no("not_a_read", format!("{name} does more than read"))
        }
        (Effect::Dangerous, Some(_)) if !ask.is_confirmed => no(
            "not_confirmed",
            format!("{name} can't be undone and has to be confirmed"),
        ),
        _ => Ok(()),
    }
}

impl Server {
    /// Carry out `BLOCK_READ` or `BLOCK_CALL`.
    pub(super) fn use_method(&mut self, client: u32, ask: Use) -> Result<(), No> {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let block = match &ask.to {
            Target::Block(block) => self.seen_block(one, *block)?.key,
            Target::Host => return Err(not_yet("methods of the host")),
            Target::Creator(_) => return Err(not_yet("methods of a creator")),
        };
        let spec = self.method_of(block, &ask.method)?;
        fits(spec, &ask)?;
        if spec.drives
            && let Some(no) = self.held_from(block, client)
        {
            return Err(no);
        }
        let longest = Duration::from_millis(spec.timeout_ms.into()) + SLACK;
        let within = ask.within_ms.map(|ms| Duration::from_millis(ms.into()));
        let within = within.map_or(longest, |within| within.min(longest));
        let method = Method {
            name: spec.name.clone(),
            args: Opaque {
                format: ask.args.format.as_str().into(),
                bytes: ask.args.bytes,
            },
            from: owner().attribution(),
            operation: ask
                .operation
                .map(|id| OperationId::from_bytes(*id.as_bytes())),
        };
        let mut waiting = self.registry.call(block, method).map_err(failed)?;
        let Some(host) = self.host() else {
            return Ok(());
        };
        let (request_id, operation) = (ask.request_id, ask.operation);
        tokio::task::spawn_local(async move {
            let said = tokio::time::timeout(within, &mut waiting).await;
            let is_late = said.is_err();
            let result = match said {
                Ok(Ok(result)) => result.map_err(failed),
                Ok(Err(_)) => Err(lost(operation.is_none(), "its creator went away")),
                Err(_) => Err(lost(operation.is_none(), "it took too long")),
            };
            host.with(|server, _| match result {
                Ok(result) => {
                    let result = BlockResult {
                        request_id,
                        result: wire::Opaque::new(&result.format, result.bytes),
                        operation,
                    };
                    server.say(client, result);
                }
                Err(no) => server.say(client, no.failed(Some(request_id), operation)),
            });
            if is_late {
                // Still taken when it comes: it was asked for.
                drop(waiting.await);
            }
        });
        Ok(())
    }

    fn method_of(&self, block: BlockKey, name: &str) -> Result<&MethodSpec, No> {
        let flavor = self.registry.flavor_of(block);
        let flavor = flavor.ok_or_else(|| not_found("the creator of that block"))?;
        let method = flavor.method(name);
        method.ok_or_else(|| not_found("that method"))
    }
}

/// Why a creator did not do it.
fn failed(why: CallFailed) -> No {
    match why {
        CallFailed::Refused { why } => No::new(ErrorCode::InvalidCommand, "refused", why),
        CallFailed::Failed { why } => No {
            outcome: Failure::Failed,
            ..No::new(ErrorCode::InternalError, "failed", why)
        },
        CallFailed::Unknown { why } => No {
            outcome: Failure::Unknown,
            ..No::new(ErrorCode::InternalError, "unknown", why)
        },
    }
}

/// No answer came. One that only reads changed nothing all the same.
fn lost(only_reads: bool, why: &str) -> No {
    let why = why.to_owned();
    failed(if only_reads {
        CallFailed::Failed { why }
    } else {
        CallFailed::Unknown { why }
    })
}

#[cfg(test)]
mod tests {
    use phux_protocol::kinds::Verb;
    use phux_resource::creator::{Need, Repeat};

    use super::*;

    fn is_refused(effect: Effect, is_call: bool, is_confirmed: bool) -> Option<String> {
        let spec = MethodSpec {
            name: "do".parse().unwrap_or_else(|_| unreachable!("a good name")),
            effect,
            need: Need::of(&[Verb::Input]),
            drives: false,
            args_schema: None,
            result_schema: None,
            repeat: Repeat::Once,
            timeout_ms: 1,
        };
        let ask = Use {
            request_id: 1,
            to: Target::Host,
            method: "do".to_owned(),
            args: wire::Opaque::new("a/1", Vec::new()),
            operation: is_call.then(|| wire::OperationId::from_bytes([1; 16])),
            is_confirmed,
            within_ms: None,
        };
        fits(&spec, &ask).err().map(|no| no.refusal.reason)
    }

    #[test]
    fn a_method_is_used_as_it_was_declared() {
        assert_eq!(is_refused(Effect::Read, false, false), None);
        assert_eq!(is_refused(Effect::Write, true, false), None);
        assert_eq!(is_refused(Effect::Dangerous, true, true), None);
        let no = |reason: &str| Some(reason.to_owned());
        assert_eq!(is_refused(Effect::Read, true, true), no("only_reads"));
        assert_eq!(is_refused(Effect::Write, false, true), no("not_a_read"));
        assert_eq!(is_refused(Effect::Dangerous, false, true), no("not_a_read"));
        assert_eq!(
            is_refused(Effect::Dangerous, true, false),
            no("not_confirmed")
        );
    }
}
