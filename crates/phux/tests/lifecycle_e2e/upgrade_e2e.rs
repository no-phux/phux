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

fn json_of(server: &ServerGuard, args: &[&str]) -> serde_json::Value {
    let out = server.stdout(args);
    serde_json::from_str(&out).unwrap_or_else(|err| panic!("{args:?} JSON ({err}): {out}"))
}

#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn program_title_stays_out_of_the_user_title_across_upgrade() {
    let title = format!("OSC_TITLE_{}", std::process::id());
    let marker = format!("TITLE_READY_{}", std::process::id());
    let server = start_with_seed(&format!(
        "printf '\\033]2;{title}\\007{marker}\\n'; exec sleep 600"
    ));
    assert_eq!(
        server.status(&["wait", SESSION, "--until", &marker, "--timeout", "10"]),
        0
    );
    assert!(common::eventually(Duration::from_secs(10), || {
        json_of(&server, &["snapshot", SESSION, "--json"])["title"] == title.as_str()
    }));
    assert!(json_of(&server, &["resource", "show", SESSION, "--json"])["title"].is_null());

    server.upgrade();

    let shown = json_of(&server, &["resource", "show", SESSION, "--json"]);
    assert!(
        shown["title"].is_null(),
        "the upgrade must not promote the program title to a user title; got {shown}"
    );
    let screen = json_of(&server, &["snapshot", SESSION, "--json"]);
    assert_eq!(screen["title"], title.as_str());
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

/// Write an executable fake Claude named `claude` (the detector identifies
/// the kind from the foreground process name) that holds a plain screen
/// until `trigger` exists, then rings the bell and paints the permission
/// dialog only `rules/claude.toml` reads as `blocked`, and holds.
fn write_gated_claude(dir: &std::path::Path, trigger: &std::path::Path) -> std::path::PathBuf {
    let rule = "\\342\\224\\200".repeat(20);
    let script = format!(
        concat!(
            "#!/bin/sh\n",
            "printf '\\033[2J\\033[H'\n",
            "echo 'waiting for the upgrade'\n",
            "while [ ! -e '{trigger}' ]; do sleep 0.1; done\n",
            "printf '\\007\\033[2J\\033[H'\n",
            "echo 'some transcript output above the live chrome'\n",
            "echo ''\n",
            "printf '{rule}\\n'\n",
            "echo ' Bash command'\n",
            "echo ''\n",
            "echo '   touch /tmp/probe.txt'\n",
            "echo ''\n",
            "echo ' Do you want to proceed?'\n",
            "printf ' \\342\\235\\257 1. Yes\\n'\n",
            "echo '   2. Yes, and always allow access'\n",
            "echo '   3. No'\n",
            "echo ''\n",
            "echo ' Esc to cancel'\n",
            "sleep 600\n",
        ),
        trigger = trigger.display(),
        rule = rule,
    );
    let path = dir.join("claude");
    crate::common::write_executable(&path, script);
    path
}

/// The detector's `state` for `target`'s agent, or `None` when no agent is
/// reported.
fn agent_state(server: &ServerGuard, target: &str) -> Option<String> {
    let out = server.stdout(&["agent", "show", target, "--json"]);
    let json: serde_json::Value = serde_json::from_str(&out).ok()?;
    json["agents"][0]["state"].as_str().map(str::to_owned)
}

/// A pane rebuilt by an upgrade is wired exactly as a fresh
/// spawn is. Its agent detector re-arms, so a screen that changes only after
/// the upgrade still moves the agent's state, and its event sink still feeds
/// the journal (`watch --until bell`).
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn agent_detector_and_pane_events_rearm_after_graceful_upgrade() {
    let dir = tempfile::tempdir().expect("temp dir");
    let trigger = dir.path().join("paint");
    let claude = write_gated_claude(dir.path(), &trigger);
    let server = ServerGuard::builder("upg")
        .seed_command(format!("exec '{}'", claude.display()))
        .env("PHUX_AGENT_STARTUP_GRACE_MS", "200")
        .start();

    // Armed before the upgrade: the idle screen is identified and published.
    assert!(
        common::eventually(Duration::from_secs(20), || agent_state(&server, SESSION)
            .is_some_and(|state| state == "idle")),
        "the detector should publish `idle` before the upgrade; last: {:?}",
        agent_state(&server, SESSION)
    );

    server.upgrade();

    // A cursor taken after the resume, so only a post-upgrade event matches.
    let first = server
        .cmd(&["watch", SESSION, "--json", "--timeout", "0"])
        .stdout(Stdio::null())
        .output()
        .expect("watch for a cursor");
    let stderr = String::from_utf8_lossy(&first.stderr);
    let tail = stderr.lines().last().unwrap_or_default();
    let cursor = serde_json::from_str::<serde_json::Value>(tail)
        .unwrap_or_else(|err| panic!("watch stderr tail {tail:?}: {err}"))["cursor"]
        .as_str()
        .expect("a journaling server issues a cursor")
        .to_owned();

    std::fs::write(&trigger, b"").expect("let the fake agent paint its dialog");

    assert!(
        common::eventually(Duration::from_secs(20), || agent_state(&server, SESSION)
            .is_some_and(|state| state == "blocked")),
        "the resumed pane's detector should derive `blocked` from the screen \
         painted after the upgrade; last: {:?}",
        agent_state(&server, SESSION)
    );
    assert_eq!(
        server.status(&[
            "watch",
            SESSION,
            "--json",
            "--after",
            &cursor,
            "--until",
            "bell",
            "--timeout",
            "20",
        ]),
        0
    );
}

