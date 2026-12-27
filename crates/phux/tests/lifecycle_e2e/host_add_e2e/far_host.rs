//! The far machine `host add` sets up: a real server behind a loopback QUIC
//! listener and a fake `ssh` that runs the remote half locally.

use std::path::{Path, PathBuf};
use std::process::{Child, Output, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

const READY_DEADLINE: Duration = Duration::from_secs(30);

const DEADLINE: Duration = Duration::from_secs(60);

/// How long to keep reading after that line, so what follows is captured.
const SETTLE: Duration = Duration::from_millis(750);

/// A real server behind a loopback QUIC listener, plus the fake ssh that
/// makes it look like a machine called `box`.
pub(super) struct FarHost {
    pub(super) dir: TempDir,
    pub(super) port: u16,
    server: Option<Child>,
}

impl FarHost {
    pub(super) fn start() -> Self {
        Self::start_with(true)
    }

    /// A far host with no `phux` on its `PATH`, where the official
    /// installer (a stub served by a fake `curl`) links this build into
    /// `~/.local/bin`, as the real one installs a release there.
    pub(super) fn start_without_phux() -> Self {
        Self::start_with(false)
    }

    pub(super) fn start_with(phux_on_path: bool) -> Self {
        let dir = TempDir::new().expect("tempdir");
        let root = dir.path();
        for sub in ["config/phux", "state", "run", "bin"] {
            std::fs::create_dir_all(root.join(sub)).expect("scratch dirs");
        }
        if phux_on_path {
            std::os::unix::fs::symlink(crate::runner::phux_bin(), root.join("bin/phux"))
                .expect("phux on the fake PATH");
        } else {
            let installer = format!(
                "mkdir -p \"$HOME/.local/bin\"\n\
                 ln -sf {phux} \"$HOME/.local/bin/phux\"\n\
                 echo \"installed phux with: $*\"\n",
                phux = shell_quote(crate::runner::phux_bin()),
            );
            let curl = format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" >> {log}\n\
                 while [ \"$1\" != -o ]; do shift; done\n\
                 cat > \"$2\" <<'INSTALLER'\n{installer}INSTALLER\n",
                log = shell_quote(&root.join("curl-calls").display().to_string()),
            );
            crate::common::write_executable(root.join("bin/curl"), &curl);
        }
        // A remote listener runs only under `paired`; `host add`
        // enrolls the certificate the direct route then presents.
        super::paired::write_paired_policy(&root.join("config/phux/config.toml"));

        // The first server binds a port the kernel picks; the fake ssh's
        // restart then asks for that same port, as a service unit would.
        let mut host = Self {
            dir,
            port: 0,
            server: None,
        };
        host.start_server();
        host.port = super::listeners::bound_listener_addr(
            &host.socket(),
            super::listeners::RemoteListenerTransport::Quic,
        )
        .port();
        let root = host.dir.path();
        let port = host.port;

        // The fake remote shell: `-G` names loopback; a remote command runs
        // this build with the far host's environment. `service install`
        // is answered by starting (or re-starting) the server the way the
        // unit would, since no init system is in the loop here.
        let env_exports =
            hermetic_env(root)
                .into_iter()
                .fold(String::new(), |mut exports, (key, value)| {
                    use std::fmt::Write as _;
                    let _ = writeln!(
                        exports,
                        "export {key}={}",
                        shell_quote(&value.display().to_string())
                    );
                    exports
                });
        // Like ssh, the remote command is the arguments joined into one line
        // for the far shell, so quoting survives the way it does for real.
        let path = if phux_on_path {
            "$PATH"
        } else {
            "/usr/bin:/bin"
        };
        let script = format!(
            "#!/bin/sh\n\
             printf '%s\\n' \"$*\" >> {calls}\n\
             if [ \"$1\" = \"-G\" ]; then echo 'user me'; echo 'hostname 127.0.0.1'; exit 0; fi\n\
             {env_exports}\
             export PATH={bin}:{path}\n\
             export PHUX_QUIC_ADDR=127.0.0.1:{port}\n\
             [ -f {ws} ] && export PHUX_WS_ADDR=\"$(cat {ws})\"\n\
             while [ \"$1\" = -o ]; do shift 2; done\n\
             shift\n\
             case \"$*\" in\n\
               *\"phux service install\"*)\n\
                 [ \"$1\" = 'umask 077;' ] && shift\n\
                 exec \"$1\" server --ensure ;;\n\
               *) exec /bin/sh -c \"$*\" ;;\n\
             esac\n",
            calls = shell_quote(&root.join("ssh-calls").display().to_string()),
            bin = shell_quote(&root.join("bin").display().to_string()),
            ws = shell_quote(&root.join("ws-addr").display().to_string()),
        );
        crate::common::write_executable(root.join("fake-ssh"), &script);

        host
    }

    /// Start the far host's server with its QUIC listener on a port the
    /// kernel picks.
    pub(super) fn start_server(&mut self) {
        let server = super::common::phux_cmd(crate::runner::phux_bin())
            .envs(hermetic_env(self.dir.path()))
            .arg("server")
            .arg("--socket")
            .arg(self.socket())
            .args(["--quic", super::listeners::LOOPBACK_ANY_PORT])
            // Backstop only: Drop kills the server, but a panic that skips
            // it must not leave a daemon behind for long.
            .args(["--exit-after-idle", "120"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn phux server");
        self.server = Some(server);
        let start = Instant::now();
        while !self.socket().exists() {
            assert!(start.elapsed() < READY_DEADLINE);
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn kill_server(&self) -> Output {
        self.phux_there(&["kill", "--server"])
    }

    /// Take `credential` back on the far host.
    pub(super) fn revoke(&self, credential: &str) {
        let out = self.phux_there(&["pair", "revoke", credential]);
        assert!(out.status.success(), "pair revoke: {}", stderr(&out));
    }

    /// Run `phux <args...>` as the far host does.
    fn phux_there(&self, args: &[&str]) -> Output {
        super::common::phux_cmd(crate::runner::phux_bin())
            .envs(hermetic_env(self.dir.path()))
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("run phux")
    }

    /// Stop the far host's server the way an operator's `kill` would: a
    /// clean exit that no supervisor restarts.
    pub(super) fn stop_server(&mut self) {
        let out = self.kill_server();
        assert!(out.status.success(), "kill --server: {}", stderr(&out));
        if let Some(mut server) = self.server.take() {
            let _ = server.wait();
        }
        let start = Instant::now();
        while self.socket().exists() {
            assert!(start.elapsed() < READY_DEADLINE);
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// From its next start it listens for WebSocket too, and the entry `box`
    /// goes there.
    pub(super) fn moves_to_ws(&self) -> String {
        let free = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let addr = free.local_addr().expect("its address").to_string();
        std::fs::write(self.dir.path().join("ws-addr"), &addr).expect("the address of WebSocket");
        let (quic, wss) = (
            format!("quic://127.0.0.1:{}", self.port),
            format!("wss://{addr}"),
        );
        let config = self.config().replace(&quic, &wss);
        std::fs::write(self.dir.path().join("config/phux/config.toml"), config).expect("config");
        wss
    }

    pub(super) fn socket(&self) -> PathBuf {
        self.dir.path().join("run/phux2.sock")
    }

    pub(super) fn env(&self) -> Vec<(&'static str, PathBuf)> {
        // No socket is named, so what phux takes by itself is what decides.
        let mut env = hermetic_env(self.dir.path());
        env.retain(|(key, _)| *key != "PHUX_SOCKET");
        env.push(("PHUX_SSH", self.dir.path().join("fake-ssh")));
        env
    }

    /// Run `phux <args...>` as the laptop side: same private dirs, the fake
    /// ssh, and no socket handed over, so the registry is the only way to
    /// the server.
    pub(super) fn phux(&self, args: &[&str]) -> Output {
        super::common::phux_cmd(crate::runner::phux_bin())
            .envs(self.env())
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("run phux")
    }

    pub(super) fn config(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("config/phux/config.toml")).unwrap_or_default()
    }

    pub(super) fn ssh_calls(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("ssh-calls")).unwrap_or_default()
    }

    /// Run `phux ARGS` on a PTY until `needle` appears or [`DEADLINE`]
    /// passes, then kill it. The attach's TTY preflight needs the PTY.
    pub(super) fn run_until(&self, args: &[&str], needle: &str) -> String {
        crate::common::pty_transcript(
            args,
            |cmd| {
                crate::common::clear_pty_env(cmd);
                for (key, value) in self.env() {
                    cmd.env(key, value);
                }
            },
            |seen| seen.contains(needle),
            SETTLE,
            DEADLINE,
        )
    }
}

impl Drop for FarHost {
    fn drop(&mut self) {
        // The repair rung may have started a server of its own through the
        // fake ssh; stop whatever holds the socket, then the child.
        let _ = self.kill_server();
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
    }
}

/// The environment every process in this test runs under: the far host's
/// server and the laptop side share one private state dir, which is what
/// running the remote half on this machine means.
fn hermetic_env(dir: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("HOME", dir.to_path_buf()),
        ("XDG_CONFIG_HOME", dir.join("config")),
        ("XDG_STATE_HOME", dir.join("state")),
        ("XDG_RUNTIME_DIR", dir.join("run")),
        ("PHUX_SOCKET", dir.join("run/phux2.sock")),
        ("PHUX_PROFILE", PathBuf::from("default")),
        ("PHUX_NO_AUTO_LISTEN", PathBuf::from("1")),
        ("PHUX_TAILSCALE", dir.join("no-such-tailscale")),
        // A loopback listener expects no token preamble; the far host is
        // only on loopback here, so force the routable path (TLS pin plus
        // bearer token) the real one takes.
        ("PHUX_WS_SECURE", PathBuf::from("1")),
    ]
}

fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

pub(super) fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}
