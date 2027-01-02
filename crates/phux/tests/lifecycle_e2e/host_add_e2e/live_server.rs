//! `host add` onto a machine whose phux already runs, started by hand with
//! no `[policy]` and no listener: the running server opens one with its panes
//! kept, or nothing there changes. The far machine is this one under its own
//! `HOME`, behind a fake `ssh`; its init tools are fakes that run nothing.

use std::net::UdpSocket;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use phux_protocol::wire::{ListenerDisabledReason, RemoteListenerTransport};

use crate::{common, listeners};

/// What the far machine's owner wrote before any of this.
const CONFIG: &str = "# mine\n[sidebar]\nwidth = 30\n";

struct Machines {
    dir: tempfile::TempDir,
    server: common::AutoSpawnedServer,
    pane: u32,
}

impl Machines {
    fn start() -> Self {
        Self::start_with(&[])
    }

    fn start_with(extra: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().canonicalize().expect("root");
        for sub in ["far/config/phux", "far/run", "bin", "near/config/phux"] {
            std::fs::create_dir_all(root.join(sub)).expect("scratch dirs");
        }
        if !extra.is_empty() {
            // A server that is given an address has to be told who may come in.
            super::paired::write_paired_policy(&root.join("far/config/phux/config.toml"));
        }
        for tool in ["launchctl", "systemctl", "loginctl"] {
            // Nothing is running or lingering; every write is accepted.
            common::write_executable(
                root.join("bin").join(tool),
                "#!/bin/sh\ncase \"$*\" in print*|*status*|*show*) exit 3 ;; esac\nexit 0\n",
            );
        }
        std::os::unix::fs::symlink(crate::runner::phux_bin(), root.join("bin/phux"))
            .expect("phux on the far PATH");
        let far = env(&root.join("far"));
        let exports = far
            .iter()
            .map(|(key, value)| format!("export {key}='{}'", value.display()))
            .collect::<Vec<_>>()
            .join("\n");
        // The far bind moves to loopback; nothing else about it changes.
        let script = format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"-G\" ]; then echo 'user me'; echo 'hostname 127.0.0.1'; exit 0; fi\n\
             {exports}\n\
             export PATH='{bin}':/usr/bin:/bin\n\
             while [ \"$1\" = -o ]; do shift 2; done\n\
             shift\n\
             exec /bin/sh -c \"$(printf %s \"$*\" | sed 's/0\\.0\\.0\\.0/127.0.0.1/')\"\n",
            bin = root.join("bin").display(),
        );
        common::write_executable(root.join("fake-ssh"), &script);
        let server = common::AutoSpawnedServer::new(
            crate::runner::phux_bin(),
            root.join("far/run/phux2.sock"),
        );
        let mut machines = Self {
            dir,
            server,
            pane: 0,
        };
        let out = machines
            .command(
                "far",
                &["new", "-s", "work", "--json", "--", "sleep", "600"],
            )
            .envs(extra.iter().copied())
            .output()
            .expect("run phux");
        assert!(out.status.success(), "{}", super::stderr(&out));
        machines.pane = common::child_of(machines.server.capture_pid()).expect("pane");
        machines
    }

    fn root(&self) -> PathBuf {
        self.dir.path().canonicalize().expect("root")
    }

    fn run(&self, machine: &str, args: &[&str]) -> Output {
        self.command(machine, args).output().expect("run phux")
    }

    fn command(&self, machine: &str, args: &[&str]) -> Command {
        let root = self.root();
        let mut command = common::phux_cmd(crate::runner::phux_bin());
        command
            .envs(env(&root.join(machine)))
            .env("PHUX_SSH", root.join("fake-ssh"))
            .env("PHUX_DIRECT_PROBE_TIMEOUT_MS", "3000")
            // The usual one may be taken by a phux of whoever runs this.
            .env("PHUX_FIRST_QUIC_PORT", free_port())
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", root.join("bin").display()),
            )
            .args(args)
            .stdin(Stdio::null());
        command
    }

    fn unit(&self) -> PathBuf {
        let home = self.root().join("far");
        if cfg!(target_os = "macos") {
            home.join("Library/LaunchAgents/com.phux.server.plist")
        } else {
            home.join("config/systemd/user/phux.service")
        }
    }

    fn far_config_path(&self) -> PathBuf {
        self.root().join("far/config/phux/config.toml")
    }

    fn far_config(&self) -> Option<String> {
        std::fs::read_to_string(self.far_config_path()).ok()
    }

    /// The pane runs on, and the config and unit are as before the add.
    fn assert_untouched(&self) {
        assert!(common::process_exists(self.pane), "the pane survives");
        assert!(!self.unit().exists(), "no unit is left behind");
        assert_eq!(self.far_config().as_deref(), Some(CONFIG));
        assert!(
            !self
                .root()
                .join("far/state/phux/service-adopt-pending")
                .exists()
        );
    }
}

