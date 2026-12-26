//! `ask`, `notify`, `seen`, `watch` and answering, on a real 2.0 server.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::cli::{Said, claude, phux, shows, with};
use crate::server::{Server, built, until};

fn refusal(server: &Server, args: &[&str]) -> String {
    phux(server, args).refusal().0
}

#[test]
fn a_question_is_asked_and_stays_open() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let empty = phux(&server, &["ask", "--json", &at, ""]).refusal();
    assert_eq!(empty.0, "cli_error");
    let surface = refusal(&server, &["ask", "--json", &at, "--surface", "@9", "Go?"]);
    assert_eq!(surface, "unsupported_server");

    let ask = ["ask", "--json", "--id", "deploy", "--suggest", "yes"];
    let asked = phux(&server, &[&ask[..], &[&at, "Go?"]].concat()).json();
    assert_eq!(asked["event"], "asked");
    assert_eq!(asked["id"], "deploy");
    assert_eq!(asked["terminal"], at);
    let listed = open_in(&server, &at);
    assert_eq!(listed["id"], "deploy");
    assert_eq!(listed["question"], "Go?");
    assert_eq!(listed["suggestions"][0], "yes");

    let other = answer(&server, &at, "other", "yes");
    assert_ne!(other.code, Some(0), "{other:?}");
    assert_eq!(open_in(&server, &at)["id"], "deploy");
}

#[test]
fn an_agent_that_asks_gets_one_answer() {
    let server = Server::new();
    let script = format!("stty -icanon; {MARK}; cat");
    let at = with(&server, "work", &[&claude(&server), "-c", &script]);
    let id = asks_in(&server, &at);
    answer(&server, &at, &id, "certainly").ok();
    shows(&server, &at, "certainly");
    let count = || {
        let shown = phux(&server, &["snapshot", &at]).out;
        shown.matches("certainly").count()
    };
    let once = count();
    let again = answer(&server, &at, &id, "certainly");
    assert_ne!(again.code, Some(0), "{again:?}");
    assert!(
        again.err.contains("somebody else was first") || again.err.contains("not asking"),
        "{again:?}"
    );
    assert_eq!(once, count(), "a second answer was typed");
}

/// Asks with a title, as a program does.
const MARK: &str = r"printf '\033]2;phux-ask[go]:Deploy?\007'";

/// What is asked there now.
pub fn open_in(server: &Server, at: &str) -> Value {
    let listed = phux(server, &["agent", "questions", at]).json();
    listed["questions"][0].clone()
}

pub fn asks_in(server: &Server, at: &str) -> String {
    until("a question", || {
        open_in(server, at)["id"].as_str().map(str::to_owned)
    })
}

pub fn answer(server: &Server, at: &str, id: &str, text: &str) -> Said {
    let args = ["agent", "answer", "--allow-unlisted", "--id", id];
    phux(server, &[&args[..], &["--text", text, at]].concat())
}

/// The shells people use, as far as they are here, without what is set up for
/// them, and bash with prompts that take their time.
fn shells() -> Vec<Vec<String>> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = |name: &str| {
        let mut dirs = std::env::split_paths(&path);
        dirs.find_map(|dir| Some(dir.join(name)).filter(|at| at.is_file()))
    };
    let slow = |prompt| ["env", prompt, "bash", "--norc", "-i"];
    let all: [&[&str]; 9] = [
        &["sh", "-i"],
        &["dash", "-i"],
        &["busybox", "sh", "-i"],
        &["bash", "--norc", "-i"],
        &["zsh", "-f", "-i"],
        &["fish", "--no-config", "-i"],
        &slow("PS1=$(sleep 1)$ "),
        &slow("PROMPT_COMMAND=sleep 1"),
        &slow("PROMPT_COMMAND=for ((i=0;i<300000;i++)); do :; done"),
    ];
    let here = all.iter().filter_map(|shell| {
        let program = found(shell[0])?.display().to_string();
        let args = shell[1..].iter().map(|arg| (*arg).to_owned());
        Some(std::iter::once(program).chain(args).collect())
    });
    here.collect()
}

