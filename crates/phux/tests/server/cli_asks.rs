//! `ask`, `notify`, `seen` and answering.

use std::time::{Duration, Instant};

use phux_config::is_executable;
use serde_json::Value;

use crate::cli::{Said, claude, phux, shows, with};
use crate::server::{Server, built, until};
use crate::shown::{named, person};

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
    // Published integrations refuse an answer without it.
    assert!(
        asked
            .get("elapsed_seconds")
            .is_some_and(serde_json::Value::is_null)
    );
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
    let script = format!("stty -icanon; {MARK}; cat; :");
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

/// The first choice was "keep" when it was read, and is "delete" when it is
/// pressed.
#[test]
fn an_answer_is_for_the_question_that_was_read() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let asks = |question, first| {
        let ask = ["ask", "--id", "go", "--suggest", first, &at, question];
        phux(&server, &ask).ok();
        open_in(&server, &at)["revision"].to_string()
    };
    let press = |more: &[&str]| {
        let press = ["agent", "answer", "--id", "go", "--choice", "1", &at];
        phux(&server, &[&press[..], more].concat())
    };
    let read = asks("Keep it?", "keep");
    let now = asks("Delete it?", "delete");
    let late = press(&["--json", "--revision", &read]);
    assert_eq!(late.refusal().0, "no_active_ask");
    assert!(late.err.contains("it now asks 'Delete it?'"), "{late:?}");
    assert_eq!(open_in(&server, &at)["question"], "Delete it?");
    let said = press(&["--revision", &now]);
    assert!(said.out.contains("answered 'Delete it?'"), "{said:?}");

    // Whoever does not say what they read hears which one they answered.
    asks("Really?", "yes");
    let said = press(&[]);
    assert!(said.out.contains("answered 'Really?'"), "{said:?}");
}

/// Asks with a title, as a program does.
const MARK: &str = r"printf '\033]2;phux-ask[go]:Deploy?\007'";

/// What is asked there now.
pub fn open_in(server: &Server, at: &str) -> Value {
    let listed = phux(server, &["agent", "questions", at]).json();
    listed["questions"][0].clone()
}

/// It is silent for every client: `off` is not counted either. What the block
/// does is still said as it is, and a restart keeps it.
#[test]
fn a_block_that_is_muted_says_so_and_is_not_counted() {
    let mut server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let _ = phux(&server, &["ask", "--json", &at, "Go?"]).json();
    let said = |server: &Server| {
        let listed = phux(server, &["ls", "--json"]).json();
        let sessions = listed["sessions"].as_array().unwrap();
        let work = sessions.iter().find(|one| one["name"] == "work").unwrap();
        let block = phux(server, &["ls", "--json", "work"]).json()["blocks"][0].clone();
        (work["needs_you"].clone(), block)
    };
    assert_eq!(said(&server).1["notices"], "on");
    for (target, mode, counted, word) in [
        ("work", "on", 1, "needs you "),
        (&at, "unread-only", 1, "needs you, unread only"),
        ("work", "off", 0, "needs you, muted"),
    ] {
        let set = phux(&server, &["notify-mode", "--json", target, mode]).json();
        assert_eq!(set["terminals"][0], at);
        assert_eq!(set["mode"], mode);
        let (count, block) = said(&server);
        assert_eq!(count, counted, "{mode}");
        assert_eq!(block["notices"], mode.replace('-', "_"));
        assert_eq!(block["needs_you"], true, "{mode}");
        let listed = phux(&server, &["ls", "work"]);
        assert!(listed.out.contains(word), "{listed:?}");
    }
    server.restart();
    assert_eq!(said(&server).1["notices"], "off");
}

