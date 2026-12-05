//! Captured legacy actions use the same process/group supervisor as stdio-v1.
//! Handles own cancellation; clients never reconstruct argv/environment/log records.
use crate::action_process::{PreparedAction, resolve_catalog_action};
use crate::catalog::CatalogSnapshot;
use crate::session::SessionOutcome;
use crate::supervision::{ChildPipes, OwnedGroup, Signals, supervise};
use crate::{PluginActionError, PluginActionOutcome, PluginActionOutput, PluginActionRequest};
use std::path::PathBuf;
use std::time::Instant;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::{oneshot, watch};

/// Maximum captured raw stdout bytes for a legacy action.
pub const MAX_LEGACY_STDOUT_BYTES: usize = 1024 * 1024;
/// Maximum captured raw stderr bytes for a legacy action.
pub const MAX_LEGACY_STDERR_BYTES: usize = 64 * 1024;

/// Pollable owned legacy invocation. Drop/cancel retires it; completion is sent
/// only after direct-child reap and cleanup.
///
/// Linux/macOS also terminate the owned process group; other platforms provide
/// direct-child-only cleanup. It borrows no UI state.
#[derive(Debug)]
pub struct LegacyAction {
    cancel: watch::Sender<bool>,
    completion: oneshot::Receiver<Result<PluginActionOutput, PluginActionError>>,
}

impl LegacyAction {
    /// Retire this invocation immediately; never signal an unrelated PID/group.
    pub fn cancel(&self) {
        let _ = self.cancel.send(true);
    }
    /// Client-side completion admission must also fence its private generation/epoch.
    #[must_use]
    pub fn is_retired(&self) -> bool {
        *self.cancel.borrow() || self.completion.is_terminated()
    }
    /// Poll on a synchronous client's event loop. An outer Empty means still
    /// running; an inner error is the structured action failure/cancellation.
    /// # Errors
    /// Empty while running, or Closed if the worker ended without a result.
    pub fn try_finish(
        &mut self,
    ) -> Result<Result<PluginActionOutput, PluginActionError>, oneshot::error::TryRecvError> {
        self.completion.try_recv()
    }
    /// Await terminal output or cancellation after owned process cleanup.
    /// # Errors
    /// Action failure/cancellation, or unexpected worker channel closure.
    pub async fn finish(&mut self) -> Result<PluginActionOutput, PluginActionError> {
        (&mut self.completion)
            .await
            .map_err(std::io::Error::other)?
    }
}
impl Drop for LegacyAction {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct LegacySpec {
    request: PluginActionRequest,
    action: phux_config::plugin::PluginManifestAction,
    prepared: PreparedAction,
    cwd: PathBuf,
}
impl LegacySpec {
    fn capture(
        catalog: &CatalogSnapshot,
        request: &PluginActionRequest,
    ) -> Result<Self, PluginActionError> {
        let (root, action) = resolve_catalog_action(catalog, request)?;
        if action.protocol != phux_config::plugin::ActionProtocol::Legacy {
            return Err(PluginActionError::ClientOnlyUnsupported);
        }
        let cwd = request
            .cwd
            .as_ref()
            .map_or_else(|| root.clone(), |cwd| root.join(cwd));
        let prepared = PreparedAction::new(&root, &action, request, cwd.clone())?;
        Ok(Self {
            request: request.clone(),
            action,
            prepared,
            cwd,
        })
    }
}

fn channels() -> (
    LegacyAction,
    Signals,
    oneshot::Sender<Result<PluginActionOutput, PluginActionError>>,
) {
    let (cancel, receiver) = watch::channel(false);
    let (completion_tx, completion) = oneshot::channel();
    let signals = Signals {
        cancel: receiver,
        retire: cancel.clone(),
    };
    (LegacyAction { cancel, completion }, signals, completion_tx)
}

/// Start an admitted legacy declaration on the current Tokio runtime, with one
/// existing-format run-log record. No config/manifest read occurs after capture.
/// # Errors
/// Snapshot identity/availability, stdio protocol, input/state or runtime failure.
pub fn start_catalog_legacy_action(
    catalog: &CatalogSnapshot,
    request: &PluginActionRequest,
    log_path: PathBuf,
) -> Result<LegacyAction, PluginActionError> {
    let error_log = log_path.clone();
    let result =
        LegacySpec::capture(catalog, request).and_then(|spec| spawn_async(spec, Some(log_path)));
    record_start_failure(&error_log, request, &result);
    result
}

/// Start the same pollable invocation on an owned runtime thread for sync clients.
/// # Errors
/// Snapshot validation or runtime/thread startup failure; no frontend state borrowed.
pub fn start_catalog_legacy_action_blocking(
    catalog: &CatalogSnapshot,
    request: &PluginActionRequest,
    log_path: PathBuf,
) -> Result<LegacyAction, PluginActionError> {
    let error_log = log_path.clone();
    let result =
        LegacySpec::capture(catalog, request).and_then(|spec| spawn_blocking(spec, log_path));
    record_start_failure(&error_log, request, &result);
    result
}

fn record_start_failure(
    log_path: &std::path::Path,
    request: &PluginActionRequest,
    result: &Result<LegacyAction, PluginActionError>,
) {
    if let Err(error) = result {
        let _ = crate::run_log::record_at(
            log_path,
            &crate::run_log::RunRecord::action_failure(request, error),
        );
    }
}

fn spawn_blocking(spec: LegacySpec, log_path: PathBuf) -> Result<LegacyAction, PluginActionError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (action, signals, completion) = channels();
    std::thread::Builder::new()
        .name("phux-plugin-legacy".into())
        .spawn(move || runtime.block_on(run(spec, signals, completion, Some(log_path))))?;
    Ok(action)
}

