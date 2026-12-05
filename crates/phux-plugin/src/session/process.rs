use super::{MAX_SESSION_DURATION, SessionOutcome, SessionOutput, Worker};
use crate::wire::{
    Capability, ChildMessage, EffectReply, EffectRequest, EffectResult, HostMessage,
    MAX_FRAME_BYTES, MAX_REQUESTS,
};
use crate::{ActionContext, PluginActionError, PluginActionRequest};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

mod framing;
use framing::{read_frame, validate_reply, write_message};

pub(super) struct SessionSpec {
    root: PathBuf,
    argv: Vec<String>,
    plugin_id: String,
    action_id: String,
    context: ActionContext,
    capabilities: Vec<Capability>,
    state: PathBuf,
    deadline: Duration,
}

impl SessionSpec {
    pub(super) fn resolve(
        config: &Path,
        request: &PluginActionRequest,
        supported: &[Capability],
    ) -> Result<Self, PluginActionError> {
        let (root, action) = crate::resolve_action(config, request)?;
        if action.protocol != phux_config::plugin::ActionProtocol::StdioV1 {
            return Err(PluginActionError::ProtocolRequired);
        }
        if serde_json::to_vec(&request.context)?.len() > 16 * 1024 {
            return Err(PluginActionError::ContextTooLarge);
        }
        let state = crate::paths::default_plugin_state_dir(&request.plugin_id);
        crate::paths::create_state_dir(&state)?;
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
            deadline: request
                .timeout
                .unwrap_or(MAX_SESSION_DURATION)
                .min(MAX_SESSION_DURATION),
        })
    }
}

/// This guard owns only the newly spawned process group, never a socket/port/name.
struct OwnedGroup {
    #[cfg(unix)]
    pid: nix::unistd::Pid,
}
impl OwnedGroup {
    fn new(child: &Child) -> Result<Self, String> {
        let id = child.id().ok_or("spawned child has no process ID")?;
        #[cfg(unix)]
        {
            Ok(Self {
                pid: nix::unistd::Pid::from_raw(
                    i32::try_from(id).map_err(|error| error.to_string())?,
                ),
            })
        }
        #[cfg(not(unix))]
        {
            let _ = id;
            Ok(Self {})
        }
    }
    fn kill(&self) {
        #[cfg(unix)]
        {
            let _ = nix::sys::signal::killpg(self.pid, nix::sys::signal::Signal::SIGKILL);
        }
    }
}
impl Drop for OwnedGroup {
    fn drop(&mut self) {
        self.kill();
    }
}

pub(super) async fn run(spec: SessionSpec, mut worker: Worker) {
    let output = run_owned(&spec, &mut worker).await;
    let _ = worker.completion.send(output);
}

async fn run_owned(spec: &SessionSpec, worker: &mut Worker) -> SessionOutput {
    let mut diagnostics = String::new();
    let mut cancel = worker.cancel.clone();
    let result = tokio::select! {
        biased;
        _ = cancel.changed() => Err((SessionOutcome::Cancelled, "invocation owner retired".to_owned())),
        result = tokio::time::timeout(spec.deadline, execute(spec, worker, &mut diagnostics)) => match result {
            Ok(result) => result.map_err(|error| (SessionOutcome::Failed, error)),
            Err(_) => Err((SessionOutcome::TimedOut, "stdio-v1 session deadline expired".to_owned())),
        },
    };
    let (outcome, exit_code, message) = match result {
        Ok((code, message)) => (SessionOutcome::Completed, code, message),
        Err((outcome, error)) => {
            diagnostics.push_str(&format!("\n{error}"));
            (outcome, None, String::new())
        }
    };
    SessionOutput {
        outcome,
        exit_code,
        diagnostics,
        message,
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
) -> Result<(Option<i32>, String), String> {
    let mut child = spawn(spec)?;
    let group = OwnedGroup::new(&child)?;
    let mut stdin = child.stdin.take().ok_or("missing child stdin")?;
    let stdout = child.stdout.take().ok_or("missing child stdout")?;
    let stderr = child.stderr.take().ok_or("missing child stderr")?;
    let hello = HostMessage::Hello {
        protocol: "stdio-v1",
        context: spec.context.clone(),
        capabilities: spec.capabilities.clone(),
        state_path: spec.state.clone(),
    };
    write_message(&mut stdin, &hello).await?;
    let stderr_read = async {
        let mut bytes = Vec::new();
        let count = stderr
            .take(u64::try_from(MAX_FRAME_BYTES + 1).map_err(|error| error.to_string())?)
            .read_to_end(&mut bytes)
            .await
            .map_err(|error| error.to_string())?;
        diagnostics.push_str(&String::from_utf8_lossy(
            &bytes[..bytes.len().min(MAX_FRAME_BYTES)],
        ));
        if count > MAX_FRAME_BYTES {
            return Err("stderr exceeds diagnostic limit".to_owned());
        }
        Ok(())
    };
    let (result, ()) = tokio::try_join!(
        dialogue(spec, worker, &mut child, &group, stdin, stdout),
        stderr_read
    )?;
    Ok(result)
}

async fn dialogue(
    spec: &SessionSpec,
    worker: &mut Worker,
    child: &mut Child,
    group: &OwnedGroup,
    mut stdin: ChildStdin,
    stdout: ChildStdout,
) -> Result<(Option<i32>, String), String> {
    let mut stdout = BufReader::new(stdout);
    let mut expected = 1;
    let mut total = 0;
    loop {
        let frame = read_frame(&mut stdout, &mut total)
            .await?
            .ok_or("child exited without complete")?;
        let message: ChildMessage = serde_json::from_slice(&frame)
            .map_err(|error| format!("invalid stdio-v1 frame: {error}"))?;
        match message {
            ChildMessage::Complete { message } => {
                stdin.shutdown().await.map_err(|error| error.to_string())?;
                let status = child.wait().await.map_err(|error| error.to_string())?;
                group.kill();
                if read_frame(&mut stdout, &mut total).await?.is_some() {
                    return Err("unexpected frame after complete".into());
                }
                if !status.success() {
                    return Err(format!("child exited with {status}"));
                }
                return Ok((status.code(), message));
            }
            ChildMessage::Request { id, effect } => {
                if id != expected || id > MAX_REQUESTS {
                    return Err("request IDs must be sequential, starting at 1, at most 128".into());
                }
                effect.validate()?;
                let request = EffectRequest { id, effect };
                let reply = effect_reply(spec, worker, &request, &mut stdout, &mut total).await?;
                validate_reply(&request, &reply)?;
                write_message(&mut stdin, &HostMessage::Reply(reply)).await?;
                expected += 1;
            }
        }
    }
}

async fn effect_reply(
    spec: &SessionSpec,
    worker: &mut Worker,
    request: &EffectRequest,
    stdout: &mut BufReader<ChildStdout>,
    total: &mut usize,
) -> Result<EffectReply, String> {
    if !spec.capabilities.contains(&request.effect.capability()) {
        return Ok(EffectReply { id: request.id, result: EffectResult::Unsupported { reason: "capability unavailable on invoking client (headless clients cannot borrow another client)".into() } });
    }
    worker
        .requests
        .try_send(request.clone())
        .map_err(|error| format!("effect channel unavailable: {error}"))?;
    tokio::select! {
        biased;
        frame = read_frame(stdout, total) => { frame?; Err("child pipelined a frame or exited with an effect pending".into()) },
        reply = worker.replies.recv() => reply.ok_or_else(|| "adapter reply channel retired".into()),
    }
}
