//! Shared plugin runtime surface for CLI and agent consumers.

mod action_context;
pub mod activation;
pub mod catalog;
mod catalog_diagnostics;
mod catalog_identity;
mod catalog_projection;
pub mod health;
pub mod paths;
pub mod session;
pub mod wire;
mod wire_bounds;
mod wire_effect;
pub use session::{
    ActionSession, SessionOutcome, SessionOutput, start_action_session,
    start_action_session_blocking, start_catalog_action_session,
    start_catalog_action_session_blocking,
};
mod launch;
mod links;
pub mod run_log;
pub mod sidebar;
pub mod startup_log;
pub mod widgets;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use phux_config::plugin::actions::supported_actions;
use phux_config::plugin::{self, PluginManifestAction};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

pub use action_context::{ActionContext, ActionSource, ActionTarget};
pub use launch::{
    KindClaim, KindLaunchError, LaunchError, LaunchMode, LaunchableIntegration, NativeExecution,
    ResolvedLaunch, auth_command, builtin_integrations, builtin_program_path, executable_on_path,
    executable_path, integration_for_kind, kind_matches, list_launchable, resolve_launch,
    resolve_launch_for_kind,
};
pub use links::{
    ConfiguredLink, LinkCommand, LinkContext, configured_links, handler_for, links_from_catalog,
};

/// One child-process execution request, shared by plugin actions, hooks,
/// and `exec` widgets. Always a child process, with `kill_on_drop` set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    /// Command argv; `argv[0]` is the program. Must be non-empty.
    pub argv: Vec<String>,
    /// Working directory. `None` inherits the parent process cwd.
    pub cwd: Option<PathBuf>,
    /// Extra environment entries, additive over the parent environment.
    pub env: Vec<(String, String)>,
    /// Optional execution timeout. `None` waits indefinitely; on expiry the
    /// child is killed and the run reports [`PluginActionOutcome::TimedOut`].
    pub timeout: Option<Duration>,
}

/// Result of running one [`CommandSpec`] to completion (or timeout).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpecOutput {
    /// Completed or timed out.
    pub outcome: PluginActionOutcome,
    /// Process exit code, when the OS provided one.
    pub exit_code: Option<i32>,
    /// Captured stdout as UTF-8 lossily decoded text.
    pub stdout: String,
    /// Captured stderr as UTF-8 lossily decoded text.
    pub stderr: String,
    /// Wall-clock runtime in milliseconds.
    pub duration_ms: u128,
}

/// Run one [`CommandSpec`] child process to completion; on timeout the
/// child is killed and the output is [`PluginActionOutcome::TimedOut`].
///
/// # Errors
///
/// When `argv` is empty or the process cannot be spawned or awaited.
pub async fn run_command_spec(spec: CommandSpec) -> std::io::Result<CommandSpecOutput> {
    run_child(spec, false).await
}

async fn run_child(
    spec: CommandSpec,
    clean_environment: bool,
) -> std::io::Result<CommandSpecOutput> {
    let Some((program, args)) = spec.argv.split_first() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "command spec argv is empty",
        ));
    };
    let start = Instant::now();
    let mut process = Command::new(program);
    process.args(args).kill_on_drop(true);
    if clean_environment {
        prepare_action_environment(&mut process);
    }
    if let Some(cwd) = &spec.cwd {
        process.current_dir(cwd);
    }
    for (key, value) in &spec.env {
        process.env(key, value);
    }
    let output = match spec.timeout {
        None => Some(process.output().await?),
        Some(timeout) => tokio::time::timeout(timeout, process.output())
            .await
            .ok()
            .transpose()?,
    };
    let duration_ms = start.elapsed().as_millis();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    Ok(match output {
        Some(output) => CommandSpecOutput {
            outcome: PluginActionOutcome::Completed,
            exit_code: output.status.code(),
            stdout: text(&output.stdout),
            stderr: text(&output.stderr),
            duration_ms,
        },
        None => CommandSpecOutput {
            outcome: PluginActionOutcome::TimedOut,
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            duration_ms,
        },
    })
}

fn prepare_action_environment(process: &mut Command) {
    process.env_clear();
    for key in [
        "PATH",
        "HOME",
        "LANG",
        "LC_ALL",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "PHUX_BIN",
    ] {
        if let Some(value) = std::env::var_os(key) {
            process.env(key, value);
        }
    }
    // Older plugin scripts call phux without a route. An unset socket
    // would select the owner default, possibly on the wrong machine.
    // This cannot connect or be created: /dev/null is not a directory.
    #[cfg(unix)]
    process.env("PHUX_SOCKET", "/dev/null/phux-action.sock");
}

