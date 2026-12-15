//! The owned real `OpenCode` service and the ordinary parent pane the direct
//! session rides on.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};

use super::{Fixture, MODEL, PROVIDER, Service, free_port, model::Stub, run_in};
use crate::ios::qualify::lane::{Env, Lane, text};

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

/// The private environment for the service, phux server, parent pane and CLI.
pub(crate) fn environment(scratch: &Path, opencode: &Path) -> Result<Env> {
    for name in [
        "home", "config", "state", "data", "cache", "prefs", "tmp", "work",
    ] {
        fs::create_dir_all(scratch.join(name))?;
    }
    let at = |name: &str| text(&scratch.join(name));
    let path = opencode.parent().context("OpenCode has no directory")?;
    let path = format!("{}:/usr/bin:/bin", text(path));
    let pairs: [(&str, String); 16] = [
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
        // The lane config defines the only model it uses. Neither startup
        // nor first admission should depend on the public catalog or updater.
        ("OPENCODE_DISABLE_MODELS_FETCH", "1".into()),
        ("OPENCODE_DISABLE_AUTOUPDATE", "1".into()),
        // 2.5.1 otherwise discovers ancestor project configs and ~/.opencode
        // even with fresh HOME/XDG paths. Only this lane's config may apply.
        ("OPENCODE_DISABLE_PROJECT_CONFIG", "1".into()),
        // The fixture never edits its project or reloads config. Avoid
        // starting six filesystem watchers on the ACP launch path.
        ("OPENCODE_DISABLE_FILEWATCHER", "1".into()),
    ];
    Ok(pairs
        .into_iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect::<std::collections::BTreeMap<_, _>>())
}

