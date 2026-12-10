//! An independent native journey against a real, isolated `OpenCode` service.
//!
//! The CLI is supplied explicitly by the caller; this lane never searches a
//! user's HOME or PATH. The service, its config, state and the deterministic
//! loopback OpenAI-compatible model all live under the lane's short `/tmp`
//! scratch and are stopped by their own recorded PIDs.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};

use super::lane::{Env, Lane, text, wait_until};
use super::reports::{OPENCODE_MARKER, SESSION, validate_opencode};

/// The one real CLI version this lane's config and protocol are known against.
pub(crate) const VERSION: &str = "2.5.1";
/// The exact distinctive prompt typed through the system field.
pub(crate) const PROMPT: &str = "RUNE-IOS-OPENCODE-20261210";
pub(crate) const STOP_PROMPT: &str = "HOLD_STREAM_FOR_STOP-RUNE-IOS-20261210";
const PROVIDER: &str = "local-stub";
const MODEL: &str = "stub-echo";

/// Check an explicit `OpenCode` binary and its version before touching a
/// simulator. No PATH or HOME discovery, and no unrelated version.
pub(crate) fn version(path: &Path) -> Result<String> {
    ensure!(path.is_absolute(), "OpenCode must be an absolute path");
    let meta = fs::metadata(path).with_context(|| format!("no OpenCode at {}", path.display()))?;
    ensure!(meta.is_file(), "OpenCode is not a file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        ensure!(
            meta.permissions().mode() & 0o111 != 0,
            "OpenCode is not executable"
        );
    }
    let output = Command::new(path)
        .arg("--version")
        .env_clear()
        .output()
        .with_context(|| format!("cannot run {} --version", path.display()))?;
    ensure!(output.status.success(), "OpenCode --version failed");
    let text = String::from_utf8_lossy(&output.stdout);
    let text = text.trim();
    Ok(text
        .strip_prefix("opencode v")
        .or_else(|| text.strip_prefix('v'))
        .unwrap_or(text)
        .to_owned())
}

/// The private environment for the service, phux server, ACP launch and CLI.
pub(crate) fn environment(scratch: &Path, opencode: &Path) -> Result<Env> {
    for name in [
        "home", "config", "state", "data", "cache", "prefs", "tmp", "work",
    ] {
        fs::create_dir_all(scratch.join(name))?;
    }
    let at = |name: &str| text(&scratch.join(name));
    let path = opencode.parent().context("OpenCode has no directory")?;
    let path = format!("{}:/usr/bin:/bin", text(path));
    let pairs: [(&str, String); 12] = [
        ("HOME", at("home")),
        ("XDG_CONFIG_HOME", at("config")),
        ("XDG_STATE_HOME", at("state")),
        ("XDG_DATA_HOME", at("data")),
        ("XDG_CACHE_HOME", at("cache")),
        ("RUNE_PREFS_DIR", at("prefs")),
        ("TMPDIR", at("tmp")),
        ("PATH", path),
        ("SHELL", "/bin/sh".into()),
        ("TERM", "xterm-256color".into()),
        ("LANG", "en_US.UTF-8".into()),
        ("PHUX_WS_SECURE", "1".into()),
    ];
    Ok(pairs
        .into_iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect::<BTreeMap<_, _>>())
}

/// One request the loopback model answered.
#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct Call {
    pub prompt: String,
    pub reply: String,
    pub interrupted: bool,
}

/// The owned `OpenCode` service and loopback model.
pub(crate) struct Fixture {
    pub env: Env,
    pub service_url: String,
    pub service_pid: u32,
    pub agent: String,
    pub native: String,
    pub terminal: String,
    service_json: PathBuf,
    service: Service,
    stub: Stub,
}

