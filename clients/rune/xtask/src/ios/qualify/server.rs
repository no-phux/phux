//! The isolated, paired dev server the simulator connects to.

use std::fs::{self, File};
use std::os::unix::fs::FileTypeExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail, ensure};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde_json::{Value, json};

use super::lane::{Env, Lane, strings, text, wait_until};
use super::reports::SESSION;

/// `urllib.parse.quote`'s safe set, which the app's link parser expects.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.');
const QUOTE: &AsciiSet = &UNRESERVED.remove(b'_').remove(b'~').remove(b'/');

/// The isolated server's environment: fresh private directories only.
pub(crate) fn server_environment(scratch: &Path) -> Result<Env> {
    for name in ["home", "config", "prefs"] {
        fs::create_dir(scratch.join(name))?;
    }
    let at = |name: &str| text(&scratch.join(name));
    #[rustfmt::skip]
    let pairs = [
        ("HOME", at("home")), ("XDG_CONFIG_HOME", at("config")),
        ("XDG_DATA_HOME", at("data")), ("XDG_STATE_HOME", at("state")),
        ("PATH", "/usr/bin:/bin".into()), ("SHELL", "/bin/sh".into()),
        ("TERM", "xterm-256color".into()), ("TMPDIR", text(scratch)),
        ("PHUX_PROFILE", "rune-ios-qualification".into()), ("PHUX_WS_SECURE", "1".into()),
        ("RUNE_PREFS_DIR", at("prefs")),
    ];
    let env = pairs.into_iter().map(|(k, v)| (k.into(), v.into()));
    Ok(env.collect())
}

/// `phux pair --json --enroll`: the fields the pairing link carries.
#[derive(Deserialize)]
struct Pair {
    quic_addr: String,
    ws_addr: Option<String>,
    cert_fingerprint: String,
    ca_fingerprint: String,
    token: String,
    enrollment_ticket: String,
}

/// Whether the server that wrote `log` is the one asked for: a phux without 2.0
/// would serve 1.x at any socket.
pub(crate) fn came_up(line_two: bool, log: &str) -> Result<()> {
    let is_two = log.contains("server: phux 2.0 (");
    ensure!(
        is_two == line_two,
        "the wrong server came up; see server.log"
    );
    Ok(())
}

impl Lane {
    /// Prepare this lane's private environment, policy and workload authority.
    fn prepare_server(&mut self) -> Result<Env> {
        let mut env = if let Some(opencode) = &self.opencode_bin {
            super::opencode::environment(&self.scratch, opencode)?
        } else {
            server_environment(&self.scratch)?
        };
        // Extra server phases are opt-in for this isolated fixture only.
        let log = "phux=info,warn,phux_server::publication_diagnostics=debug,\
                   phux_server::enrollment_diagnostics=debug,phux_server::native_launch=debug";
        env.insert("RUST_LOG".into(), log.into());
        if self.opencode_bin.is_some() {
            // ACP owns a separate OpenCode server even when the direct
            // service is warm. Its startup logs live in the guardian's PTY;
            // retain them only as failure evidence, never readiness.
            env.insert("OPENCODE_PRINT_LOGS".into(), "1".into());
        }
        let config = self.scratch.join("config/phux");
        fs::create_dir_all(&config)?;
        fs::write(config.join("config.toml"), "[policy]\nmode = \"paired\"\n")?;
        let phux = text(&self.phux);
        // Offline, so not --socket; HOME/config/state are this lane's own.
        let init = strings([&phux, "workload", "authority", "--init"]);
        self.run(&init, 30, Some(&env))?;
        Ok(env)
    }

    /// Start the isolated, paired dev server: the connection document the
    /// fresh simulator imports.
    pub(crate) fn start_server(&mut self) -> Result<Value> {
        // A 2.0 server is asked for by the name of its socket.
        let name = if self.line_two { "phux2.sock" } else { "s" };
        let socket = self.scratch.join(name);
        let address = text(&socket);
        let env = self.prepare_server()?;
        let log = File::create(self.out.join("server.log"))?;
        let mut command = Command::new(&self.phux);
        command.args(["--socket", &address, "server", "--session", SESSION]);
        command.args(["--quic", "127.0.0.1:0", "--listen", "127.0.0.1:0"]);
        let cwd = if self.opencode_bin.is_some() {
            self.scratch.join("work")
        } else {
            self.scratch.clone()
        };
        command.env_clear().envs(&env).current_dir(cwd);
        command.stdin(Stdio::null());
        command.stdout(log.try_clone()?).stderr(log);
        let server = self
            .server
            .insert(command.spawn().context("cannot start the dev server")?);
        fs::write(
            self.out.join("server-pid.txt"),
            format!("{}\n", server.id()),
        )?;
        let deadline = self.host.clock.now() + 30.0;
        while !fs::metadata(&socket).is_ok_and(|m| m.file_type().is_socket()) {
            if server.try_wait()?.is_some() {
                bail!("isolated dev server exited; see server.log");
            }
            let late = self.host.clock.now() >= deadline;
            ensure!(!late, "isolated dev server never listened");
            self.host.clock.sleep(0.1);
        }
        came_up(
            self.line_two,
            &fs::read_to_string(self.out.join("server.log"))?,
        )?;
        if self.line_two {
            self.let_guest_in(&env, &address)?;
        }
        self.pair_server(&env, &address)
    }

    fn pair_server(&mut self, env: &Env, address: &str) -> Result<Value> {
        // Never log the pairing document: only the simulator's Documents see it.
        let phux = text(&self.phux);
        let pair = strings([&phux, "--socket", address, "pair", "--json", "--enroll"]);
        let (paired, output) = self.quiet(&pair, Some(env), 30)?;
        ensure!(paired, "phux pair failed");
        let pair = serde_json::from_str(&output).context("unexpected phux pair output")?;
        self.connection(&pair)
    }

    /// The direct QUIC-only pairing link native SSH setup produces, plus the
    /// WSS endpoint to qualify; the app runs its real importer and enrollment.
    fn connection(&self, pair: &Pair) -> Result<Value> {
        let quic = format!("quic://{}", pair.quic_addr);
        #[rustfmt::skip]
        let fields = [
            ("quic", &*quic), ("name", SESSION), ("fp", &pair.cert_fingerprint),
            ("ca", &pair.ca_fingerprint), ("token", &pair.token),
            ("enroll", &pair.enrollment_ticket),
        ];
        let field = |(k, v): &(&str, &str)| format!("{k}={}", utf8_percent_encode(v, QUOTE));
        let query: Vec<String> = fields.iter().map(field).collect();
        let link = format!("https://phux.sh/connect?{}", query.join("&"));
        let mut configuration = json!({ "pairing_link": link });
        if self.transport == "wss" {
            let endpoint = pair.ws_addr.as_ref();
            let endpoint = endpoint.context("phux pair reported no WSS address")?;
            configuration["qualification_endpoint"] = format!("wss://{endpoint}").into();
        }
        Ok(configuration)
    }

    /// Stop the server this lane started, by its own PID: TERM, then KILL.
    pub(crate) fn stop_server(&mut self) -> Result<()> {
        let Some(server) = &mut self.server else {
            return Ok(());
        };
        if server.try_wait()?.is_some() {
            return Ok(());
        }
        kill(Pid::from_raw(i32::try_from(server.id())?), Signal::SIGTERM)?;
        if wait_until(server, 10)?.is_none() {
            server.kill()?;
            wait_until(server, 10)?.context("server survived SIGKILL")?;
        }
        Ok(())
    }
}
