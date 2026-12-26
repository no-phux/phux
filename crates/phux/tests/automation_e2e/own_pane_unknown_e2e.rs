//! What a process in a pane may do while phux cannot check that it is in
//! one: the pane's server is there and does not answer.

use crate::common;

use std::time::{Duration, Instant};

use common::InPane;

/// The hooks' own limit is 5 s; phux must be done well before it.
const HOOK_LIMIT: Duration = Duration::from_millis(3500);

/// What `lines` give, all done inside [`HOOK_LIMIT`]. They run side by side:
/// each waits for the server's answer. A loaded machine can delay any one run,
/// so only one that is never quick fails.
fn soon(pane: &InPane, lines: &[String]) -> Vec<common::Recorded> {
    let mut took = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        let ran = pane.run_together(lines);
        took.push(started.elapsed());
        if started.elapsed() < HOOK_LIMIT {
            return ran;
        }
    }
    panic!("always over {HOOK_LIMIT:?}: {took:?}");
}

/// The server, stopped until this drops: a panic must not leave it so.
struct Stopped(u32);

impl Stopped {
    fn new(server: &common::ServerGuard) -> Self {
        common::signal(server.pid(), libc::SIGSTOP).unwrap();
        Self(server.pid())
    }
}

impl Drop for Stopped {
    fn drop(&mut self) {
        let _ = common::signal(self.0, libc::SIGCONT);
    }
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_pane_whose_server_is_stopped_is_never_taken_for_the_person() {
    let pane = InPane::new();
    let server = common::ServerGuard::builder("own-pane-stopped")
        .isolated_home()
        .env("USER", "pane-owner")
        .seed_command(format!("exec {}", pane.argv().join(" ")))
        .start();
    let private = [
        "mail",
        "send",
        "@1",
        "pane-owner",
        "-t",
        "t",
        "-m",
        "private",
        "--json",
    ];
    assert_eq!(pane.phux(&private).status, 0);
    let taken = pane.phux(&["claim", "take", "/work/mine", "--json"]).json();
    assert_eq!(taken["holder"], "@1", "{taken}");
    let fence = taken["claim"]["claims"][0]["fence"].to_string();
    let took = pane
        .phux(&["mail", "wait", "--timeout", "0", "--json"])
        .json();
    let id = took["mail"][0]["id"].as_str().unwrap().to_owned();

    let stopped = Stopped::new(&server);
    // Anything that takes or changes something fails, soon, and says to retry.
    let changes = [
        &["claim", "take", "/work/new", "--json"][..],
        &["claim", "renew", &fence, "--json"],
        &["claim", "release", &fence, "--json"],
        &["mail", "read", "--json"],
        &["mail", "ack", &id, "--json"],
        &["mail", "release", &id, "--json"],
        &["mail", "wait", "--timeout", "0", "--json"],
    ];
    let lines = changes.map(InPane::line);
    for (args, refused) in changes.iter().zip(soon(&pane, &lines)) {
        assert_eq!(refused.status, 4, "{args:?}: {refused:?}");
        let error: serde_json::Value = serde_json::from_str(&refused.err).unwrap();
        assert_eq!(error["error"]["code"], "caller_unknown", "{error}");
        assert!(
            error["remedy"].as_str().unwrap().contains("retry"),
            "{error}"
        );
    }
    // Saying something goes on as the pane, with the doubt stated.
    let sent = pane.phux(&["mail", "send", "@7", "-t", "t", "-m", "hi", "--json"]);
    assert_eq!(sent.json()["mail"]["from"], "@1");
    assert!(sent.err.contains("could not check"), "{sent:?}");
    // The agent hooks finish inside their limit.
    let here = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets the manifest dir");
    let scripts = std::path::Path::new(&here)
        .join("../../integrations/claude/scripts")
        .canonicalize()
        .unwrap();
    let phux = crate::runner::phux_bin();
    let hooks = [
        "phux-mail.sh UserPromptSubmit",
        "phux-mail.sh SessionStart",
        "phux-hook.sh start",
    ];
    let lines = hooks.map(|hook| {
        format!(
            "echo '{{}}' | PHUX_AGENT_PHUX_BIN='{phux}' sh {}/{hook}",
            scripts.display()
        )
    });
    for (hook, ran) in hooks.iter().zip(soon(&pane, &lines)) {
        assert_eq!((ran.status, ran.out.as_str()), (0, ""), "{hook}: {ran:?}");
    }
    drop(stopped);

    // Nothing moved meanwhile: the claim is still the pane's to renew, no
    // other was taken, and the person's mail is unread.
    let renewed = pane.phux(&["claim", "renew", &fence, "--json"]).json();
    assert_eq!(renewed["holder"], "@1", "{renewed}");
    let claims = pane.phux(&["claim", "list", "--json"]).json();
    assert_eq!(claims["claims"].as_array().unwrap().len(), 1, "{claims}");
    let released = pane.phux(&["mail", "release", &id, "--json"]).json();
    assert_eq!(released["released"], 1, "{released}");
    let person = pane
        .phux(&["mail", "read", "--as", "pane-owner", "--json"])
        .json();
    assert_eq!(person["mail"][0]["body"], "private", "{person}");
}

/// A tmux that never answers is killed with the rest of the check.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_stuck_tmux_is_killed_and_leaves_the_pane_unknown() {
    let pane = InPane::new();
    let _server = common::ServerGuard::builder("own-pane-stuck-tmux")
        .isolated_home()
        .env("USER", "pane-owner")
        .seed_command(format!("exec {}", pane.argv().join(" ")))
        .start();
    let bin = pane.dir().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let pid = pane.dir().join("tmux.pid");
    common::write_executable(
        bin.join("tmux"),
        format!("#!/bin/sh\necho $$ >'{}'\nexec sleep 30\n", pid.display()),
    );
    // A daemon that says it is under a tmux server, and is: its own parent.
    std::fs::write(
        pane.dir().join("under_tmux.py"),
        "import os, subprocess, sys\n\
         if os.fork(): os._exit(0)\n\
         os.setsid()\n\
         if os.fork(): os._exit(0)\n\
         os.environ.update(TMUX='/none,%d,0' % os.getpid(), TMUX_PANE='%0')\n\
         os.environ['PATH'] = sys.argv[1] + ':' + os.environ['PATH']\n\
         subprocess.run(sys.argv[2:])\n",
    )
    .unwrap();
    let started = Instant::now();
    pane.run(&format!(
        "cd '{}'\npython3 under_tmux.py '{}' ./record wait '{}' mail wait --timeout 0 --json",
        pane.dir().display(),
        bin.display(),
        crate::runner::phux_bin()
    ));
    let refused = pane.recorded("wait");
    // It would sleep for 30 s.
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(refused.status, 4, "{refused:?}");
    let tmux: u32 = std::fs::read_to_string(&pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        common::eventually(Duration::from_secs(5), || !common::process_exists(tmux)),
        "tmux {tmux} outlived the check"
    );
}
