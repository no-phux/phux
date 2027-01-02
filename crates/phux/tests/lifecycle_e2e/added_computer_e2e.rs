//! `box/@2` and `box/work` on a computer that this side alone knows
//! (`[[remote]]`): what goes there, and what never does. Two real servers,
//! and a fake `ssh` that runs `phux stdio-bridge` at the far one.

use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::common::{
    Out, ServerGuard, eventually, phux_cmd, process_exists, signal, socket_dir, write_executable,
};
use crate::mcp::Mcp;
use crate::runner::phux_bin;

const SOON: Duration = Duration::from_secs(20);

struct Two {
    dir: tempfile::TempDir,
    near: ServerGuard,
    far: ServerGuard,
}

impl Two {
    /// Sessions `here` on this computer and `there` on `box`.
    fn new(here: &str, there: &str) -> Self {
        let server = |prefix: &str, session: &str| {
            ServerGuard::builder(prefix)
                .session(session)
                .seed_command("/bin/cat")
                .start()
        };
        let two = Self {
            dir: socket_dir(),
            near: server("added-near", here),
            far: server("added-far", there),
        };
        let ssh = format!(
            "#!/bin/sh\necho $$ >> '{}'\nexec '{}' stdio-bridge --socket '{}'\n",
            two.dir.path().join("ways").display(),
            phux_bin(),
            two.far.socket.display()
        );
        write_executable(two.dir.path().join("ssh"), ssh);
        std::fs::create_dir(two.dir.path().join("tmp")).unwrap();
        two.config("[[remote]]\nname = \"box\"\nendpoint = \"ssh://box\"\n");
        two
    }

