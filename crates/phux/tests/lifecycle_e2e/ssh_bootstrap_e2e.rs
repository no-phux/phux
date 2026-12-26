//! `phux bootstrap` and `phux attach --ssh` through the real binary.

use crate::{common, paired};

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_client::attach::{CertTrust, Dial, QuicDial};
use phux_protocol::caps::ServerFeature;
use tempfile::TempDir;

const DEADLINE: Duration = Duration::from_secs(30);

/// How long to keep reading after that line, so what follows it is captured.
const SETTLE: Duration = Duration::from_millis(750);

#[derive(Clone, Copy)]
enum Remote {
    Current,
    TooOld,
    /// Fail the way ssh itself does when it cannot reach the host.
    Unreachable,
}

/// One scratch home per test: private dirs, a fake ssh, and a `phux` on the
/// fake remote's `PATH` that is this build.
struct Home {
    dir: TempDir,
    enrolled: Option<paired::Enrolled>,
}

impl Home {
    fn new(remote: Remote, hostname: &str) -> Self {
        let dir = TempDir::new().expect("tempdir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("config/phux")).expect("config dir");
        std::fs::create_dir_all(root.join("run")).expect("runtime dir");
        std::fs::create_dir_all(root.join("bin")).expect("bin dir");
        std::os::unix::fs::symlink(crate::runner::phux_bin(), root.join("bin/phux"))
            .expect("phux on the fake PATH");

        let bootstrap = match remote {
            Remote::Current => format!(
                "PATH=\"{}:$PATH\" exec sh -c \"$last\"",
                root.join("bin").display()
            ),
            Remote::TooOld => {
                "echo \"error: unrecognized subcommand 'bootstrap'\" >&2; exit 2".to_owned()
            }
            Remote::Unreachable => {
                "echo 'ssh: connect to host box port 22: Connection refused' >&2; exit 255"
                    .to_owned()
            }
        };
        let script = format!(
            "#!/bin/sh\n\
             # -G names the host; -T runs the remote command here; anything\n\
             # else is the `ssh -t` fallback, which just reports itself.\n\
             # Leading `-o` pairs (phux's ssh master options) are skipped.\n\
             while [ \"$1\" = \"-o\" ]; do shift 2; done\n\
             if [ \"$1\" = \"-G\" ]; then echo 'user me'; echo 'hostname {hostname}'; exit 0; fi\n\
             if [ \"$1\" = \"-T\" ]; then\n\
               for last in \"$@\"; do :; done\n\
               {bootstrap}\n\
             fi\n\
             echo \"FAKE SSH FALLBACK: $*\"\n"
        );
        let ssh = root.join("fake-ssh");
        common::write_executable(&ssh, script);
        paired::write_paired_policy(&root.join("config/phux/config.toml"));
        let mut home = Self {
            dir,
            enrolled: None,
        };
        let enrolled = paired::enroll_client(home.dir.path(), |args, stdin| {
            let mut command = common::phux_cmd(crate::runner::phux_bin());
            command.envs(home.env()).args(args);
            paired::output_with_stdin(command, stdin)
        });
        home.enrolled = Some(enrolled);
        home
    }

    fn env(&self) -> Vec<(&'static str, PathBuf)> {
        let root = self.dir.path();
        vec![
            ("XDG_CONFIG_HOME", root.join("config")),
            ("XDG_STATE_HOME", root.join("state")),
            ("XDG_RUNTIME_DIR", root.join("run")),
            // Dev binaries refuse the default-profile production socket even
            // under a hermetic XDG_RUNTIME_DIR (refuse_dev_on_production).
            ("PHUX_PROFILE", PathBuf::from("dev")),
            ("PHUX_TAILSCALE", root.join("no-such-tailscale")),
            ("PHUX_SSH", root.join("fake-ssh")),
        ]
        .into_iter()
        .chain(self.enrolled.iter().flat_map(paired::Enrolled::env))
        .collect()
    }

    /// Run `phux ARGS` on a PTY until `needle` appears or [`DEADLINE`]
    /// passes, then kill it. The PTY is what the attach's TTY preflight
    /// requires; reading on a thread keeps a quiet child from parking the
    /// test past its deadline.
    fn run_until(&self, args: &[&str], needle: &str) -> String {
        self.run_until_then(args, needle, SETTLE)
    }

    /// [`Self::run_until`], reading on for `settle` after `needle`.
    fn run_until_then(&self, args: &[&str], needle: &str, settle: Duration) -> String {
        crate::common::pty_transcript(
            args,
            |cmd| {
                for key in common::ambient_phux_keys() {
                    cmd.env_remove(key);
                }
                for (key, value) in self.env() {
                    cmd.env(key, value);
                }
            },
            |seen| seen.contains(needle),
            settle,
            DEADLINE,
        )
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = common::phux_cmd(crate::runner::phux_bin())
            .envs(self.env())
            .args(["kill", "--server"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex digit pair"))
        .collect()
}

#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn bootstrap_prints_one_line_that_is_enough_to_dial() {
    let home = Home::new(Remote::Current, "127.0.0.1");
    let out = common::phux_cmd(crate::runner::phux_bin())
        .envs(home.env())
        .args([
            "bootstrap",
            "--client-version",
            "0.0.0-test",
            "--linger",
            "30",
        ])
        .stdin(Stdio::null())
        .output()
        .expect("run phux bootstrap");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "bootstrap failed: {stderr}");
    assert!(
        stderr.contains("the attaching client is 0.0.0-test"),
        "a version difference is named on stderr: {stderr}"
    );
    // An older client asks for the last session and begins none itself.
    let ls = common::phux_cmd(crate::runner::phux_bin())
        .envs(home.env())
        .args(["ls", "--quiet"])
        .output()
        .expect("run phux ls");
    assert!(!ls.stdout.is_empty(), "{ls:?}");

    let stdout = String::from_utf8(out.stdout).expect("utf-8");
    assert_eq!(stdout.lines().count(), 1, "stdout is one line: {stdout:?}");
    let doc: serde_json::Value = serde_json::from_str(stdout.trim()).expect("one JSON document");
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["linger_secs"], 30);
    assert_eq!(doc["phux_version"], env!("CARGO_PKG_VERSION"));
    assert!(doc["protocol_version"].is_string());
    let port = u16::try_from(doc["port"].as_u64().expect("port")).expect("u16");
    let token = doc["token"].as_str().expect("token");
    assert_eq!(token.len(), 64);
    let fingerprint = doc["cert_fingerprint"].as_str().expect("fingerprint");

    let rt = crate::common::runtime();
    let dial = Dial::Quic(QuicDial {
        addr: SocketAddr::from(([127, 0, 0, 1], port)),
        alternates: Vec::new(),
        server_name: "localhost".to_owned(),
        token: Some(unhex(token)),
        trust: CertTrust::Pinned(fingerprint.to_owned()),
        identity: home
            .enrolled
            .as_ref()
            .map(|enrolled| phux_dial::TlsClientIdentity::PemFiles {
                certificate: enrolled.cert.clone(),
                private_key: enrolled.key.clone(),
            }),
        inner: None,
    });
    let features = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), Connection::connect_dial(&dial))
            .await
            .expect("the dial completes")
            .expect("the listener admits the token it printed")
            .negotiated_bootstrap()
            .map(|n| n.server_features)
    });
    assert!(features.is_some_and(|caps| caps.contains(ServerFeature::OpenListener)));
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn attach_over_ssh_falls_back_when_the_host_cannot_bootstrap() {
    let home = Home::new(Remote::TooOld, "127.0.0.1");
    let seen = home.run_until(&["attach", "--ssh", "me@box"], "FAKE SSH FALLBACK");
    assert!(
        seen.contains("falling back"),
        "the fallback is announced: {seen}"
    );
    assert!(
        seen.contains("FAKE SSH FALLBACK: -t me@box phux attach"),
        "the fallback is `ssh -t HOST phux attach`: {seen}"
    );
}

