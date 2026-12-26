//! `phux watch` and `phux on`: what a script hears of a 2.0 server.

use std::process::{Child, Stdio};

use serde_json::{Value, json};

use crate::cli::{phux, phux_command, with};
use crate::server::{Server, until};

fn starts(server: &Server, args: &[&str]) -> Child {
    phux_command(server.home.path(), &server.socket())
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// What it printed last. What happened before it listens does not count, so
/// `again` happens until it has heard one.
fn hears(server: &Server, args: &[&str], mut again: impl FnMut(u32)) -> Value {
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
    let mut child = starts(&server, &["watch", "--json", &at]);
    // It has begun once it has told of a name.
    let mut n = 0;
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let (told, first) = std::sync::mpsc::channel();
    let reads = std::thread::spawn(move || {
        use std::io::BufRead as _;
        let mut lines = Vec::new();
        let mut line = String::new();
        while out.read_line(&mut line).unwrap() > 0 {
            _ = told.send(());
            lines.push(serde_json::from_str::<Value>(&line).unwrap());
            line.clear();
        }
        lines
    });
    until("it has begun", || {
        n += 1;
        phux(&server, &["ask", "--id", "q", &at, &format!("Go {n}?")]);
        first.try_recv().ok()
    });
    phux(&server, &["send-keys", &at, "Enter"]);
    assert!(child.wait().unwrap().success());
    let lines = reads.join().unwrap();
    let ended = lines
        .iter()
        .filter(|line| line["event"] == "command_finished");
    let codes: Vec<_> = ended.map(|line| line["exit_code"].clone()).collect();
    assert_eq!(codes, [1, 2, 3, 4, 5]);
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
            phux(&server, &["new", "-s", &name, "--", "sh", "-c", "exit 4"]);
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
    let mut child = starts(&server, &["watch", "--json", &at]);
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    std::thread::scope(|scope| {
        use std::io::BufRead as _;
        let reads = scope.spawn(|| out.read_line(&mut first).unwrap());
        let mut n = 0;
        until("it has begun", || {
            n += 1;
            phux(&server, &["ask", "--id", "q", &at, &format!("Go {n}?")]);
            reads.is_finished().then_some(())
        });
    });
    phux(&server, &["send-keys", &at, "Enter"]).ok();
    let rest = std::io::read_to_string(out).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(rest.matches(r#""event":"done""#).count(), 1, "{rest}");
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
