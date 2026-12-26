use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::agent::document::V1;
use phux_client::launch::{LaunchListDocument, LaunchableDocument, LaunchedDocument};
use phux_config::integration::LaunchWorkingDirectory;
use phux_config::loader as config_loader;
use phux_config::socket::default_socket_path;
use phux_plugin::{LaunchError, LaunchMode, ResolvedLaunch};
use phux_protocol::ids::GroupId;
use phux_protocol::wire::frame::{FrameKind, SpawnResult};

use crate::commands::agent::{PreparedAgentSession, prepare_for_launch};
use crate::commands::spawn::{
    dispatch_spawn, dispatch_spawn_placed, owner_pane, report_spawn_failure,
};
use crate::commands::{SpawnSplit, json_err};
use crate::output::quoted;

/// What resolving a launch found. Making the pane is a later step, so a 2.0
/// server can make the block the way `phux spawn` does.
pub(crate) enum Ready {
    /// Already answered: listed, printed, or refused.
    Done(ExitCode),
    /// An ACP agent. A 2.0 server has no place for one yet.
    Native {
        resolved: Box<ResolvedLaunch>,
        session: Option<String>,
        json: bool,
    },
    /// A terminal to make from the resolved template.
    Terminal(Box<TerminalReady>),
}

/// A resolved terminal launch, before a pane is made.
pub(crate) struct TerminalReady {
    pub resolved: ResolvedLaunch,
    prepared: Option<PreparedAgentSession>,
    pub target: Option<String>,
    pub split: SpawnSplit,
    pub ratio: f32,
    pub json: bool,
}

impl TerminalReady {
    /// The command the pane runs: the template's, or the resumed one's.
    pub(crate) fn argv(&self) -> &[String] {
        self.prepared
            .as_ref()
            .map_or(&self.resolved.argv, |session| &session.argv)
    }

    /// Environment the resumed session needs. Empty when there is none.
    pub(crate) fn env(&self) -> Vec<(String, String)> {
        let sets = self.prepared.iter().flat_map(|session| &session.env);
        sets.map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }

    /// Where the template runs.
    pub(crate) fn cwd(&self) -> &Path {
        &self.resolved.cwd
    }

    /// Provenance a relaunch needs, when the template names a session.
    ///
    /// # Errors
    ///
    /// The record does not encode.
    pub(crate) fn restore(&self) -> Result<Option<Vec<u8>>, String> {
        self.prepared
            .as_ref()
            .map(|session| session.record.encode())
            .transpose()
    }
}

mod native;

/// `phux launch` — resolve a named agent integration
/// template from an enabled plugin and spawn a pane running its `[launch]`
/// command.
pub(crate) fn run(args: crate::commands::LaunchArgs, socket: Option<PathBuf>) -> ExitCode {
    match prepare(args) {
        Ready::Done(code) => code,
        Ready::Native {
            resolved,
            session,
            json,
        } => native::spawn(&resolved, session.as_deref(), socket.as_deref(), json),
        Ready::Terminal(ready) => spawn_ready(&ready, socket),
    }
}

/// Resolve the template. Listing, printing and a bad name are already answered.
pub(crate) fn prepare(args: crate::commands::LaunchArgs) -> Ready {
    let crate::commands::LaunchArgs {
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
    } = args;
    let mode = if acp {
        LaunchMode::Native
    } else {
        LaunchMode::Terminal
    };
    let json = json.json;
    let config_path = config_loader::config_path();
    if list {
        return Ready::Done(run_list(&config_path, mode, json));
    }
    if session.is_some() && mode == LaunchMode::Terminal {
        return Ready::Done(refused(
            json,
            "--session works only with --acp",
            "to start it beside a pane instead: `phux launch INTEGRATION --target SESSION`",
        ));
    }
    let Some(integration) = integration else {
        return Ready::Done(refused(
            json,
            "launch requires an INTEGRATION name (or --list)",
            "`phux launch --list` names the integrations enabled plugins provide",
        ));
    };
    let workspace_cwd = match cwd {
        Some(dir) => dir,
        None => match std::env::current_dir() {
            Ok(dir) => dir,
            Err(err) => {
                return Ready::Done(
                    json_err::Refusal::new(
                        json_err::codes::IO,
                        format!("launch could not read the current directory: {err}"),
                        "pass `-c DIR`, or run from a directory that still exists",
                        crate::exit_codes::EXIT_FAILURE,
                    )
                    .emit(json),
                );
            }
        },
    };
    let resolved =
        match phux_plugin::resolve_launch(&config_path, &integration, &extra, &workspace_cwd, mode)
        {
            Ok(resolved) => resolved,
            Err(err) => return Ready::Done(report_launch_error(json, &err)),
        };
    if mode == LaunchMode::Native {
        if print {
            return Ready::Done(print_resolved(&resolved, &resolved.argv, json));
        }
        return Ready::Native {
            resolved: Box::new(resolved),
            session,
            json,
        };
    }
    let prepared = match prepare_for_launch(&resolved) {
        Ok(prepared) => prepared,
        Err(err) => {
            error!("could not prepare agent session: {err}");
            return Ready::Done(ExitCode::FAILURE);
        }
    };
    let ready = TerminalReady {
        resolved,
        prepared,
        target,
        split,
        ratio,
        json,
    };
    if print {
        return Ready::Done(print_resolved(&ready.resolved, ready.argv(), json));
    }
    Ready::Terminal(Box::new(ready))
}

