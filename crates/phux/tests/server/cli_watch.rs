//! `phux watch` and `phux on`: what a script hears of the server.

use std::fs::Permissions;
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt as _;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};

use serde_json::{Value, json};

use crate::cli::{phux, phux_command, with};
use crate::person::configure;
use crate::server::{SOON, Server, tell, until};

fn starts(server: &Server, args: &[&str]) -> Child {
    phux_command(server.home.path(), &server.socket())
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// A `watch` that has begun, and what it prints.
pub struct Watch {
    child: Child,
    lines: Receiver<Value>,
}

impl Watch {
    /// It has begun once it has told of a question at `at`.
    pub fn begins(server: &Server, args: &[&str], at: &str) -> Self {
        let mut child = starts(server, args);
        let out = BufReader::new(child.stdout.take().unwrap());
        let (told, lines) = channel();
        std::thread::spawn(move || {
            for line in out.lines() {
                let line = serde_json::from_str(&line.unwrap()).unwrap();
                if told.send(line).is_err() {
                    break;
                }
            }
        });
        let mut n = 0;
        until("it has begun", || {
            n += 1;
            phux(server, &["ask", "--id", "q", at, &format!("Go {n}?")]);
            lines.try_recv().ok()
        });
        Self { child, lines }
    }

    /// Everything of these events, until it ends or `enough` have come.
    pub fn all(&self, events: &[&str], enough: usize) -> Vec<Value> {
        let mut found = Vec::new();
        while found.len() < enough {
            match self.lines.recv_timeout(SOON) {
                Ok(line) if events.iter().any(|event| line["event"] == *event) => found.push(line),
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => panic!("never: {events:?}, but {found:?}"),
            }
        }
        found
    }

    /// What it tells up to a line that `is_it`, with that one.
    fn up_to(&self, what: &str, is_it: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut found = Vec::new();
        loop {
            found.push(self.lines.recv_timeout(SOON).expect(what));
            if found.last().is_some_and(&is_it) {
                return found;
            }
        }
    }

    /// All that it tells before a last question at `at`.
    pub fn rest(&self, server: &Server, at: &str) -> Vec<Value> {
        let question = "Is that all?";
        phux(server, &["ask", "--id", "last", at, question]).ok();
        let mut found = self.up_to(question, |line| line["question"] == question);
        found.pop();
        found
    }
}

/// How often one of these events is told.
fn count(told: &[Value], event: &str) -> usize {
    told.iter().filter(|line| line["event"] == event).count()
}

impl Drop for Watch {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

/// What it printed last. What happened before it listens does not count, so
/// `again` happens until it has heard one.
pub fn hears(server: &Server, args: &[&str], mut again: impl FnMut(u32)) -> Value {
    let mut child = starts(server, args);
    let mut n = 0;
    until("it hears that", || {
        n += 1;
        again(n);
        child.try_wait().ok().flatten()
    });
    let done = child.wait_with_output().unwrap();
    let out = String::from_utf8(done.stdout).unwrap();
    let err = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{out} {err}");
    serde_json::from_str(out.lines().last().unwrap_or_default()).unwrap()
}

#[test]
fn watch_and_on_refuse_an_unknown_word() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    for args in [
        &["watch", "--until", "nosuch", &at][..],
        &["on", "nosuch", "--target", &at, "--", "true"],
    ] {
        let said = phux(&server, args);
        assert_ne!(said.code, Some(0), "{said:?}");
        assert!(said.err.contains("asked"), "{said:?}");
        assert!(said.err.contains("pane_closed"), "{said:?}");
    }
    let of_one = ["watch", "--json", "--until", "session_created", &at];
    assert_eq!(phux(&server, &of_one).refusal().0, "unknown_event_name");
}

#[test]
fn watch_hears_a_question() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let args = [
        "watch",
        "--json",
        "--until",
        "asked",
        "--timeout",
        "20s",
        &at,
    ];
    let heard = hears(&server, &args, |n| {
        let question = format!("Go {n}?");
        phux(&server, &["ask", "--id", "q", &at, &question]);
    });
    assert_eq!(heard["terminal"], at);
    assert!(heard["question"].as_str().unwrap().starts_with("Go "));
}

/// Without a target it is the only block there is.
#[test]
fn watch_hears_how_a_command_of_the_shell_ended() {
    let server = Server::new();
    let shell = "while read code; do printf '\\033]133;C\\007\\033]133;D;%s\\007' $code; done";
    let at = with(&server, "work", &["sh", "-c", shell]);
    let args = [
        "watch",
        "--json",
        "--until",
        "command_finished",
        "--timeout",
        "20s",
    ];
    let heard = hears(&server, &args, |_| {
        phux(&server, &["send-keys", &at, "3", "Enter"]);
    });
    let ended = json!({ "event": "command_finished", "terminal": at, "exit_code": 3 });
    assert_eq!(heard, ended);
}