/// A UDP port that nobody has now, and that no system gives to whoever asks for any.
fn free_port() -> String {
    let (quic, _) = crate::paired::doors().expect("free port");
    quic.port().to_string()
}

fn env(home: &std::path::Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("HOME", home.to_path_buf()),
        ("XDG_CONFIG_HOME", home.join("config")),
        ("XDG_STATE_HOME", home.join("state")),
        ("XDG_RUNTIME_DIR", home.join("run")),
        ("PHUX_SOCKET", home.join("run/phux2.sock")),
        ("PHUX_PROFILE", PathBuf::from("default")),
        ("PHUX_NO_AUTO_LISTEN", PathBuf::from("1")),
        ("PHUX_TAILSCALE", home.join("no-such-tailscale")),
        ("PHUX_WS_SECURE", PathBuf::from("1")),
        ("SHELL", PathBuf::from("/bin/sh")),
    ]
}

#[test]
#[ignore = "spawns and re-execs a real server; runs in the e2e lane"]
fn host_add_opens_a_listener_on_a_server_already_running_there() {
    let machines = Machines::start();
    let port = free_port();

    let out = machines.run("near", &["host", "add", "me@box", "--quic-port", &port]);
    let (stdout, err) = (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        super::stderr(&out),
    );
    assert!(out.status.success(), "stdout={stdout} stderr={err}");
    assert!(
        stdout.contains(&format!("Registered box -> quic://127.0.0.1:{port}")),
        "stdout={stdout} stderr={err}"
    );
    assert!(common::process_exists(machines.pane), "the pane survives");
    assert!(machines.unit().exists(), "supervision is armed");
    assert!(
        machines
            .far_config()
            .is_some_and(|config| config.contains("mode = \"paired\""))
    );
    let out = machines.run("near", &["ls", "--remote", "box"]);
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("work"),
        "{out:?}"
    );
}

#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn host_add_with_the_port_taken_changes_nothing_there() {
    let machines = Machines::start();
    let held = UdpSocket::bind("127.0.0.1:0").expect("hold a port");
    let port = held.local_addr().expect("addr").port().to_string();
    let config = machines.far_config_path();
    std::fs::write(&config, CONFIG).expect("config");

    for _ in 0..2 {
        // Nothing half applied to trip over the second time.
        let out = machines.run("near", &["host", "add", "me@box", "--quic-port", &port]);
        let err = super::stderr(&out);
        assert!(!out.status.success());
        assert!(
            err.contains("accepts no network connections")
                && err.contains(&format!("already uses UDP port {port}"))
                && err.contains("--quic-port PORT"),
            "{err}"
        );
        assert!(!err.contains("pass `--listen"), "{err}");
        machines.assert_untouched();
    }
}

#[test]
#[ignore = "spawns and re-execs a real server; runs in the e2e lane"]
fn host_add_without_a_port_takes_the_next_free_one() {
    let machines = Machines::start();
    let held = UdpSocket::bind("127.0.0.1:0").expect("hold a port");
    let port = held.local_addr().expect("addr").port();

    let out = machines
        .command("near", &["host", "add", "me@box"])
        .env("PHUX_FIRST_QUIC_PORT", port.to_string())
        .output()
        .expect("run phux");
    let (stdout, err) = (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        super::stderr(&out),
    );
    assert!(out.status.success(), "stdout={stdout} stderr={err}");
    assert!(
        err.contains(&format!("uses UDP port {port}; trying the next one")),
        "{err}"
    );
    assert!(
        stdout.contains("Registered box -> quic://127.0.0.1:")
            && !stdout.contains(&format!("127.0.0.1:{port}")),
        "stdout={stdout} stderr={err}"
    );
    assert!(common::process_exists(machines.pane), "the pane survives");
}

