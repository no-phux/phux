//! An independent native journey against a real, isolated `OpenCode` service.
//!
//! The CLI is supplied explicitly by the caller; this lane never searches a
//! user's HOME or PATH. The service, its config, state and the deterministic
//! loopback OpenAI-compatible model all live under the lane's short `/tmp`
//! scratch and are stopped by their own recorded PIDs.
//!
//! The native session is created through the service's own API and bound to an
//! ordinary parent pane by `phux agent session open`; no ACP client stands
//! between the app's direct composer and the service, and the parent's raw
//! bytes are the receipt that no prompt reached its PTY.

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, ensure};
use serde_json::Value;

use super::lane::{Env, Lane, wait_until};

pub(crate) mod binding;
mod bootstrap;
mod events;
pub(crate) mod failure;
mod launch_evidence;
mod model;
mod proof;
mod readiness;
pub(crate) mod receipts;
mod reconnect;

pub(crate) use bootstrap::{environment, version};

/// The one real CLI version this lane's config and protocol are known against.
pub(crate) const VERSION: &str = "2.5.1";
/// The exact distinctive prompt typed through the system field.
pub(crate) const PROMPT: &str = "RUNE-IOS-OPENCODE-20261210";
/// The dedicated prompt whose turn asks one native question.
pub(crate) const QUESTION_PROMPT: &str = "RUNE-IOS-OPENCODE-QUESTION-20261210";
/// The question header and text the loopback model asks.
pub(crate) const QUESTION_HEADER: &str = "Rune check";
pub(crate) const QUESTION_TEXT: &str = "Which test token?";
/// The one option the app must select, and the answer the model receives.
pub(crate) const QUESTION_OPTION: &str = "Cedar";
/// The distinct reply after the persisted answer.
pub(crate) const QUESTION_REPLY: &str = "SYNTHETIC-STUB-QUESTION-ANSWERED-CEDAR";
/// The exact distinctive prompt whose stream the Stop control interrupts.
pub(crate) const STOP_PROMPT: &str = "HOLD_STREAM_FOR_STOP-RUNE-IOS-20261210";
/// The prompt that proves the filled parent PTY sink is live.
pub(crate) const PTY_CONTROL: &str = "RUNE-IOS-PTY-CONTROL-20261210";
pub(crate) const PROVIDER: &str = "local-stub";
pub(crate) const MODEL: &str = "stub-echo";

/// One request the loopback model answered.
#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct Call {
    pub prompt: String,
    pub reply: String,
    pub interrupted: bool,
    pub question: bool,
    pub answer: Option<String>,
    /// When the whole HTTP request had arrived at the stub, not its first byte.
    pub received_unix_ms: u64,
    /// When the whole finite response was written locally, not its remote ack.
    pub responded_unix_ms: Option<u64>,
}

/// UTC wall milliseconds for the journey's diagnostic timestamps.
pub(super) fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

/// The owned `OpenCode` service and loopback model.
pub(crate) struct Fixture {
    pub env: Env,
    pub service_url: String,
    pub service_pid: u32,
    /// The agent-session resource the app opens, e.g. `@3`.
    pub agent: String,
    /// The real provider-native session the service created, `ses_…`.
    pub native: String,
    /// The ordinary pane whose PTY receives no prompt bytes.
    pub terminal: String,
    pub service_json: PathBuf,
    service: Service,
    stub: model::Stub,
}

impl Fixture {
    pub(crate) fn calls(&self) -> Vec<Call> {
        self.stub
            .calls
            .lock()
            .map_or_else(|_| Vec::new(), |calls| calls.clone())
    }

    /// The completed calls, or the fact that the log cannot be trusted.
    pub(crate) fn calls_checked(&self) -> Result<Vec<Call>, ()> {
        self.stub
            .calls
            .lock()
            .map(|calls| calls.clone())
            .map_err(|_| ())
    }

    /// The call count only, for failure evidence (never a false zero).
    pub(crate) fn call_count(&self) -> failure::ModelCalls {
        failure::ModelCalls::read(Some(&self.stub.calls))
    }

    /// A fixture for counts only: no service child and no stub listener.
    #[cfg(test)]
    pub(crate) fn for_call_count(calls: std::sync::Arc<std::sync::Mutex<Vec<Call>>>) -> Self {
        Self {
            env: Env::new(),
            service_url: String::new(),
            service_pid: 0,
            agent: String::new(),
            native: String::new(),
            terminal: String::new(),
            service_json: PathBuf::new(),
            service: Service { child: None },
            stub: model::Stub::for_calls(calls),
        }
    }

    /// Stop the exact foreground child this lane started, once.
    pub(crate) fn stop(&mut self) -> Result<()> {
        let stopped = self.service.stop();
        let _ = fs::remove_file(&self.service_json);
        stopped
    }
}

/// The foreground `opencode serve --service` process. It is retained from the
/// moment it spawns, so a later setup failure cannot leak it.
pub(crate) struct Service {
    child: Option<std::process::Child>,
}

impl Service {
    pub(crate) const fn new(child: std::process::Child) -> Self {
        Self { child: Some(child) }
    }

    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(std::process::Child::id)
    }

    pub(crate) fn exited(&mut self) -> Result<bool> {
        self.child
            .as_mut()
            .map_or(Ok(true), |child| Ok(child.try_wait()?.is_some()))
    }

    pub(crate) fn stop(&mut self) -> Result<()> {
        let Some(mut child) = self.child.take() else {
            return Ok(());
        };
        if child.try_wait()?.is_none() {
            child.kill().context("kill owned OpenCode service")?;
        }
        child.wait().context("reap owned OpenCode service")?;
        Ok(())
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Run a journey command in the isolated work directory, recording its
/// argv and output. This keeps the project root out of the caller's checkout.
fn run_in(lane: &mut Lane, argv: &[String], env: &Env, cwd: &Path, secs: u64) -> Result<String> {
    lane.sequence += 1;
    let stem = format!("journey-command-{:03}", lane.sequence);
    let out = lane.out.join(format!("{stem}.log"));
    let err = lane.out.join(format!("{stem}.stderr.log"));
    fs::write(
        lane.out.join(format!("{stem}.json")),
        serde_json::to_string(argv)? + "\n",
    )?;
    let (program, rest) = argv.split_first().context("empty journey command")?;
    let mut command = Command::new(program);
    command
        .args(rest)
        .env_clear()
        .envs(env)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::from(fs::File::create(&out)?))
        .stderr(std::process::Stdio::from(fs::File::create(&err)?));
    let mut child = command.spawn().context(program.clone())?;
    let Some(status) = wait_until(&mut child, secs)? else {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("{} timed out after {secs}s", argv.join(" "));
    };
    ensure!(
        status.success(),
        "{} failed; see {}",
        argv.join(" "),
        err.display()
    );
    Ok(fs::read_to_string(&out)?)
}

fn free_port() -> Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}

fn service_password(service_json: &Path) -> Result<String> {
    let marker: Value = serde_json::from_slice(&fs::read(service_json)?)?;
    marker["password"]
        .as_str()
        .filter(|password| !password.is_empty())
        .map(str::to_owned)
        .context("OpenCode service registered no password")
}

#[cfg(test)]
mod service_tests {
    use super::*;

    #[test]
    fn the_foreground_service_child_is_reaped_once() {
        let child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let mut service = Service::new(child);
        assert!(service.pid().is_some());
        service.stop().unwrap();
        assert!(service.exited().unwrap());
        service.stop().unwrap();
    }
}
