//! Explicit local-owner preparation and approval for raw archived recipes.

use crate::org_wire as ow;
use crate::runtime::commands::CommandContext;
use crate::state::ServerState;
use phux_core::{LaunchSpec, Refusal};
use phux_protocol::ids::{OperationId, ResourceKey, Revision};
use phux_protocol::native_agent::relaunch::RelaunchApproval;
use phux_protocol::wire::frame::{Command, CommandResult};
use sha2::{Digest as _, Sha256};

const INHERITED_ENV_DIGEST_DOMAIN: &[u8] = b"phux.relaunch.inherited_env.v1\0";
pub(super) const INHERITED_ENV_SHA256_FIELD: &str = "inherited_env_sha256";
pub(super) const INHERITED_ENV_COUNT_FIELD: &str = "inherited_env_count";

struct InheritedEnvBinding {
    sha256: String,
    count: usize,
}

fn digest_inherited_env(entries: &[(String, String)]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(INHERITED_ENV_DIGEST_DOMAIN);
    hasher.update((entries.len() as u64).to_le_bytes());
    for (key, value) in entries {
        hasher.update((key.len() as u64).to_le_bytes());
        hasher.update(key.as_bytes());
        hasher.update((value.len() as u64).to_le_bytes());
        hasher.update(value.as_bytes());
    }
    hex::encode(hasher.finalize())
}

fn refused(reason: impl Into<String>) -> CommandResult {
    CommandResult::Refused(ow::refusal(&Refusal::InvalidArgument {
        field: "archived_recipe",
        reason: reason.into(),
    }))
}

pub(crate) fn owner(s: &ServerState, client: crate::state::ClientId) -> bool {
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
        let document =
            serde_json::to_string(&proposal).map_err(|error| refused(error.to_string()))?;
        let carrier_bytes = r#"{"type":"approve_relaunch","approval":}"#.len();
        if document.len().saturating_add(carrier_bytes)
            > phux_protocol::native_agent::MAX_NATIVE_PAYLOAD_BYTES
        {
            return Err(CommandResult::error(
                phux_protocol::wire::frame::ErrorCode::Unsupported,
                "the complete exact raw recipe exceeds this peer's bounded approval payload; nothing was approved",
            ));
        }
        s.native_agents_mut()
            .relaunch_proposals
            .insert(ctx.client_id, proposal);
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
    if record.kind == phux_core::ResourceKind::Process {
        return Err(refused("a process requires a new explicit launch"));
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
    let inherited_binding = if let LaunchSpec::Terminal(terminal) = &mut exact
        && !terminal
            .env
            .iter()
            .any(|(key, _)| key == phux_protocol::native_agent::NATIVE_HOST_SPEC_ENV)
    {
        Some(resolve_terminal_execution(s, terminal)?)
    } else {
        None
    };
    let mut value = serde_json::to_value(exact).map_err(|error| refused(error.to_string()))?;
    if let Some(binding) = inherited_binding {
        let map = value
            .as_object_mut()
            .ok_or_else(|| refused("terminal execution must serialize as an object"))?;
        map.insert(
            INHERITED_ENV_SHA256_FIELD.to_owned(),
            serde_json::Value::String(binding.sha256),
        );
        map.insert(
            INHERITED_ENV_COUNT_FIELD.to_owned(),
            serde_json::Value::from(binding.count),
        );
    }
    Ok(value)
}

fn resolve_terminal_execution(
    s: &ServerState,
    terminal: &mut phux_core::TerminalLaunch,
) -> Result<InheritedEnvBinding, CommandResult> {
    let recipe_keys: std::collections::BTreeSet<String> =
        terminal.env.iter().map(|(key, _)| key.clone()).collect();
    let baseline = phux_terminal_api::launch::LaunchCommand::new("");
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
    let mut explicit = Vec::new();
    let mut inherited = Vec::new();
    for (key_os, value_os) in command.environment() {
        let (key, value) = (text(key_os)?, text(value_os)?);
        let from_inherited = !recipe_keys.contains(&key)
            && baseline
                .environment()
                .get(key_os)
                .is_some_and(|base_value| base_value == value_os);
        if from_inherited {
            inherited.push((key, value));
        } else {
            explicit.push((key, value));
        }
    }
    explicit.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    inherited.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    terminal.env = explicit;
    Ok(InheritedEnvBinding {
        sha256: digest_inherited_env(&inherited),
        count: inherited.len(),
    })
}

pub(super) fn launch_from_execution(
    execution: &serde_json::Value,
) -> Result<LaunchSpec, CommandResult> {
    let mut value = execution.clone();
    if let Some(map) = value.as_object_mut() {
        map.remove(INHERITED_ENV_SHA256_FIELD);
        map.remove(INHERITED_ENV_COUNT_FIELD);
    }
    serde_json::from_value::<LaunchSpec>(value).map_err(|error| refused(error.to_string()))
}

pub(in crate::runtime) fn approve(
    ctx: &CommandContext,
    approval: &RelaunchApproval,
) -> CommandResult {
    let checked = ctx.state.with(|s| {
        if !owner(s, ctx.client_id)
            || s.native_agents().relaunch_proposals.get(&ctx.client_id) != Some(approval)
        {
            return Err(refused(
                "approval was not prepared on this live local-owner connection, or its operation/content changed",
            ));
        }
        if let Some(receipt) = s.org().receipt(&ow::core_operation(&approval.operation)) {
            return Err(if matches!(
                &receipt.op,
                phux_core::Op::ResourceRelaunch { resource, expected, .. }
                    if *resource == ow::core_resource_key(&approval.resource)
                        && *expected == ow::core_revision(approval.expected)
            ) {
                CommandResult::Accepted {
                    operation: approval.operation,
                }
            } else {
                CommandResult::Refused(ow::refusal(&Refusal::DuplicateOperation))
            });
        }
        let current = proposal(
            s,
            ctx.client_id,
            approval.operation,
            approval.resource,
            approval.expected,
        )?;
        if current != *approval {
            return Err(refused(
                "approval does not match the current host, operation, revision and complete recipe",
            ));
        }
        let command = Command::ResourceRelaunch {
            operation: approval.operation,
            resource: approval.resource,
            expected: approval.expected,
        };
        if !matches!(
            crate::policy::authorize_command(s, ctx.client_id, &command),
            Ok(crate::policy::Admission::Run)
        ) {
            return Err(refused("relaunch authority is no longer current"));
        }
        launch_from_execution(&approval.execution)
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
