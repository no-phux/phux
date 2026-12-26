//! `phux agent session`, `emit`, `log` and `set`, on a real 2.0 server.

use std::error::Error;
use std::io::{BufRead as _, BufReader};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{FlavorRef, Opaque, PlaceAt, Why};
use phux_protocol::v2::agent::{CREATOR, OPTIONS, SESSION};
use serde_json::{Value, json};

use crate::cli::{claude, phux, with};
use crate::client::Client;
use crate::life::{made, session, sh};
use crate::person::configure;
use crate::server::{Server, built, until};

type Tested = Result<(), Box<dyn Error>>;

/// An agent's session in a block.
fn open(server: &Server, at: &str) -> String {
    let args = ["agent", "session", "open", "--provider", "claude", at];
    let opened = phux(server, &args);
    assert_eq!(opened.code, Some(0), "{opened:?}");
    opened.out.trim().to_owned()
}

fn emit(server: &Server, at: &str, kind: &str, data: &Value) -> Value {
    let data = data.to_string();
    let args = [
        "agent", "emit", "--json", at, "--type", kind, "--data", &data,
    ];
    phux(server, &args).json()
}

/// The numbers of the records in a log.
fn numbers(log: &Value) -> Vec<u64> {
    let records = log["records"].as_array().unwrap().iter();
    records.map(|one| one["seq"].as_u64().unwrap()).collect()
}

fn log(server: &Server, args: &[&str]) -> Value {
    phux(server, &[&["agent", "log", "--json"], args].concat()).json()
}

/// What it refuses, and its exit code.
fn refused(server: &Server, args: &[&str]) -> (String, Option<i32>) {
    let said = phux(server, args);
    (said.refusal().0, said.code)
}

#[test]
fn a_session_is_opened_told_read_and_closed() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let args = ["--provider", "claude", "--native-id", "abc", "--json", &at];
    let opened = phux(
        &server,
        &[&["agent", "session", "open"][..], &args].concat(),
    )
    .json();
    let session = opened["resource"].as_str().unwrap().to_owned();
    assert_eq!(
        opened,
        json!({
            "schema_version": 1, "resource": session, "parent": at,
            "provider": "claude", "native_id": "abc",
        })
    );

    let first = emit(&server, &at, "prompt", &json!({"text": "go"}));
    assert_eq!(first["resource"], session.as_str());
    assert_eq!(
        (&first["seq"], &first["type"]),
        (&json!(1), &json!("prompt"))
    );
    let quiet = phux(&server, &["agent", "emit", &session, "--type", "stop"]);
    assert_eq!((quiet.code, quiet.out.as_str()), (Some(0), ""), "{quiet:?}");

    // The block it runs in and the session itself mean the same.
    let read = log(&server, &[&at]);
    assert_eq!(read, log(&server, &[&session]));
    assert_eq!(read["parent"], at);
    assert_eq!(
        (&read["provider"], &read["native_id"]),
        (&json!("claude"), &json!("abc"))
    );
    assert_eq!(numbers(&read), [1, 2]);
    assert_eq!(read["records"][0]["data"], json!({"text": "go"}));
    assert_eq!(read["records"][0]["ts_ms"], first["ts_ms"]);
    assert_eq!(numbers(&log(&server, &["--tail", "1", &at])), [2]);
    assert_eq!(numbers(&log(&server, &["--tail", "0", &at])), [0; 0]);
    let text = phux(&server, &["agent", "log", &at]);
    let line = text.out.lines().next().unwrap();
    assert!(line.starts_with("1\t"), "{line}");
    assert!(line.ends_with("\tprompt\t{\"text\":\"go\"}"), "{line}");

    // It is told with the block that it is in, and is no agent of its own.
    let shown = phux(&server, &["agent", "show", "--json", &at]).json();
    let its = json!({"resource": session, "provider": "claude", "native_id": "abc"});
    assert_eq!(shown["agents"][0]["agent_session"], its);
    let listed = phux(&server, &["agent", "list", "--json"]).json();
    for one in listed["agents"].as_array().unwrap() {
        assert_eq!(one["terminal"], at, "{listed}");
    }

    let closed = phux(&server, &["agent", "session", "close", &at]);
    assert_eq!(closed.out, format!("{session}\tclosed\n"), "{closed:?}");
    let none = refused(&server, &["agent", "log", "--json", &at]);
    assert_eq!(none, ("no_agent_session".to_owned(), Some(2)));
}

