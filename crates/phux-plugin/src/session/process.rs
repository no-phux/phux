use super::{MAX_SESSION_DURATION, SessionOutcome, SessionOutput, Worker};
use crate::wire::{
    Capability, ChildMessage, EffectReply, EffectRequest, EffectResult, HostMessage,
    MAX_FRAME_BYTES, MAX_REQUESTS,
};
use crate::{ActionContext, PluginActionError, PluginActionRequest};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

mod framing;
mod lifecycle;
use framing::{FrameReader, validate_reply, write_message};
use lifecycle::lifecycle;

pub(super) struct SessionSpec {
    root: PathBuf,
    argv: Vec<String>,
    plugin_id: String,
    action_id: String,
    context: ActionContext,
    capabilities: Vec<Capability>,
    state: PathBuf,
    invocation: std::sync::Arc<tempfile::TempDir>,
    deadline: Duration,
}

impl SessionSpec {
    pub(super) fn invocation(&self) -> std::sync::Arc<tempfile::TempDir> {
        self.invocation.clone()
    }

    pub(super) fn resolve(
        config: &Path,
        request: &PluginActionRequest,
        supported: &[Capability],
    ) -> Result<Self, PluginActionError> {
        let (root, action) = crate::resolve_action(config, request)?;
        Self::from_action(root, action, request, supported)
    }

    pub(super) fn from_catalog(
        catalog: &crate::catalog::CatalogSnapshot,
        request: &PluginActionRequest,
        supported: &[Capability],
    ) -> Result<Self, PluginActionError> {
        let (root, action) = catalog
            .action(&request.plugin_id, &request.action_id)
            .ok_or_else(|| PluginActionError::ActionNotFound {
                plugin_id: request.plugin_id.clone(),
                action_id: request.action_id.clone(),
            })?;
        Self::from_action(root.to_path_buf(), action.clone(), request, supported)
    }

    fn from_action(
        root: PathBuf,
        action: phux_config::plugin::PluginManifestAction,
        request: &PluginActionRequest,
        supported: &[Capability],
    ) -> Result<Self, PluginActionError> {
        if !cfg!(unix) {
            return Err(PluginActionError::UnsupportedPlatform);
        }
        if action.protocol != phux_config::plugin::ActionProtocol::StdioV1 {
            return Err(PluginActionError::ProtocolRequired);
        }
        if serde_json::to_vec(&request.context)?.len() > 16 * 1024 {
            return Err(PluginActionError::ContextTooLarge);
        }
        let state = crate::paths::default_plugin_state_dir(&request.plugin_id);
        crate::paths::create_state_dir(&state)?;
        let invocation = create_invocation(&root, &state)?;
        Ok(Self {
            argv: crate::executable_argv(&root, &action.command),
            root,
            plugin_id: request.plugin_id.clone(),
            action_id: action.id,
            context: request.context.clone(),
            capabilities: action
                .capabilities
                .into_iter()
                .filter(|cap| supported.contains(cap))
                .collect(),
            state,
            invocation,
            deadline: request
                .timeout
                .unwrap_or(MAX_SESSION_DURATION)
                .min(MAX_SESSION_DURATION),
        })
    }
}

fn create_invocation(
    root: &Path,
    state: &Path,
) -> std::io::Result<std::sync::Arc<tempfile::TempDir>> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("phux-invocation-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let directory = builder.tempdir()?;
    let path = directory.path().canonicalize()?;
    if path.starts_with(root.canonicalize()?) || path.starts_with(state.canonicalize()?) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invocation temporary directory must be outside package and persistent state",
        ));
    }
    Ok(std::sync::Arc::new(directory))
}

/// This guard owns only the newly spawned process group, never a socket/port/name.
struct OwnedGroup {
    active: std::sync::atomic::AtomicBool,
    #[cfg(unix)]
    pid: nix::unistd::Pid,
}
impl OwnedGroup {
    fn new(child: &Child) -> Result<Self, String> {
        let id = child.id().ok_or("spawned child has no process ID")?;
        #[cfg(unix)]
        {
            Ok(Self {
                active: std::sync::atomic::AtomicBool::new(true),
                pid: nix::unistd::Pid::from_raw(
                    i32::try_from(id).map_err(|error| error.to_string())?,
                ),
            })
        }
        #[cfg(not(unix))]
        {
            let _ = id;
            Ok(Self {
                active: std::sync::atomic::AtomicBool::new(true),
            })
        }
    }
    fn kill(&self) {
        if !self.active.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        #[cfg(unix)]
        {
            let _ = nix::sys::signal::killpg(self.pid, nix::sys::signal::Signal::SIGKILL);
        }
    }
    fn disarm(&self) {
        self.active
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }
}
impl Drop for OwnedGroup {
    fn drop(&mut self) {
        self.kill();
    }
}