/// Each command is told, also those that end at once.
#[test]
fn no_command_goes_untold() {
    let server = Server::new();
    let shell = "read go; for code in 1 2 3 4 5; do printf '\\033]133;D;%s\\007' $code; done";
    let at = with(&server, "work", &["sh", "-c", shell]);
    let mut watch = Watch::begins(&server, &["watch", "--json", &at], &at);
    phux(&server, &["send-keys", &at, "Enter"]);
    let ended = watch.all(&["command_finished"], usize::MAX).into_iter();
    assert!(watch.child.wait().unwrap().success());
    let codes: Vec<_> = ended.map(|line| line["exit_code"].clone()).collect();
    assert_eq!(codes, [1, 2, 3, 4, 5]);
}

/// The watch sleeps meanwhile, so all of it happens while nobody listens.
#[test]
fn what_ends_during_an_upgrade_is_told_once() {
    let server = Server::new();
    let shell = "while read code; do printf '\\033]133;D;%s\\007' $code; echo over-$code; done";
    let shell = with(&server, "work", &["sh", "-c", shell]);
    let ends = with(&server, "ends", &["sh", "-c", "read go; exit 4"]);
    let code = |code: &str| {
        phux(&server, &["send-keys", &shell, code, "Enter"]).ok();
        let over = format!("over-{code}");
        until("it is over", || {
            let screen = phux(&server, &["snapshot", &shell]).out;
            screen.contains(&over).then_some(())
        });
    };
    let watch = Watch::begins(&server, &["watch", "--json", "--all"], &shell);
    code("1");
    watch.all(&["command_finished"], 1);
    tell(&watch.child, libc::SIGSTOP);
    phux(&server, &["upgrade"]).ok();
    code("2");
    phux(&server, &["ask", "--id", "new", &shell, "Still there?"]).ok();
    until("it has ended", || {
        let typed = phux(&server, &["send-keys", &ends, "Enter"]).code;
        (typed != Some(0)).then_some(())
    });
    tell(&watch.child, libc::SIGCONT);
    // Each session is told of by itself, in no order.
    let events = ["asked", "command_finished", "exited"];
    let mut told = watch.all(&events, events.len());
    told.sort_by_key(|line| line["event"].to_string());
    let [asked, finished, exited] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!(asked["question"], "Still there?", "{told:?}");
    assert_eq!(finished["exit_code"], 2, "{told:?}");
    assert_eq!(exited["terminal"], ends, "{told:?}");
    assert_eq!(exited["exit_code"], 4, "{told:?}");
    code("3");
    let next = &watch.all(&events, 1)[0];
    assert_eq!(next["exit_code"], 3, "{next}");
}

/// Nobody has it any more, and that is no error.
#[test]
fn a_block_that_closes_during_an_upgrade_ends_its_watch() {
    let server = Server::new();
    let at = with(&server, "work", &["sh", "-c", "read go; exit 4"]);
    let mut watch = Watch::begins(&server, &["watch", "--json", &at], &at);
    tell(&watch.child, libc::SIGSTOP);
    phux(&server, &["upgrade"]).ok();
    until("it has closed", || {
        let typed = phux(&server, &["send-keys", &at, "Enter"]).code;
        (typed != Some(0)).then_some(())
    });
    tell(&watch.child, libc::SIGCONT);
    let told = watch.all(&["exited", "pane_closed"], usize::MAX);
    assert_eq!(count(&told, "exited"), 1, "{told:?}");
    assert_eq!(count(&told, "pane_closed"), 1, "{told:?}");
    assert!(watch.child.wait().unwrap().success());
}

/// The next server does not know that it moved, only where it is.
#[test]
fn a_move_during_an_upgrade_is_no_end() {
    let server = Server::new();
    let here = with(&server, "other", &["cat"]);
    let stays = with(&server, "stays", &["cat"]);
    phux(&server, &["spawn", "--session", "stays", "--", "cat"]).ok();
    let last = with(&server, "last", &["cat"]);
    let of_all = Watch::begins(&server, &["watch", "--json", "--all"], &last);
    let of = |at: &str| Watch::begins(&server, &["watch", "--json", at], at);
    let watches = [
        (of_all, &last),
        (of(&stays), &stays),
        (of(&last), &last),
        (of(&here), &here),
    ];
    for (watch, _) in &watches {
        tell(&watch.child, libc::SIGSTOP);
    }
    for at in [&stays, &last] {
        phux(&server, &["mv", at, "other"]).ok();
    }
    phux(&server, &["upgrade"]).ok();
    for (watch, at) in &watches {
        tell(&watch.child, libc::SIGCONT);
        let told = watch.rest(&server, at);
        assert_eq!(count(&told, "pane_closed"), 0, "{told:?}");
        assert_eq!(count(&told, "pane_spawned"), 0, "{told:?}");
    }
}

