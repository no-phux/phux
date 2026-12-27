//! The `--remote` resolution ladder through the real binary on a
//! PTY (attach sits behind the TTY preflight). Pins the pairing half of each
//! rung: which entry is written, where the token lands, what the operator is
//! told; the dial afterwards is not re-tested. Network-free: fake `ssh` via
//! `$PHUX_SSH`, and the direct probe dials TEST-NET under a short timeout.
//! The shared ssh middle (step order, fallbacks) is pinned in
//! `tests/fleet/host_enroll.rs`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::TempDir;

use crate::common::PtyAttach;

/// TEST-NET-3 (RFC 5737): never routed, so a probe cannot reach a real
/// machine and cannot succeed.
const OVERLAY: &str = "203.0.113.7";

const TOKEN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const FINGERPRINT: &str = "abababababababababababababababababababababababababababababababab";

/// How long to wait for the pairing line before declaring the run stuck.
const DEADLINE: Duration = Duration::from_secs(20);

/// How long to keep draining after the needle, so a multi-line report that
/// spans several PTY reads is captured whole.
const SETTLE: Duration = Duration::from_millis(750);

struct RemoteHome {
    dir: TempDir,
}

impl RemoteHome {
    fn new() -> Self {
        Self {
            dir: TempDir::new().expect("tempdir"),
        }
    }

    /// A fake `ssh` answering the bootstrap rung's commands and logging every
    /// call; `overlay` is the address `phux pair` advertises.
    fn install_fake_ssh(&self, overlay: &str) -> PathBuf {
        let service = "echo \"service installed\"";
        let path = self.dir.path().join("fake-ssh");
        let overlay_json = format!("[\"{overlay}\"]");
        let script = format!(
            "#!/bin/sh\n\
             printf '%s\\n' \"$*\" >> \"$PHUX_TEST_SSH_CALLS\"\n\
             if [ \"$1\" = \"-G\" ]; then echo 'user me'; echo 'hostname {OVERLAY}'; exit 0; fi\n\
             case \"$*\" in\n\
               *\"phux --version\"*) echo \"phux 0.0.0-test\" ;;\n\
               *\"phux service install\"*) {service} ;;\n\
               *\"phux server --ensure\"*) echo \"ensured\" ;;\n\
               *\"phux pair --json\"*)\n\
                 printf '%s\\n' '{{\"token\":\"{TOKEN}\",\"cert_fingerprint\":\"{FINGERPRINT}\",\"overlay_addresses\":{overlay_json}}}' ;;\n\
               *) echo \"fake ssh: unexpected: $*\" >&2; exit 1 ;;\n\
             esac\n"
        );
        crate::common::write_executable(&path, script);
        path
    }

    fn configure(&self, ssh: &Path, cmd: &mut portable_pty::CommandBuilder) {
        cmd.env("HOME", self.dir.path());
        cmd.env("XDG_CONFIG_HOME", self.dir.path().join("config"));
        cmd.env("XDG_STATE_HOME", self.dir.path().join("state"));
        // The released layout (`state/phux`), not the debug `dev` profile.
        cmd.env("PHUX_PROFILE", "default");
        cmd.env("PHUX_SSH", ssh);
        cmd.env("PHUX_TAILSCALE", self.dir.path().join("no-such-tailscale"));
        cmd.env("PHUX_TEST_SSH_CALLS", self.dir.path().join("ssh-calls"));
        // The probe dials a TEST-NET address: fail it fast.
        cmd.env("PHUX_DIRECT_PROBE_TIMEOUT_MS", "300");
        // The default profile would otherwise use the operator's
        // socket and auto-bind the overlay port.
        cmd.env("PHUX_SOCKET", self.dir.path().join("phux2.sock"));
        cmd.env("PHUX_NO_AUTO_LISTEN", "1");
    }

    /// Run `phux <args...>` on a PTY and collect output until `needle`
    /// appears (plus [`SETTLE`]) or [`DEADLINE`] elapses, then kill the child:
    /// the attach after pairing would block forever. Reads happen on a thread
    /// so a quiet child cannot park the deadline.
    fn run_until(&self, args: &[&str], ssh: &Path, needle: &str) -> String {
        crate::common::pty_transcript(
            args,
            |cmd| {
                // No ambient `PHUX_*` from a live pane: rebuild the table.
                crate::common::clear_pty_env(cmd);
                self.configure(ssh, cmd);
            },
            |seen| seen.contains(needle),
            SETTLE,
            DEADLINE,
        )
    }

