//! A pane `phux launch` started from an enabled integration, restored
//! through that integration's current template.
//!
//! An integration with no caller-supplied fresh id (`OpenCode`, Codex, omp)
//! records no provenance at launch: its id is known only once the agent
//! opens an `AgentSession` under the pane. That record outlives a restart,
//! so a relaunch resumes the session it names. Only the inert native id
//! comes from the store; argv always comes from the current template, the
//! rule `archive export` follows for the same sessions.

use phux_core::{LaunchSpec, Refusal, Resource, ResourceKind, TerminalLaunch};
use phux_plugin::LaunchMode;
use phux_protocol::wire::frame::RebootAction;

use crate::state::ServerState;

/// An admitted recipe, with the words `phux restore --dry-run` shows for it.
pub(super) type Admitted = (LaunchSpec, String, RebootAction);

/// The integration launch `record` resumes or restarts, a refusal that says
/// why its reported session cannot resume, or `None` when no enabled
/// integration claims the pane.
pub(super) fn launched(
    s: &ServerState,
    record: &Resource,
    launch: &TerminalLaunch,
) -> Option<Result<Admitted, Refusal>> {
    if launch.restore.is_some() {
        return None;
    }
    let cwd = launch.relaunch_cwd()?;
    let config = phux_config::loader::config_path();
    // A known conversation that cannot be resumed is not a new conversation.
    if let Some((provider, native_id)) = reported_session(s, record) {
        return Some(resume(&config, launch, cwd, provider, native_id));
    }
    fresh(&config, launch, cwd).map(Ok)
}

/// The provider and native id of the newest `AgentSession` under `record`
/// that reported one.
fn reported_session<'a>(s: &'a ServerState, record: &Resource) -> Option<(&'a str, &'a str)> {
    s.org()
        .resources()
        .filter(|child| {
            child.kind == ResourceKind::AgentSession && child.provenance.parent == Some(record.key)
        })
        .filter_map(|child| match child.launch.as_ref() {
            Some(LaunchSpec::Agent(agent)) => Some((
                child.activation.as_ref().map(|a| a.started),
                agent.provider.as_str(),
                agent.native_id.as_deref()?,
            )),
            _ => None,
        })
        .max_by_key(|(started, ..)| *started)
        .map(|(_, provider, native_id)| (provider, native_id))
}

fn resume(
    config: &std::path::Path,
    launch: &TerminalLaunch,
    cwd: &std::path::Path,
    provider: &str,
    native_id: &str,
) -> Result<Admitted, Refusal> {
    let refused = |why: String| Refusal::InvalidArgument {
        field: "archived_recipe",
        reason: format!("its {provider} session {native_id} cannot resume: {why}"),
    };
    let resolved = phux_plugin::resolve_launch_for_kind(
        config,
        None,
        provider,
        &[],
        cwd,
        LaunchMode::Terminal,
    )
    .map_err(|err| refused(err.to_string()))?;
    let native_env = resolved
        .session_identity
        .as_ref()
        .filter(|policy| policy.supports_native_restore())
        .ok_or_else(|| {
            refused(format!(
                "integration {} declares no session resume",
                resolved.integration_id
            ))
        })?
        .native_env
        .clone();
    let mut admitted = launch.clone();
    admitted.argv = resolved
        .resume_argv(native_id)
        .map_err(|err| refused(err.to_string()))?;
    admitted.cwd = Some(resolved.cwd);
    admitted.env = vec![(native_env, native_id.to_owned())];
    admitted.last_cwd = None;
    admitted.resume = None;
    let action = format!("resume {} session {native_id}", resolved.integration_id);
    Ok((LaunchSpec::Terminal(admitted), action, RebootAction::Agent))
}

/// The agent never reported a session: start the integration whose current
/// template the pane was launched from again, fresh, in its directory.
/// Archived extra arguments and environment are not carried.
fn fresh(
    config: &std::path::Path,
    launch: &TerminalLaunch,
    cwd: &std::path::Path,
) -> Option<Admitted> {
    let resolved = phux_plugin::list_launchable(config, LaunchMode::Terminal)
        .ok()?
        .iter()
        .filter_map(|item| {
            phux_plugin::resolve_launch(
                config,
                &item.integration_id,
                &[],
                cwd,
                LaunchMode::Terminal,
            )
            .ok()
        })
        .filter(|resolved| !resolved.argv.is_empty() && launch.argv.starts_with(&resolved.argv))
        .max_by_key(|resolved| resolved.argv.len())?;
    let action = format!(
        "start {} fresh: it reported no session to resume",
        resolved.integration_id
    );
    let mut admitted = launch.clone();
    admitted.argv = resolved.argv;
    admitted.cwd = Some(resolved.cwd);
    admitted.env.clear();
    admitted.last_cwd = None;
    admitted.resume = None;
    Some((LaunchSpec::Terminal(admitted), action, RebootAction::Fresh))
}
