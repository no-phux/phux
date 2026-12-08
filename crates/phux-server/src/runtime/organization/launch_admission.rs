//! Archived intent is inert until a current host template or an exact owner decision admits it.
use crate::org_wire as ow;
use crate::runtime::commands::CommandContext;
use crate::state::ServerState;
use phux_core::{LaunchSpec, Refusal};
use phux_protocol::ids::{OperationId, ResourceKey, Revision};
use phux_protocol::native_agent::relaunch::RelaunchApproval;
use phux_protocol::wire::frame::{Command, CommandResult};

fn refused(reason: impl Into<String>) -> CommandResult {
    CommandResult::Refused(ow::refusal(&Refusal::InvalidArgument {
        field: "archived_recipe",
        reason: reason.into(),
    }))
}

fn owner(s: &ServerState, client: crate::state::ClientId) -> bool {
    s.clients()
        .peer_identity(client)
        .is_some_and(|peer| peer.transport == phux_protocol::policy::TransportType::UnixSocket)
        && s.connection_grant(client).is_some_and(|grant| {
            grant.is_owner()
                && grant.kind() == phux_core::actor::PrincipalKind::Human
                && grant.on_behalf_of().is_none()
                && grant.revocation().is_none()
        })
        && s.bearer_admission(client).is_none()
}

pub(in crate::runtime) fn prepare(
    ctx: &CommandContext,
    operation: OperationId,
    resource: ResourceKey,
    expected: Revision,
) -> CommandResult {
    let prepared = ctx.state.with_mut(|s| {
        let proposal = proposal(s, ctx.client_id, operation, resource, expected)?;
        let document = serde_json::to_string(&proposal).map_err(|error| refused(error.to_string()))?;
        let carrier_bytes = r#"{"type":"approve_relaunch","approval":}"#.len();
        if document.len().saturating_add(carrier_bytes) > phux_protocol::native_agent::MAX_NATIVE_PAYLOAD_BYTES {
            return Err(CommandResult::error(phux_protocol::wire::frame::ErrorCode::Unsupported,
                "the complete exact raw recipe exceeds this peer's bounded approval payload; nothing was approved"));
        }
        s.native_agents_mut().relaunch_proposals.insert(ctx.client_id, proposal);
        Ok::<_, CommandResult>(document)
    });
    match prepared {
        Ok(document) => {
            CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(document))
        }
        Err(error) => error,
    }
}

fn proposal(
    s: &ServerState,
    client: crate::state::ClientId,
    operation: OperationId,
    resource: ResourceKey,
    expected: Revision,
) -> Result<RelaunchApproval, CommandResult> {
    if !owner(s, client) {
        return Err(refused(
            "raw recipe approval requires the non-delegated local owner socket",
        ));
    }
    let record = s
        .org()
        .resource(&ow::core_resource_key(&resource))
        .ok_or_else(|| refused("archived target is missing"))?;
    if record.revision != ow::core_revision(expected) {
        return Err(CommandResult::Refused(ow::refusal(&Refusal::Conflict {
            current: record.revision,
        })));
    }
    let launch = record
        .launch
        .as_ref()
        .ok_or_else(|| refused("target has no saved recipe"))?;
    let recipe = serde_json::to_value(launch).map_err(|error| refused(error.to_string()))?;
    let execution = execution(s, launch)?;
    let activation =
        serde_json::to_value(&record.activation).map_err(|error| refused(error.to_string()))?;
    Ok(RelaunchApproval {
        instance: *s.idspace.instance().as_bytes(),
        operation,
        resource,
        expected,
        activation,
        recipe,
        execution,
    })
}

fn execution(s: &ServerState, launch: &LaunchSpec) -> Result<serde_json::Value, CommandResult> {
    let mut exact = launch.clone();
    if let LaunchSpec::Terminal(terminal) = &mut exact
        && !terminal
            .env
            .iter()
            .any(|(key, _)| key == phux_protocol::native_agent::NATIVE_HOST_SPEC_ENV)
    {
        let command = crate::runtime::apps::terminal::launch::spec_command(s, terminal);
        let text = |value: &std::ffi::OsStr| {
            value.to_str().map(str::to_owned).ok_or_else(|| {
                refused("raw approval cannot display non-UTF-8 executable input losslessly")
            })
        };
        terminal.argv = command
            .get_argv()
            .iter()
            .map(|value| text(value))
            .collect::<Result<_, _>>()?;
        terminal.cwd = command.get_cwd().map(std::path::PathBuf::from);
        terminal.last_cwd = None;
        terminal.env = command
            .environment()
            .iter()
            .map(|(key, value)| Ok((text(key)?, text(value)?)))
            .collect::<Result<_, CommandResult>>()?;
    }
    serde_json::to_value(exact).map_err(|error| refused(error.to_string()))
}