fn refused(json: bool, message: &str, remedy: &str) -> ExitCode {
    json_err::Refusal::new(
        json_err::codes::USAGE_ERROR,
        message,
        remedy,
        crate::exit_codes::EXIT_USAGE,
    )
    .emit(json)
}

fn spawn_ready(ready: &TerminalReady, socket: Option<PathBuf>) -> ExitCode {
    let restore = match ready.restore() {
        Ok(restore) => restore,
        Err(err) => {
            error!("could not encode agent session provenance: {err}");
            return ExitCode::FAILURE;
        }
    };
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let request_id = 1u32;
    // With no target it joins the pane it was started from.
    let owner = if ready.target.is_some() {
        None
    } else {
        crate::environment::own_terminal_id_on(&socket_path)
            .and_then(|own| owner_pane(&socket_path, own))
    };
    let argv = ready.argv().to_vec();
    let env = ready.prepared.as_ref().map(|_| ready.env());
    let frame = spawn_resource_frame(
        request_id,
        argv.clone(),
        ready.cwd().display().to_string(),
        env,
        restore,
        owner,
    );
    let record = ready.prepared.as_ref().map(|session| &session.record);
    let result = match ready.target.as_deref() {
        Some(target) => dispatch_spawn_placed(
            &socket_path,
            frame,
            request_id,
            "launch",
            target,
            ready.split,
            ready.ratio,
            record,
            ready.json,
        ),
        None => dispatch_spawn(&socket_path, &frame, "launch", record, ready.json),
    };
    match result {
        Ok(SpawnResult::Ok(terminal_id)) => {
            print_launched(&ready.resolved, &argv, &terminal_id, ready.json)
        }
        Ok(other) => report_spawn_failure(ready.json, &other),
        Err(code) => code,
    }
}

fn run_list(config_path: &std::path::Path, mode: LaunchMode, json: bool) -> ExitCode {
    let integrations = match phux_plugin::list_launchable(config_path, mode) {
        Ok(integrations) => integrations,
        Err(err) => return report_launch_error(json, &err),
    };
    if json {
        let integrations = integrations
            .iter()
            .map(|item| {
                let native_detail = native::availability(item);
                LaunchableDocument {
                    integration: item.integration_id.clone(),
                    plugin: item.plugin_id.clone(),
                    display_name: item.display_name.clone(),
                    kind: item.kind.clone(),
                    // The detection slug from `[agent_identity]` — the value
                    // `phux agent start --kind` resolves against — as
                    // distinct from the category `kind` above. Additive.
                    agent_kind: item
                        .agent_identity
                        .as_ref()
                        .and_then(|identity| identity.kind.clone()),
                    native: item.native.is_some(),
                    native_available: item.native.is_some() && native_detail.is_none(),
                    native_detail,
                }
            })
            .collect();
        return crate::output::json(&LaunchListDocument {
            schema_version: V1,
            integrations,
        });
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
    report_launched(resolved, argv, &selector, id, json)
}

/// The same answer 1.x prints, for a pane this host just made.
pub(crate) fn report_launched(
    resolved: &ResolvedLaunch,
    argv: &[String],
    selector: &str,
    id: u32,
    json: bool,
) -> ExitCode {
    if json {
        return crate::output::json(&LaunchedDocument {
            schema_version: V1,
            terminal_id: id,
            integration: &resolved.integration_id,
            plugin: &resolved.plugin_id,
            argv,
        });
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