/// Whatever has the terminal when the answer comes, the shell there gets
/// nothing to run.
#[test]
fn an_answer_is_no_command_for_a_shell() {
    let server = Server::new();
    let claude = claude(&server);
    let ways = [
        format!("'{}' ask --id go . 'Deploy?'", built("phux").display()),
        format!("{MARK}; sleep 1"),
        // An agent that asks and does not wait.
        format!("'{claude}' -c \"$ASKS\"; echo en''ded"),
    ];
    let asks = format!("ASKS=stty -icanon; {MARK}; sleep 1; stty icanon");
    let (server, ways, asks) = (&server, &ways, &asks);
    std::thread::scope(|scope| {
        for (n, shell) in shells().into_iter().enumerate() {
            scope.spawn(move || {
                let mut program = vec!["/usr/bin/env", asks];
                program.extend(shell.iter().map(String::as_str));
                for (way, asks) in ways.iter().enumerate() {
                    let at = with(server, &format!("work-{n}-{way}"), &program);
                    let ran = server.home.path().join(format!("ran-{n}-{way}"));
                    phux(server, &["send-keys", &at, asks, "Enter"]).ok();
                    let id = asks_in(server, &at);
                    if way == 2 {
                        shows(server, &at, "ended");
                    }
                    let text = format!("touch {}", ran.display());
                    if way == 0 {
                        answer(server, &at, &id, &text).ok();
                        let read = phux(server, &["ask", "--result", &id, &at]);
                        assert_eq!(read.out.trim_end(), text);
                    }
                    let end = Instant::now() + Duration::from_secs(3);
                    while Instant::now() < end {
                        let said = answer(server, &at, &id, &text);
                        assert_ne!(said.code, Some(0), "{shell:?} {asks}: {said:?}");
                    }
                    phux(server, &["send-keys", &at, "echo aft''er", "Enter"]).ok();
                    shows(server, &at, "after");
                    assert!(!ran.exists(), "{shell:?} ran the answer to {asks}");
                }
            });
        }
    });
}

#[test]
fn a_note_is_posted_and_an_empty_one_is_refused() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let empty = phux(&server, &["notify", "--json", "--pane", &at, ""]).refusal();
    assert_eq!(empty.0, "cli_error");
    let level = refusal(
        &server,
        &[
            "notify", "--json", "--level", "error", "--pane", &at, "built",
        ],
    );
    assert_eq!(level, "unsupported_server");
    let shared = refusal(&server, &["share", "--json", "ls", "notes"]);
    assert_eq!(shared, "unsupported_server");
    let noted = phux(
        &server,
        &["notify", "--json", "--pane", &at, "built", "done"],
    );
    let noted = noted.json();
    assert_eq!(noted["terminal"], at);
    assert_eq!(noted["note"]["title"], "built");
    assert_eq!(noted["note"]["body"], "done");
}

#[test]
fn approvals_are_listed_and_an_unknown_id_is_refused() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let listed = phux(&server, &["approvals"]);
    assert_eq!(listed.code, Some(0), "{listed:?}");
    assert!(
        listed.out.contains("no actions await approval"),
        "{listed:?}"
    );
    let bad = refusal(&server, &["approve", "--json", "nope"]);
    assert_eq!(bad, "usage_error");
    let missing = "0123456789abcdef0123456789abcdef";
    let gone = phux(&server, &["deny", "--json", missing]);
    assert!(gone.err.contains("no longer pending"), "{gone:?}");
}

#[test]
fn a_pane_is_marked_seen_and_a_missing_one_is_not() {
    let server = Server::new();
    let script = "printf '\\007'; exec cat";
    let at = with(&server, "work", &["/bin/sh", "-c", script]);
    until("a bell", || {
        let listed = phux(&server, &["ls", "--json", "work"]).json();
        (listed["sessions"][0]["unseen"].as_u64().unwrap_or(0) > 0).then_some(())
    });
    let seen = phux(&server, &["seen", "--json", &at]).json();
    assert_eq!(seen["terminals"][0], at);
    until("looked", || {
        let listed = phux(&server, &["ls", "--json", "work"]).json();
        (listed["sessions"][0]["unseen"] == 0).then_some(())
    });
    assert_eq!(
        refusal(&server, &["seen", "--json", "@99"]),
        "no_such_target"
    );
}