pub(in crate::runtime) fn approve(
    ctx: &CommandContext,
    approval: &RelaunchApproval,
) -> CommandResult {
    let checked = ctx.state.with(|s| {
        if !owner(s, ctx.client_id) || s.native_agents().relaunch_proposals.get(&ctx.client_id) != Some(approval) {
            return Err(refused("approval was not prepared on this live local-owner connection, or its operation/content changed"));
        }
        if let Some(receipt) = s.org().receipt(&ow::core_operation(&approval.operation)) {
            return Err(if matches!(&receipt.op, phux_core::Op::ResourceRelaunch { resource, expected, .. }
                if *resource == ow::core_resource_key(&approval.resource) && *expected == ow::core_revision(approval.expected)) {
                CommandResult::Accepted { operation: approval.operation }
            } else {
                CommandResult::Refused(ow::refusal(&Refusal::DuplicateOperation))
            });
        }
        let current = proposal(s, ctx.client_id, approval.operation, approval.resource, approval.expected)?;
        if current != *approval { return Err(refused("approval does not match the current host, operation, revision and complete recipe")); }
        let command = Command::ResourceRelaunch { operation: approval.operation, resource: approval.resource, expected: approval.expected };
        if !matches!(crate::policy::authorize_command(s, ctx.client_id, &command), Ok(crate::policy::Admission::Run)) {
            return Err(refused("relaunch authority is no longer current"));
        }
        serde_json::from_value::<LaunchSpec>(approval.execution.clone()).map_err(|error| refused(error.to_string()))
    });
    let launch = match checked {
        Ok(launch) => launch,
        Err(error) => return error,
    };
    if let Some(result) = crate::runtime::commands::native_agent::claim_approved_relaunch(
        ctx,
        approval.operation,
        &approval.resource,
        approval.expected,
    ) {
        return result;
    }
    crate::state::org_operation::relaunch_admitted(
        &ctx.state,
        ctx.client_id,
        phux_core::Command {
            operation: ow::core_operation(&approval.operation),
            op: phux_core::Op::ResourceRelaunch {
                resource: ow::core_resource_key(&approval.resource),
                expected: ow::core_revision(approval.expected),
                launch: Some(launch),
            },
        },
        &ctx.root_token,
    )
}

pub(super) fn relaunch_op(
    s: &ServerState,
    operation: OperationId,
    resource: ResourceKey,
    expected: Revision,
) -> Result<phux_core::Op, Refusal> {
    if let Some(receipt) = s.org().receipt(&ow::core_operation(&operation)) {
        return match &receipt.op {
            phux_core::Op::ResourceRelaunch {
                resource: target,
                expected: revision,
                ..
            } if *target == ow::core_resource_key(&resource)
                && *revision == ow::core_revision(expected) =>
            {
                Ok(receipt.op.clone())
            }
            _ => Err(Refusal::DuplicateOperation),
        };
    }
    terminal(
        s,
        &ow::core_resource_key(&resource),
        ow::core_revision(expected),
    )
    .map(|launch| phux_core::Op::ResourceRelaunch {
        resource: ow::core_resource_key(&resource),
        expected: ow::core_revision(expected),
        launch,
    })
}

/// Only current template data supplies executable argv. Archived environment
/// additions are raw executable intent and need their own owner decision.
pub(super) fn terminal(
    s: &ServerState,
    resource: &phux_core::ResourceKey,
    expected: phux_core::Revision,
) -> Result<Option<LaunchSpec>, Refusal> {
    let Some(record) = s.org().resource(resource) else {
        return Ok(None);
    };
    if record.revision != expected {
        return Ok(None);
    }
    let Some(launch) = relaunchable(record) else {
        return Ok(None);
    };
    admit(s, record, launch).map(|(spec, _)| Some(spec))
}

/// The saved Terminal recipe of a record a relaunch may start now.
fn relaunchable(record: &phux_core::Resource) -> Option<&phux_core::TerminalLaunch> {
    if record.activation.as_ref().is_some_and(|activation| {
        activation.state.is_current() || activation.state == phux_core::ExecState::Lost
    }) {
        return None;
    }
    match record.launch.as_ref() {
        Some(LaunchSpec::Terminal(launch)) => Some(launch),
        _ => None,
    }
}

