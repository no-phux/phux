//! `phux resource`: what a block is, what it declares, and
//! when its run has ended.
//!
//! The JSON keeps a 1.x field where the fact is the same, and adds the
//! [`BlockRow`] every other 2.0 command writes. What cannot be done yet is
//! refused, never skipped.

mod around;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_client::blocks::{BlockRow, LinkError, same};
use phux_client::deadline::Deadline;
use phux_core::block::BlockKey;
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::CREATOR;
use phux_protocol::v2::{self as wire, Change, LeftWhy, Outcome};
use phux_protocol::wire::frame::ErrorCode;
use serde::Serialize;

use around::Around;
pub(super) use around::ports;

use super::aim::row_from_here;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, LIST, Refusal, Server, codes, no_execution, without};
use crate::commands::attach::far;
use crate::commands::resource::ports_line;
use crate::commands::{ResourceAction, ResourceArgs};
use crate::exit_codes::EXIT_WAIT_TIMEOUT;

const SCHEMA: u32 = 1;

pub(super) async fn run(mut server: Server, args: ResourceArgs) -> Done {
    match args.action {
        ResourceAction::List { session } => list(&mut server, &session).await,
        ResourceAction::Execution(_) => Err(no_execution()),
        ResourceAction::Show { target, .. } => show(&mut server, target.as_deref()).await,
        ResourceAction::Methods { target, .. } => methods(&mut server, &target).await,
        ResourceAction::Wait {
            timeout,
            after,
            target,
            ..
        } => {
            let instead = "leave it out: one that has ended already is told at once";
            without(&[("--after", after.is_some(), instead)])?;
            wait(&mut server, &target, timeout).await
        }
    }
}

async fn list(server: &mut Server, session: &str) -> Done {
    let key: wire::SessionKey = session.parse().map_err(|_| {
        Refusal::new(
            codes::CLI_ERROR,
            "invalid session key",
            "Use the full key from `phux ls --json`.",
            EXIT_USAGE,
        )
    })?;
    let host = server.host().await?;
    let line = host.sessions.iter().find(|line| line.session.key == key);
    let line = line.ok_or_else(|| {
        let message = format!("there is no session `{session}`");
        Refusal::new(codes::NO_SUCH_TARGET, message, LIST, EXIT_FAILURE)
    })?;
    server.watch(line).await?;
    let name = line.session.name.clone();
    let view = server.view()?;
    let rows = rows_of(view);
    let listed: Vec<_> = rows
        .into_iter()
        .map(|block| listed(&name, key, &block))
        .collect();
    Ok(crate::output::json(&listed))
}

fn rows_of(view: &phux_client_core::blocks::SessionView) -> Vec<BlockRow> {
    let here = view.tabs().flat_map(|tab| tab.layout.leaves());
    let rest = view.detached().into_iter().map(|block| block.key);
    here.flat_map(|stack| stack.blocks().to_vec())
        .chain(rest)
        .map(|key| row_from_here(view, key))
        .collect()
}

fn listed(session_name: &str, key: wire::SessionKey, block: &BlockRow) -> serde_json::Value {
    serde_json::json!({
        "schema_version": SCHEMA,
        "resource": block.id,
        "session": key.to_string(),
        "name": block.name,
        "kind": kind(block),
        "terminal_id": alias_number(block.at.as_deref()),
        "session_name": session_name,
        "block": block,
    })
}

/// The word 1.x has for a terminal, whatever was started in it. Any other
/// block is what its creator calls it.
fn kind(block: &BlockRow) -> Option<&str> {
    let is_terminal = block.creator.as_deref() == Some(CREATOR);
    is_terminal
        .then_some("terminal")
        .or(block.flavor.as_deref())
}

fn alias_number(at: Option<&str>) -> Option<u32> {
    at?.strip_prefix('@')?.parse().ok()
}

async fn show(server: &mut Server, target: Option<&str>) -> Done {
    let found = server.own_or_read(target).await?;
    let block = server.row(&found).await?;
    let session = session_name(server, found.session).await?;
    let around = around::read(server, &found).await?;
    let doc = shown(&block, session.as_deref(), around);
    if server.json {
        return Ok(crate::output::json(&doc));
    }
    print_show(&doc);
    Ok(ExitCode::SUCCESS)
}