fn state(server: &Server, at: &str) -> Value {
    phux(server, &["agent", "show", "--json", at]).json()["agents"][0]["state"].clone()
}

/// What a record says is seen on the block that the agent runs in.
#[test]
fn a_record_says_what_the_agent_does() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    open(&server, &at);
    let does = |wanted: &str| until(wanted, || (state(&server, &at) == wanted).then_some(()));
    emit(&server, &at, "tool_start", &json!({}));
    does("working");
    let asked = json!({"id": "q", "question": "Go?", "suggestions": ["yes"]});
    emit(&server, &at, "ask", &asked);
    does("blocked");
    let asks = || {
        let asks = phux(&server, &["agent", "questions", &at]).json();
        asks["questions"][0]["question"].as_str().map(str::to_owned)
    };
    assert_eq!(asks().as_deref(), Some("Go?"));
    // Its hook asks as well, with words that say nothing, and takes neither
    // back.
    for goes_on in ["tool_start", "stop"] {
        emit(&server, &at, "ask", &json!({}));
        does("blocked");
        let asked = ["ask", "--for-program", &at, "Claude needs attention"];
        let asked = phux(&server, &asked);
        assert_eq!(asked.code, Some(0), "{asked:?}");
        assert_eq!(asks().as_deref(), Some("Claude needs attention"));
        emit(&server, &at, goes_on, &json!({}));
        until("nothing is asked", || asks().is_none().then_some(()));
    }
}

/// Until its session is closed, and over an upgrade: a dialog may stand on the
/// screen for long after somebody answered it.
#[test]
fn what_an_agent_says_goes_over_what_its_screen_shows() {
    const ASKS: &str = r"
printf '────────\nDo you want to proceed?\n❯ 1. Yes\n  2. No\n'
while read -r line; do :; done
";
    let server = Server::new();
    let at = with(&server, "work", &[&claude(&server), "-c", ASKS]);
    let does = |wanted: &str| until(wanted, || (state(&server, &at) == wanted).then_some(()));
    // It is looked at again whenever it changes.
    let stays = |wanted: &str| {
        for _ in 0..4 {
            let typed = phux(&server, &["send-keys", &at, "x"]);
            assert_eq!(typed.code, Some(0), "{typed:?}");
            let end = Instant::now() + Duration::from_millis(400);
            until("a while", || {
                assert_eq!(state(&server, &at), wanted);
                (Instant::now() > end).then_some(())
            });
        }
    };
    does("blocked");
    let session = open(&server, &at);
    emit(&server, &at, "prompt", &json!({}));
    does("working");
    stays("working");
    let upgraded = phux(&server, &["upgrade", "--json"]);
    assert_eq!(upgraded.code, Some(0), "{upgraded:?}");
    does("working");
    stays("working");
    let closed = phux(&server, &["agent", "session", "close", &session]);
    assert_eq!(closed.code, Some(0), "{closed:?}");
    does("blocked");
}