#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn program_status_and_inheritance_survive_graceful_upgrade() {
    let marker = format!("STATUS_READY_{}", std::process::id());
    let server = start_with_seed(&format!(
        "printf '\\033]7501;state=idle:app=build\\007'; \
         printf '\\033]7501;id=build/test:state=blocked:kind=question:progress=42:msg=UmVhZHk/\\033\\\\'; \
         printf '{marker}\\n'; \
         read answer; \
         printf '\\033]7501;state=idle\\007'; \
         exec sleep 600"
    ));
    assert_eq!(
        server.status(&["wait", SESSION, "--until", &marker, "--timeout", "10"]),
        0,
    );
    assert!(common::eventually(Duration::from_secs(10), || {
        json_of(&server, &["resource", "show", SESSION, "--json"])["program_status"]["active"]["state"]
            == "blocked"
    }));
    let before = json_of(&server, &["resource", "show", SESSION, "--json"]);
    assert_eq!(before["program_status"]["active"]["app"], "build");
    assert_eq!(before["program_status"]["active"]["state"], "blocked");
    assert_eq!(before["program_status"]["active"]["progress"], 42);
    assert_eq!(before["program_status"]["active"]["msg"], "Ready?");

    server.upgrade();
    assert!(common::eventually(Duration::from_secs(10), || {
        let shown = json_of(&server, &["resource", "show", SESSION, "--json"]);
        shown["program_status"] == before["program_status"] && shown["agent"]["state"] == "blocked"
    }));
    let after = json_of(&server, &["resource", "show", SESSION, "--json"]);
    assert_eq!(after["program_status"], before["program_status"]);
    assert_eq!(after["agent"]["state"], "blocked");

    assert_eq!(server.status(&["send-keys", SESSION, "go", "Enter"]), 0);
    assert!(common::eventually(Duration::from_secs(10), || {
        let shown = json_of(&server, &["resource", "show", SESSION, "--json"]);
        shown["program_status"]["active"]["state"] == "blocked"
            && shown["program_status"]["active"]["app"].is_null()
    }));
}

#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn open_questions_survive_graceful_upgrade() {
    let server = start_with_seed(
        "printf '\\033]2;phux-ask[t1]:Ship it??s=Yes|No\\007'; read answer; \
         printf '\\033]2;done\\007'; exec sleep 600",
    );
    let spawned = json_of(&server, &["spawn", "--json", "--", "cat"]);
    let reported = format!("@{}", spawned["terminal_id"]);
    let ask = [
        "ask",
        "--id",
        "q2",
        "--suggest",
        "Yes",
        &reported,
        "Keep me?",
    ];
    assert_eq!(server.status(&ask), 0);
    let panes = [("@1", "t1"), (reported.as_str(), "q2")];
    let questions = |pane: &str| json_of(&server, &["agent", "questions", pane]);
    let holds = |pane: &str, id: &str| questions(pane)["questions"][0]["id"] == id;
    for (pane, id) in panes {
        assert!(
            common::eventually(Duration::from_secs(10), || holds(pane, id)),
            "{pane} should ask {id}: {}",
            questions(pane)
        );
    }
    let before = panes.map(|(pane, _)| questions(pane));

    server.upgrade();
    assert_eq!(panes.map(|(pane, _)| questions(pane)), before);

    for (pane, id) in panes {
        let answer = ["agent", "answer", "--id", id, "--choice", "1", pane];
        assert_eq!(server.status(&answer), 0, "{pane} answers {id}");
        assert!(
            common::eventually(Duration::from_secs(10), || !holds(pane, id)),
            "{pane} should have closed {id}: {}",
            questions(pane)
        );
    }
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