async fn session_name(
    server: &mut Server,
    key: wire::SessionKey,
) -> Result<Option<String>, Refusal> {
    let host = server.host().await?;
    let line = host.sessions.iter().find(|line| line.session.key == key);
    Ok(line.map(|line| line.session.name.clone()))
}

#[derive(Debug, Serialize)]
struct Shown<'a> {
    schema_version: u32,
    resource: String,
    kind: Option<&'a str>,
    session: Option<&'a str>,
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<&'a str>,
    lifecycle: Option<&'static str>,
    exit: Option<ExitDoc>,
    #[serde(flatten)]
    around: Around,
    block: &'a BlockRow,
}

fn shown<'a>(block: &'a BlockRow, session: Option<&'a str>, around: Around) -> Shown<'a> {
    Shown {
        schema_version: SCHEMA,
        resource: block.at.clone().unwrap_or_else(|| block.id.clone()),
        kind: kind(block),
        session,
        title: &block.title,
        cwd: block.directory.as_deref(),
        lifecycle: lifecycle(block.state),
        exit: exit_of(block),
        around,
        block,
    }
}

fn lifecycle(state: &str) -> Option<&'static str> {
    match state {
        "running" | "starting" | "stopping" => Some("running"),
        "ended" => Some("exited"),
        _ => None,
    }
}

#[derive(Debug, Serialize)]
struct ExitDoc {
    status: Option<i32>,
    signal: Option<i32>,
}

fn exit_of(block: &BlockRow) -> Option<ExitDoc> {
    let outcome = block.outcome.as_ref()?;
    Some(ExitDoc {
        status: outcome.code,
        signal: outcome.signal,
    })
}

fn print_show(doc: &Shown<'_>) {
    outln!("resource: {}", doc.resource);
    if let Some(kind) = doc.kind {
        outln!("kind: {kind}");
    }
    if let Some(session) = doc.session {
        outln!("session: {session}");
    }
    outln!("title: {}", doc.title);
    outln!("state: {}", doc.block.state);
    outln!("notify: {}", doc.block.notices.replace('_', "-"));
    if let Some(exit) = &doc.exit {
        outln!("exit: {}", describe_exit(exit));
    }
    if let Some(typist) = &doc.around.last_typed_by {
        outln!("last typed by: {typist}");
    }
    if let Some(line) = doc.around.ports.as_deref().and_then(ports_line) {
        outln!("{line}");
    }
}

fn describe_exit(exit: &ExitDoc) -> String {
    match (exit.status, exit.signal) {
        (Some(status), _) => format!("status {status}"),
        (None, Some(signal)) => format!("signal {signal}"),
        (None, None) => "status unknown".to_owned(),
    }
}

async fn methods(server: &mut Server, target: &str) -> Done {
    let found = server.block(target).await?;
    let block = server.row(&found).await?;
    let flavor = server.declared(&found).await?;
    let flavor = flavor.ok_or_else(|| {
        let message = "its creator has not said what it can do";
        Refusal::new(codes::NO_SUCH_TARGET, message, "", EXIT_FAILURE)
    })?;
    let methods: Vec<_> = flavor
        .methods
        .iter()
        .map(|method| method_doc(method))
        .collect();
    let doc = serde_json::json!({
        "schema_version": SCHEMA,
        "resource": block.at.clone().unwrap_or_else(|| block.id.clone()),
        "kind": kind(&block),
        "block": block,
        "methods": methods,
    });
    if server.json {
        return Ok(crate::output::json(&doc));
    }
    for method in &methods {
        let state = method.reason.map_or_else(
            || "available".to_owned(),
            |why| format!("unavailable ({why})"),
        );
        outln!(
            "{:<28}{:<12}{:<22}{state}",
            method.name,
            method.effect,
            method.verb
        );
    }
    Ok(ExitCode::SUCCESS)
}

impl Server {
    /// What the creator of a block says its kind can do and shows. `None`: it
    /// has not said.
    pub(super) async fn declared(
        &mut self,
        of: &wire::Match,
    ) -> Result<Option<wire::Kept<wire::Flavor>>, Refusal> {
        let creators = self.link.creators().await?;
        let mut creators = creators.iter();
        let creator = creators.find(|one| one.name.as_str() == of.made_by.creator.as_str());
        let declared = creator.and_then(|one| one.declared.as_ref());
        let flavor = of.made_by.flavor.as_str();
        Ok(declared.and_then(|declared| flavor_named(declared, flavor).cloned()))
    }
}