impl Fixture {
    pub(crate) fn calls(&self) -> Vec<Call> {
        self.stub
            .calls
            .lock()
            .map_or_else(|_| Vec::new(), |calls| calls.clone())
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
struct Service {
    child: Option<std::process::Child>,
}

impl Service {
    const fn new(child: std::process::Child) -> Self {
        Self { child: Some(child) }
    }

    fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(std::process::Child::id)
    }

    fn exited(&mut self) -> Result<bool> {
        self.child
            .as_mut()
            .map_or(Ok(true), |child| Ok(child.try_wait()?.is_some()))
    }

    fn stop(&mut self) -> Result<()> {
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

impl Lane {
    /// Start the explicit `OpenCode` service and its deterministic loopback
    /// model. The phux server follows, using the same isolated environment.
    pub(crate) fn start_opencode(&mut self) -> Result<()> {
        let bin = self
            .opencode_bin
            .clone()
            .context("the OpenCode journey needs an explicit CLI path")?;
        let env = environment(&self.scratch, &bin)?;
        let stub = Stub::start()?;
        let config = self.scratch.join("config/opencode");
        fs::create_dir_all(&config)?;
        fs::write(
            config.join("opencode.json"),
            serde_json::to_vec_pretty(&json!({
                "model": {"providerID": PROVIDER, "model": MODEL},
                "small_model": {"providerID": PROVIDER, "model": MODEL},
                "disabled_providers": ["opencode"],
                "providers": {PROVIDER: {
                    "name": "Local Stub",
                    "package": "@opencode/ai/providers/openai-compatible",
                    "settings": {"baseURL": stub.base_url.clone(), "apiKey": "local-test-stub-only"},
                    "models": {MODEL: {"name": "Stub Echo"}},
                }},
            }))?,
        )?;
        let port = free_port()?;
        let work = self.scratch.join("work");
        run_in(
            self,
            &[
                text(&bin),
                "service".into(),
                "set".into(),
                "port".into(),
                port.to_string(),
            ],
            &env,
            &work,
            30,
        )?;
        let service_log = fs::File::create(self.out.join("opencode-service.log"))?;
        let mut service = Command::new(&bin);
        service
            .args(["serve", "--service"])
            .env_clear()
            .envs(&env)
            .current_dir(&work)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::from(service_log.try_clone()?))
            .stderr(std::process::Stdio::from(service_log));
        let mut service = Service::new(service.spawn().context("start owned OpenCode service")?);
        let service_pid = service.pid().context("OpenCode service has no child PID")?;
        let service_json = self.scratch.join("state/opencode/service.json");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !service_json.is_file() {
            ensure!(
                !service.exited()?,
                "OpenCode service exited before writing service.json"
            );
            ensure!(
                Instant::now() < deadline,
                "OpenCode service never wrote service.json"
            );
            thread::sleep(Duration::from_millis(100));
        }
        let marker: Value = serde_json::from_slice(&fs::read(&service_json)?)?;
        ensure!(
            marker["pid"].as_u64() == Some(u64::from(service_pid)),
            "OpenCode service marker names a different PID"
        );
        let service_url = marker["url"]
            .as_str()
            .filter(|url| url.starts_with("http://127.0.0.1:"))
            .context("OpenCode service is not loopback")?
            .to_owned();
        self.journey = Some(Fixture {
            env,
            service_url,
            service_pid,
            agent: String::new(),
            native: String::new(),
            terminal: String::new(),
            service_json,
            service,
            stub,
        });
        Ok(())
    }

    /// Start the ACP session on the isolated phux server and wait for its
    /// native `OpenCode` id.
    #[expect(
        clippy::too_many_lines,
        reason = "one isolated ACP handshake with its owned evidence"
    )]
    pub(crate) fn launch_opencode_acp(&mut self) -> Result<()> {
        let env = self
            .journey
            .as_ref()
            .context("no OpenCode fixture")?
            .env
            .clone();
        let bin = self.opencode_bin.clone().context("no OpenCode CLI")?;
        let phux = text(&self.phux);
        let socket = text(&self.scratch.join("s"));
        let work = self.scratch.join("work");
        let output = run_in(
            self,
            &[
                phux.clone(),
                "--socket".into(),
                socket.clone(),
                "launch".into(),
                "opencode".into(),
                "--acp".into(),
                "--session".into(),
                SESSION.into(),
                "--json".into(),
            ],
            &env,
            &work,
            60,
        )?;
        let launch: Value = serde_json::from_str(&output).context("ACP launch JSON")?;
        let agent = launch["agent_session_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("ACP launch has no agent session id")?
            .to_owned();
        let mut native = None;
        for _ in 0..100 {
            let (ok, output) = self.quiet(
                &[
                    phux.clone(),
                    "--socket".into(),
                    socket.clone(),
                    "agent".into(),
                    "log".into(),
                    "--json".into(),
                    agent.clone(),
                ],
                Some(&env),
                30,
            )?;
            if ok && let Ok(log) = serde_json::from_str::<Value>(&output) {
                native = log["native_id"]
                    .as_str()
                    .filter(|id| id.starts_with("ses_"))
                    .map(str::to_owned);
            }
            if native.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        let native = native.context("ACP session never reported a native OpenCode id")?;
        let ls = run_in(
            self,
            &[
                phux,
                "--socket".into(),
                socket,
                "ls".into(),
                "--json".into(),
            ],
            &env,
            &work,
            30,
        )?;
        let listed: Value = serde_json::from_str(&ls).context("OpenCode lane ls JSON")?;
        let terminal = listed["resources"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|resource| resource["id"].as_str() == Some(&agent))
            .and_then(|resource| resource["parent"].as_str())
            .filter(|parent| !parent.is_empty())
            .context("the OpenCode agent has no parent terminal")?
            .to_owned();
        let title = json!({"title": "Isolated iOS OpenCode journey"});
        run_in(
            self,
            &[
                text(&bin),
                "api".into(),
                "PATCH".into(),
                format!("/api/session/{native}"),
                "-d".into(),
                title.to_string(),
            ],
            &env,
            &work,
            30,
        )?;
        let model = json!({"model": {"providerID": PROVIDER, "id": MODEL}});
        run_in(
            self,
            &[
                text(&bin),
                "api".into(),
                "POST".into(),
                format!("/api/session/{native}/model"),
                "-d".into(),
                model.to_string(),
            ],
            &env,
            &work,
            30,
        )?;
        let fixture = self.journey.as_mut().context("no OpenCode fixture")?;
        fixture.agent = agent;
        fixture.native = native;
        fixture.terminal = terminal;
        Ok(())
    }

    /// The parent terminal's server-rendered screen, as JSON. It is a
    /// side-effect-free read of the pane that would receive any leaked input.
    fn snapshot_opencode_terminal(&mut self) -> Result<String> {
        let fixture = self.journey.as_ref().context("no OpenCode fixture")?;
        let (env, terminal) = (fixture.env.clone(), fixture.terminal.clone());
        ensure!(
            !terminal.is_empty(),
            "no parent terminal for the OpenCode agent"
        );
        let phux = text(&self.phux);
        let socket = text(&self.scratch.join("s"));
        let work = self.scratch.join("work");
        run_in(
            self,
            &[
                phux,
                "--socket".into(),
                socket,
                "snapshot".into(),
                terminal,
                "--json".into(),
            ],
            &env,
            &work,
            30,
        )
    }

    /// Install and launch the simulator app with the lab on and the journey
    /// arguments, then wait for its independent receipt.
    pub(crate) fn run_opencode_app(&mut self, configuration: &Value) -> Result<Value> {
        let agent = self
            .journey
            .as_ref()
            .context("no OpenCode fixture")?
            .agent
            .clone();
        self.create_simulator()?;
        let pid = self.launch_opencode(configuration, &agent, PROMPT)?;
        let documents = self
            .documents
            .clone()
            .context("app container not resolved")?;
        let source = documents.join("rune-opencode.json");
        let deadline = Instant::now() + Duration::from_secs(90);
        while !source.is_file() {
            self.require_alive(pid)?;
            ensure!(
                Instant::now() < deadline,
                "native OpenCode journey wrote no receipt"
            );
            self.host.clock.sleep(0.5);
        }
        let receipt: Value = serde_json::from_slice(&fs::read(&source)?)?;
        fs::copy(&source, self.out.join("rune-opencode.json"))?;
        validate_opencode(&receipt, &agent, PROMPT)?;
        self.screenshot("ios-opencode.png")?;
        self.require_alive(pid)?;
        Ok(receipt)
    }

    /// The independent journey pipeline, leaving the terminal lane alone.
    pub(crate) fn opencode_pipeline(&mut self) -> Result<()> {
        self.start_opencode()?;
        let configuration = self.start_server()?;
        self.launch_opencode_acp()?;
        let before = self.snapshot_opencode_terminal()?;
        let receipt = self.run_opencode_app(&configuration)?;
        let after = self.snapshot_opencode_terminal()?;
        fs::write(self.out.join("opencode-terminal-before.json"), &before)?;
        fs::write(self.out.join("opencode-terminal-after.json"), &after)?;
        for prompt in [PROMPT, STOP_PROMPT] {
            ensure!(
                !before.contains(prompt) && !after.contains(prompt),
                "OpenCode prompt marker found on the parent terminal"
            );
        }
        let mut calls = Vec::new();
        for _ in 0..50 {
            calls = self
                .journey
                .as_ref()
                .context("no OpenCode fixture")?
                .calls();
            if calls
                .iter()
                .any(|call| call.prompt == STOP_PROMPT && call.interrupted)
            {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        ensure!(
            calls
                .iter()
                .any(|call| call.prompt == STOP_PROMPT && call.interrupted),
            "OpenCode Stop did not interrupt the holding model stream"
        );
        let fixture = self.journey.as_ref().context("no OpenCode fixture")?;
        let evidence = json!({
            "schema": 1, "journey": "opencode", "transport": format!("paired-{}", self.transport),
            "agent": fixture.agent, "native_id": fixture.native,
            "opencode_version": VERSION, "service_url": fixture.service_url,
            "service_pid": fixture.service_pid,
            "prompt": PROMPT, "stop_prompt": STOP_PROMPT, "receipt": receipt,
            "stub_calls": calls, "prompt_markers_absent_from_terminal_snapshots": true,
            "input_proof": "UIKit inserts text into the labelled field; neither prompt marker is visible in the parent terminal snapshots",
        });
        fs::write(
            self.out.join("opencode-evidence.json"),
            serde_json::to_string_pretty(&evidence)? + "\n",
        )?;
        Ok(())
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
        bail!("{} timed out after {secs}s", argv.join(" "));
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

mod model;
use model::Stub;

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