/// The exact `phux spawn` argv for the parent sink: an ordinary pane whose
/// raw bytes prove no prompt reached a PTY. The explicit cwd is the lane's
/// work directory, so the guardian a new launch resolves is in the same
/// project as the native service, never the isolated HOME.
fn sink_spawn_argv(
    phux: &str,
    socket: &str,
    root: &str,
    sink: &str,
    log: &str,
    work: &str,
) -> Vec<String> {
    [
        phux,
        "--socket",
        socket,
        "spawn",
        "--json",
        "--target",
        root,
        "--cwd",
        work,
        "--split",
        "vertical",
        "--",
        sink,
        "ios",
        "qualify-sink",
        log,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

fn write_config(config: &Path, base_url: &str) -> Result<()> {
    fs::create_dir_all(config)?;
    fs::write(
        config.join("opencode.json"),
        serde_json::to_vec_pretty(&json!({
            "model": {"providerID": PROVIDER, "model": MODEL},
            "agents": {"title": {"model": {"providerID": PROVIDER, "model": MODEL}}},
            "disabled_providers": ["opencode"],
            "providers": {PROVIDER: {
                "name": "Local Stub",
                "package": "@opencode/ai/providers/openai-compatible",
                "settings": {"baseURL": base_url, "apiKey": "local-test-stub-only"},
                "models": {MODEL: {"name": "Stub Echo"}},
            }},
        }))?,
    )?;
    Ok(())
}

fn spawn_service(bin: &Path, env: &Env, work: &Path, log: &Path) -> Result<Service> {
    let service_log = fs::File::create(log)?;
    let mut service = Command::new(bin);
    service
        .args(["serve", "--service"])
        .env_clear()
        .envs(env)
        .current_dir(work)
        .stdin(Stdio::null())
        .stdout(Stdio::from(service_log.try_clone()?))
        .stderr(Stdio::from(service_log));
    Ok(Service::new(
        service.spawn().context("start owned OpenCode service")?,
    ))
}

fn service_url(service: &mut Service, marker: &Path, service_pid: u32) -> Result<String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !marker.is_file() {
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
    let marker: Value = serde_json::from_slice(&fs::read(marker)?)?;
    ensure!(
        marker["pid"].as_u64() == Some(u64::from(service_pid)),
        "OpenCode service marker names a different PID"
    );
    let url = marker["url"]
        .as_str()
        .filter(|url| url.starts_with("http://127.0.0.1:"))
        .context("OpenCode service is not loopback")?;
    Ok(url.to_owned())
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
        write_config(&config, &stub.base_url)?;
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
        let mut service = spawn_service(&bin, &env, &work, &self.out.join("opencode-service.log"))?;
        let service_pid = service.pid().context("OpenCode service has no child PID")?;
        let service_json = self.scratch.join("state/opencode/service.json");
        let service_url = service_url(&mut service, &service_json, service_pid)?;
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

    /// Create the provider-native session through the service's own API, in
    /// the lane's work directory, and point it at the loopback model.
    pub(crate) fn create_opencode_session(&mut self) -> Result<()> {
        let (env, bin, work) = self.opencode_parts()?;
        let created = run_in(
            self,
            &[
                text(&bin),
                "api".into(),
                "POST".into(),
                "/api/session".into(),
                "-d".into(),
                json!({
                    "title": "Isolated iOS OpenCode journey",
                    "location": {"directory": text(&work)},
                })
                .to_string(),
            ],
            &env,
            &work,
            30,
        )?;
        let created: Value = serde_json::from_str(&created).context("session create JSON")?;
        let native = created["data"]["id"]
            .as_str()
            .filter(|id| id.starts_with("ses_"))
            .context("OpenCode created no native session id")?
            .to_owned();
        let work_text = text(&work);
        let session_dir = created["data"]["location"]["directory"]
            .as_str()
            .filter(|dir| !dir.is_empty())
            .context("OpenCode created a session with no location directory")?;
        ensure!(
            session_dir == work_text,
            "OpenCode session location {session_dir} does not match work directory {work_text}"
        );
        run_in(
            self,
            &[
                text(&bin),
                "api".into(),
                "POST".into(),
                format!("/api/session/{native}/model"),
                "-d".into(),
                json!({"model": {"providerID": PROVIDER, "id": MODEL}}).to_string(),
            ],
            &env,
            &work,
            30,
        )?;
        self.fixture_mut()?.native = native;
        Ok(())
    }

    /// Run a raw-byte sink in an ordinary parent pane and bind the API-created
    /// session to it. The app reaches the real service through that pane's own
    /// registration; no ACP client sits in the path.
    pub(crate) fn bind_parent_sink(&mut self) -> Result<()> {
        let (env, _, work) = self.opencode_parts()?;
        let log = self.scratch.join("parent.input");
        fs::write(&log, b"")?;
        let sink = std::env::current_exe().context("the qualification binary has no path")?;
        let root = self.opencode_root_pane(&env)?;
        let phux = text(&self.phux);
        let socket = text(&self.scratch.join("s"));
        let argv = sink_spawn_argv(
            &phux,
            &socket,
            &root,
            &text(&sink),
            &text(&log),
            &text(&work),
        );
        let spawned = run_in(self, &argv, &env, &work, 30)?;
        let spawned: Value = serde_json::from_str(&spawned).context("spawn JSON")?;
        let terminal = spawned["terminal_id"]
            .as_u64()
            .map(|id| format!("@{id}"))
            .context("the sink pane has no terminal id")?;
        let native = self.fixture()?.native.clone();
        let opened = run_in(
            self,
            &[
                phux,
                "--socket".into(),
                socket,
                "agent".into(),
                "session".into(),
                "open".into(),
                terminal.clone(),
                "--provider".into(),
                "opencode".into(),
                "--native-id".into(),
                native,
                "--json".into(),
            ],
            &env,
            &work,
            30,
        )?;
        let opened: Value = serde_json::from_str(&opened).context("agent session open JSON")?;
        let agent = opened["resource"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("the OpenCode agent session has no resource")?
            .to_owned();
        let fixture = self.fixture_mut()?;
        fixture.terminal = terminal;
        fixture.agent = agent;
        Ok(())
    }

    /// The environment, CLI and work directory of the owned journey.
    pub(crate) fn opencode_parts(&self) -> Result<(Env, PathBuf, PathBuf)> {
        let fixture = self.fixture()?;
        let bin = self
            .opencode_bin
            .clone()
            .context("the OpenCode journey needs an explicit CLI path")?;
        Ok((fixture.env.clone(), bin, self.scratch.join("work")))
    }

    pub(crate) fn fixture(&self) -> Result<&Fixture> {
        self.journey.as_ref().context("no OpenCode fixture")
    }

    pub(crate) fn fixture_mut(&mut self) -> Result<&mut Fixture> {
        self.journey.as_mut().context("no OpenCode fixture")
    }

    /// The seeded terminal in the qualification session, as a selector.
    fn opencode_root_pane(&mut self, env: &Env) -> Result<String> {
        let phux = text(&self.phux);
        let socket = text(&self.scratch.join("s"));
        let argv = [
            phux,
            "--socket".into(),
            socket,
            "ls".into(),
            "--json".into(),
        ];
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let (ok, listed) = self.quiet(&argv, Some(env), 30)?;
            if ok
                && let Ok(listed) = serde_json::from_str::<Value>(&listed)
                && let Some(root) = listed["resources"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|resource| {
                        resource["kind"].as_str() == Some("terminal")
                            && resource["parent"].is_null()
                            && resource["lifecycle"].as_str() != Some("exited")
                    })
                    .and_then(|resource| resource["id"].as_str())
                    .filter(|root| !root.is_empty())
            {
                return Ok(root.to_owned());
            }
            ensure!(
                Instant::now() < deadline,
                "the qualification session seeded no terminal"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_pins_primary_and_title_models_to_the_local_stub() -> Result<()> {
        let root = tempfile::tempdir()?;
        let config = root.path().join("config");
        let base_url = "http://127.0.0.1:12345/v1";
        write_config(&config, base_url)?;
        let value: Value = serde_json::from_slice(&fs::read(config.join("opencode.json"))?)?;
        let model = json!({"providerID": PROVIDER, "model": MODEL});
        assert_eq!(value["model"], model);
        assert_eq!(value["agents"]["title"]["model"], model);
        assert!(value.get("small_model").is_none());
        assert_eq!(value["disabled_providers"], json!(["opencode"]));
        assert_eq!(
            value["providers"],
            json!({PROVIDER: {
                "name": "Local Stub",
                "package": "@opencode/ai/providers/openai-compatible",
                "settings": {"baseURL": base_url, "apiKey": "local-test-stub-only"},
                "models": {MODEL: {"name": "Stub Echo"}},
            }})
        );
        Ok(())
    }

    #[test]
    fn the_service_uses_only_the_lane_config_not_ancestor_projects() {
        let root = tempfile::tempdir().unwrap();
        let env = environment(root.path(), Path::new("/fixture/bin/opencode")).unwrap();
        assert_eq!(env.len(), 16);
        assert_eq!(
            env.get(std::ffi::OsStr::new("OPENCODE_DISABLE_FILEWATCHER")),
            Some(&OsString::from("1"))
        );
        assert_eq!(
            env.get(std::ffi::OsStr::new("OPENCODE_DISABLE_PROJECT_CONFIG")),
            Some(&OsString::from("1"))
        );
        assert_eq!(
            env.get(std::ffi::OsStr::new("XDG_CONFIG_HOME")),
            Some(&root.path().join("config").into_os_string())
        );
        for key in [
            "PHUX_SOCKET",
            "PHUX_TERMINAL_ID",
            "PHUX_PROFILE",
            "OPENCODE_CONFIG_CONTENT",
        ] {
            assert!(!env.contains_key(std::ffi::OsStr::new(key)), "{key}");
        }
    }

    #[test]
    fn the_parent_sink_spawns_in_the_lane_work_directory() {
        let argv = sink_spawn_argv(
            "phux",
            "sock",
            "@1",
            "/bin/sink",
            "/tmp/parent.input",
            "/tmp/work",
        );
        assert_eq!(
            argv,
            [
                "phux",
                "--socket",
                "sock",
                "spawn",
                "--json",
                "--target",
                "@1",
                "--cwd",
                "/tmp/work",
                "--split",
                "vertical",
                "--",
                "/bin/sink",
                "ios",
                "qualify-sink",
                "/tmp/parent.input",
            ]
        );
        let cwd = argv.iter().position(|arg| arg == "--cwd").unwrap();
        assert_eq!(argv.get(cwd + 1).map(String::as_str), Some("/tmp/work"));
        let command = argv.iter().position(|arg| arg == "--").unwrap();
        assert!(command > cwd);
        assert_eq!(argv.get(command + 1).map(String::as_str), Some("/bin/sink"));
    }
}