fn flavor_named<'a>(
    declared: &'a wire::Declaration,
    name: &str,
) -> Option<&'a wire::Kept<wire::Flavor>> {
    declared.flavors.iter().find(|flavor| {
        flavor.name.as_str() == name
            || flavor
                .other_names
                .iter()
                .any(|other| other.as_str() == name)
    })
}

#[derive(Debug, Serialize)]
struct MethodDoc {
    name: String,
    effect: &'static str,
    verb: String,
    mutating: bool,
    dangerous: bool,
    available: bool,
    reason: Option<&'static str>,
}

fn method_doc(method: &wire::MethodSpec) -> MethodDoc {
    let effect = effect_name(&method.effect);
    let available = may_use(method);
    MethodDoc {
        name: method.name.clone(),
        effect,
        verb: verb_label(method),
        mutating: effect != "read",
        dangerous: effect == "dangerous",
        available,
        reason: (!available).then_some("not_allowed"),
    }
}

const fn effect_name(effect: &wire::Open<wire::Effect>) -> &'static str {
    match effect.known() {
        Some(wire::Effect::Read) => "read",
        Some(wire::Effect::Write) => "write",
        _ => "dangerous",
    }
}

/// This connection is the owner's, who holds every verb this build knows. A
/// verb it does not know cannot be held, so the method is not for this caller.
fn may_use(method: &wire::MethodSpec) -> bool {
    method.need.verbs.iter().all(|verb| verb.known().is_some())
}

/// The verbs that asking for `method` takes.
pub(crate) fn verb_label(method: &wire::MethodSpec) -> String {
    let mut verbs = Vec::new();
    for verb in &method.need.verbs {
        let Some(verb) = verb.known() else {
            continue;
        };
        verbs.push(kinds_verb(*verb));
    }
    if effect_name(&method.effect) != "read" {
        verbs.push(Verb::Input);
    }
    let set = Verbs::of(&verbs);
    if set.is_empty() {
        return "none".to_owned();
    }
    set.iter().map(Verb::name).collect::<Vec<_>>().join("+")
}

const fn kinds_verb(verb: wire::Verb) -> Verb {
    match verb {
        wire::Verb::Inventory => Verb::Inventory,
        wire::Verb::Observe => Verb::Observe,
        wire::Verb::Create => Verb::Create,
        wire::Verb::Bind => Verb::Bind,
        wire::Verb::Input => Verb::Input,
        wire::Verb::Signal => Verb::Signal,
        wire::Verb::Organize => Verb::Organize,
        wire::Verb::Terminate => Verb::Terminate,
    }
}

async fn wait(
    server: &mut Server,
    target: &str,
    timeout: Option<crate::commands::duration::DurationArg>,
) -> Done {
    let started = Instant::now();
    let deadline = Deadline::new(timeout.map(|time| Duration::from_secs(time.secs_ceil())));
    let found = match server.block(target).await {
        Ok(found) => found,
        Err(refusal) if refusal.err.code == codes::NO_SUCH_TARGET => {
            return Ok(finish(server.json, &Waited::gone(target, started)));
        }
        Err(refusal) => return Err(refusal),
    };
    let key = same::<BlockKey>(&found.block.block).map_err(LinkError::from)?;
    let session = same(&found.session).map_err(LinkError::from)?;
    // Listen first, then read: an end between the two is in the read.
    if let Err(why) = server.link.watch(session).await {
        if is_missing(&why) {
            return Ok(finish(server.json, &Waited::gone(target, started)));
        }
        return Err(why.into());
    }
    let ended = await_end(server, &found, key, deadline).await?;
    let block = server.row(&found).await.ok();
    let waited = Waited::of(&found, ended, block, started);
    Ok(finish(server.json, &waited))
}

fn is_missing(why: &LinkError) -> bool {
    matches!(why, LinkError::Refused(failed) if failed.code == ErrorCode::NotFound)
}