pub(super) async fn run(spec: SessionSpec, mut worker: Worker) {
    let start = std::time::Instant::now();
    let output = run_owned(&spec, &mut worker).await;
    let _ = worker.retire.send(true);
    let record = crate::run_log::RunRecord::from_session(
        &spec.plugin_id,
        &spec.action_id,
        &spec.argv,
        start.elapsed().as_millis(),
        &output,
    );
    crate::run_log::record_async(crate::run_log::default_path(), record).await;
    let _ = worker.completion.send(output);
}

async fn run_owned(spec: &SessionSpec, worker: &mut Worker) -> SessionOutput {
    let mut diagnostics = String::new();
    let mut observed_exit = None;
    let result = lifecycle(spec, worker, &mut diagnostics, &mut observed_exit).await;
    let (outcome, exit_code, message) = match result {
        Ok((code, message)) => (SessionOutcome::Completed, code, message),
        Err((outcome, error)) => {
            let _ = write!(diagnostics, "\n{error}");
            (outcome, observed_exit, String::new())
        }
    };
    SessionOutput {
        outcome,
        exit_code,
        diagnostics,
        message,
    }
}

struct ChildPipes {
    stdin: ChildStdin,
    stdout: ChildStdout,
    stderr: tokio::process::ChildStderr,
}

impl ChildPipes {
    fn take(child: &mut Child) -> Result<Self, String> {
        Ok(Self {
            stdin: child.stdin.take().ok_or("missing child stdin")?,
            stdout: child.stdout.take().ok_or("missing child stdout")?,
            stderr: child.stderr.take().ok_or("missing child stderr")?,
        })
    }
}

fn spawn(spec: &SessionSpec) -> Result<Child, String> {
    let (program, args) = spec.argv.split_first().ok_or("action argv is empty")?;
    let mut command = Command::new(program);
    crate::prepare_action_environment(&mut command);
    command
        .args(args)
        .current_dir(&spec.root)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PHUX_PLUGIN_ID", &spec.plugin_id)
        .env("PHUX_PLUGIN_ROOT", &spec.root)
        .env("PHUX_PLUGIN_ACTION_ID", &spec.action_id)
        .env("PHUX_PLUGIN_STATE", &spec.state)
        .env("PHUX_PLUGIN_INVOCATION", spec.invocation.path())
        .env(
            "PHUX_ACTION_CONTEXT",
            serde_json::to_string(&spec.context).map_err(|error| error.to_string())?,
        );
    #[cfg(unix)]
    command.process_group(0);
    command.spawn().map_err(|error| error.to_string())
}

async fn execute(
    spec: &SessionSpec,
    worker: &mut Worker,
    diagnostics: &mut String,
    pipes: ChildPipes,
    group: &OwnedGroup,
) -> Result<String, String> {
    let ChildPipes {
        mut stdin,
        stdout,
        mut stderr,
    } = pipes;
    let hello = HostMessage::Hello {
        protocol: "stdio-v1",
        context: Box::new(spec.context.clone()),
        capabilities: spec.capabilities.clone(),
        state_path: spec.state.clone(),
        invocation_path: spec.invocation.path().to_path_buf(),
    };
    write_message(&mut stdin, &hello).await?;
    let stderr_read = async {
        let result = read_diagnostics(&mut stderr, diagnostics).await;
        if result.is_err() {
            group.kill();
        }
        result
    };
    let main = async {
        let result = dialogue(spec, worker, stdin, stdout).await;
        if result.is_err() {
            group.kill();
        }
        result
    };
    // A dialogue failure must still drain the child's already-written diagnostics.
    // Either failure kills the owned group, closing both pipes without a hang.
    let (result, stderr_result) = tokio::join!(main, stderr_read);
    stderr_result?;
    result
}

