//! Methods a creator declares, for its blocks or for itself: `BLOCK_READ` and
//! `BLOCK_CALL`.
//!
//! What was declared is checked here, before the creator hears of it: that
//! there is such a method, whether this client may use it, whether it only reads, whether it has to be
//! confirmed, and whether someone else alone may type now.

use std::time::Duration;

use bytes::Bytes;
use phux_core::OperationId;
use phux_core::block::{BlockKey, CreatorName, Opaque, RunState};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{BlockCall, BlockRead, Target};
use phux_protocol::v2::forward::{FORWARDS, READ};
use phux_protocol::v2::server::{BlockResult, Failure};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{CallFailed, Effect, Local, MethodSpec, NamedBlock, Need, Refused};
use tokio::sync::oneshot::error::RecvError;

use super::asks::{not_allowed, not_found};
use super::audited::Deed;
use super::client::Client;
use super::forwards;
use super::host::Server;
use super::machine;
use super::rights::{On, Rights};
use crate::creators::Method;
use crate::edge2::No;

/// What a creator gets beyond the time its method has, to say itself that it
/// took too long.
const SLACK: Duration = Duration::from_millis(500);

/// Most answers that one client waits for at a time. Some stay open for long,
/// as one for each file that it shows and watches.
pub(super) const MOST_CALLS: usize = 32;

/// Whose method it is.
#[derive(Debug)]
enum Whose {
    Block(BlockKey),
    Creator(CreatorName),
    /// The machine this server runs on.
    Host,
}

impl Whose {
    /// How the audit log names it.
    fn recorded(&self) -> String {
        match self {
            Self::Block(block) => format!("resource:{block}"),
            Self::Creator(name) => name.to_string(),
            Self::Host => "host".to_owned(),
        }
    }
}

/// The result, or nothing when whoever has the method went away.
type Waiting = Local<Result<Result<Opaque, CallFailed>, RecvError>>;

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

/// Refuse a method to who lacks what it was declared to take.
fn may_use(spec: &MethodSpec, rights: &Rights, on: On<'_>) -> Result<(), No> {
    let need = Need {
        verbs: spec.needs(),
        class: spec.need.class,
    };
    rights.check(&need, on, &format!("use {} here", spec.name))
}

/// Whether it asks for the rights by itself, once it knows which block it is
/// about.
fn judges_itself(whose: &Whose, spec: &MethodSpec) -> bool {
    matches!(whose, Whose::Host) && machine::is_about_a_block(spec.name.as_str())
}

fn creator(name: &wire::CreatorName) -> Result<CreatorName, No> {
    let name: Result<CreatorName, _> = name.as_str().parse();
    name.map_err(|why| No::new(ErrorCode::InvalidCommand, "wrong_name", why.to_string()))
}

impl Server {
    /// Carry out `BLOCK_READ` or `BLOCK_CALL`.
    pub(super) fn use_method(&mut self, client: u32, ask: Use) -> Result<(), No> {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let whose = match &ask.to {
            Target::Block(block) => Whose::Block(self.seen_block(one, *block)?.key),
            Target::Creator(name) => Whose::Creator(creator(name)?),
            Target::Host => Whose::Host,
        };
        let spec = self.method_of(&whose, &ask.method)?;
        self.may_begin(one, &whose, spec, &ask)?;
        let longest = Duration::from_millis(spec.timeout_ms.into()) + SLACK;
        let within = ask.within_ms.map(|ms| Duration::from_millis(ms.into()));
        let within = within.map_or(longest, |within| within.min(longest));
        let args = Opaque {
            format: ask.args.format.as_str().into(),
            bytes: ask.args.bytes,
        };
        let method = Method {
            name: spec.name.clone(),
            names: self.named_by(one, spec, &args)?,
            args,
            from: one.caller.attribution(),
            operation: ask
                .operation
                .map(|id| OperationId::from_bytes(*id.as_bytes())),
        };
        let spec = spec.clone();
        let Some(host) = self.host() else {
            return Ok(());
        };
        let is_host = matches!(whose, Whose::Host);
        // Those keep records of their own, and one for each piece says nothing.
        let is_forward = is_host && ask.method.starts_with(FORWARDS);
        if spec.effect != Effect::Read && !is_forward {
            Deed::call(whose.recorded(), &ask.method, method.args.bytes.len()).keep(one);
        }
        let mut waiting: Waiting = match &whose {
            Whose::Block(block) => Box::pin(self.registry.call(*block, method).map_err(failed)?),
            Whose::Creator(name) => {
                let waiting = self.registry.call_creator(name, method);
                Box::pin(waiting.map_err(failed)?)
            }
            Whose::Host => {
                let (host, gone) = (host.clone(), one.gone.clone());
                Box::pin(async move {
                    let answer = machine::answer(host, client, method);
                    let left = || Err(Refused::new("its client left").into());
                    Ok(gone.run_until_cancelled(answer).await.unwrap_or_else(left))
                })
            }
        };
        let Some(one) = self.clients.get_mut(&client) else {
            return Ok(());
        };
        let is_counted = !(is_host && forwards::is_bounded(&ask.method));
        let is_news = is_host && machine::waits_for_news(&ask.method);
        one.calls += usize::from(is_counted);
        one.listens += usize::from(is_news);
        let is_carried = is_host && ask.method == READ;
        let (request_id, operation) = (ask.request_id, ask.operation);
        tokio::task::spawn_local(async move {
            let said = tokio::time::timeout(within, &mut waiting).await;
            let is_late = said.is_err();
            let result = match said {
                Ok(Ok(result)) => result.map_err(failed),
                Ok(Err(_)) => Err(lost(operation.is_none(), "its creator went away")),
                Err(_) => Err(lost(operation.is_none(), "it took too long")),
            };
            host.with(|server, _| {
                let Some(one) = server.clients.get(&client) else {
                    return;
                };
                let still = server.may_still(one, &whose, &spec);
                let result = match still {
                    Ok(()) => result,
                    Err(no) => without_words(result, operation.is_some(), no),
                };
                let Some(one) = server.clients.get_mut(&client) else {
                    return;
                };
                one.calls -= usize::from(is_counted);
                one.listens -= usize::from(is_news);
                match result {
                    Ok(result) => {
                        let result = BlockResult {
                            request_id,
                            result: wire::Opaque::new(&result.format, result.bytes),
                            operation,
                        };
                        if is_carried {
                            one.out.say_last(result);
                        } else {
                            one.out.say(result);
                        }
                    }
                    Err(no) => one.out.say(no.failed(Some(request_id), operation)),
                }
            });
            if is_late {
                // Still taken when it comes: it was asked for.
                drop(waiting.await);
            }
        });
        Ok(())
    }

