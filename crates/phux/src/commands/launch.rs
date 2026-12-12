use std::path::PathBuf;
use std::process::ExitCode;

use phux_config::integration::LaunchWorkingDirectory;
use phux_config::loader as config_loader;
use phux_config::socket::default_socket_path;
use phux_plugin::{LaunchError, LaunchMode, ResolvedLaunch};
use phux_protocol::ids::GroupId;
use phux_protocol::wire::frame::{FrameKind, SpawnResult};

use crate::commands::agent::{PreparedAgentSession, prepare_for_launch};
use crate::commands::spawn::{
    dispatch_spawn, dispatch_spawn_placed, owner_pane, report_spawn_error,
};
use crate::commands::{SpawnSplit, json_err};
use crate::output::quoted;

mod native;

/// `phux launch` — resolve a named agent integration
/// template from an enabled plugin and spawn a pane running its `[launch]`
/// command.
pub(crate) fn run(
    crate::commands::LaunchArgs {
        integration,
        list,
        print,
        acp,
        session,
        json,
        target,
        split,
        ratio,
        cwd,
        extra,
    }: crate::commands::LaunchArgs,
    socket: Option<PathBuf>,
) -> ExitCode {
    let mode = if acp {
        LaunchMode::Native
    } else {
        LaunchMode::Terminal
    };
    let session = session.as_deref();
    let json = json.json;
    let extra = extra.as_slice();
    let config_path = config_loader::config_path();
    if list {
        return run_list(&config_path, mode, json);
    }
    if session.is_some() && mode == LaunchMode::Terminal {
        return json_err::Refusal::new(
            json_err::codes::USAGE_ERROR,
            "--session works only with --acp",
            "to start it beside a pane instead: `phux launch INTEGRATION --target SESSION`",
            crate::exit_codes::EXIT_USAGE,
        )
        .emit(json);
    }
    let Some(integration) = integration else {
        return json_err::Refusal::new(
            json_err::codes::USAGE_ERROR,
            "launch requires an INTEGRATION name (or --list)",
            "`phux launch --list` names the integrations enabled plugins provide",
            crate::exit_codes::EXIT_USAGE,
        )
        .emit(json);
    };
    let workspace_cwd = match cwd {
        Some(dir) => dir,
        None => match std::env::current_dir() {
            Ok(dir) => dir,
            Err(err) => {
                return json_err::Refusal::new(
                    json_err::codes::IO,
                    format!("launch could not read the current directory: {err}"),
                    "pass `-c DIR`, or run from a directory that still exists",
                    crate::exit_codes::EXIT_FAILURE,
                )
                .emit(json);
            }
        },
    };
    let resolved = match phux_plugin::resolve_launch(
        &config_path,
        &integration,
        extra,
        &workspace_cwd,
        mode,
    ) {
        Ok(resolved) => resolved,
        Err(err) => return report_launch_error(json, &err),
    };
    if mode == LaunchMode::Native {
        if print {
            return print_resolved(&resolved, &resolved.argv, json);
        }
        return native::spawn(&resolved, session, socket.as_deref(), json);
    }
    let prepared = match prepare_for_launch(&resolved) {
        Ok(prepared) => prepared,
        Err(err) => {
            error!("could not prepare agent session: {err}");
            return ExitCode::FAILURE;
        }
    };
    let argv = prepared
        .as_ref()
        .map_or(&resolved.argv, |session| &session.argv);
    if print {
        return print_resolved(&resolved, argv, json);
    }
    spawn_resolved(
        &resolved,
        prepared.as_ref(),
        socket,
        json,
        target,
        split,
        ratio,
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_resolved(
    resolved: &ResolvedLaunch,
    prepared: Option<&PreparedAgentSession>,
    socket: Option<PathBuf>,
    json: bool,
    target: Option<String>,
    split: SpawnSplit,
    ratio: f32,
) -> ExitCode {
    let argv = prepared.map_or(&resolved.argv, |session| &session.argv);
    let env = prepared.map(|session| {
        session
            .env
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    });
    let agent_session = match prepared.map(|session| session.record.encode()).transpose() {
        Ok(record) => record,
        Err(err) => {
            error!("could not encode agent session provenance: {err}");
            return ExitCode::FAILURE;
        }
    };
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let request_id = 1u32;
    // With no target it joins the pane it was started from.
    let owner = match target {
        Some(_) => None,
        None => crate::environment::own_terminal_id_on(&socket_path)
            .and_then(|own| owner_pane(&socket_path, own)),
    };
    let frame = spawn_resource_frame(
        request_id,
        argv.clone(),
        resolved.cwd.display().to_string(),
        env,
        agent_session,
        owner,
    );
    let result = match target {
        Some(target) => dispatch_spawn_placed(
            &socket_path,
            frame,
            request_id,
            "launch",
            &target,
            split,
            ratio,
            prepared.map(|session| &session.record),
            json,
        ),
        None => dispatch_spawn(
            &socket_path,
            &frame,
            "launch",
            prepared.map(|session| &session.record),
            json,
        ),
    };
    match result {
        Ok(SpawnResult::Ok(terminal_id)) => print_launched(resolved, argv, &terminal_id, json),
        Ok(SpawnResult::Err(err)) => report_spawn_error(json, &err),
        // `SpawnResult` is `#[non_exhaustive]`: a kind with no arm here is a
        // vocabulary this client does not have, i.e. version skew.
        Ok(_) => {
            error!(
                "{}",
                phux_client::explain::unexpected_reply("SPAWN_RESOURCE")
            );
            ExitCode::FAILURE
        }
        Err(code) => code,
    }
}

fn run_list(config_path: &std::path::Path, mode: LaunchMode, json: bool) -> ExitCode {
    let integrations = match phux_plugin::list_launchable(config_path, mode) {
        Ok(integrations) => integrations,
        Err(err) => return report_launch_error(json, &err),
    };
    if json {
        let items: Vec<_> = integrations
            .iter()
            .map(|item| {
                let native_detail = native::availability(item);
                serde_json::json!({
                    "integration": item.integration_id,
                    "plugin": item.plugin_id,
                    "display_name": item.display_name,
                    "kind": item.kind,
                    // The detection slug from `[agent_identity]` — the value
                    // `phux agent start --kind` resolves against — as
                    // distinct from the category `kind` above. Additive.
                    "agent_kind": item.agent_identity.as_ref()
                        .and_then(|identity| identity.kind.clone()),
                    "native": item.native.is_some(),
                    "native_available": item.native.is_some() && native_detail.is_none(),
                    "native_detail": native_detail,
                })
            })
            .collect();
        let payload = serde_json::json!({ "schema_version": 1, "integrations": items });
        return crate::output::json(&payload);
    }
    if integrations.is_empty() {
        outln!("No agent integrations available. {GET_INTEGRATIONS}");
        return ExitCode::SUCCESS;
    }
    let mut table = crate::human::Table::new(&["INTEGRATION", "NAME", "PLUGIN"]);
    for item in &integrations {
        let name = item.display_name.as_deref().unwrap_or(&item.integration_id);
        table.row([item.integration_id.as_str(), name, item.plugin_id.as_str()]);
    }
    table.print();
    ExitCode::SUCCESS
}

fn print_resolved(resolved: &ResolvedLaunch, argv: &[String], json: bool) -> ExitCode {
    if json {
        let payload = serde_json::json!({
            "schema_version": 1,
            "integration": resolved.integration_id,
            "plugin": resolved.plugin_id,
            "cwd": resolved.cwd.display().to_string(),
            "working_directory": working_directory_slug(resolved.working_directory),
            "argv": argv,
            "native": resolved.native.as_ref().map(|native| serde_json::json!({
                "backend": native.backend.as_str(), "provider": native.provider,
            })),
        });
        return crate::output::json(&payload);
    }
    outln!("{} ({})", resolved.integration_id, resolved.plugin_id);
    outln!("  cwd: {}", resolved.cwd.display());
    outln!("  argv: {}", argv.join(" "));
    ExitCode::SUCCESS
}

fn print_launched(
    resolved: &ResolvedLaunch,
    argv: &[String],
    terminal_id: &phux_protocol::ids::ResourceId,
    json: bool,
) -> ExitCode {
    let selector = phux_client::selector::format_terminal_id(terminal_id);
    let id = match terminal_id {
        phux_protocol::ids::ResourceId::Local { id }
        | phux_protocol::ids::ResourceId::Satellite { id, .. } => *id,
    };
    if json {
        let payload = serde_json::json!({
            "schema_version": 1,
            "terminal_id": id,
            "integration": resolved.integration_id,
            "plugin": resolved.plugin_id,
            "argv": argv,
        });
        return crate::output::json(&payload);
    }
    created!(
        selector,
        "Launched {} in pane {selector}. Next: `phux agent show {selector}`.",
        resolved.integration_id
    );
    ExitCode::SUCCESS
}

const fn working_directory_slug(dir: LaunchWorkingDirectory) -> &'static str {
    match dir {
        LaunchWorkingDirectory::Workspace => "workspace",
        LaunchWorkingDirectory::PluginRoot => "plugin-root",
    }
}

/// One `SPAWN_RESOURCE` for the default group. The file keeps a single
/// `FrameKind::` so the raw-connection gate's cap stays at one.
pub(crate) const fn spawn_resource_frame(
    request_id: u32,
    command: Vec<String>,
    cwd: String,
    env: Option<Vec<(String, String)>>,
    agent_session: Option<Vec<u8>>,
    owner_terminal: Option<phux_protocol::ids::ResourceId>,
) -> FrameKind {
    FrameKind::SpawnResource {
        request_id,
        // v0.1 servers expose the single default group.
        group: GroupId::new(1),
        command: Some(command),
        cwd: Some(cwd),
        env,
        term: None,
        satellite: None,
        owner_terminal,
        agent_session,
        initial_size: None,
        resource: None,
    }
}

/// Where launch templates come from: a fresh install enables none, and the
/// starter layer bundled in the binary carries agent-tools (no git needed).
const GET_INTEGRATIONS: &str = "Launch templates for Claude Code, Codex, OpenCode, pi and \
     other agents ship with phux: run `phux config distro use starter` to turn them on. Any \
     agent also runs in a plain pane: `phux new -- opencode`. Per-agent setup: \
     https://docs.phux.sh/agents#agent-setup";

fn launch_error_text(err: &LaunchError) -> String {
    match err {
        LaunchError::NotFound { name, available } if available.is_empty() => format!(
            "no launchable integration named {}: no agent integrations are enabled",
            quoted(name)
        ),
        LaunchError::NotFound { name, available } => format!(
            "no launchable integration named {}; available: {}",
            quoted(name),
            available.join(", ")
        ),
        LaunchError::NoLaunchCommand { name } => format!(
            "no enabled plugin has a terminal launch template for {}",
            quoted(name)
        ),
        other => format!("launch failed: {other}"),
    }
}

fn report_launch_error(json: bool, err: &LaunchError) -> ExitCode {
    let (code, remedy) = match err {
        LaunchError::NotFound { available, .. } if available.is_empty() => {
            (json_err::codes::UNKNOWN_INTEGRATION, GET_INTEGRATIONS)
        }
        // A fresh install knows `opencode` (its ACP template) but has no
        // terminal template for it until agent-tools is enabled.
        LaunchError::NoLaunchCommand { .. } => (json_err::codes::REGISTRY, GET_INTEGRATIONS),
        LaunchError::NotFound { .. } => (
            json_err::codes::UNKNOWN_INTEGRATION,
            "`phux launch --list` names what is launchable; `phux plugin list` shows what is enabled",
        ),
        LaunchError::Config(_) => (
            json_err::codes::INVALID_CONFIG,
            "run `phux config check` to see what is wrong with the config",
        ),
        _ => (
            json_err::codes::REGISTRY,
            "run `phux plugin validate` on the plugin that provides this integration",
        ),
    };
    json_err::Refusal::new(
        code,
        launch_error_text(err),
        remedy,
        crate::exit_codes::EXIT_FAILURE,
    )
    .emit(json)
}
