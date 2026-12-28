//! `phux host add HOST` where a direct route answers: a real
//! server with a loopback QUIC listener stands in for the far machine, and a
//! fake `ssh` via `$PHUX_SSH` runs the remote half locally with the same
//! state. Hermetic dirs, no overlay detection; `PHUX_WS_SECURE=1` makes the
//! loopback listener take the routable (pinned + token) path.

// Every process here starts from a scrubbed `PHUX_*` environment: run from
// a phux pane, an inherited `PHUX_WS_TOKENS` / `PHUX_WS_TLS_CERT` would
// point the far host's server and its `phux pair` at the operator's real
// credential store and certificate.
use crate::{common, listeners, paired};

mod far_host;
mod live_server;

use far_host::{FarHost, stderr};

#[test]
#[ignore = "spawns a real server and a PTY-backed binary; runs in the e2e lane"]
fn host_add_registers_a_direct_route_and_attach_restarts_a_stopped_server() {
    let mut host = FarHost::start();
    let port = host.port.to_string();

    // 1. Add the machine. The far host's `phux pair --json` is the real one,
    //    against the real listener's token store; the probe dials it.
    let out = host.phux(&["host", "add", "me@box", "--quic-port", &port]);
    let (stdout, err) = (String::from_utf8_lossy(&out.stdout), stderr(&out));
    assert!(
        out.status.success(),
        "host add: stdout={stdout} stderr={err}"
    );
    let endpoint = format!("quic://127.0.0.1:{port}");
    assert!(
        stdout.contains(&format!("Registered box -> {endpoint}"))
            && stdout.contains("phux attach box"),
        "stdout={stdout}\nstderr={err}"
    );
    assert!(
        err.contains("box: paired")
            && err.contains(&format!("direct route reachable at {endpoint}")),
        "stderr={err}"
    );
    let config = host.config();
    assert!(
        config.contains(&format!("endpoint = \"{endpoint}\""))
            && config.contains("ssh = \"me@box\"")
            && !config.contains("direct ="),
        "a route that answered is the endpoint, with nothing left to promote; config={config}"
    );
    assert!(
        host.dir
            .path()
            .join("state/phux/remotes/box.token")
            .exists()
    );
    let calls = host.ssh_calls();
    assert!(
        calls.contains("phux --version")
            && calls.contains("phux service install")
            && calls.contains("phux pair --json")
            && calls.contains("-G -- me@box"),
        "calls={calls:?}"
    );

    // 2. The entry is enough for the session verbs: no ssh in the path.
    let before = host.ssh_calls().lines().count();
    let out = host.phux(&["ls", "--remote", "box", "--json"]);
    assert!(out.status.success(), "ls --remote box: {}", stderr(&out));
    assert_eq!(host.ssh_calls().lines().count(), before);

    // 3. Adding it again finds it answering and re-pairs nothing.
    let out = host.phux(&["host", "add", "me@box", "--quic-port", &port]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "re-add: {}", stderr(&out));
    assert!(
        stdout.contains("already registered and answering"),
        "stdout={stdout}"
    );
    assert_eq!(host.ssh_calls().lines().count(), before);

    // 4. Stop the server by hand. The attach finds nobody answering, starts
    //    it over ssh, and attaches with the credentials it already has.
    host.stop_server();
    let seen = host.run_until(&["attach", "box"], "\u{1b}[?1049h");
    assert!(
        seen.contains(&format!("box is not answering at {endpoint}"))
            && seen.contains("starting its server over ssh (me@box)"),
        "the attach must start the stopped server rather than fail; got: {seen}"
    );
    assert!(
        !seen.contains("re-pairing"),
        "the saved credentials still work, so nothing is re-paired; got: {seen}"
    );
    assert!(
        seen.contains("\u{1b}[?1049h"),
        "the TUI came up over the direct route after the restart: {seen}"
    );
    let calls = host.ssh_calls();
    assert_eq!(
        calls.matches("phux service install").count(),
        1,
        "attaching starts what is set up there and changes nothing of it; calls={calls:?}"
    );
    assert_eq!(
        calls.matches("phux pair --json").count(),
        1,
        "pairing happened exactly once, at the add; calls={calls:?}"
    );
}