/// Request to execute one action declared by a configured plugin manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginActionRequest {
    /// Configured plugin id.
    pub plugin_id: String,
    /// Plugin-local action id.
    pub action_id: String,
    /// Optional execution timeout. `None` waits indefinitely.
    pub timeout: Option<Duration>,
    /// Optional cwd override. Relative paths resolve under the plugin root.
    pub cwd: Option<PathBuf>,
    /// Versioned, non-authorizing input to the child.
    pub context: ActionContext,
}

/// Structured plugin action execution result.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PluginActionOutput {
    /// JSON contract version.
    pub schema_version: u16,
    /// Configured plugin id.
    pub plugin_id: String,
    /// Plugin-local action id.
    pub action_id: String,
    /// Manifest command argv that was executed.
    pub command: Vec<String>,
    /// Effective process cwd.
    pub cwd: PathBuf,
    /// Completed or timed out.
    pub outcome: PluginActionOutcome,
    /// Process exit code, when the OS provided one.
    pub exit_code: Option<i32>,
    /// Captured stdout as UTF-8 lossily decoded text.
    pub stdout: String,
    /// Captured stderr as UTF-8 lossily decoded text.
    pub stderr: String,
    /// Wall-clock runtime in milliseconds.
    pub duration_ms: u128,
}

/// Plugin action outcome.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PluginActionOutcome {
    /// The process exited and output was captured.
    Completed,
    /// The timeout elapsed and the process was killed.
    TimedOut,
}

/// Plugin action runtime failure before a structured action result exists.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PluginActionError {
    /// Config load failed.
    #[error("{0}")]
    Config(#[from] phux_config::ConfigError),
    /// Manifest load failed.
    #[error("could not load {path}: {source}")]
    Manifest {
        /// Manifest path.
        path: PathBuf,
        /// Manifest error.
        source: plugin::PluginManifestError,
    },
    /// Plugin id was not configured.
    #[error("plugin {0:?} is not configured")]
    PluginNotFound(String),
    /// Plugin exists but is disabled.
    #[error("plugin {0:?} is disabled")]
    PluginDisabled(String),
    /// Action id was not declared by the plugin.
    #[error("plugin {plugin_id:?} has no action {action_id:?}")]
    ActionNotFound {
        /// Plugin id.
        plugin_id: String,
        /// Action id.
        action_id: String,
    },
    /// This manifest or action opted out on the executing platform.
    #[error("plugin action is unavailable on this platform")]
    UnsupportedPlatform,
    /// Context is passed in one bounded environment value.
    #[error("plugin action context exceeds 16384 bytes")]
    ContextTooLarge,
    /// Could not encode the process input.
    #[error("could not encode plugin action context: {0}")]
    Context(#[from] serde_json::Error),
    /// Headless captured-output calls cannot execute client dialogue.
    #[error(
        "stdio-v1 requires an invoking client adapter; client-only effects are unsupported headlessly"
    )]
    ClientOnlyUnsupported,
    /// Session API requires explicit stdio-v1 opt-in.
    #[error("action does not declare protocol = stdio-v1")]
    ProtocolRequired,
    /// Catalog refuses ambiguous configured identities.
    #[error("plugin {0:?} has conflicting enabled manifest identities")]
    ConflictingIdentity(String),
    /// Process spawn or wait failed.
    #[error("plugin action process failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Execute one configured plugin action.
///
/// # Errors
///
/// Returns an error when the config/manifest cannot be loaded, the plugin or
/// action is missing, the plugin is disabled, or the process cannot be spawned.
pub async fn run_configured_action(
    config_path: &Path,
    request: &PluginActionRequest,
) -> Result<PluginActionOutput, PluginActionError> {
    let (plugin_root, action) = resolve_action(config_path, request)?;
    if action.protocol == plugin::ActionProtocol::StdioV1 {
        return Err(PluginActionError::ClientOnlyUnsupported);
    }
    let context = serde_json::to_string(&request.context)?;
    if context.len() > 16 * 1024 {
        return Err(PluginActionError::ContextTooLarge);
    }
    let state = paths::default_plugin_state_dir(&request.plugin_id);
    paths::create_state_dir(&state)?;
    let cwd = request
        .cwd
        .as_ref()
        .map_or_else(|| plugin_root.clone(), |cwd| plugin_root.join(cwd));
    let spec = CommandSpec {
        argv: executable_argv(&plugin_root, &action.command),
        cwd: Some(cwd.clone()),
        env: vec![
            ("PHUX_PLUGIN_ID".to_owned(), request.plugin_id.clone()),
            ("PHUX_PLUGIN_STATE".to_owned(), state.display().to_string()),
            ("PHUX_PLUGIN_ACTION_ID".to_owned(), action.id.clone()),
            (
                "PHUX_PLUGIN_ROOT".to_owned(),
                plugin_root.display().to_string(),
            ),
            ("PHUX_ACTION_CONTEXT".to_owned(), context),
        ],
        timeout: request.timeout,
    };
    let output = run_child(spec, true).await?;
    Ok(PluginActionOutput {
        schema_version: 1,
        plugin_id: request.plugin_id.clone(),
        action_id: action.id,
        command: action.command,
        cwd,
        outcome: output.outcome,
        exit_code: output.exit_code,
        stdout: output.stdout,
        stderr: output.stderr,
        duration_ms: output.duration_ms,
    })
}