    fn config(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("config/phux/config.toml")).unwrap_or_default()
    }

    fn token_path(&self, name: &str) -> PathBuf {
        self.dir
            .path()
            .join("state/phux/remotes")
            .join(format!("{name}.token"))
    }

    fn register_direct(&self, name: &str, endpoint: &str) {
        let config = self.dir.path().join("config/phux/config.toml");
        std::fs::create_dir_all(config.parent().expect("config parent"))
            .expect("create config parent");
        let token = self.token_path(name);
        std::fs::create_dir_all(token.parent().expect("token parent"))
            .expect("create token parent");
        std::fs::write(&token, format!("{TOKEN}\n")).expect("write token");
        std::fs::write(
            config,
            format!(
                "[[remote]]\nname = {name:?}\nendpoint = {endpoint:?}\ntoken-file = {:?}\n",
                token.display().to_string()
            ),
        )
        .expect("write config");
    }

    fn ssh_calls(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("ssh-calls")).unwrap_or_default()
    }
}

fn assert_token(path: &Path) {
    assert_eq!(
        std::fs::read_to_string(path).expect("read token"),
        format!("{TOKEN}\n")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(path)
            .expect("stat token")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "a bearer token must be owner-only");
    }
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn ssh_rung_registers_a_pinned_entry_under_the_typed_name() {
    let home = RemoteHome::new();
    let ssh = home.install_fake_ssh(OVERLAY);

    let size = (80, 24);
    let mut attach = PtyAttach::start_client("--remote", &["me@mini"], size, |_, cmd| {
        home.configure(&ssh, cmd);
    });
    attach.await_painted(&["and pair with it? [y/N]"], DEADLINE);
    assert_eq!(home.ssh_calls(), "", "asked before anything is done there");
    attach.send(b"y\r");
    attach.await_painted(&["registered me@mini"], DEADLINE);
    let seen = attach.painted();
    assert!(
        seen.contains("setting mini up over ssh")
            && seen.contains("found over ssh")
            && seen.contains("server running, supervised by its service unit")
            && seen.contains("paired"),
        "the operator must be told what is happening as it happens; got: {seen}"
    );

    let config = home.config();
    assert!(
        config.contains("[[remote]]"),
        "pairing must write the remote registry; config={config}"
    );
    assert!(
        config.contains("name = \"me@mini\"") && config.contains("ssh = \"me@mini\""),
        "the entry is keyed by the spelling the operator typed and remembers it for ssh; config={config}"
    );
    assert!(
        config.contains(&format!("direct = \"quic://{OVERLAY}:8788\"")),
        "the overlay address plus the auto-listen port is kept to promote; config={config}"
    );
    assert!(
        config.contains(FINGERPRINT),
        "an unpinned routable entry would be refused at dial; config={config}"
    );
    assert_token(&home.token_path("me@mini"));
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn registered_but_unreachable_host_is_started_then_repaired_over_ssh() {
    for args in [
        ["--remote", "me@mini"].as_slice(),
        ["attach", "me@mini"].as_slice(),
    ] {
        let home = RemoteHome::new();
        home.register_direct("me@mini", "wss://127.0.0.1:9");
        let ssh = home.install_fake_ssh(OVERLAY);

        let seen = home.run_until(args, &ssh, "registered me@mini");
        assert!(
            seen.contains("me@mini is not answering at wss://127.0.0.1:9")
                && seen.contains("starting its server over ssh (me@mini)"),
            "args={args:?}: a cold registered host must be started first; got: {seen}"
        );
        assert!(
            seen.contains("still does not answer with the saved credentials; re-pairing"),
            "args={args:?}: only after the retry fails is the host re-paired; got: {seen}"
        );
        let calls = home.ssh_calls();
        let start = calls
            .find("phux service install")
            .expect("repair must start the remote service");
        let pair = calls.find("phux pair --json").expect("then re-pair");
        assert!(
            start < pair,
            "args={args:?}: start before re-pair; calls={calls:?}"
        );
        assert!(
            home.config()
                .contains(&format!("direct = \"quic://{OVERLAY}:8788\""))
                && !home.config().contains("wss://127.0.0.1:9"),
            "args={args:?}: repair must replace the dead endpoint; config={}",
            home.config()
        );
    }
}

/// Who only attaches moves no server to another port.
#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn a_server_is_started_and_paired_with_again_at_the_port_of_its_entry() {
    let home = RemoteHome::new();
    home.register_direct("me@mini", "wss://127.0.0.1:9");
    let config = home.dir.path().join("config/phux/config.toml");
    let kept = home.config() + "direct = \"quic://127.0.0.1:9\"\n";
    std::fs::write(&config, kept).expect("its QUIC route");
    let ssh = home.install_fake_ssh(OVERLAY);
    let seen = home.run_until(&["attach", "me@mini"], &ssh, "registered me@mini");
    let calls = home.ssh_calls();
    let installs: Vec<&str> = (calls.lines())
        .filter(|call| call.contains("phux service install"))
        .collect();
    assert_eq!(installs.len(), 2, "started, then paired again: {seen}");
    for call in installs {
        assert!(call.contains("--quic 0.0.0.0:9"), "{call}");
        assert!(!call.contains("8788"), "{call}");
    }
    let direct = format!("direct = \"quic://{OVERLAY}:9\"");
    assert!(home.config().contains(&direct), "{}", home.config());
}

