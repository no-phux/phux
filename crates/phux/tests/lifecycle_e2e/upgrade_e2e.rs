//! Graceful server upgrade: after a real in-place `execve`, the
//! server PID is unchanged, the pane's child is alive, its scrollback
//! survived, and the pane still has its normal kill/reap lifecycle.

use crate::common;

use std::process::Stdio;
use std::time::Duration;

use common::ServerGuard;

const SESSION: &str = "work";

/// Spawn `phux server` with a seed pane running `seed_command`, then block
/// until the socket appears.
fn start_with_seed(seed_command: &str) -> ServerGuard {
    ServerGuard::builder("upg")
        .seed_command(seed_command)
        .start()
}

impl ServerGuard {
    fn status(&self, args: &[&str]) -> i32 {
        self.cmd(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("run verb")
            .code()
            .expect("exited normally")
    }

    fn stdout(&self, args: &[&str]) -> String {
        let out = self
            .cmd(args)
            .stderr(Stdio::null())
            .output()
            .expect("verb output");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

/// `pid` is alive iff `kill -0 pid` succeeds (POSIX; no `libc` dependency,
/// which is macOS-gated in the server crate anyway).
fn alive(pid: u32) -> bool {
    common::process_exists(pid)
}

/// Read the exact pid the seed shell wrote before printing its marker.
fn read_pane_pid(path: &std::path::Path) -> u32 {
    let raw = std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("read pane pid {}: {err}", path.display()));
    raw.trim().parse().unwrap_or_else(|err| {
        panic!(
            "pane pid file {} is not a u32: {raw:?} ({err})",
            path.display()
        )
    })
}

#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn child_and_scrollback_survive_graceful_upgrade() {
    let marker = format!("UPGRADE_SURVIVES_{}", std::process::id());
    // A fixture-private pid file in a unique tempdir; the path travels in an
    // environment variable, so the seed command needs no shell quoting.
    let dir = tempfile::Builder::new()
        .prefix("upgrade seed's pid ")
        .tempdir()
        .expect("pane pid tempdir");
    let pidfile = dir.path().join("pane.pid");
    // The seed shell records its own `$$` before printing the marker, then
    // `exec`s a long-lived `sleep`. `exec` preserves the shell's pid, so this
    // recorded pid is exactly the pane child — unlike the first `pgrep` hit,
    // which can be a startup sidecar such as the background restore client.
    let server = ServerGuard::builder("upg")
        .seed_command(format!(
            "printf '%s\\n' \"$$\" > \"$UPGRADE_SEED_PID_FILE\" && \
             printf '{marker}\\n' && exec sleep 600"
        ))
        .env("SHELL", "/bin/sh")
        .env("UPGRADE_SEED_PID_FILE", pidfile.as_os_str())
        .start();
    let server_pid = server.pid();

    // The marker must reach the grid (observable via `wait --until`); the
    // shell wrote its pid before printing it.
    assert_eq!(
        server.status(&["wait", SESSION, "--until", &marker, "--timeout", "10"]),
        0
    );
    let child_pid = read_pane_pid(&pidfile);
    assert!(
        child_pid > 1 && child_pid != server_pid,
        "the seed shell must report a real pane pid, not {child_pid} \
         (server {server_pid})"
    );
    assert!(
        alive(child_pid),
        "the pane's child (pid {child_pid}) must be alive before the upgrade"
    );

    // Trigger the graceful upgrade. It downloads nothing, so it must not
    // read as an update, and the same binary is still the running version.
    let (code, _, stderr) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "`phux upgrade` should ack: {stderr}");
    let still = format!("still phux {}", phux_config::build_name::label());
    assert!(
        stderr.contains("restarted on the binary installed on disk")
            && stderr.contains(&still)
            && stderr.contains("nothing was downloaded")
            && !stderr.contains("upgrading"),
        "{stderr}"
    );

    // The decisive check: the server re-execed IN PLACE, so its PID survives.
    // A kill+restart would not preserve it.
    assert!(
        common::eventually(Duration::from_secs(10), || alive(server_pid)),
        "the server process (pid {server_pid}) must survive the in-place execve"
    );
    // The pane's child survived the upgrade with its master fd intact.
    assert!(
        alive(child_pid),
        "the pane's child (pid {child_pid}) must survive the upgrade"
    );

    // The resumed server rebuilt the tree + replayed the snapshot: reconnect
    // and confirm the session is back and the marker survived.
    assert!(common::eventually(Duration::from_secs(15), || server
        .status(&["ls"])
        == 0));
    let snap = server.stdout(&["snapshot", SESSION]);
    assert!(
        snap.contains(&marker),
        "the pane's scrollback marker should survive the upgrade; got:\n{snap}"
    );

    // A kill of the resumed session leaves the authoritative list at once
    // (its reply follows the committed teardown), and its child then
    // dies inside the pane-kill grace, so the child is awaited, not assumed
    // dead the moment `ls` stops listing it. This harness never attaches a
    // client, so the server intentionally stays alive after becoming empty.
    assert_eq!(server.status(&["kill", "--yes", SESSION]), 0);
    assert!(common::eventually(Duration::from_secs(10), || !server
        .stdout(&["ls"])
        .contains(SESSION)));
    assert!(common::eventually(Duration::from_secs(10), || !alive(
        child_pid
    )));
}

#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn agent_session_and_its_log_survive_graceful_upgrade() {
    let marker = format!("AGENT_LOG_SURVIVES_{}", std::process::id());
    let server = start_with_seed("exec sleep 600");
    assert!(common::eventually(Duration::from_secs(10), || server
        .status(&["ls"])
        == 0));

    let agent = server
        .stdout(&[
            "agent",
            "session",
            "open",
            SESSION,
            "--provider",
            "upgrade-e2e",
            "--native-id",
            "native-upg",
        ])
        .trim()
        .to_owned();
    assert!(
        agent.starts_with('@'),
        "open prints the session id: {agent:?}"
    );
    let data = format!("{{\"marker\":\"{marker}\"}}");
    assert_eq!(
        server.status(&["agent", "emit", &agent, "--type", "prompt", "--data", &data]),
        0
    );

    server.upgrade();

    let log = server.stdout(&["agent", "log", &agent]);
    assert!(
        log.starts_with("1\t") && log.contains(&marker),
        "`agent log {agent}` should replay the pre-upgrade record; got:\n{log}"
    );
    let next = server.stdout(&[
        "agent", "emit", &agent, "--type", "stop", "--data", "{}", "--json",
    ]);
    let next: serde_json::Value = serde_json::from_str(&next)
        .unwrap_or_else(|err| panic!("emit --json prints a document ({err}): {next}"));
    assert_eq!(
        next["seq"], 2,
        "the resumed session continues its sequence: {next}"
    );
}

/// A tag outlives `phux upgrade`, so a command that names it still finds its
/// panes.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn a_tag_still_names_its_pane_after_an_upgrade() {
    let server = ServerGuard::builder("tagupg")
        .seed_command("exec sleep 600")
        .start();
    let pane = server.spawn_pane(std::path::Path::new("/bin/cat"));
    let pane = format!("@{pane}");
    server.success(&["tag", "add", &pane, "red"]);
    server.upgrade();
    assert!(server.success(&["tag", "ls", &pane]).contains("red"));
    assert_eq!(server.run(&["snapshot", "#red"]).0, 0, "#red finds it");
}