/// A person says yes in the dialog itself, and no hook tells of that: the
/// question is over at once and not when the tool is.
#[test]
fn a_question_is_over_when_its_dialog_is_gone() {
    const ASKS: &str = r"
printf '────────\nDo you want to proceed?\n❯ 1. Yes\n  2. No\n'
read -r line
printf '\033[2J\033[Hbuilding\n'
while read -r line; do :; done
";
    let server = Server::new();
    let at = with(&server, "work", &[&claude(&server), "-c", ASKS]);
    let does = |wanted: &str| until(wanted, || (state(&server, &at) == wanted).then_some(()));
    let asks = || phux(&server, &["agent", "questions", &at]).json()["questions"][0].is_object();
    does("blocked");
    open(&server, &at);
    emit(&server, &at, "tool_start", &json!({}));
    does("working");
    emit(
        &server,
        &at,
        "ask",
        &json!({"id": "q", "question": "Build?"}),
    );
    does("blocked");
    until("it is asked", || asks().then_some(()));
    let typed = phux(&server, &["send-keys", &at, "Enter"]);
    assert_eq!(typed.code, Some(0), "{typed:?}");
    does("working");
    until("nothing is asked", || (!asks()).then_some(()));
}

/// With the codes and exits of a 1.x server.
#[test]
fn what_is_wrong_is_refused() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let open_ = ["agent", "session", "open", "--json", "--provider"];
    let invalid = ("record_invalid".to_owned(), Some(2));
    assert_eq!(
        refused(&server, &[&open_[..], &["", &at]].concat()),
        invalid
    );
    let emit_ = ["agent", "emit", "--json", "--type"];
    let none = refused(&server, &[&emit_[..], &["stop", &at]].concat());
    assert_eq!(none, ("no_agent_session".to_owned(), Some(2)));

    let session = open(&server, &at);
    let nested = refused(&server, &[&open_[..], &["codex", &session]].concat());
    assert_eq!(nested.1, Some(2), "{nested:?}");
    assert_eq!(
        refused(&server, &[&emit_[..], &["dance", &at]].concat()),
        invalid
    );
    let list = refused(
        &server,
        &[&emit_[..], &["stop", "--data", "[1]", &at]].concat(),
    );
    assert_eq!(list, invalid);
    emit(&server, &at, "session_end", &json!({}));
    assert_eq!(
        refused(&server, &[&emit_[..], &["stop", &at]].concat()),
        invalid
    );

    let other = open(&server, &at);
    let two = refused(&server, &["agent", "log", "--json", &at]);
    assert_eq!(two, ("agent_session_ambiguous".to_owned(), Some(2)));
    assert_eq!(numbers(&log(&server, &[&other])), [0; 0]);
}

/// Old records go, and no number is used twice.
#[test]
fn what_is_kept_has_a_bound() -> Tested {
    let home = tempfile::tempdir()?;
    configure(home.path(), "[defaults]\nagent-log-bytes = 4096\n")?;
    let server = Server::at(home);
    let at = with(&server, "work", &["cat"]);
    open(&server, &at);
    for _ in 0..8 {
        emit(&server, &at, "prompt", &json!({"text": "x".repeat(1000)}));
    }
    let kept = numbers(&log(&server, &[&at]));
    assert!((1..=4).contains(&kept.len()), "{kept:?}");
    assert_eq!(kept.last(), Some(&8));
    Ok(())
}

/// `phux agent log --follow`, which is ended when this goes.
struct Follower {
    child: Child,
    lines: BufReader<ChildStdout>,
}

impl Follower {
    fn new(server: &Server, at: &str) -> Self {
        let mut child = Command::new(built("phux"))
            .env_clear()
            .env("HOME", server.home.path())
            .env("PHUX_SOCKET", server.socket())
            .args(["agent", "log", "--follow", "--json", at])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap());
        Self { child, lines }
    }

    fn next(&mut self) -> Value {
        let mut line = String::new();
        self.lines.read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect(&line)
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

/// Over an upgrade it has every record, once and in order, and it ends well
/// when the block that the agent runs in is closed.
#[test]
fn a_log_is_followed_over_an_upgrade_to_its_end() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let session = open(&server, &at);
    emit(&server, &at, "prompt", &json!({}));
    let mut follower = Follower::new(&server, &at);
    assert_eq!(follower.next()["seq"], 1);
    for round in 0..2 {
        let said = phux(&server, &["upgrade", "--json"]);
        assert_eq!(said.code, Some(0), "{said:?}");
        for step in 2..4 {
            let seq = round * 2 + step;
            assert_eq!(emit(&server, &session, "stop", &json!({}))["seq"], seq);
            assert_eq!(follower.next()["seq"], seq);
        }
    }
    assert_eq!(numbers(&log(&server, &[&at])), [1, 2, 3, 4, 5]);
    let closed = phux(&server, &["kill", "--yes", &at]);
    assert_eq!(closed.code, Some(0), "{closed:?}");
    let status = until("it ends", || follower.child.try_wait().unwrap());
    assert!(status.success(), "{status}");
}