async fn await_end(
    server: &mut Server,
    found: &wire::Match,
    key: BlockKey,
    deadline: Deadline,
) -> Result<End, Refusal> {
    let run = server.run_in(found);
    if let Some(end) = look(server, key) {
        return Ok(end);
    }
    loop {
        if deadline.expired() {
            return Ok(End::TimedOut);
        }
        let next = server.link.next();
        match deadline.run(next).await {
            None => return Ok(End::TimedOut),
            Some(Err(why)) if is_missing(&why) => return Ok(End::Gone),
            // The next server has what still runs, or says how it ended.
            Some(Err(why)) if why.is_lost() => match deadline.run(server.again()).await {
                None => return Ok(End::TimedOut),
                Some(Err(refusal)) if refusal.err.code == codes::NO_SUCH_TARGET => {
                    return Ok(End::Gone);
                }
                Some(again) => again?,
            },
            Some(Err(why)) => return Err(why.into()),
            Some(Ok(message)) => {
                if let Some(exit) = end_of(&message, key) {
                    return Ok(End::Left(exit));
                }
            }
        }
        // A restart ended it, and another runs there now.
        if server.is_after(found, run) {
            let (status, signal) = (None, None);
            return Ok(End::Left(ExitDoc { status, signal }));
        }
        if let Some(end) = look(server, key) {
            return Ok(end);
        }
    }
}

/// How its run ended, when that also took the block away.
fn end_of(message: &ToClient, key: BlockKey) -> Option<ExitDoc> {
    let ToClient::EventSent(event) = message else {
        return None;
    };
    let Change::BlockGone { block, left, .. } = event.event.change.known()? else {
        return None;
    };
    if block.as_bytes() != key.as_bytes() {
        return None;
    }
    let LeftWhy::Ended { outcome } = left.as_deref()?.why.known()? else {
        return None;
    };
    let (status, signal) = match outcome.known() {
        Some(Outcome::Exited { code }) => (Some(*code), None),
        Some(Outcome::Signaled { signal }) => (None, Some(*signal)),
        _ => (None, None),
    };
    Some(ExitDoc { status, signal })
}

fn look(server: &Server, key: BlockKey) -> Option<End> {
    if server.link.mirror().is_gone() {
        return Some(End::Gone);
    }
    let view = server.link.mirror().view()?;
    // The read has landed. A block that is not in it has gone.
    let Some(block) = view.block(key) else {
        return Some(End::Gone);
    };
    let ended = block
        .run
        .as_ref()
        .is_some_and(|run| !run.state.may_be_running());
    ended.then_some(End::Exited)
}

enum End {
    Exited,
    /// This is all there is of it: its block has gone too, or runs another.
    Left(ExitDoc),
    Gone,
    TimedOut,
}

struct Waited {
    resource: String,
    outcome: &'static str,
    exit: Option<ExitDoc>,
    took_ms: u64,
    block: Option<BlockRow>,
    code: u8,
}

impl Waited {
    fn gone(target: &str, started: Instant) -> Self {
        Self {
            resource: far::as_written(target),
            outcome: "gone",
            exit: None,
            took_ms: waited_ms(started),
            block: None,
            code: EXIT_FAILURE,
        }
    }

    fn of(found: &wire::Match, end: End, block: Option<BlockRow>, started: Instant) -> Self {
        let resource = far::from_here(found.alias.0).to_string();
        let (outcome, code, exit) = match end {
            End::Exited => ("exited", 0, block.as_ref().and_then(exit_of)),
            End::Left(exit) => ("exited", 0, Some(exit)),
            End::Gone => ("gone", EXIT_FAILURE, None),
            End::TimedOut => ("timed_out", EXIT_WAIT_TIMEOUT, None),
        };
        Self {
            resource,
            outcome,
            exit,
            took_ms: waited_ms(started),
            block,
            code,
        }
    }
}

fn waited_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn finish(json: bool, waited: &Waited) -> ExitCode {
    if json {
        let doc = serde_json::json!({
            "schema_version": SCHEMA,
            "resource": waited.resource,
            "outcome": waited.outcome,
            "exit": waited.exit,
            "waited_ms": waited.took_ms,
            "block": waited.block,
        });
        let code = crate::output::json(&doc);
        if code != ExitCode::SUCCESS {
            return code;
        }
        return ExitCode::from(waited.code);
    }
    match waited.outcome {
        "exited" => {
            let how = waited
                .exit
                .as_ref()
                .map_or_else(|| "status unknown".to_owned(), describe_exit);
            outln!("{} exited: {how}", waited.resource);
        }
        "gone" => error!("{} is gone", waited.resource),
        _ => error!("resource wait timed out after {}ms", waited.took_ms),
    }
    ExitCode::from(waited.code)
}