/// Nothing is heard of it before a second command could say so, and a session
/// keeps what it was set to for what is made in it later.
#[test]
fn a_block_is_muted_from_its_start() {
    let mut server = Server::new();
    let loud = with(&server, "work", &["cat"]);
    let spawn = |server: &Server, more: &[&str]| {
        let spawn = ["spawn", "--json", "--session", "work"];
        let made = phux(server, &[&spawn[..], more, &["--", "cat"]].concat()).json();
        let heard = made["block"]["notices"].as_str().unwrap().to_owned();
        (made["block"]["at"].as_str().unwrap().to_owned(), heard)
    };
    let (quiet, heard) = spawn(&server, &["--notify", "off"]);
    assert_eq!(heard, "off");
    let shown = phux(&server, &["resource", "show", &quiet]);
    assert!(shown.out.contains("notify: off\n"), "{shown:?}");
    let shown = phux(&server, &["resource", "show", &loud]);
    assert!(shown.out.contains("notify: on\n"), "{shown:?}");
    assert_eq!(spawn(&server, &[]).1, "on");

    phux(&server, &["notify-mode", "work", "unread-only"]).ok();
    server.restart();
    assert_eq!(spawn(&server, &[]).1, "unread_only");
    assert_eq!(spawn(&server, &["--notify", "on"]).1, "on");

    // Also a session with nothing in it yet.
    phux(&server, &["new", "--json", "-s", "later", "--empty"]).ok();
    phux(&server, &["notify-mode", "later", "off"]).ok();
    let made = phux(&server, &["spawn", "--json", "--session", "later"]).json();
    assert_eq!(made["block"]["notices"], "off");

    let new = [
        "new", "--json", "-s", "hush", "--notify", "off", "--", "cat",
    ];
    assert_eq!(phux(&server, &new).json()["block"]["notices"], "off");
    let made = phux(&server, &["spawn", "--json", "--session", "hush"]).json();
    assert_eq!(made["block"]["notices"], "off");
    let listed = phux(&server, &["ls", "--json", "hush"]).json();
    assert_eq!(listed["sessions"][0]["notices"], "off");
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
        dirs.find_map(|dir| Some(dir.join(name)).filter(|at| is_executable(at)))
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
    let gone = refusal(&server, &["api", "--json"]);
    assert_eq!(gone, "unsupported_server");
    let page = phux(&server, &["agent", "page", "mirror", "first"]);
    assert!(
        page.err.contains("`phux spawn --app chrome --browser URL`"),
        "{page:?}"
    );
    let noted = phux(
        &server,
        &[
            "notify", "--json", "--level", "error", "--pane", &at, "built", "done",
        ],
    );
    let noted = noted.json();
    assert_eq!(noted["terminal"], at);
    assert_eq!(noted["note"]["title"], "built");
    assert_eq!(noted["note"]["body"], "done");
    assert_eq!(noted["note"]["level"], "error");
    let nowhere = refusal(&server, &["notify", "--json", "built"]);
    assert_eq!(nowhere, "ambiguous_target");
    let _person = person(&server, named(&server, "work"));
    let from_outside = until("it is in front", || {
        let said = phux(&server, &["notify", "--json", "built"]);
        (said.code == Some(0)).then(|| said.json())
    });
    assert_eq!(from_outside["terminal"], at, "the one in front");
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

/// An agent is a block whose creator says so, found by the block's own name.
#[test]
fn agents_are_listed_and_named() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let other = with(&server, "play", &["cat"]);
    let none = phux(&server, &["agent", "list", "--json"]).json();
    let kinds: Vec<_> = (none["agents"].as_array().unwrap().iter())
        .map(|one| &one["agent"]["kind"])
        .collect();
    assert_eq!(kinds, ["unknown", "unknown"], "no shell is one");
    let said = phux(&server, &["agent", "list"]).out;
    assert_eq!(said.trim(), "No block says that it is an agent.");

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

/// Whoever waits for an answer waits for a person, whatever block it is, until
/// it is answered or goes on.
#[test]
fn who_asks_is_blocked() {
    let server = Server::new();
    let state = |at: &str| {
        let shown = phux(&server, &["agent", "show", "--json", at]).json();
        shown["agents"][0]["state"].clone()
    };
    let is = |at: &str, word: &str| until(word, || (state(at) == word).then_some(()));
    let blocked = || {
        let list = ["agent", "list", "--state", "blocked", "--json"];
        let listed = phux(&server, &list).json();
        listed["agents"].as_array().map(Vec::len)
    };
    let asks = |at: &str| phux(&server, &["ask", "--id", "go", at, "Go?"]).ok();

    let plain = with(&server, "work", &["cat"]);
    phux(&server, &["agent", "set", &plain, "--name", "critic"]).ok();
    assert_eq!((state(&plain), blocked()), ("unknown".into(), Some(0)));
    asks(&plain);
    assert_eq!((state(&plain), blocked()), ("blocked".into(), Some(1)));
    answer(&server, &plain, "go", "yes").ok();
    is(&plain, "unknown");

    let agent = [&claude(&server), "-c", "stty -icanon; cat; :"];
    let agent = with(&server, "other", &agent);
    is(&agent, "idle");
    asks(&agent);
    assert_eq!((state(&agent), blocked()), ("blocked".into(), Some(1)));
    phux(&server, &["upgrade", "--json"]).ok();
    is(&agent, "blocked");
    phux(&server, &["agent", "report-state", &agent, "working"]).ok();
    is(&agent, "working");
    assert_eq!(blocked(), Some(0));
}

/// `phux pick` in a block shows its choice to whoever looks. It is made there:
/// nothing is typed for a program that is no agent.
#[test]
fn a_choice_is_seen_from_elsewhere_and_made_in_its_block() {
    let server = Server::new();
    let phux_at = built("phux");
    let picks = |prompt, items| format!("'{}' pick --prompt {prompt} {items}", phux_at.display());
    let script = format!(
        "printf 'alpha\\nbeta\\n' | {}; echo ended $?; {}; echo ended $?; exec cat",
        picks("Which", ""),
        picks("Again", "gamma")
    );
    let at = with(&server, "work", &["sh", "-c", &script]);
    asks_in(&server, &at);
    let asked = open_in(&server, &at);
    assert_eq!(asked["question"], "Which", "{asked}");
    assert_eq!(asked["suggestions"], serde_json::json!(["alpha", "beta"]));
    phux(&server, &["send-keys", &at, "2", "Enter"]).ok();
    shows(&server, &at, "beta\nended 0");
    until("the next one", || {
        (open_in(&server, &at)["question"] == "Again").then_some(())
    });
    phux(&server, &["send-keys", &at, "Escape"]).ok();
    shows(&server, &at, "ended 1");
    assert!(open_in(&server, &at).is_null());
}
