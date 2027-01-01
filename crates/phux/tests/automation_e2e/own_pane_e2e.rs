//! Which processes phux takes for a pane's own. Every process a pane starts
//! inherits its `PHUX_TERMINAL_ID`; only one still running in that pane
//! speaks as it.

use crate::common;

use common::InPane;
use serde_json::Value;

const USER: &str = "pane-owner";

/// Runs its arguments the way a daemon does: its own session, its parent
/// gone. This is how Pi Roam's server left the pane that started it.
const DAEMONIZE: &str = "import os, sys
if os.fork(): os._exit(0)
os.setsid()
if os.fork(): os._exit(0)
while os.getppid() != 1 and sys.platform == 'darwin': pass
os.execvp(sys.argv[1], sys.argv[1:])
";
/// Runs its arguments in a new session under a living parent, as an agent
/// starts its tools.
const NEW_SESSION: &str = "import subprocess, sys
sys.exit(subprocess.run(sys.argv[1:], start_new_session=True).returncode)
";

/// A server whose seed pane, `@1`, serves the [`InPane`].
fn server_and_pane(tag: &str) -> (common::ServerGuard, InPane) {
    let pane = InPane::new();
    std::fs::write(pane.dir().join("daemonize.py"), DAEMONIZE).unwrap();
    std::fs::write(pane.dir().join("new_session.py"), NEW_SESSION).unwrap();
    let server = common::ServerGuard::builder(tag)
        .isolated_home()
        .env("USER", USER)
        .seed_command(format!("exec {}", pane.argv().join(" ")))
        .start();
    (server, pane)
}

fn phux() -> String {
    let phux = crate::runner::phux_bin();
    assert!(!phux.contains([' ', '\'']), "used unquoted: {phux}");
    phux.to_owned()
}

fn from(sent: &common::Recorded) -> Value {
    sent.json()["mail"]["from"].clone()
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_detached_process_does_not_speak_as_the_pane_it_left() {
    let (server, pane) = server_and_pane("own-pane");
    let phux = phux();
    let hello = format!("{phux} mail send @7 -t self -m hi --json");
    let started = pane.run(&format!(
        "cd '{dir}'\n\
         ./record child {hello}\n\
         python3 new_session.py ./record new-session {hello}\n\
         ( ./record background {hello} & )\n\
         python3 daemonize.py ./record daemon {hello}\n\
         PHUX_AGENT_ADDRESS=@1 python3 daemonize.py ./record addressed {hello}\n\
         python3 daemonize.py ./record flagged {hello} --as @1\n",
        dir = pane.dir().display()
    ));
    assert_eq!(started.status, 0, "{started:?}");
    // Still the pane's: a child, one in its own session under a living
    // parent, and a background job whose parent exited. An address given on
    // purpose is not second-guessed.
    for name in ["child", "new-session", "background", "addressed", "flagged"] {
        let mail = pane.recorded(name);
        assert_eq!(from(&mail), "@1", "{name}");
        assert_eq!(mail.err, "", "{name}");
    }
    // Detached for good: it only inherited the variable.
    let mail = pane.recorded("daemon");
    assert_eq!(from(&mail), USER);
    for part in ["@1", "PHUX_TERMINAL_ID", "PHUX_AGENT_ADDRESS"] {
        assert!(mail.err.contains(part), "{part} not in: {}", mail.err);
    }
    // The upgraded server keeps the pane's process, so it is still the pane.
    server.upgrade();
    assert_eq!(from(&pane.run(&hello)), "@1");
}

/// A tmux server is a daemon, so nothing in it descends from the pane. The
/// tmux client does, and stands for what it shows.
#[test]
#[ignore = "spawns a real phux server and tmux; run via `just e2e`."]
fn a_process_in_tmux_in_the_pane_speaks_as_the_pane_while_it_is_shown() {
    if std::process::Command::new("tmux")
        .arg("-V")
        .output()
        .is_err()
    {
        return;
    }
    let (_server, pane) = server_and_pane("own-pane-tmux");
    let send = format!("{} mail send @7 -t self -m hi --json", phux());
    let tmux = format!(
        "env -u TMUX tmux -S '{}/tmux' -f /dev/null",
        pane.dir().display()
    );
    let started = pane.run(&format!(
        "cd '{dir}'\n\
         tty=/dev/$(ps -o tty= -p $$ | tr -d ' ')\n\
         TERM=xterm-256color {tmux} new-session './record shown {send}; \
             python3 daemonize.py ./record left {send}; while [ ! -e left.status ]; do sleep 0.1; done' \
             <$tty >$tty\n\
         {tmux} new-session -d './record hidden {send}; sleep 600'\n",
        dir = pane.dir().display()
    ));
    assert_eq!(started.status, 0, "{started:?}");
    let (shown, left, hidden) = (
        pane.recorded("shown"),
        pane.recorded("left"),
        pane.recorded("hidden"),
    );
    pane.run(&format!("{tmux} kill-server"));
    assert_eq!(from(&shown), "@1", "{shown:?}");
    assert_eq!(from(&left), USER, "a daemon left tmux too");
    assert_eq!(from(&hidden), USER, "no client shows it");
}

/// Codex and Claude Code may run a shell in a sandbox with process ids of
/// its own. It cannot see the pane's process; the server sees it.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_shell_with_its_own_process_ids_is_still_in_the_pane() {
    const SANDBOX: &str = "unshare --user --map-current-user --pid --fork --mount-proc";
    let (_server, pane) = server_and_pane("own-pane-sandbox");
    let allowed = pane.run(&format!("{SANDBOX} true"));
    if allowed.status != 0 {
        // A runner may forbid user namespaces. The unit tests hold the rule.
        return;
    }
    let phux = phux();
    // Started here, so the keeper outlives the sandboxes.
    assert_eq!(pane.phux(&["claim", "list"]).status, 0);
    let who = pane.run(&format!("{SANDBOX} {phux} whoami --json")).json();
    assert_eq!(who["pane"], "@1", "{who}");
    let taken = pane.run(&format!("{SANDBOX} {phux} claim take /work/a --json"));
    assert_eq!(taken.json()["holder"], "@1");
    assert_eq!(taken.err, "");
    // A detached service's sandboxed shell is still not the pane's.
    let started = pane.run(&format!(
        "cd '{}'\npython3 daemonize.py ./record left {SANDBOX} {phux} claim take /work/b --json",
        pane.dir().display()
    ));
    assert_eq!(started.status, 0, "{started:?}");
    let left = pane.recorded("left");
    assert_eq!(left.status, 2, "{left:?}");
}