/// Each run counts its questions and its commands from the start.
#[test]
fn what_another_run_says_first_is_told() {
    let home = tempfile::tempdir().unwrap();
    let shell = home.path().join("asks");
    let says = r"printf '\033]133;D;7\007\033]2;phux-ask[go]:Deploy?\007'; read go";
    std::fs::write(&shell, format!("#!/bin/sh\n{says}\n")).unwrap();
    std::fs::set_permissions(&shell, Permissions::from_mode(0o755)).unwrap();
    let config = format!("[defaults]\nshell = {:?}\n", shell.to_str().unwrap());
    configure(home.path(), &config).unwrap();
    let mut server = Server::at(home);
    let [ear, at] = ["ear", "work"].map(|session| {
        let made = phux(&server, &["new", "--json", "-s", session]).json();
        format!("@{}", made["terminal_id"])
    });
    let asks = |server: &Server| {
        for at in [&ear, &at] {
            until("it asks", || {
                let listed = phux(server, &["agent", "questions", at]).json();
                (listed["questions"][0]["id"].is_string()).then_some(())
            });
        }
    };
    asks(&server);
    let watch = Watch::begins(&server, &["watch", "--json", "--all"], &ear);
    tell(&watch.child, libc::SIGSTOP);
    server.restart();
    // Only a shell starts again without a person.
    phux(&server, &["restore"]).ok();
    asks(&server);
    tell(&watch.child, libc::SIGCONT);
    // While it catches up it may hear the last question first.
    let mut told = watch.up_to("the question at work", |line| {
        line["event"] == "asked" && line["terminal"] == at
    });
    told.extend(watch.rest(&server, &ear));
    let of_it: Vec<_> = told
        .into_iter()
        .filter(|line| line["terminal"] == at)
        .collect();
    assert_eq!(count(&of_it, "asked"), 1, "{of_it:?}");
    assert_eq!(count(&of_it, "command_finished"), 1, "{of_it:?}");
}

#[test]
fn watch_goes_on_with_a_server_that_is_started_again() {
    let mut server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let watch = Watch::begins(&server, &["watch", "--json", "--all"], &at);
    server.restart();
    with(&server, "more", &["cat"]);
    let made = &watch.all(&["session_created"], 1)[0];
    assert_eq!(made["name"], "more");
}

/// What it waits for can't come any more.
#[test]
fn a_watch_ends_with_its_block() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let args = ["watch", "--json", "--until", "bell", &at];
    let mut watch = Watch::begins(&server, &args, &at);
    phux(&server, &["kill", "--yes", &at]).ok();
    assert_eq!(watch.all(&["pane_closed"], 1).len(), 1);
    assert_eq!(watch.child.wait().unwrap().code(), Some(1));
}

#[test]
fn watch_hears_of_every_session() {
    let server = Server::new();
    let args = [
        "watch",
        "--json",
        "--all",
        "--until",
        "session_created",
        "--timeout",
        "20s",
    ];
    let heard = hears(&server, &args, |n| {
        with(&server, &format!("work-{n}"), &["cat"]);
    });
    assert!(
        heard["name"].as_str().unwrap().starts_with("work-"),
        "{heard}"
    );

    let at = with(&server, "ends", &["sh", "-c", "read go; exit 4"]);
    let args = [
        "watch",
        "--json",
        "--all",
        "--until",
        "exited",
        "--timeout",
        "20s",
    ];
    let heard = hears(&server, &args, |n| {
        let is_begun = phux(&server, &["send-keys", &at, "Enter"]).code;
        // One that ended before it listened is no news.
        if is_begun != Some(0) {
            // It may be gone before `new` has read of it.
            let name = format!("more-{n}");
            let args = ["new", "--json", "-s", &name, "--", "sh", "-c", "exit 4"];
            phux(&server, &args);
        }
    });
    assert_eq!(heard["exit_code"], 4, "{heard}");
}