    fn config(&self, text: &str) {
        let dir = self.dir.path().join("phux");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), text).unwrap();
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = phux_cmd(phux_bin());
        cmd.args(args)
            .env("PHUX_SOCKET", &self.near.socket)
            .stdin(Stdio::null());
        self.knows(&mut cmd);
        cmd
    }

    fn knows(&self, cmd: &mut Command) {
        cmd.env("PHUX_TIMEOUT", "2")
            .env("PHUX_SSH", self.dir.path().join("ssh"))
            .env("XDG_CONFIG_HOME", self.dir.path())
            .env("TMPDIR", self.dir.path().join("tmp"));
    }

    fn run(&self, args: &[&str]) -> Out {
        Out::of(&mut self.cmd(args))
    }

    /// The processes of the ways that were ever opened.
    fn ways(&self) -> Vec<u32> {
        let ways = std::fs::read_to_string(self.dir.path().join("ways"));
        let ways = ways.unwrap_or_default();
        ways.lines().map(|pid| pid.parse().unwrap()).collect()
    }

    fn far_shows(&self, text: &str) -> bool {
        self.far.success(&["snapshot", "@1"]).contains(text)
    }

    fn sessions(server: &ServerGuard) -> Vec<String> {
        let listed = server.json(&["ls", "--json"]);
        let names = listed["sessions"].as_array().unwrap().iter();
        names
            .map(|session| session["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// As a shell has it, whether the signal ended it or it ended itself.
fn status(ended: ExitStatus) -> Option<i32> {
    ended.code().or_else(|| Some(128 + ended.signal()?))
}

fn sockets_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

/// The far one took the second of two equal commands.
#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_name_never_ends_a_session_of_another_computer() {
    let two = Two::new("box/work", "work");
    let key = "0123456789abcdef0123456789abcdef";
    let kill = ["kill", "box/work", "--yes", "--idempotency-key", key];
    assert_eq!(two.run(&kill).code, 0);
    assert!(!Two::sessions(&two.near).contains(&"box/work".to_owned()));

    // The same request again is answered, and ends nothing.
    assert_eq!(two.run(&kill).code, 0);
    assert!(Two::sessions(&two.far).contains(&"work".to_owned()));
    let bare = two.run(&["kill", "box/work", "--yes"]);
    assert_eq!(bare.code, 1);
    assert!(bare.stderr.contains("box/@N"), "{}", bare.stderr);
    assert!(Two::sessions(&two.far).contains(&"work".to_owned()));

    let asks = two.run(&["kill", "box/@1"]);
    assert_eq!(asks.code, 2);
    assert!(asks.stderr.contains("on 'box'"), "{}", asks.stderr);

    // The number says the same whatever is here.
    assert_eq!(two.run(&["send-keys", "box/@1", "typed", "Enter"]).code, 0);
    assert!(eventually(SOON, || two.far_shows("typed")));
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_server_that_does_not_answer_has_not_said_no() {
    let two = Two::new("main", "work");
    assert_eq!(two.run(&["snapshot", "box/work"]).code, 0);
    signal(two.near.pid(), libc::SIGSTOP).unwrap();
    let sent = two.run(&["send-keys", "box/work", "typed", "Enter"]);
    let killed = two.run(&["kill", "box/work", "--yes"]);
    let read = two.run(&["snapshot", "box/work"]);
    let by_number = two.run(&["snapshot", "box/@1"]);
    signal(two.near.pid(), libc::SIGCONT).unwrap();
    for refused in [&sent, &killed, &read] {
        assert_ne!(refused.code, 0, "{}", refused.stdout);
    }
    assert!(read.stderr.contains("may be a name on this computer"));
    assert_eq!(by_number.code, 0, "{}", by_number.stderr);
    assert!(Two::sessions(&two.far).contains(&"work".to_owned()));
    assert!(!two.far_shows("typed"));
}

/// As one in a build sandbox can be.
#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_long_temporary_folder_is_no_hindrance() {
    let two = Two::new("main", "work");
    let long = two.dir.path().join("t".repeat(100));
    std::fs::create_dir(&long).unwrap();
    let read = Out::of(two.cmd(&["snapshot", "box/@1"]).env("TMPDIR", &long));
    assert_eq!(read.code, 0, "{}", read.stderr);
}

/// The laptop on which only the other computer's phux runs.
#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_name_reaches_the_computer_when_no_server_runs_here() {
    let mut two = Two::new("main", "work");
    two.near.sigkill();
    for left in ["a socket that nobody hears", "no socket"] {
        for args in [
            &["snapshot", "box/work"][..],
            &["wait", "box/work", "--until", "", "--timeout", "5s"],
        ] {
            let out = two.run(args);
            assert_eq!(out.code, 0, "{left}: {args:?} {}", out.stderr);
        }
        for args in [
            &["kill", "box/work", "--yes"][..],
            &["send-keys", "box/work", "typed", "Enter"],
        ] {
            let out = two.run(args);
            assert_ne!(out.code, 0, "{left}");
            assert!(out.stderr.contains("box/@N"), "{left}: {}", out.stderr);
        }
        let _ = std::fs::remove_file(&two.near.socket);
    }
    assert!(Two::sessions(&two.far).contains(&"work".to_owned()));
    assert!(!two.far_shows("typed"));

    let renamed = two.run(&["rename", "box/@1", "new"]);
    assert_eq!(renamed.code, 0, "{}", renamed.stderr);
    assert!(renamed.stdout.contains("on 'box'"), "{}", renamed.stdout);
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_label_with_a_slash_is_found_before_another_computer() {
    let two = Two::new("main", "work");
    assert_eq!(two.run(&["rename", "@1", "box/work"]).code, 0);
    assert_eq!(two.run(&["send-keys", "@1", "near one", "Enter"]).code, 0);
    assert!(eventually(SOON, || {
        two.run(&["snapshot", "box/work"])
            .stdout
            .contains("near one")
    }));
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_computer_that_is_switched_off_does_not_become_another() {
    let two = Two::new("main", "work");
    two.config(
        "[[remote]]\nname = \"box\"\nendpoint = \"ssh://box\"\n\
         [[satellites]]\nname = \"box\"\nendpoint = \"ssh://other\"\nenabled = false\n",
    );
    for args in [["snapshot", "box/@1"], ["snapshot", "box/work"]] {
        let out = two.run(&args);
        assert_eq!(out.code, 2, "{}", out.stdout);
        assert!(out.stderr.contains("switched off"), "{}", out.stderr);
    }
    let sent = two.run(&["send-keys", "box/@1", "typed", "Enter"]);
    assert_eq!(sent.code, 2, "{}", sent.stderr);
    assert!(!two.far_shows("typed"));
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_wait_that_is_stopped_or_loses_its_computer_leaves_nothing() {
    let mut two = Two::new("main", "work");
    let tmp = two.dir.path().join("tmp");
    let wait = |two: &Two, timeout: &str| -> (Child, u32) {
        let before = two.ways().len();
        let child = two
            .cmd(&[
                "wait",
                "box/@1",
                "--until",
                "never seen",
                "--timeout",
                timeout,
            ])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let way = || two.ways().get(before).copied();
        assert!(eventually(SOON, || way().is_some()));
        (child, way().unwrap())
    };
    let (mut stopped, way) = wait(&two, "60s");
    signal(stopped.id(), libc::SIGTERM).unwrap();
    assert_eq!(status(stopped.wait().unwrap()), Some(143));
    assert!(eventually(SOON, || !process_exists(way)));
    assert_eq!(sockets_in(&tmp), 0);

    // The computer may come back, so only the time that the wait has ends it.
    let (lost, way) = wait(&two, "5s");
    // It has said something to the far server by then.
    std::thread::sleep(Duration::from_millis(500));
    two.far.sigkill();
    let lost = lost.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&lost.stderr);
    assert_eq!(lost.status.code(), Some(124), "{said}");
    assert!(said.contains("box/@1"), "{said}");
    assert!(eventually(SOON, || !process_exists(way)));
    assert_eq!(sockets_in(&tmp), 0);
}

/// The last try to reach the computer is answered only when the wait has no
/// more time: it is stopped while it dials, and goes on after that.
#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_wait_ends_with_its_time_whatever_the_last_try_says() {
    let mut two = Two::new("main", "work");
    let held = two.dir.path().join("held");
    let wait = ["wait", "box/@1", "--until", "never seen", "--timeout", "4s"];
    let started = Instant::now();
    let wait = two.cmd(&wait).stderr(Stdio::piped()).spawn().unwrap();
    let is_past = |seconds| move || started.elapsed() > Duration::from_secs(seconds);
    assert!(eventually(SOON, || !two.ways().is_empty()));
    // It has read the screen there by then.
    assert!(eventually(SOON, is_past(1)));
    let ssh = format!(
        "#!/bin/sh\nmkdir '{}' && kill -STOP {}\nexec '{}' stdio-bridge --socket '{}'\n",
        held.display(),
        wait.id(),
        phux_bin(),
        two.far.socket.display()
    );
    write_executable(two.dir.path().join("ssh"), ssh);
    two.far.sigkill();
    let is_held = eventually(SOON, || held.exists());
    assert!(eventually(SOON, is_past(5)));
    signal(wait.id(), libc::SIGCONT).unwrap();
    let went_on = Instant::now();
    let wait = wait.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&wait.stderr);
    assert!(is_held, "it never dialed again: {said}");
    assert_eq!(wait.status.code(), Some(124), "{said}");
    let late = went_on.elapsed();
    assert!(late < Duration::from_secs(3), "{late:?} after its time");
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_copy_that_is_stopped_takes_its_way_along() {
    let two = Two::new("main", "work");
    two.config(
        "[[remote]]\nname = \"box\"\nendpoint = \"ssh://box\"\n\
         [[remote]]\nname = \"other\"\nendpoint = \"ssh://other\"\n",
    );
    let tmp = two.dir.path().join("tmp");
    // A way is open then, and nothing goes over it.
    signal(two.far.pid(), libc::SIGSTOP).unwrap();
    let mut copy = two
        .cmd(&["cp", "box:/etc/hostname", "other:"])
        .env("PHUX_TIMEOUT", "60")
        .spawn()
        .unwrap();
    let open = eventually(SOON, || !two.ways().is_empty());
    signal(copy.id(), libc::SIGTERM).unwrap();
    let code = status(copy.wait().unwrap());
    signal(two.far.pid(), libc::SIGCONT).unwrap();
    assert!(open, "the copy opened a way");
    assert_eq!((code, sockets_in(&tmp)), (Some(143), 0));
    let gone = || !two.ways().into_iter().any(process_exists);
    assert!(eventually(SOON, gone), "a way outlived its copy");
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn an_error_shows_what_is_unseen_in_a_name_and_does_not_send_it_to_the_screen() {
    let two = Two::new("main", "work");
    for name in ["a\u{1b}]0;x\u{7}", "box/a\u{1b}[2J", "a\u{202e}b"] {
        let out = two.run(&["snapshot", name]);
        assert_ne!(out.code, 0);
        let unseen = |ch: char| (ch.is_control() && ch != '\n') || ch == '\u{202e}';
        assert!(!out.stderr.contains(unseen), "{:?}", out.stderr);
    }
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_pane_is_moved_only_on_its_own_computer() {
    let two = Two::new("main", "work");
    let made = two.run(&["spawn", "--json", "--target", "box/@1"]).json();
    assert_eq!(made["satellite"], "box", "{made}");
    let pane = format!("box/@{}", made["terminal_id"]);
    for other in ["@1", "main", "box/work"] {
        let out = two.run(&["mv", &pane, other]);
        assert_eq!(out.code, 2, "{other}: {}", out.stdout);
        assert!(out.stderr.contains("box/@N"), "{other}: {}", out.stderr);
    }
    assert_eq!(two.run(&["swap-pane", &pane, "box/@1"]).code, 0);
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn a_tool_call_follows_the_same_rule() {
    let two = Two::new("box/work", "work");
    let mut mcp = Mcp::start(&two.near.socket, "added", |cmd| {
        two.knows(cmd);
        cmd.env_remove("PHUX_PROFILE");
    });
    let seen = mcp.call("phux_snapshot", &json!({ "target": "box/@1" }));
    assert_eq!(seen["computer"], "box", "{seen}");
    let made = mcp.call("phux_spawn", &json!({ "target": "box/@1" }));
    assert_eq!(
        made["resource_id"],
        format!("box/@{}", made["terminal_id"]),
        "{made}"
    );

    // Here first, and a change to a name never leaves here.
    let here = mcp.call("phux_snapshot", &json!({ "target": "box/work" }));
    assert!(here.get("computer").is_none(), "{here}");
    let kill = json!({
        "name": "phux_kill",
        "arguments": { "target": "box/work", "confirm": true },
    });
    assert_eq!(mcp.request("tools/call", &kill)["isError"], false);
    let again = mcp.request("tools/call", &kill);
    assert_eq!(again["isError"], true, "{again}");
    assert!(again.to_string().contains("box/@N"), "{again}");
    assert!(Two::sessions(&two.far).contains(&"work".to_owned()));
}