fn spawn_async(
    spec: LegacySpec,
    log_path: Option<PathBuf>,
) -> Result<LegacyAction, PluginActionError> {
    let runtime = tokio::runtime::Handle::try_current().map_err(std::io::Error::other)?;
    let (action, signals, completion) = channels();
    runtime.spawn(run(spec, signals, completion, log_path));
    Ok(action)
}

/// Execute the exact admitted legacy action without logging. Dropping this future
/// cancels its owned worker; standalone headless legacy execution remains permitted.
/// # Errors
/// Snapshot/protocol validation, process failure, output limit or cancellation.
pub async fn run_catalog_action(
    catalog: &CatalogSnapshot,
    request: &PluginActionRequest,
) -> Result<PluginActionOutput, PluginActionError> {
    let mut action = spawn_async(LegacySpec::capture(catalog, request)?, None)?;
    action.finish().await
}

/// The captured async API with the current profile's existing run log.
/// # Errors
/// Same as `run_catalog_action`; recording is best effort, including prelaunch errors.
pub async fn run_catalog_action_logged(
    catalog: &CatalogSnapshot,
    request: &PluginActionRequest,
) -> Result<PluginActionOutput, PluginActionError> {
    run_with_log(catalog, request, crate::run_log::default_path()).await
}

/// Captured one-shot blocking bridge with an explicit existing-format log path.
/// Clients needing reload/window-close cancellation should use the pollable starter.
/// # Errors
/// Same as the captured async API, plus runtime startup failure.
pub fn run_catalog_action_blocking(
    catalog: &CatalogSnapshot,
    request: &PluginActionRequest,
    log_path: PathBuf,
) -> Result<PluginActionOutput, PluginActionError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(run_with_log(catalog, request, log_path))
}

pub(crate) async fn run_with_log(
    catalog: &CatalogSnapshot,
    request: &PluginActionRequest,
    log_path: PathBuf,
) -> Result<PluginActionOutput, PluginActionError> {
    let mut action = start_catalog_legacy_action(catalog, request, log_path)?;
    action.finish().await
}

async fn run(
    spec: LegacySpec,
    signals: Signals,
    completion: oneshot::Sender<Result<PluginActionOutput, PluginActionError>>,
    log_path: Option<PathBuf>,
) {
    let retire = signals.retire.clone();
    let result = execute(&spec, signals).await;
    let _ = retire.send(true);
    if let Some(path) = log_path {
        crate::run_log::record_async(
            path,
            crate::run_log::RunRecord::from_action(&spec.request, &result),
        )
        .await;
    }
    let _ = completion.send(result);
}

#[derive(Default)]
struct Capture {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

async fn execute(
    spec: &LegacySpec,
    signals: Signals,
) -> Result<PluginActionOutput, PluginActionError> {
    let start = Instant::now();
    let mut capture = Capture::default();
    let command = spec.prepared.command(None)?;
    let output = supervise(
        command,
        spec.request.timeout,
        false,
        signals,
        |pipes, group| Box::pin(capture_pipes(pipes, group, &mut capture)),
    )
    .await;
    let outcome = match output.outcome {
        SessionOutcome::Completed => {
            output.result?;
            PluginActionOutcome::Completed
        }
        SessionOutcome::TimedOut => PluginActionOutcome::TimedOut,
        SessionOutcome::Cancelled => return Err(PluginActionError::Cancelled),
        SessionOutcome::Failed => {
            return Err(output
                .result
                .err()
                .unwrap_or_else(|| std::io::Error::other("legacy action failed"))
                .into());
        }
    };
    Ok(PluginActionOutput {
        schema_version: 1,
        plugin_id: spec.request.plugin_id.clone(),
        action_id: spec.action.id.clone(),
        command: spec.action.command.clone(),
        cwd: spec.cwd.clone(),
        outcome,
        exit_code: if outcome == PluginActionOutcome::Completed {
            output.exit_code
        } else {
            None
        },
        stdout: String::from_utf8_lossy(&capture.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&capture.stderr).into_owned(),
        duration_ms: start.elapsed().as_millis(),
    })
}

async fn capture_pipes(
    pipes: ChildPipes,
    group: std::sync::Arc<OwnedGroup>,
    capture: &mut Capture,
) -> Result<(), String> {
    let ChildPipes {
        stdin,
        stdout,
        stderr,
    } = pipes;
    drop(stdin); // Actual EOF, not Tokio Unix's non-closing shutdown().
    let result = tokio::try_join!(
        read_output(
            stdout,
            &mut capture.stdout,
            MAX_LEGACY_STDOUT_BYTES,
            "stdout"
        ),
        read_output(
            stderr,
            &mut capture.stderr,
            MAX_LEGACY_STDERR_BYTES,
            "stderr"
        )
    );
    if result.is_err() {
        group.kill();
    }
    result.map(|_| ())
}

async fn read_output(
    mut reader: impl AsyncRead + Unpin,
    output: &mut Vec<u8>,
    limit: usize,
    stream: &str,
) -> Result<(), String> {
    let mut bytes = [0; 4096];
    loop {
        let remaining = limit.saturating_sub(output.len());
        let count = reader
            .read(&mut bytes[..(remaining + 1).min(4096)])
            .await
            .map_err(|error| error.to_string())?;
        output.extend_from_slice(&bytes[..count.min(remaining)]);
        if count > remaining {
            return Err(format!("legacy {stream} exceeds {limit} byte limit"));
        }
        if count == 0 {
            return Ok(());
        }
    }
}