/// What a relaunch of `record` starts, and the words for it; else why not.
fn admit(
    s: &ServerState,
    record: &phux_core::Resource,
    launch: &phux_core::TerminalLaunch,
) -> Result<integration::Admitted, Refusal> {
    match terminal_recipe(s, launch) {
        Ok(spec) => {
            let action = action(launch, &spec);
            Ok((spec, action))
        }
        Err(refusal) => integration::launched(s, record, launch).unwrap_or(Err(refusal)),
    }
}

/// `phux restore --dry-run`'s words for an admitted recipe.
fn action(launch: &phux_core::TerminalLaunch, spec: &LaunchSpec) -> String {
    let LaunchSpec::Terminal(admitted) = spec else {
        return "relaunch".to_owned();
    };
    if admitted.argv.is_empty() {
        return "shell".to_owned();
    }
    let provenance = launch
        .restore
        .as_deref()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(bytes).ok());
    let field = |name: &str| {
        provenance
            .as_ref()
            .and_then(|value| value.get(name))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    if let (Some(integration), Some(native_id)) = (field("integration_id"), field("native_id")) {
        return format!("resume {integration} session {native_id}");
    }
    let resumed = |record: Option<&phux_core::ProgramResume>| record.is_some_and(|r| r.tried);
    if resumed(admitted.program_resume.as_deref()) && !resumed(launch.program_resume.as_deref()) {
        return format!("resume: {}", phux_core::escape_command(&admitted.argv));
    }
    format!("run: {}", phux_core::escape_command(&admitted.argv))
}

/// The [`phux_protocol::wire::frame::RESTORE_PLAN_KEY`] document: what a
/// relaunch of each Terminal would do now, computed by the same admission a
/// relaunch runs so `phux restore --dry-run` and `phux restore` agree.
pub(in crate::runtime) fn restore_plan(s: &ServerState) -> Vec<u8> {
    let mut plan = serde_json::Map::new();
    for record in s.org().resources() {
        let Some(launch) = relaunchable(record) else {
            continue;
        };
        let entry = match admit(s, record, launch) {
            Ok((_, action)) => serde_json::json!({ "action": action }),
            Err(refusal) => serde_json::json!({ "refused": refusal.to_string() }),
        };
        plan.insert(record.key.to_string(), entry);
    }
    serde_json::to_vec(&plan).unwrap_or_else(|_| b"{}".to_vec())
}