#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn host_add_install_puts_phux_on_a_host_without_it() {
    let mut host = FarHost::start_without_phux();
    let port = host.port.to_string();

    let out = host.phux(&["host", "add", "me@box", "--quic-port", &port, "--json"]);
    assert!(!out.status.success(), "no phux there, no --install");
    let err = stderr(&out);
    assert!(
        err.contains("\"code\":\"registry\"") && err.contains("phux host add me@box --install"),
        "the refusal offers --install: {err}"
    );

    let out = host.phux(&[
        "host",
        "add",
        "me@box",
        "--quic-port",
        &port,
        "--install",
        "--accept-new-host-key",
    ]);
    let (stdout, err) = (String::from_utf8_lossy(&out.stdout), stderr(&out));
    assert!(
        out.status.success(),
        "host add --install: stdout={stdout} stderr={err}"
    );
    let installed = host.dir.path().join(".local/bin/phux");
    assert!(installed.exists());
    assert!(
        err.contains("box: phux is not installed there; installing the latest")
            && err.contains(&format!("at {}", installed.display()))
            && err.contains("box: paired"),
        "stderr={err}"
    );
    assert!(
        stdout.contains(&format!("Registered box -> quic://127.0.0.1:{port}")),
        "stdout={stdout}\nstderr={err}"
    );
    let calls = host.ssh_calls();
    assert!(
        calls.contains(&format!("{} pair --json", installed.display()))
            && calls.contains(&format!("{} service install", installed.display())),
        "enrollment drives the installed binary by its path: {calls}"
    );
    assert!(
        calls.contains("-o BatchMode=yes -o StrictHostKeyChecking=accept-new me@box sh -c ")
            && calls.matches("-o BatchMode=yes me@box").count() == 1,
        "every remote command after the refused first add trusts a first-seen host key: {calls}"
    );
    let curl = std::fs::read_to_string(host.dir.path().join("curl-calls")).unwrap_or_default();
    assert!(curl.contains("https://phux.sh/install"), "curl={curl}");

    assert!(
        host.config()
            .contains(&format!("remote-phux = \"{}\"", installed.display())),
        "the installed phux is recorded for later ssh commands: {}",
        host.config()
    );

    // With the server stopped, a plain re-add (no --install) reaches it
    // through the recorded phux, which is not on the far PATH.
    host.stop_server();
    let out = host.phux(&["host", "add", "me@box", "--quic-port", &port]);
    assert!(
        out.status.success(),
        "re-add through the recorded phux: {}",
        stderr(&out)
    );

    // Set up again from scratch: the phux installed before is found where
    // the installer put it, not installed a second time.
    let out = host.phux(&["host", "rm", "box"]);
    assert!(out.status.success(), "host rm: {}", stderr(&out));
    let out = host.phux(&["host", "add", "me@box", "--quic-port", &port, "--install"]);
    let err = stderr(&out);
    assert!(out.status.success(), "second host add --install: {err}");
    assert!(!err.contains("installing the latest"), "stderr={err}");
    let curl = std::fs::read_to_string(host.dir.path().join("curl-calls")).unwrap_or_default();
    assert_eq!(curl.lines().count(), 1, "installed once: {curl}");
}

