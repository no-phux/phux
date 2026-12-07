//! The throwaway soak server: `release_soak serve`.
//!
//! Isolation: the process re-execs itself with a cleared environment (no
//! `PHUX_SOCKET`, `PHUX_PROFILE`, `PHUX_WS_TOKENS`, `PHUX_WS_TLS_*` or any
//! other `PHUX_*`) and `HOME`/`XDG_*` inside `--dir`, so every default path
//! the server or its pane resolves lands there. Its socket, certificate and
//! token store are explicit paths in `--dir`, and it refuses a socket that is
//! a default or production one. The overlay auto-listener is off.
//!
//! The pane prints 50k warm history lines, enters a full-screen alternate
//! screen, then writes `SQ<12 digits>.` tokens at `--rate` lines per second,
//! each at a cursor-addressed row with its own colour.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use phux_protocol::wire::RemoteListenerTransport;
use phux_protocol::wire::listeners::RemoteListenersReport;
use phux_server::{LaunchCommand, ServerConfig, ServerEnv};
use serde::{Deserialize, Serialize};

pub(crate) const SESSION: &str = "soak";
pub(crate) const HISTORY_LINES: u32 = 50_000;
const WARM_DEADLINE: Duration = Duration::from_secs(300);

#[derive(Debug)]
pub(crate) struct ServeConfig {
    dir: PathBuf,
    quic: Option<SocketAddr>,
    ws: Option<SocketAddr>,
    rate: u32,
    /// Stop when stdin closes (the local-mode parent holds it open).
    parent_stdin: bool,
}

/// The one stdout line a ready server prints (also `DIR/announce.json`).
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Announce {
    pub(crate) pid: u32,
    pub(crate) socket: PathBuf,
    pub(crate) quic: Option<SocketAddr>,
    pub(crate) ws: Option<SocketAddr>,
    /// Hex bearer for a routable QUIC listener; `None` on loopback.
    pub(crate) token: Option<String>,
    /// SHA-256 of the listener's self-signed leaf.
    pub(crate) pin: String,
}

pub(crate) fn parse(args: &[String]) -> Result<ServeConfig, String> {
    let mut cfg = ServeConfig {
        dir: PathBuf::new(),
        quic: None,
        ws: None,
        rate: 200,
        parent_stdin: false,
    };
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        if flag == "--parent-stdin" {
            cfg.parent_stdin = true;
            continue;
        }
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let addr = || value.parse().map_err(|e| format!("{flag}: {e}"));
        match flag.as_str() {
            "--dir" => cfg.dir = PathBuf::from(value),
            "--quic" => cfg.quic = Some(addr()?),
            "--ws" => cfg.ws = Some(addr()?),
            "--rate" => cfg.rate = value.parse().map_err(|_| "--rate wants a number")?,
            other => return Err(format!("unknown serve flag {other:?}")),
        }
    }
    if cfg.dir.as_os_str().is_empty() {
        return Err("serve needs --dir".to_owned());
    }
    if cfg.ws.is_some_and(|a| !a.ip().is_loopback()) {
        return Err(
            "--ws is plaintext loopback only; use --quic for a routable address".to_owned(),
        );
    }
    Ok(cfg)
}