async fn read_diagnostics(
    stderr: &mut tokio::process::ChildStderr,
    diagnostics: &mut String,
) -> Result<(), String> {
    let mut bytes = [0; 4096];
    let mut total = 0;
    loop {
        let count = stderr
            .read(&mut bytes)
            .await
            .map_err(|error| error.to_string())?;
        if count == 0 {
            return Ok(());
        }
        total += count;
        if total > MAX_FRAME_BYTES {
            return Err("stderr exceeds diagnostic limit".to_owned());
        }
        diagnostics.push_str(&String::from_utf8_lossy(&bytes[..count]));
    }
}

async fn dialogue(
    spec: &SessionSpec,
    worker: &mut Worker,
    mut stdin: ChildStdin,
    stdout: ChildStdout,
) -> Result<String, String> {
    let mut stdout = FrameReader::new(BufReader::new(stdout));
    let mut expected = 1;
    loop {
        match next_child_message(worker, &mut stdout).await? {
            ChildMessage::Complete { message } => {
                finish_dialogue(stdin, &mut stdout).await?;
                return Ok(message);
            }
            ChildMessage::Request { id, effect } => {
                validate_request_id(id, expected)?;
                effect.validate()?;
                let request = EffectRequest { id, effect };
                let reply = effect_reply(spec, worker, &request, &mut stdout).await?;
                validate_reply(&request, &reply)?;
                if let Some(record) =
                    crate::run_log::RunRecord::from_effect(&spec.plugin_id, &spec.action_id, &reply)
                {
                    crate::run_log::record_async(crate::run_log::default_path(), record).await;
                }
                write_message(&mut stdin, &HostMessage::Reply(reply)).await?;
                expected += 1;
            }
        }
    }
}

async fn next_child_message(
    worker: &mut Worker,
    stdout: &mut FrameReader<BufReader<ChildStdout>>,
) -> Result<ChildMessage, String> {
    let frame = tokio::select! {
        biased;
        reply = worker.replies.recv() => return Err(reply.map_or_else(|| "adapter reply channel retired".to_owned(), |reply| format!("unsolicited adapter reply ID {}", reply.id))),
        frame = stdout.next() => frame?.ok_or("child exited without complete")?,
    };
    serde_json::from_slice(&frame).map_err(|error| format!("invalid stdio-v1 frame: {error}"))
}

fn validate_request_id(id: u64, expected: u64) -> Result<(), String> {
    if id != expected || id > MAX_REQUESTS {
        return Err("request IDs must be sequential, starting at 1, at most 128".into());
    }
    Ok(())
}

async fn finish_dialogue(
    stdin: ChildStdin,
    stdout: &mut FrameReader<BufReader<ChildStdout>>,
) -> Result<(), String> {
    // Tokio Unix shutdown does not close ChildStdin's descriptor. Ownership
    // must end here so children awaiting EOF can exit before we wait/reap.
    drop(stdin);
    if stdout.next().await?.is_some() {
        return Err("unexpected frame after complete".into());
    }
    Ok(())
}

async fn effect_reply(
    spec: &SessionSpec,
    worker: &mut Worker,
    request: &EffectRequest,
    stdout: &mut FrameReader<BufReader<ChildStdout>>,
) -> Result<EffectReply, String> {
    let mut retirement = worker.cancel.clone();
    if *retirement.borrow() {
        return Err("invocation retired with an effect pending".into());
    }
    if !spec.capabilities.contains(&request.effect.capability()) {
        return Ok(EffectReply { id: request.id, result: EffectResult::Unsupported { reason: "capability unavailable on invoking client (headless clients cannot borrow another client)".into() } });
    }
    worker
        .requests
        .try_send(request.clone())
        .map_err(|error| format!("effect channel unavailable: {error}"))?;
    let reply = tokio::select! {
        biased;
        _ = retirement.changed() => return Err("invocation retired with an effect pending".into()),
        frame = stdout.next() => { frame?; return Err("child pipelined a frame or exited with an effect pending".into()); },
        reply = worker.replies.recv() => reply.ok_or_else(|| "adapter reply channel retired".to_owned())?,
    };
    if stdout.has_partial() {
        return Err("child pipelined a partial frame with an effect pending".into());
    }
    Ok(reply)
}