fn executable_argv(root: &Path, command: &[String]) -> Vec<String> {
    let mut argv = command.to_vec();
    if let Some(program) = argv.first_mut() {
        let path = Path::new(program);
        if path.is_relative() && path.components().count() > 1 {
            *program = root.join(path).to_string_lossy().into_owned();
        }
    }
    argv
}

/// [`run_configured_action`], then append the result (success or failure)
/// to the current profile's run log ([`run_log`]) for `phux plugin log`.
///
/// # Errors
///
/// Exactly those of [`run_configured_action`]; logging is best effort.
pub async fn run_configured_action_logged(
    config_path: &Path,
    request: &PluginActionRequest,
) -> Result<PluginActionOutput, PluginActionError> {
    run_with_log(config_path, request, run_log::default_path()).await
}

async fn run_with_log(
    config_path: &Path,
    request: &PluginActionRequest,
    log_path: PathBuf,
) -> Result<PluginActionOutput, PluginActionError> {
    let result = run_configured_action(config_path, request).await;
    run_log::record_async(log_path, run_log::RunRecord::from_action(request, &result)).await;
    result
}

/// One locally installed action suitable for presentation in a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredAction {
    /// Manifest id of the enabled plugin.
    pub plugin: String,
    /// Plugin-local action id.
    pub id: String,
    /// Human-readable palette title.
    pub title: String,
}

/// List platform-compatible actions in the local configuration.
pub fn configured_actions(config_path: &Path) -> Result<Vec<ConfiguredAction>, PluginActionError> {
    let snapshot = catalog::CatalogSnapshot::load(config_path, 0)?;
    Ok(supported_actions(&snapshot.manifests)
        .map(|(manifest, action)| ConfiguredAction {
            plugin: manifest.id.clone(),
            id: action.id.clone(),
            title: action.title.clone(),
        })
        .collect())
}

/// Run on an embedder's worker thread, with the same process and log contract
/// as clients that already have an async runtime.
pub fn run_configured_action_blocking(
    config_path: &Path,
    request: &PluginActionRequest,
    log_path: PathBuf,
) -> Result<PluginActionOutput, PluginActionError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(run_with_log(config_path, request, log_path))
}

/// Find the configured plugin's root and the requested action.
fn resolve_action(
    config_path: &Path,
    request: &PluginActionRequest,
) -> Result<(PathBuf, PluginManifestAction), PluginActionError> {
    use catalog::CatalogStatus;
    let plugin_id = &request.plugin_id;
    let snapshot = catalog::CatalogSnapshot::load(config_path, 0)?;
    let row = snapshot
        .rows
        .iter()
        .filter(|row| row.plugin_id.as_deref() == Some(plugin_id))
        .max_by_key(|row| row.enabled)
        .ok_or_else(|| PluginActionError::PluginNotFound(plugin_id.clone()))?;
    match row.status {
        CatalogStatus::Conflict => {
            return Err(PluginActionError::ConflictingIdentity(plugin_id.clone()));
        }
        CatalogStatus::Disabled => {
            return Err(PluginActionError::PluginDisabled(plugin_id.clone()));
        }
        CatalogStatus::Unsupported => return Err(PluginActionError::UnsupportedPlatform),
        CatalogStatus::Invalid => return Err(PluginActionError::PluginNotFound(plugin_id.clone())),
        CatalogStatus::Ready => {}
    }
    if row
        .unavailable_contributions
        .contains(&catalog::ContributionId::action(
            plugin_id,
            &request.action_id,
        ))
    {
        return Err(PluginActionError::UnsupportedPlatform);
    }
    let manifest = snapshot
        .manifests
        .into_iter()
        .find(|manifest| manifest.id == *plugin_id)
        .ok_or_else(|| PluginActionError::PluginNotFound(plugin_id.clone()))?;
    let action = manifest
        .actions
        .into_iter()
        .find(|action| action.id == request.action_id)
        .ok_or_else(|| PluginActionError::ActionNotFound {
            plugin_id: plugin_id.clone(),
            action_id: request.action_id.clone(),
        })?;
    Ok((manifest.plugin_root, action))
}

#[cfg(test)]
#[cfg(unix)]
mod action_tests;