pub(crate) fn main(cfg: &ServeConfig) -> ExitCode {
    match run(cfg) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("release-soak serve: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cfg: &ServeConfig) -> Result<(), String> {
    fs::create_dir_all(&cfg.dir).map_err(|e| format!("create {}: {e}", cfg.dir.display()))?;
    let dir = fs::canonicalize(&cfg.dir).map_err(|e| e.to_string())?;
    let home = dir.join("home");
    if std::env::var_os("HOME").as_deref() != Some(home.as_os_str()) {
        return Err(reexec_isolated(&dir, &home));
    }
    let socket = dir.join("phux.sock");
    refuse_production_socket(&socket)?;
    let creds = dir.join("creds");
    fs::create_dir_all(&creds).map_err(|e| e.to_string())?;
    let (cert, key, tokens) = (
        creds.join("cert.pem"),
        creds.join("key.pem"),
        creds.join("remote-tokens"),
    );
    phux_server::transport::tls::ensure_self_signed(&cert, &key).map_err(|e| e.to_string())?;
    let pin = phux_server::transport::tls::cert_fingerprint(&cert).map_err(|e| e.to_string())?;
    let token = cfg
        .quic
        .filter(|addr| !addr.ip().is_loopback())
        .map(|_| phux_server::auth::mint_token(&tokens).map(|m| m.secret().to_owned()))
        .transpose()
        .map_err(|e| format!("mint bearer: {e}"))?;

    let warm = dir.join("warm.ready");
    let _ = fs::remove_file(&warm);
    let mut config = ServerConfig {
        socket_path: socket.clone(),
        pre_seeded_session: Some(SESSION.to_owned()),
        env: ServerEnv {
            tls_cert: Some(cert),
            tls_key: Some(key),
            ws_tokens: Some(tokens),
            no_auto_listen: true,
            ..ServerEnv::default()
        },
        ..ServerConfig::with_default_socket()
    };
    phux_server_testkit::seed_pty(&mut config, producer(cfg.rate, &warm));
    // An embedder engine (ADR-0072) admits the soak clients; the server is
    // a fixture, not a `phux server` posture.
    phux_server_testkit::embedder::embed_owner_engine(&mut config);
    let (tx, rx) = tokio::sync::oneshot::channel::<RemoteListenersReport>();
    let mut server = phux_server_testkit::terminal_server(config).on_listening(move |report| {
        let _ = tx.send(report.clone());
    });
    if let Some(addr) = cfg.quic {
        server = server.listen_quic(addr);
    }
    if let Some(addr) = cfg.ws {
        server = server.listen_ws(addr);
    }
    let _log = phux_server::telemetry::init().map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let parent_stdin = cfg.parent_stdin;
    let announce_dir = dir;
    tokio::task::LocalSet::new().block_on(&runtime, async move {
        tokio::task::spawn_local(async move {
            let done = announce(rx, &warm, socket, token, pin, &announce_dir).await;
            if let Err(error) = done {
                eprintln!("release-soak serve: {error}");
                std::process::exit(1);
            }
            log_own_rss(&announce_dir.join("server-rss.jsonl")).await;
        });
        server
            .run_async(async move {
                if parent_stdin {
                    let _ = tokio::task::spawn_blocking(|| {
                        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
                    })
                    .await;
                } else {
                    let _ = tokio::signal::ctrl_c().await;
                }
            })
            .await
            .map_err(|e| e.to_string())
    })
}

/// Replace this process with itself under a cleared environment.
fn reexec_isolated(dir: &Path, home: &Path) -> String {
    for sub in ["home", "state", "run", "config", "cache"] {
        if let Err(e) = fs::create_dir_all(dir.join(sub)) {
            return format!("create {sub}: {e}");
        }
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return format!("current_exe: {e}"),
    };
    let mut cmd = Command::new(exe);
    cmd.args(std::env::args_os().skip(1)).env_clear();
    for key in ["PATH", "USER", "LOGNAME", "LANG", "TMPDIR"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.env("HOME", home)
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("XDG_RUNTIME_DIR", dir.join("run"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("TERM", "xterm-256color");
    format!("re-exec: {}", cmd.exec())
}

/// Refuse a socket any default resolution would pick, in this environment.
pub(crate) fn refuse_production_socket(socket: &Path) -> Result<(), String> {
    use phux_config::socket::{
        default_socket_path, production_socket_candidates, refuse_dev_on_production,
    };
    let mut defaults = production_socket_candidates();
    defaults.push(default_socket_path());
    defaults.push(phux_config::instance::runtime_dir().join("phux.sock"));
    if defaults.iter().any(|d| d == socket) {
        return Err(format!(
            "refusing default/production socket {}",
            socket.display()
        ));
    }
    if socket.as_os_str().len() >= 100 {
        return Err(format!("socket path too long: {}", socket.display()));
    }
    refuse_dev_on_production(socket)
}

pub(crate) fn producer(rate: u32, warm: &Path) -> LaunchCommand {
    let batch = rate.div_ceil(20).max(1);
    let script = format!(
        "i=1; while [ $i -le {HISTORY_LINES} ]; do printf 'warm-%08d α界\\r\\n' \"$i\"; i=$((i+1)); done; \
         printf '\\033[?1049h\\033[2J\\033[1;1H\\033[38;2;40;200;120mSOAK-FULLSCREEN\\033[0m'; \
         : > '{warm}'; i=1; while :; do j=0; while [ $j -lt {batch} ]; do \
         printf '\\033[%d;1H\\033[38;5;%dmSQ%012d.\\033[0m' $((i % 50 + 3)) $((i % 200 + 16)) \"$i\"; \
         i=$((i+1)); j=$((j+1)); done; sleep 0.05; done",
        warm = warm.display(),
    );
    let mut cmd = LaunchCommand::new("/bin/sh");
    cmd.arg("-c");
    cmd.arg(script);
    cmd
}

async fn announce(
    listeners: tokio::sync::oneshot::Receiver<RemoteListenersReport>,
    warm: &Path,
    socket: PathBuf,
    token: Option<String>,
    pin: String,
    dir: &Path,
) -> Result<(), String> {
    let report = listeners.await.map_err(|_| "server never bound")?;
    let bound = |transport| -> Result<Option<SocketAddr>, String> {
        let Some(slot) = report.listeners.iter().find(|s| s.transport == transport) else {
            return Ok(None);
        };
        slot.addr
            .as_deref()
            .filter(|_| slot.bound)
            .and_then(|a| a.parse().ok())
            .map(Some)
            .ok_or_else(|| format!("{transport} listener did not bind: {slot:?}"))
    };
    let (quic, ws) = (
        bound(RemoteListenerTransport::Quic)?,
        bound(RemoteListenerTransport::Wss)?,
    );
    let started = Instant::now();
    while !warm.exists() {
        if started.elapsed() > WARM_DEADLINE {
            return Err("the pane never finished its warm history".to_owned());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let line = serde_json::to_string(&Announce {
        pid: std::process::id(),
        socket,
        quic,
        ws,
        token,
        pin,
    })
    .map_err(|e| e.to_string())?;
    fs::write(dir.join("announce.json"), &line).map_err(|e| e.to_string())?;
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())
}

/// For `--connect` runs, where the client host cannot sample the server.
async fn log_own_rss(path: &Path) {
    let started = Instant::now();
    loop {
        if let (Ok(kib), Ok(mut file)) = (
            rss_kib(std::process::id()),
            fs::OpenOptions::new().create(true).append(true).open(path),
        ) {
            let _ = writeln!(
                file,
                r#"{{"elapsed_s":{},"rss_kib":{kib}}}"#,
                started.elapsed().as_secs()
            );
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

/// Resident set size of `pid` in KiB, via `ps` (macOS and Linux).
pub(crate) fn rss_kib(pid: u32) -> Result<u64, String> {
    let out = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .map_err(|e| format!("ps: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .map_err(|_| format!("no RSS for pid {pid} (exited?)"))
}

/// A local `serve` child; dropping it closes stdin, then kills if needed.
#[derive(Debug)]
pub(crate) struct ServerChild {
    pub(crate) child: Child,
    pub(crate) announce: Announce,
}

impl Drop for ServerChild {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Start `serve` in `dir` with loopback QUIC and WebSocket listeners, and
/// wait for its announce line.
pub(crate) fn spawn_local(dir: &Path, rate: u32, stderr_log: &Path) -> Result<ServerChild, String> {
    refuse_production_socket(&dir.join("phux.sock"))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let stderr = File::create(stderr_log).map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .arg("serve")
        .arg("--dir")
        .arg(dir)
        .args([
            "--quic",
            "127.0.0.1:0",
            "--ws",
            "127.0.0.1:0",
            "--parent-stdin",
        ])
        .args(["--rate", &rate.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr)
        .spawn()
        .map_err(|e| format!("spawn serve: {e}"))?;
    let stdout = child.stdout.take().ok_or("no serve stdout")?;
    // The child exits (closing stdout) if it fails, so this read ends.
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let announce = serde_json::from_str(&line).map_err(|_| {
        let _ = child.kill();
        format!("serve did not announce (see {})", stderr_log.display())
    })?;
    Ok(ServerChild { child, announce })
}