    /// Refuse a use that this client has no right to, or that can't be now.
    fn may_begin(
        &self,
        one: &Client,
        whose: &Whose,
        spec: &MethodSpec,
        ask: &Use,
    ) -> Result<(), No> {
        if !judges_itself(whose, spec) {
            may_use(spec, &one.rights, self.on(whose))?;
        }
        if matches!(whose, Whose::Host) && machine::is_owners(&ask.method) && !one.rights.approves()
        {
            return Err(not_allowed("decide what waits for the owner"));
        }
        fits(spec, ask)?;
        let is_bounded = matches!(whose, Whose::Host) && forwards::is_bounded(&ask.method);
        if one.calls >= MOST_CALLS && !is_bounded {
            let why = "this client waits for too many answers";
            return Err(No::new(ErrorCode::ResourceExhausted, "busy", why));
        }
        if spec.drives
            && let Whose::Block(block) = whose
            && let Some(no) = self.held_from(*block, one.id)
        {
            return Err(no);
        }
        Ok(())
    }

    /// The block that the arguments name, if this client may do there what the
    /// method declares.
    fn named_by(
        &self,
        one: &Client,
        spec: &MethodSpec,
        args: &Opaque,
    ) -> Result<Option<NamedBlock>, No> {
        let Some(names) = &spec.names else {
            return Ok(None);
        };
        let key = names.read(args).map_err(|why| failed(why.into()))?;
        let block = self.known.block(key);
        let block = block.filter(|block| one.viewer().sees_row(block));
        let block = block.ok_or_else(|| not_found("that block"))?;
        let what = format!("use {} with that block", spec.name);
        one.rights.check(&names.need, On::Block(block), &what)?;
        Ok(Some(NamedBlock {
            block: key,
            alias: block.alias,
        }))
    }

    fn may_still(&self, one: &Client, whose: &Whose, spec: &MethodSpec) -> Result<(), No> {
        let on = self.on(whose);
        if matches!(on, On::Block(block) if !one.viewer().sees_row(block)) {
            return Err(not_found("that block"));
        }
        if judges_itself(whose, spec) {
            return Ok(());
        }
        // It began, so what the owner had to approve was approved.
        may_use(spec, &one.rights.approved(&self.known), on)
    }

    fn on(&self, whose: &Whose) -> On<'_> {
        match whose {
            Whose::Block(block) => self.known.block(*block).map_or(On::Host, On::Block),
            Whose::Creator(_) | Whose::Host => On::Host,
        }
    }

    fn method_of(&self, whose: &Whose, name: &str) -> Result<&MethodSpec, No> {
        let method = match whose {
            Whose::Block(block) => match self.registry.flavor_of(*block) {
                Some(flavor) => flavor.method(name),
                None => return Err(self.nothing_of(*block)),
            },
            Whose::Creator(creator) => {
                let declared = self.registry.declared_by(creator);
                declared.and_then(|declared| declared.method(name))
            }
            Whose::Host => machine::method(name),
        };
        // A newer client may ask for one, and shows this to a person.
        method.ok_or_else(|| {
            let why = format!("this server does not know {name} here");
            No::new(ErrorCode::NotFound, "not_found", why)
        })
    }

    /// Why nothing can be seen or asked of a block that nobody has the run of,
    /// for a person.
    pub(super) fn nothing_of(&self, block: BlockKey) -> No {
        let known = self.known.block(block);
        let run = known.and_then(|block| block.run.as_ref());
        let what = match run.map(|run| run.state) {
            None => "it was not started yet",
            Some(RunState::Starting) => "it is still starting",
            Some(RunState::Ended) => "it has ended, and nothing it showed was kept",
            Some(RunState::Failed) => "it could not be started",
            Some(_) => "the program that shows it is away",
        };
        No::new(ErrorCode::NotFound, "nothing_to_show", what)
    }
}