/// A server that answers and says no is not repaired: neither one with
/// another certificate, nor one that no longer knows the key.
#[test]
#[ignore = "spawns a real server and a PTY-backed binary; runs in the e2e lane"]
fn an_attach_that_is_refused_starts_nothing_and_pairs_with_nobody() {
    let host = FarHost::start();
    let port = host.port.to_string();
    let out = host.phux(&["host", "add", "me@box", "--quic-port", &port]);
    assert!(out.status.success(), "host add: {}", stderr(&out));

    let config = host.dir.path().join("config/phux/config.toml");
    let paired = host.config();
    let pin = paired
        .lines()
        .find(|line| line.starts_with("cert-fingerprint"))
        .expect("the entry pins the certificate");
    let another = format!("cert-fingerprint = \"{}\"", "ab".repeat(32));
    std::fs::write(&config, paired.replace(pin, &another)).expect("pin another certificate");
    assert_nothing_done(&host, &["attach", "box"], "fingerprint mismatch");

    std::fs::write(&config, &paired).expect("pin the right one again");
    let out = host.phux(&["whoami", "--remote", "box", "--json"]);
    let me: serde_json::Value = serde_json::from_slice(&out.stdout).expect("whoami --json");
    let credential = me["credential_id"].as_str().expect("a paired credential");
    host.revoke(credential);
    let why = "doesn't take this computer's key";
    assert_nothing_done(&host, &["attach", "box"], why);

    // What it names lets this computer in again.
    let out = host.phux(&["ls", "--remote", "box"]);
    let add = format!("phux host add me@box --name box --quic-port {port}");
    assert!(stderr(&out).contains(&add), "{}", stderr(&out));
    let words: Vec<_> = add.split(' ').skip(1).collect();
    let out = host.phux(&words);
    assert!(out.status.success(), "host add: {}", stderr(&out));
    let out = host.phux(&["ls", "--remote", "box"]);
    assert!(out.status.success(), "{}", stderr(&out));
}

/// A new session on a computer that was stopped begins there.
#[test]
#[ignore = "spawns a real server and a PTY-backed binary; runs in the e2e lane"]
fn a_new_session_starts_the_stopped_server_and_a_scripts_does_not() {
    let mut host = FarHost::start();
    let port = host.port.to_string();
    let out = host.phux(&["host", "add", "me@box", "--quic-port", &port]);
    assert!(out.status.success(), "host add: {}", stderr(&out));
    host.stop_server();
    let calls = host.ssh_calls();
    let out = host.phux(&["new", "--remote", "box", "--json", "work"]);
    assert!(!out.status.success(), "{}", stderr(&out));
    assert_eq!(host.ssh_calls(), calls, "a script: {}", stderr(&out));
    let seen = host.run_until(&["new", "--remote", "box", "work"], "\u{1b}[?1049h");
    assert!(
        seen.contains("starting its server over ssh (me@box)") && seen.contains("\u{1b}[?1049h"),
        "{seen}"
    );
}

/// Its ports open after its socket, and a dial in between is refused.
#[test]
#[ignore = "spawns a real server and a PTY-backed binary; runs in the e2e lane"]
fn a_stopped_server_comes_back_with_its_websocket() {
    let mut host = FarHost::start();
    let port = host.port.to_string();
    let out = host.phux(&["host", "add", "me@box", "--quic-port", &port]);
    assert!(out.status.success(), "host add: {}", stderr(&out));
    host.stop_server();
    let endpoint = host.moves_to_ws();
    let config = host.config();
    let seen = host.run_until(&["attach", "box"], "\u{1b}[?1049h");
    assert!(
        seen.contains(&format!("box is not answering at {endpoint}"))
            && seen.contains("\u{1b}[?1049h"),
        "{seen}"
    );
    assert_eq!(host.config(), config);
}

/// The attach `args` fails and says `why`, with nothing done over ssh or
/// to the entry.
fn assert_nothing_done(host: &FarHost, args: &[&str], why: &str) {
    let (calls, config) = (host.ssh_calls(), host.config());
    let seen = host.run_until(args, "hint:");
    assert!(seen.contains(why), "{why}: {seen}");
    assert!(!seen.contains("\u{1b}[?1049h"), "{why}: attached: {seen}");
    assert_eq!(host.ssh_calls(), calls, "{why}: {seen}");
    assert_eq!(host.config(), config, "{why}: {seen}");
}