fn terminal_recipe(
    s: &ServerState,
    launch: &phux_core::TerminalLaunch,
) -> Result<LaunchSpec, Refusal> {
    let deny = || {
        Refusal::InvalidArgument { field: "archived_recipe", reason:
        "no current trusted host template admits this recipe; inspect and explicitly approve its exact content on the local owner socket".into() }
    };
    let uid = rustix::process::geteuid().as_raw();
    let mut admitted = launch.clone();
    if uid_changed(launch, uid) {
        admitted.program_resume = None;
    }
    if let Some(bytes) = &launch.restore {
        let provenance: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| deny())?;
        let integration = provenance
            .get("integration_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(deny)?;
        let plugin = provenance
            .get("plugin_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(deny)?;
        let native_id = provenance
            .get("native_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(deny)?;
        let cwd = launch.relaunch_cwd().ok_or_else(deny)?;
        let resolved = phux_plugin::resolve_launch(
            &phux_config::loader::config_path(),
            integration,
            &[],
            cwd,
            phux_plugin::LaunchMode::Terminal,
        )
        .map_err(|_| deny())?;
        if resolved.plugin_id != plugin {
            return Err(deny());
        }
        admitted.argv = resolved.resume_argv(native_id).map_err(|_| deny())?;
        admitted.cwd = Some(resolved.cwd);
        let expected_env = vec![(
            resolved
                .session_identity
                .as_ref()
                .ok_or_else(deny)?
                .native_env
                .clone(),
            native_id.to_owned(),
        )];
        if !launch.env.is_empty() && launch.env != expected_env {
            return Err(deny());
        }
        admitted.env = expected_env;
        admitted.last_cwd = None;
        admitted.resume = None;
    } else if let Some(spec) = program_resume_launch(s, &admitted, uid) {
        return Ok(spec);
    } else if let Some(resume) = admitted.resume.as_ref() {
        if !launch.env.is_empty() {
            return Err(deny());
        }
        if !resume.is_valid() {
            return Err(deny());
        }
        admitted.argv = s
            .config()
            .restore
            .resume_argv(&resume.app, &resume.token)
            .ok_or_else(deny)?;
        admitted.resume = None;
    } else {
        return shell_recipe(s, launch, admitted).ok_or_else(deny);
    }
    Ok(LaunchSpec::Terminal(admitted))
}

/// A plain shell pane: the current shell template, another listed interactive
/// shell, or a shell after a resume that was already tried. `None` is a refusal.
fn shell_recipe(
    s: &ServerState,
    launch: &phux_core::TerminalLaunch,
    mut admitted: phux_core::TerminalLaunch,
) -> Option<LaunchSpec> {
    let mut shell = phux_terminal_api::launch::default_shell_command(
        s.config().shell.as_str(),
        s.config().login_shell,
    );
    phux_terminal_api::launch::apply_term(&mut shell, s.config().term.as_str());
    let current_argv = shell.get_argv();
    let same_shell = launch.argv.is_empty()
        || (launch.argv.len() == current_argv.len()
            && launch
                .argv
                .iter()
                .zip(current_argv)
                .all(|(saved, current)| std::ffi::OsStr::new(saved) == current.as_os_str()));
    let current_env = launch
        .env
        .iter()
        .all(|(key, value)| shell.get_env(key) == Some(std::ffi::OsStr::new(value)));
    let already_tried = launch.program_resume.as_ref().is_some_and(|record| {
        record.tried
            && launch.argv == record.argv
            && launch.env.iter().all(|pair| record.env.contains(pair))
    });
    if already_tried {
        admitted.argv.clear();
        admitted.env.clear();
        return Some(LaunchSpec::Terminal(admitted));
    }
    if !same_shell
        && listed_shell(
            &launch.argv,
            &std::fs::read_to_string("/etc/shells").unwrap_or_default(),
        )
    {
        // Another interactive shell is a session, not a one-shot command:
        // keep its argv, never its saved environment.
        admitted.env.clear();
        return Some(LaunchSpec::Terminal(admitted));
    }
    if !same_shell || !current_env {
        return None;
    }
    // The current host's shell template owns these defaults. Retain the
    // semantic template, not its archived executable or injected environment.
    admitted.argv.clear();
    admitted.env.clear();
    Some(LaunchSpec::Terminal(admitted))
}

/// A trusted, allowlisted, not-yet-tried OSC 7577 record, launched as argv
/// with no shell and its recorded `[restore] program-env` variables. Anything
/// else falls through; it is not a refusal.
fn program_resume_launch(
    s: &ServerState,
    launch: &phux_core::TerminalLaunch,
    uid: u32,
) -> Option<LaunchSpec> {
    if !s.config().restore.program_resume || uid == 0 {
        return None;
    }
    let record = launch.program_resume.as_deref()?;
    if !record.is_valid() || !record.trusted || record.tried || record.uid != uid {
        return None;
    }
    if !s.config().restore.trusts_program(&record.argv) {
        return None;
    }
    let cwd = record.cwd.as_ref().filter(|dir| dir.is_dir())?;
    let mut admitted = launch.clone();
    admitted.argv.clone_from(&record.argv);
    admitted.cwd = Some(cwd.clone());
    admitted.last_cwd = None;
    // Only variables the current config still names, whatever the store says.
    let names = s.config().restore.program_env_names();
    admitted.env = record
        .env
        .iter()
        .filter(|(name, _)| names.contains(&name.as_str()))
        .cloned()
        .collect();
    admitted.resume = None;
    let mut next = record.clone();
    next.tried = true;
    admitted.program_resume = Some(Box::new(next));
    Some(LaunchSpec::Terminal(admitted))
}

/// Whether `argv` is one program listed in `shells` (the text of
/// `/etc/shells`) followed by nothing but login or interactive flags. A bare
/// name matches a listed path's file name.
fn listed_shell(argv: &[String], shells: &str) -> bool {
    let Some((program, flags)) = argv.split_first() else {
        return false;
    };
    flags
        .iter()
        .all(|flag| matches!(flag.as_str(), "-l" | "--login" | "-i"))
        && shells
            .lines()
            .map(str::trim)
            .filter(|listed| listed.starts_with('/'))
            .any(|listed| {
                listed == program
                    || (!program.contains('/')
                        && std::path::Path::new(listed).file_name()
                            == Some(std::ffi::OsStr::new(program)))
            })
}

fn uid_changed(launch: &phux_core::TerminalLaunch, uid: u32) -> bool {
    launch
        .program_resume
        .as_ref()
        .is_some_and(|record| record.uid != uid)
}

mod integration;

#[cfg(test)]
mod tests;