#[test]
fn watch_prints_asked_and_refuses_an_unknown_word() {
    let server = Server::new();
    let unknown = phux(&server, &["watch", "--until", "nosuch", "@1"]);
    assert_ne!(unknown.code, Some(0), "{unknown:?}");
    assert!(unknown.err.contains("asked"), "{unknown:?}");
    assert!(unknown.err.contains("pane_closed"), "{unknown:?}");
    let all = refusal(&server, &["watch", "--json", "--all"]);
    assert_eq!(all, "unsupported_server");

    let at = with(&server, "work", &["cat"]);
    let home = server.home.path();
    let mut child = Command::new(built("phux"))
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .env("SHELL", "/bin/sh")
        .env("PHUX_SOCKET", server.socket())
        .current_dir(home)
        .args(["watch", "--until", "asked", "--timeout", "20s", &at])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A question asked before the watch subscribes does not count. Ask again,
    // with new words, until the watch has seen one.
    let mut n = 0u32;
    until("the watch sees the question", || {
        n += 1;
        let question = format!("Go {n}?");
        let _ = phux(&server, &["ask", "--id", "q", &at, &question]);
        child.try_wait().ok().flatten()
    });
    let finished = child.wait_with_output().unwrap();
    let out = String::from_utf8(finished.stdout).unwrap();
    assert!(
        finished.status.success(),
        "{out} {}",
        String::from_utf8_lossy(&finished.stderr)
    );
    assert!(out.contains("asked"), "{out}");
    assert!(out.contains("Go "), "{out}");
}

#[test]
fn on_refuses_an_unknown_event() {
    let server = Server::new();
    let said = phux(&server, &["on", "nosuch", "--target", "@1", "--", "true"]);
    assert_ne!(said.code, Some(0), "{said:?}");
    assert!(said.err.contains("asked"), "{said:?}");
}

#[test]
fn on_runs_the_command_when_asked() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let home = server.home.path();
    let mark = home.join("heard");
    let mut child = Command::new(built("phux"))
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .env("SHELL", "/bin/sh")
        .env("PHUX_SOCKET", server.socket())
        .current_dir(home)
        .args([
            "on",
            "asked",
            "--target",
            &at,
            "--",
            "touch",
            mark.to_str().unwrap(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut n = 0u32;
    until("the handler ran", || {
        n += 1;
        let question = format!("On {n}?");
        let _ = phux(&server, &["ask", "--id", "on", &at, &question]);
        mark.exists().then_some(())
    });
    let pid = i32::try_from(child.id()).unwrap();
    let _ = nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(pid),
        nix::sys::signal::Signal::SIGTERM,
    );
    let _ = child.wait();
}

/// An agent is a block whose creator says so, found by the block's own name.
#[test]
fn agents_are_listed_and_named() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let other = with(&server, "play", &["cat"]);
    let none = phux(&server, &["agent", "list", "--json"]).json();
    assert_eq!(none["agents"], serde_json::json!([]), "no shell is one");

    let named = phux(&server, &["agent", "set", &at, "--name", "critic"]);
    assert_eq!(named.code, Some(0), "{named:?}");
    let shown = phux(&server, &["agent", "show", "--json", "%critic"]).json();
    assert_eq!(shown["agents"][0]["terminal"], at);
    assert_eq!(shown["agents"][0]["address"], "%critic");

    // Two of one name are no address, whichever session they are in.
    let twice = phux(&server, &["agent", "set", &other, "--name", "critic"]);
    assert_eq!(twice.code, Some(0), "{twice:?}");
    let shown = phux(&server, &["agent", "show", "--json", &at]).json();
    assert_eq!(shown["agents"][0]["address"], serde_json::Value::Null);

    let state = refusal(
        &server,
        &[
            "agent", "set", &at, "--name", "x", "--state", "idle", "--json",
        ],
    );
    assert_eq!(state, "unsupported_server");
    let cleared = phux(&server, &["agent", "clear", &other]);
    assert_eq!(cleared.code, Some(0), "{cleared:?}");
    let shown = phux(&server, &["agent", "show", "--json", &at]).json();
    assert_eq!(shown["agents"][0]["address"], "%critic");
}