#[test]
#[ignore = "spawns and re-execs a real server; runs in the e2e lane"]
fn host_add_takes_back_a_setup_whose_listener_does_not_open() {
    let missing = "/nonexistent/phux-test.pem";
    let machines =
        Machines::start_with(&[("PHUX_WS_TLS_CERT", missing), ("PHUX_WS_TLS_KEY", missing)]);
    std::fs::write(machines.far_config_path(), CONFIG).expect("config");

    let port = free_port();
    let out = machines.run("near", &["host", "add", "me@box", "--quic-port", &port]);
    let err = super::stderr(&out);
    assert!(!out.status.success());
    assert!(
        err.contains("accepts no network connections")
            && err.contains(&format!(
                "the running server could not open quic on 127.0.0.1:{port}"
            ))
            && err.contains("ssh me@box phux doctor")
            && !err.contains("--install"),
        "{err}"
    );
    machines.assert_untouched();
}

#[test]
#[ignore = "spawns and re-execs a real server; runs in the e2e lane"]
fn a_server_made_local_lets_nobody_in_after_an_upgrade() {
    let machines = Machines::start();
    let out = machines.run("near", &["host", "add", "me@box"]);
    assert!(out.status.success(), "{}", super::stderr(&out));
    let reach = || machines.run("near", &["ls", "--remote", "box"]);
    assert!(reach().status.success(), "it is open before");
    let quic = || {
        let report = listeners::listener_report(&machines.root().join("far/run/phux2.sock"));
        report
            .into_iter()
            .find(|slot| slot.transport == RemoteListenerTransport::Quic)
    };
    assert!(quic().is_some_and(|slot| slot.bound));

    let config = machines.far_config().expect("config");
    let local = config.replace("mode = \"paired\"", "mode = \"local\"");
    assert_ne!(local, config);
    std::fs::write(machines.far_config_path(), local).expect("config");
    let out = machines.run("far", &["upgrade"]);
    assert!(out.status.success(), "{}", super::stderr(&out));

    // The service still names the address, and it is refused.
    let unit = std::fs::read_to_string(machines.unit()).expect("unit");
    assert!(unit.contains("PHUX_QUIC_ADDR"), "{unit}");
    let refused = common::until(Duration::from_secs(20), || {
        quic().filter(|slot| !slot.bound)
    });
    let why = refused.and_then(|slot| slot.disabled_reason);
    assert_eq!(why, Some(ListenerDisabledReason::PolicyModeRefused));
    let out = reach();
    assert!(!out.status.success(), "{out:?}");
    assert!(common::process_exists(machines.pane), "the pane survives");
}

/// A server that its service started has the address of then in its environment.
#[test]
#[ignore = "spawns and re-execs a real server; runs in the e2e lane"]
fn a_server_listens_where_its_unit_says_now_and_not_where_it_was_started() {
    let (old, new) = (free_port(), free_port());
    let at = |port: &str| format!("127.0.0.1:{port}");
    let machines = Machines::start_with(&[("PHUX_QUIC_ADDR", &at(&old))]);
    let out = machines.run("near", &["host", "add", "me@box", "--quic-port", &old]);
    assert!(out.status.success(), "{}", super::stderr(&out));
    let quic = || {
        let report = listeners::listener_report(&machines.root().join("far/run/phux2.sock"));
        let all = report.into_iter();
        all.filter(|slot| slot.transport == RemoteListenerTransport::Quic && slot.bound)
            .filter_map(|slot| slot.addr)
            .collect::<Vec<_>>()
    };
    assert_eq!(quic(), [at(&old)]);

    let unit = std::fs::read_to_string(machines.unit()).expect("unit");
    assert!(unit.contains(&at(&old)), "{unit}");
    std::fs::write(machines.unit(), unit.replace(&at(&old), &at(&new))).expect("unit");
    let out = machines.run("far", &["upgrade"]);
    assert!(out.status.success(), "{}", super::stderr(&out));
    let moves = || quic() == [at(&new)];
    let is_there = common::eventually(Duration::from_secs(20), moves);
    assert!(is_there, "it listens at {:?}, not at {new}", quic());
    assert!(common::process_exists(machines.pane), "the pane survives");
}