/// What kind of agent it is was said by somebody, so the server's end does
/// not change it.
#[test]
fn what_was_said_of_an_agent_stays() {
    let mut server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let set = |server: &Server, args: &[&str]| {
        let args = [&["agent", "set", &at, "--json", "--name"], args].concat();
        phux(server, &args).json()["record"].clone()
    };
    let all = [
        "critic",
        "--kind",
        "codex",
        "--attention",
        "high",
        "--session",
        "fleet",
    ];
    let record = set(&server, &all);
    assert_eq!(
        (&record["name"], &record["kind"]),
        (&json!("critic"), &json!("codex"))
    );
    assert_eq!(
        (&record["attention"], &record["session"]),
        (&json!("high"), &json!("fleet"))
    );
    // Only the kind is kept when it is left out.
    let record = set(&server, &["judge"]);
    assert_eq!(
        (&record["name"], &record["kind"]),
        (&json!("judge"), &json!("codex"))
    );
    assert_eq!(record["session"], Value::Null);

    server.restart();
    let listed = phux(&server, &["agent", "list", "--json", "--query", "codex"]).json();
    let agent = &listed["agents"][0];
    assert_eq!(
        (&agent["terminal"], &agent["address"]),
        (&json!(at), &json!("%judge"))
    );
    assert_eq!(
        (&agent["agent"]["id"], &agent["agent"]["label"]),
        (&json!("codex"), &json!("judge"))
    );
    assert_eq!(agent["agent"]["kind"], "codex");

    let cleared = phux(&server, &["agent", "clear", &at]);
    assert_eq!(cleared.code, Some(0), "{cleared:?}");
    let listed = phux(&server, &["agent", "list", "--json"]).json();
    // The pane is still there for whoever looks for one.
    assert_eq!(listed["agents"][0]["terminal"], at);
    assert_eq!(listed["agents"][0]["agent"]["kind"], "unknown");
}

/// Whoever never closes one does not take the place of the next, once its
/// agent has said that it is over.
#[test]
fn a_session_that_is_over_makes_room() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(sh()))));
    let mut opens = || {
        let made_by = FlavorRef {
            creator: CREATOR.parse().unwrap(),
            flavor: SESSION.parse().unwrap(),
            from: None,
            base: None,
        };
        let options = Opaque {
            format: OPTIONS.into(),
            bytes: br#"{"provider":"claude"}"#[..].into(),
        };
        let mut opening = Opening::new(made_by, options);
        opening.block.bound_to = Some(block);
        let at = PlaceAt::Detached {
            session: work,
            why: Why::NoView,
        };
        client.done(&Request::open(&opening, at, None)).blocks[0].alias
    };
    let first = format!("@{}", opens().0);
    emit(&server, &first, "session_end", &json!({}));
    for _ in 1..256 {
        opens();
    }
    let last = open(&server, "work");
    let gone = phux(&server, &["agent", "log", &first]);
    assert_ne!(gone.code, Some(0), "{gone:?}");
    assert_eq!(numbers(&log(&server, &[&last])), [0; 0]);
    let args = ["agent", "session", "open", "--provider", "claude", "work"];
    let full = phux(&server, &args);
    assert_ne!(full.code, Some(0), "{full:?}");
    assert!(full.err.contains("256 agents have a session"), "{full:?}");
    let all = phux(&server, &["ls", "--json"]).json();
    let failed = |block: &&Value| block["state"] == "failed";
    let left: Vec<_> = all["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(failed)
        .collect();
    assert_eq!(left, Vec::<&Value>::new());
}

