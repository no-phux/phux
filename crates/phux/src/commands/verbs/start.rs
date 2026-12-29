//! `phux agent start`: type the line that starts an agent into
//! a shell that waits for one, and wait until the agent is seen there.
//!
//! What is typed, and what refuses it, is the same as on a 1.x one.

use std::path::Path;
use std::process::ExitCode;

use phux_client::agent::document::{AgentStartDocument, V1};
use phux_client::agent_meta::AgentMetaState;
use phux_client::send_keys::events_for;
use phux_client_core::blocks::Request;
use phux_core::block::BlockKey;
use serde_json::json;
use tokio::time::{Instant, timeout_at};

use super::agents::{One, all, watched};
use super::refusals::is_unknown;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::agent::action_flags::StartFlags;
use crate::commands::agent::start::{Plan, StartRequest, preflight, shell_available, submitted};
use crate::exit_codes::EXIT_WAIT_TIMEOUT;

pub(super) async fn run(
    mut server: Server,
    name: &str,
    flags: &StartFlags,
    args: &[String],
) -> Done {
    let timeout = flags.timeout;
    let request = StartRequest {
        name,
        kind: &flags.kind,
        integration: flags.integration.as_deref(),
        timeout: timeout.map(crate::commands::duration::DurationArg::secs_ceil),
        no_wait: flags.no_wait,
        json: server.json,
        args,
    };
    let plan = preflight(&request)?;
    let line = plan.line()?;
    let found = server.block(&flags.target).await?;
    let at = super::asks::at_of(found.alias.0);
    server.runs_lines(&found).await?;
    let others = all(&mut server).await?;
    let key = watched(&mut server, &found).await?;
    is_free(&others, key, name)?;
    server.is_in(key, &at, &plan)?;
    if !flags.force {
        let (_, availability) = server.shell_in(&found).await?;
        shell_available(&at, availability)?;
    }

    let had = server
        .view()?
        .block(key)
        .and_then(|block| block.name.clone());
    let called = Request::rename_block(key, Some(name.to_owned()));
    server.done(&called).await?;
    let started = Instant::now();
    let events = events_for(&[line, "Enter".to_owned()]);
    if let Err(why) = server.type_in(&found, &events, None, None).await {
        if !is_unknown(&why) {
            server.done(&Request::rename_block(key, had)).await?;
        }
        return Err(why);
    }
    if flags.no_wait {
        return Ok(submitted(&request, &plan, at));
    }
    let state = server.seen_there(key, &at, &plan, started).await?;
    let took = started.elapsed().as_millis();
    if !server.json {
        let (kind, state) = (&plan.kind, state.as_str());
        created!(at, "{at}\t{name}\t{kind}\t{state}\tready in {took}ms");
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&AgentStartDocument {
        schema_version: V1,
        terminal: at,
        name: name.to_owned(),
        kind: plan.kind,
        integration: plan.integration_id,
        started: true,
        ready: true,
        state: Some(state.as_str()),
        shell_check: Some(if flags.force { "skipped" } else { "at-prompt" }),
        readiness: Some(json!({ "latency_ms": u64::try_from(took).unwrap_or(u64::MAX) })),
    }))
}

/// Nothing else has the name, and no agent is there already.
fn is_free(others: &[One], key: BlockKey, name: &str) -> Result<(), Refusal> {
    let refused = |code: &'static str, message: String, remedy: &str| {
        Err(Refusal::new(code, message, remedy, EXIT_USAGE))
    };
    for one in others {
        let at = &one.report.terminal;
        if one.key == key {
            if one.is_agent && one.record.state != AgentMetaState::Unknown {
                let message = format!("{at} has an agent already, {}", one.record.name);
                let remedy = "`agent start` starts one and takes over none; name another shell";
                return refused(codes::AGENT_PANE_BUSY, message, remedy);
            }
        } else if one.record.name.eq_ignore_ascii_case(name) {
            let message = format!("'{name}' is the name of {at} already");
            let remedy = "choose another, so that `%NAME` means one block";
            return refused(codes::AGENT_NAME_TAKEN, message, remedy);
        }
    }
    Ok(())
}

impl Server {
    /// The shell is where the agent wants to run. Nobody's shell is moved.
    fn is_in(&self, key: BlockKey, at: &str, plan: &Plan) -> Result<(), Refusal> {
        let live = self.view()?.live_of(key);
        let directory = live.and_then(|live| live.status.as_ref()?.directory.clone());
        let Some(directory) = directory.filter(|dir| Path::new(dir) != plan.resolved_cwd) else {
            return Ok(());
        };
        Err(Refusal::new(
            codes::AGENT_CWD_MISMATCH,
            format!(
                "{} is to run in {}, and {at} is in {directory}",
                plan.integration_id,
                plan.resolved_cwd.display(),
            ),
            "run this from that directory, or use `phux launch`, which opens a block of its own",
            EXIT_USAGE,
        ))
    }

    /// Wait until the agent of `plan` is seen in the block and does something.
    async fn seen_there(
        &mut self,
        key: BlockKey,
        at: &str,
        plan: &Plan,
        started: Instant,
    ) -> Result<AgentMetaState, Refusal> {
        loop {
            let agent = self.agent(key, None)?;
            let agent = agent.filter(|agent| agent.state != AgentMetaState::Unknown);
            if let Some((kind, state)) = agent.and_then(|agent| Some((agent.kind?, agent.state))) {
                if phux_plugin::kind_matches(&kind, &plan.kind) {
                    return Ok(state);
                }
                let message = format!("{at} has {kind} now, and not {}", plan.kind);
                let remedy = format!("the name stays; `phux agent clear {at}` takes it back");
                return Err(Refusal::new(
                    codes::AGENT_KIND_MISMATCH,
                    message,
                    remedy,
                    EXIT_FAILURE,
                ));
            }
            match timeout_at(started + plan.timeout, self.link.next()).await {
                Ok(Err(why)) if why.is_lost() => self.again().await?,
                Ok(told) => drop(told?),
                Err(_) => {
                    let message = format!(
                        "no {} was seen in {at} after the line that starts it was typed",
                        plan.kind
                    );
                    let remedy = format!(
                        "`phux snapshot {at}` shows why; the name stays, and `phux agent clear \
                         {at}` takes it back"
                    );
                    return Err(Refusal::new(
                        codes::AGENT_START_TIMEOUT,
                        message,
                        remedy,
                        EXIT_WAIT_TIMEOUT,
                    ));
                }
            }
        }
    }
}