/// What of an answer is for a client that may not ask for it any more: of
/// what it read nothing, and of what it did whether it was done, or it would do
/// it again.
fn without_words(result: Result<Opaque, No>, is_call: bool, no: No) -> Result<Opaque, No> {
    if !is_call {
        return Err(no);
    }
    let empty = |said: Opaque| Opaque {
        bytes: Bytes::new(),
        ..said
    };
    let outcome = |said: No| No {
        outcome: said.outcome,
        ..no
    };
    result.map(empty).map_err(outcome)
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
    use phux_protocol::v2::host;
    use phux_resource::creator::Repeat;

    use super::*;
    use crate::policy::ConnectionGrant;
    use crate::policy::testing::{parse_scopes, scoped_grant};
    use crate::server2::rights::tests::a_model;

    /// A creator may ask for too little, and one that only looks still
    /// changes nothing.
    #[test]
    fn who_only_looks_calls_nothing_that_changes_something() {
        let model = a_model();
        let [looks, types] =
            [true, false].map(|looks| Rights::new(&ConnectionGrant::owner(), looks, &model));
        for (effect, is_let) in [(Effect::Read, true), (Effect::Write, false)] {
            let spec = MethodSpec {
                need: Need::of(&[Verb::Observe]),
                ..spec(effect)
            };
            assert_eq!(
                may_use(&spec, &looks, On::Host).is_ok(),
                is_let,
                "{effect:?}"
            );
            assert!(may_use(&spec, &types, On::Host).is_ok(), "{effect:?}");
        }
        assert!(may_use(&spec(Effect::Read), &looks, On::Host).is_err());
    }

    /// Files, keys and the config are the machine's, and a grant on a session
    /// gives nothing there. The search asks for each block by itself.
    #[test]
    fn a_grant_on_a_session_does_not_reach_the_machine() -> Result<(), Box<dyn std::error::Error>> {
        let model = a_model();
        let mine = [
            host::AWAKE,
            host::FILE,
            host::PUT,
            host::SSH_NEXT,
            host::AUDIT,
            host::PERMISSIONS,
            host::RELOAD,
            host::REVIEW,
            host::UPGRADE,
        ];
        let ours = format!("*@session:{}", model.intake());
        for (scope, may) in [
            (ours.as_str(), &[][..]),
            ("observe@global", &mine[..1]),
            ("observe,input@global", &mine[..4]),
            ("*@global", &mine[..]),
        ] {
            let grant = scoped_grant(&parse_scopes(&[scope]), None)?;
            let rights = Rights::new(&grant, false, &model);
            let uses = |name: &&str| {
                let spec = machine::method(name);
                spec.is_some_and(|spec| may_use(spec, &rights, On::Host).is_ok())
            };
            assert!(uses(&host::SEARCH), "{scope}");
            let let_in: Vec<_> = mine.into_iter().filter(uses).collect();
            assert_eq!(let_in, may, "{scope}");
        }
        Ok(())
    }

    fn spec(effect: Effect) -> MethodSpec {
        MethodSpec {
            name: "do".parse().unwrap_or_else(|_| unreachable!("a good name")),
            effect,
            need: Need::of(&[Verb::Input]),
            drives: false,
            names: None,
            args_schema: None,
            result_schema: None,
            repeat: Repeat::Once,
            timeout_ms: 1,
        }
    }

    #[test]
    fn who_may_not_ask_any_more_hears_only_what_was_done() {
        let said = || Opaque {
            format: "a/1".into(),
            bytes: Bytes::from_static(b"of the block"),
        };
        let late = |result, is_call| without_words(result, is_call, not_found("that block"));
        assert_eq!(late(Ok(said()), true).unwrap_or_else(|_| said()).bytes, "");
        assert!(late(Ok(said()), false).is_err());
        let why = "of the block".to_owned();
        for (why, outcome) in [
            (CallFailed::Failed { why: why.clone() }, Failure::Failed),
            (CallFailed::Unknown { why }, Failure::Unknown),
        ] {
            let no = late(Err(failed(why)), true).err();
            let no = no.map(|no| (no.outcome, no.message));
            assert_eq!(no, Some((outcome, not_found("that block").message)));
        }
    }

    fn is_refused(effect: Effect, is_call: bool, is_confirmed: bool) -> Option<String> {
        let ask = Use {
            request_id: 1,
            to: Target::Host,
            method: "do".to_owned(),
            args: wire::Opaque::new("a/1", Vec::new()),
            operation: is_call.then(|| wire::OperationId::from_bytes([1; 16])),
            is_confirmed,
            within_ms: None,
        };
        fits(&spec(effect), &ask).err().map(|no| no.refusal.reason)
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