/// The address of a relay is not where the server listens.
#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn a_silent_relay_changes_nothing_on_the_computer_behind_it() {
    let home = RemoteHome::new();
    home.register_direct("me@mini", "quic://127.0.0.1:9");
    let config = home.dir.path().join("config/phux/config.toml");
    let relayed = home.config() + "tls-server-name = \"mini-route\"\n";
    std::fs::write(&config, &relayed).expect("a relay on the way");
    let ssh = home.install_fake_ssh(OVERLAY);
    let seen = home.run_until(&["attach", "me@mini"], &ssh, "hint:");
    assert!(seen.contains("me@mini"), "{seen}");
    assert_eq!(home.ssh_calls(), "", "{seen}");
    assert_eq!(home.config(), relayed);
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn no_enroll_does_not_repair_an_unreachable_registered_host() {
    let home = RemoteHome::new();
    home.register_direct("me@mini", "wss://127.0.0.1:9");
    let ssh = home.install_fake_ssh(OVERLAY);

    let seen = home.run_until(
        &["attach", "--remote", "me@mini", "--no-enroll"],
        &ssh,
        "is not reached",
    );
    assert!(
        seen.contains("is not reached") && !seen.contains("starting its server"),
        "the saved dead endpoint should fail without repair; got: {seen}"
    );
    assert_eq!(home.ssh_calls(), "");
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn code_rung_registers_from_a_connect_link_without_ssh() {
    let home = RemoteHome::new();
    let no_ssh = home.dir.path().join("no-such-ssh");
    let link =
        format!("https://phux.sh/connect?url=wss://100.64.0.7:8787&fp={FINGERPRINT}&token={TOKEN}");

    let seen = home.run_until(
        &["attach", "--remote", "mini", "--code", &link],
        &no_ssh,
        "paired",
    );

    let config = home.config();
    assert!(
        config.contains("name = \"mini\"") && config.contains("wss://100.64.0.7:8787"),
        "the link's own endpoint is what gets registered; config={config}"
    );
    assert!(config.contains(FINGERPRINT), "config={config}");
    assert_token(&home.token_path("mini"));
    assert!(
        seen.contains("needs no code"),
        "the operator should learn the code is one-time; got: {seen}"
    );
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn code_rung_keeps_the_links_quic_route_for_promotion() {
    let home = RemoteHome::new();
    let no_ssh = home.dir.path().join("no-such-ssh");
    let link = format!(
        "https://phux.sh/connect?url=wss://{OVERLAY}:8787&quic=quic://{OVERLAY}:8788\
         &fp={FINGERPRINT}&token={TOKEN}"
    );

    home.run_until(
        &["attach", "--remote", "mini", "--code", &link],
        &no_ssh,
        "needs no code",
    );

    let config = home.config();
    assert!(
        config.contains(&format!("endpoint = \"wss://{OVERLAY}:8787\""))
            && config.contains(&format!("direct = \"quic://{OVERLAY}:8788\"")),
        "an unanswered QUIC route is kept beside the url; config={config}"
    );
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn a_bad_code_registers_nothing() {
    let home = RemoteHome::new();
    let no_ssh = home.dir.path().join("no-such-ssh");

    let seen = home.run_until(
        &[
            "attach",
            "--remote",
            "mini",
            "--code",
            "https://phux.sh/connect?url=wss://x",
        ],
        &no_ssh,
        "--code",
    );
    assert!(
        seen.contains("token"),
        "the refusal names what is missing; got: {seen}"
    );
    assert!(
        !home.config().contains("[[remote]]"),
        "a rejected code must not leave a registry entry; config={}",
        home.config()
    );
    assert!(!home.token_path("mini").exists());
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn no_enroll_refuses_an_unregistered_host_with_both_remedies() {
    let home = RemoteHome::new();
    let ssh = home.install_fake_ssh(OVERLAY);

    let seen = home.run_until(
        &["attach", "--remote", "me@mini", "--no-enroll"],
        &ssh,
        "not a registered host",
    );
    assert!(
        seen.contains("--code") && seen.contains("phux host add"),
        "the refusal must name both remedies; got: {seen}"
    );
    assert!(
        !home.config().contains("[[remote]]"),
        "--no-enroll must not pair; config={}",
        home.config()
    );
}

#[test]
#[ignore = "spawns a PTY-backed binary; runs in the e2e lane"]
fn a_computer_that_ssh_does_not_reach_either_is_refused_with_both_reasons() {
    let home = RemoteHome::new();
    home.register_direct("me@mini", "wss://127.0.0.1:9");
    let ssh = home.dir.path().join("fake-ssh");
    let script =
        "#!/bin/sh\necho 'ssh: connect to host mini port 22: No route to host' >&2\nexit 255\n";
    crate::common::write_executable(&ssh, script);

    let seen = home.run_until(&["attach", "me@mini"], &ssh, "shows whether it answers");
    for reason in [
        "dial 127.0.0.1:9",
        "could not be started over ssh",
        "No route to host",
    ] {
        assert!(seen.contains(reason), "{reason:?} is missing: {seen}");
    }
}