/// An integration writes who it is, then looks whether that is still so before
/// it takes it away again.
#[test]
fn an_integration_finds_what_it_said() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let words = [
        "--name",
        "opencode",
        "--kind",
        "opencode",
        "--session",
        "opencode:s1",
    ];
    let set = phux(&server, &[&["agent", "set", &at], &words[..]].concat());
    let (terminal, said) = set.out.trim().split_once('\t').unwrap();
    assert_eq!(terminal, at);
    let shown = phux(&server, &["agent", "show", "--json", &at]).json();
    let source = &shown["agents"][0]["sources"][0];
    assert_eq!(source["kind"], "agent_record");
    for text in [said, source["observed"].as_str().unwrap()] {
        let record: Value = serde_json::from_str(text).unwrap();
        assert_eq!(record["name"], "opencode");
        assert_eq!(record["session"], "opencode:s1");
    }
    let cleared = phux(&server, &["agent", "clear", &at]);
    assert_eq!(cleared.out, format!("{at}\t-\n"));
    let shown = phux(&server, &["agent", "show", "--json", &at]).json();
    assert_eq!(shown["agents"][0]["sources"], json!([]));
}

/// `%claude` would reach neither of two. Many start at once when a fleet does.
#[test]
fn agents_of_one_kind_have_names_of_their_own() {
    let server = Server::new();
    let panes: Vec<_> = (0..4)
        .map(|n| with(&server, &format!("work-{n}"), &["cat"]))
        .collect();
    let names = || {
        std::thread::scope(|scope| {
            let set = |at| {
                let args = [
                    "agent", "set", at, "--name", "claude", "--kind", "claude", "--json",
                ];
                phux(&server, &args).json()["record"]["name"].clone()
            };
            let all: Vec<_> = panes
                .iter()
                .map(|at| scope.spawn(move || set(at)))
                .collect();
            all.into_iter()
                .map(|one| one.join().unwrap())
                .collect::<Vec<_>>()
        })
    };
    let first = names();
    let mut sorted: Vec<_> = first.iter().map(|name| name.as_str().unwrap()).collect();
    sorted.sort_unstable();
    assert_eq!(sorted, ["claude", "claude-2", "claude-3", "claude-4"]);
    assert_eq!(names(), first, "each keeps its own");
}

/// What a person called a pane is his. The agent in it is still told.
#[test]
fn a_name_that_a_person_gave_stays() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    phux(&server, &["rename", &at, "mine"]).ok();
    let set = [
        "agent", "set", &at, "--name", "claude", "--kind", "claude", "--json",
    ];
    assert_eq!(phux(&server, &set).json()["record"]["name"], "claude");
    let shown = || phux(&server, &["agent", "show", "--json", &at]).json()["agents"][0].clone();
    let agent = shown();
    assert_eq!(agent["address"], "%mine");
    assert_eq!(agent["agent"]["kind"], "claude");
    phux(&server, &["agent", "clear", &at]).ok();
    assert_eq!(shown()["address"], "%mine");
}

/// A hook asks this before it reports: a program that left its pane still has
/// the variable.
#[test]
fn a_program_outside_of_its_pane_is_told_so() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let status = crate::cli::phux_command(server.home.path(), &server.socket())
        .args(["status", "--json"])
        .env("PHUX_TERMINAL_ID", at.trim_start_matches('@'))
        .output()
        .unwrap();
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    let problem = status["pane_problem"].as_str().unwrap_or_default();
    assert!(problem.contains(&format!("names pane {at}")), "{status}");
    let own = phux(&server, &["status", "--json"]).json();
    assert_eq!(own["pane_problem"], Value::Null);
}