/// The far phux draws then, and it has to be told as well.
#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn who_only_looks_does_so_through_the_fallback_too() {
    let home = Home::new(Remote::TooOld, "127.0.0.1");
    let args = ["attach", "--viewer", "--ssh", "me@box"];
    let seen = home.run_until(&args, "FAKE SSH FALLBACK");
    assert!(seen.contains("-t me@box phux attach --viewer"), "{seen}");
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn a_server_with_nothing_open_gets_a_shell_for_who_goes_there_and_none_for_who_only_looks() {
    let home = Home::new(Remote::Current, "192.0.2.1");
    let phux = |args: &[&str]| {
        let mut command = common::phux_cmd(crate::runner::phux_bin());
        let output = command.envs(home.env()).args(args).output().expect("phux");
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    // Not even a server.
    let seen = home.run_until(&["attach", "--viewer"], "no server at");
    assert!(seen.contains("no server at"), "{seen}");

    // What the first session is, is said by the config over there.
    let ran = home.dir.path().join("ran");
    let config = home.dir.path().join("config/phux/config.toml");
    let mut text = std::fs::read_to_string(&config).expect("config");
    text.push_str("[defaults]\nsession-name-template = 'first'\n");
    let command = format!(
        "spawn-on-attach = 'echo ran > {}; exec cat'\n",
        ran.display()
    );
    text.push_str(&command);
    std::fs::write(&config, text).expect("config");

    let args = ["attach", "--viewer", "--ssh", "me@box"];
    home.run_until(&args, "FAKE SSH FALLBACK");
    assert_eq!(phux(&["ls", "--quiet"]), "");
    assert!(!ran.exists());

    let seen = home.run_until(&["attach", "--ssh", "me@box"], "\u{1b}[?1049h");
    assert!(seen.contains("\u{1b}[?1049h"), "the local TUI drew: {seen}");
    assert!(phux(&["ls"]).contains("first"));
    assert_eq!(std::fs::read_to_string(&ran).expect("it ran"), "ran\n");
}

/// When UDP cannot reach the listener, the local client attaches through
/// the ssh stdio bridge instead of hanging on a dial that cannot complete.
#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn attach_over_ssh_rides_the_stdio_bridge_when_udp_does_not_connect() {
    // TEST-NET-1: never routed, so the probe dial cannot succeed.
    let home = Home::new(Remote::Current, "192.0.2.1");
    // The alt screen is the local TUI drawing: the bridge attached.
    let seen = home.run_until(&["attach", "--ssh", "me@box"], "\u{1b}[?1049h");
    assert!(
        seen.contains("QUIC to 192.0.2.1:") && seen.contains("did not connect"),
        "the probe names what it tried: {seen}"
    );
    assert!(seen.contains("attaching through ssh instead"), "{seen}");
    assert!(seen.contains("\u{1b}[?1049h"), "the local TUI drew: {seen}");
    assert!(!seen.contains("FAKE SSH FALLBACK"), "{seen}");
    let memory = std::fs::read_to_string(home.dir.path().join("state/phux-dev/udp-unanswered"))
        .unwrap_or_default();
    assert!(memory.contains(" 192.0.2.1\n"), "remembered: {memory:?}");
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn attach_over_ssh_skips_the_probe_for_a_host_udp_left_unanswered() {
    let home = Home::new(Remote::Current, "127.0.0.1");
    let memory = home.dir.path().join("state/phux-dev/udp-unanswered");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    std::fs::create_dir_all(memory.parent().expect("parent")).expect("state dir");
    std::fs::write(&memory, format!("{now} 127.0.0.1\n")).expect("seed");

    let seen = home.run_until_then(
        &["attach", "--ssh", "me@box"],
        "\u{1b}[?1049h",
        Duration::from_secs(3),
    );
    assert!(
        seen.contains("went unanswered on a recent attach"),
        "{seen}"
    );
    assert!(seen.contains("attaching through ssh instead"), "{seen}");
    assert!(
        !seen.contains("QUIC to"),
        "no probe held the attach: {seen}"
    );
    assert!(seen.contains("\u{1b}[?1049h"), "the local TUI drew: {seen}");
    let left = std::fs::read_to_string(&memory).unwrap_or_default();
    assert!(!left.contains("127.0.0.1"), "UDP answered: {left:?}");

    let seen = home.run_until(&["attach", "--ssh", "me@box"], "\u{1b}[?1049h");
    assert!(seen.contains("attaching over QUIC to 127.0.0.1:"), "{seen}");
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn attach_over_ssh_reports_an_unreachable_host_without_falling_back() {
    let home = Home::new(Remote::Unreachable, "127.0.0.1");
    let seen = home.run_until(&["attach", "--ssh", "me@box"], "failed (see above)");
    assert!(seen.contains("ssh to me@box failed"), "{seen}");
    assert!(
        !seen.contains("FAKE SSH FALLBACK"),
        "no fallback after ssh fails: {seen}"
    );
}