#[test]
fn on_runs_the_command_when_asked() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let mark = server.home.path().join("heard");
    let mark_path = mark.to_str().unwrap();
    let args = ["on", "asked", "--target", &at, "--", "touch", mark_path];
    let mut child = starts(&server, &args);
    let mut n = 0;
    until("the handler ran", || {
        n += 1;
        phux(&server, &["ask", "--id", "on", &at, &format!("On {n}?")]);
        mark.exists().then_some(())
    });
    child.kill().unwrap();
    child.wait().unwrap();
}

/// It ends with its block, and goes on with one that moved or stayed.
#[test]
fn on_goes_on_after_an_upgrade() {
    let server = Server::new();
    let ends = with(&server, "ends", &["sh", "-c", "read go; exit 4"]);
    let moves = with(&server, "moves", &["cat"]);
    let stays = with(&server, "stays", &["cat"]);
    let mut all = [&ends, &moves, &stays].map(|at| {
        let heard = server.home.path().join(at);
        let write = format!("cat >> '{}'", heard.display());
        let args = ["on", "asked", "--target", at, "--", "sh", "-c", &write];
        let child = starts(&server, &args);
        let mut asked = 0;
        until("the handler ran", || {
            // What was asked before it listened is no news to it.
            asked += 1;
            let question = format!("Are you there? {asked}");
            phux(&server, &["ask", "--id", "on", at, &question]).ok();
            heard.exists().then_some(())
        });
        (child, heard)
    });
    for (child, _) in &all {
        tell(child, libc::SIGSTOP);
    }
    phux(&server, &["mv", &moves, "stays"]).ok();
    phux(&server, &["upgrade"]).ok();
    until("it has closed", || {
        let typed = phux(&server, &["send-keys", &ends, "Enter"]).code;
        (typed != Some(0)).then_some(())
    });
    for (child, _) in &all {
        tell(child, libc::SIGCONT);
    }
    let [(ends, _), others @ ..] = &mut all;
    assert!(ends.wait().unwrap().success());
    for ((child, heard), at) in others.iter_mut().zip([&moves, &stays]) {
        phux(&server, &["ask", "--id", "last", at, "Is that all?"]).ok();
        until("the handler ran again", || {
            let heard = std::fs::read_to_string(&*heard).unwrap();
            heard.contains("Is that all?").then_some(())
        });
        assert_eq!(child.try_wait().unwrap(), None);
        child.kill().unwrap();
        child.wait().unwrap();
    }
}

/// Once for each time, and not once more because it was unseen.
#[test]
fn done_is_told_once() {
    let server = Server::new();
    let says = |state: &str| format!("printf '\\033]7501;state={state}\\007'");
    let shell = format!(
        "read go; {}; sleep 0.1; {}; sleep 0.1",
        says("working"),
        says("done")
    );
    let at = with(&server, "work", &["sh", "-c", &shell]);
    let mut watch = Watch::begins(&server, &["watch", "--json", &at], &at);
    phux(&server, &["send-keys", &at, "Enter"]).ok();
    assert_eq!(watch.all(&["done"], usize::MAX).len(), 1);
    assert!(watch.child.wait().unwrap().success());
}

/// It is the same block, wherever it is put.
#[test]
fn a_watch_goes_where_its_block_goes() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    with(&server, "other", &["cat"]);
    // Its session is still there when it has left.
    phux(&server, &["spawn", "--session", "work", "--", "cat"]).ok();
    let args = [
        "watch",
        "--json",
        "--until",
        "asked",
        "--timeout",
        "20s",
        &at,
    ];
    let heard = hears(&server, &args, |n| {
        if n == 1 {
            phux(&server, &["mv", &at, "other"]).ok();
        }
        phux(&server, &["ask", "--id", "q", &at, &format!("Go {n}?")]);
    });
    assert_eq!(heard["terminal"], at);
}

/// No word is known only for terminals: here a log of an agent has one.
#[test]
fn an_event_that_another_creator_declares_can_be_waited_for() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let open = [
        "agent",
        "session",
        "open",
        "--json",
        &at,
        "--provider",
        "claude",
        "--native-id=a",
    ];
    let log = phux(&server, &open).json()["resource"]
        .as_str()
        .unwrap()
        .to_owned();
    let args = [
        "watch",
        "--json",
        "--until",
        "recorded",
        "--timeout",
        "20s",
        &log,
    ];
    let heard = hears(&server, &args, |_| {
        phux(&server, &["agent", "emit", &log, "--type", "stop"]).ok();
    });
    assert_eq!(heard["terminal"], log);
    let of_a_terminal = ["watch", "--json", "--until", "recorded", &at];
    assert_eq!(
        phux(&server, &of_a_terminal).refusal().0,
        "unknown_event_name"
    );
}
