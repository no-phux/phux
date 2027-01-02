//! The verbs of `phux` that change, move or end something, and
//! those that run something in it.

use phux_client_core::blocks::{OpenStack, OpenTab, Request};
use phux_core::block::LayoutNode;
use phux_protocol::v2::client::Showing;
use phux_protocol::v2::server::ToClient;
use serde_json::Value;

use crate::cli::{phux, shows, with};
use crate::client::Client;
use crate::life::{command, session};
use crate::server::{Server, until};

/// The blocks of a session as `phux ls` says it.
fn blocks(server: &Server, session: &str) -> Vec<Value> {
    let listed = phux(server, &["ls", "--json", session]).json();
    listed["blocks"].as_array().unwrap().clone()
}

/// Another block in a tab of its own.
fn another(server: &Server, session: &str) -> String {
    let args = ["spawn", "--session", session, "--", "cat"];
    let made = phux(server, &args);
    assert_eq!(made.code, Some(0), "{made:?}");
    made.out.trim().to_owned()
}

pub(crate) fn tab(blocks: &[Value], at: &str) -> Value {
    let block = blocks.iter().find(|block| block["at"] == at).unwrap();
    block["place"]["tab"].clone()
}

#[track_caller]
fn done(server: &Server, args: &[&str]) {
    let said = phux(server, args);
    assert_eq!(said.code, Some(0), "{args:?} {said:?}");
}

#[test]
fn a_block_and_a_session_are_renamed() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    done(&server, &["rename", &at, "logs"]);
    done(&server, &["rename", "work", "play"]);
    assert_eq!(blocks(&server, "play")[0]["name"], "logs");
    let named = phux(&server, &["snapshot", "--json", "%logs"]);
    assert_eq!(named.code, Some(0), "{named:?}");
}

#[test]
fn a_block_goes_where_it_is_put() {
    let server = Server::new();
    let first = with(&server, "work", &["cat"]);
    let second = another(&server, "work");
    let third = another(&server, "work");
    done(&server, &["mv", &second, &first]);
    let now = blocks(&server, "work");
    assert_eq!(tab(&now, &second), tab(&now, &first));
    assert_ne!(tab(&now, &third), tab(&now, &first));

    done(&server, &["swap-pane", &second, &third]);
    let now = blocks(&server, "work");
    assert_eq!(tab(&now, &third), tab(&now, &first));

    with(&server, "other", &["cat"]);
    done(&server, &["mv", &third, "other"]);
    assert_eq!(blocks(&server, "work").len(), 2);
    assert_eq!(blocks(&server, "other").len(), 2);
}

#[test]
fn a_stack_is_made_turned_and_left() {
    let server = Server::new();
    let first = with(&server, "work", &["cat"]);
    let alone = phux(&server, &["slot", "next", "--json", &first]);
    assert_ne!(alone.code, Some(0), "{alone:?}");
    let second = another(&server, "work");
    done(&server, &["slot", "add", &second, "--to", &first]);
    let now = blocks(&server, "work");
    assert_eq!(tab(&now, &second), tab(&now, &first));
    done(&server, &["slot", "next", &first]);
    done(&server, &["slot", "prev", &first]);
    done(&server, &["slot", "out", &second]);
    let still = phux(&server, &["slot", "next", &first]);
    assert_ne!(still.code, Some(0), "{still:?}");
}

/// What a person reads: which program runs where, and no session that nobody
/// made.
#[test]
fn a_list_says_what_runs_and_where() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    until("cat is named", || {
        let listed = phux(&server, &["ls", "work"]).out;
        listed.contains(" cat ").then_some(())
    });
    let listed = phux(&server, &["ls", "work"]).out;
    // macOS says it with `/private` in front.
    let home = server.home.path().display().to_string();
    assert!(listed.contains(" ~") || listed.contains(&home), "{listed}");
    for list in [&["ls"][..], &["ls", "-q"], &["status"]] {
        let listed = phux(&server, list).out;
        assert!(listed.contains("work"), "{listed}");
        assert!(!listed.contains("intake"), "{listed}");
    }
    let made = phux(&server, &["spawn", "--", "cat"]);
    let listed = phux(&server, &["ls", "work"]).out;
    assert!(
        listed.contains(made.out.trim()),
        "where a person is: {listed}"
    );
}

/// What still runs is not removed, only killed, and a locked tab not even
/// that.
#[test]
fn what_runs_is_only_ended_on_purpose() {
    let server = Server::new();
    let first = with(&server, "work", &["cat"]);
    let second = another(&server, "work");
    let asks = phux(&server, &["kill", "--json", &second]).refusal();
    assert_eq!(asks.0, "confirmation_required");
    let runs = phux(&server, &["rm", "--yes", "--json", &second]);
    assert_eq!(runs.refusal().1.as_deref(), Some("still_running"));
    assert!(runs.err.contains("phux kill "), "{runs:?}");

    done(&server, &["lock", &second]);
    let locked = phux(&server, &["kill", "--yes", "--json", &second]);
    assert_ne!(locked.code, Some(0), "{locked:?}");
    done(&server, &["unlock", &second]);
    done(&server, &["kill", "--yes", &second]);
    let left = blocks(&server, "work");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["at"], first.as_str());

    let whole = phux(&server, &["kill", "--yes", "--json", "work"]).json();
    assert_eq!(whole["members"], 1);
    let gone = phux(&server, &["ls", "--json", "work"]).refusal();
    assert_eq!(gone.0, "no_such_target");
}

/// By its name, with what is behind another block in it, and nothing beside
/// it. The session of the last tab stays.
#[test]
fn a_tab_is_tagged_locked_and_ended_as_a_whole() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let stack = OpenStack {
        blocks: vec![command(&["cat"]), command(&["cat"])],
        front: 0,
    };
    let notes = OpenTab {
        name: Some("notes".to_owned()),
        locked: false,
        layout: LayoutNode::Leaf(stack),
    };
    client.done(&Request::open_tab(work, None, &notes));
    let beside = another(&server, "work");

    done(&server, &["tag", "add", "work:notes", "mine"]);
    let tagged = phux(&server, &["tag", "ls", "--json", "#mine"]).json();
    let rows = tagged["terminals"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{tagged}");
    assert!(rows.iter().all(|row| row["terminal"] != beside.as_str()));

    done(&server, &["lock", "work:notes"]);
    let locked = phux(&server, &["kill", "--yes", "--json", "work:notes"]);
    assert_ne!(locked.code, Some(0), "{locked:?}");
    assert_eq!(blocks(&server, "work").len(), 3);
    done(&server, &["unlock", "work:notes"]);
    done(&server, &["kill", "--yes", "work:notes"]);
    let left = blocks(&server, "work");
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0]["at"], beside.as_str());
    done(&server, &["kill", "--yes", &beside]);
    assert!(blocks(&server, "work").is_empty(), "the session stays");
}

/// Until it has a name there is only its key, which `ls` tells.
#[test]
fn a_tab_without_a_name_is_meant_by_its_key() {
    let server = Server::new();
    let first = with(&server, "work", &["cat"]);
    let second = another(&server, "work");
    let blocks = blocks(&server, "work");
    for (at, name) in [(first, "notes"), (second, "logs")] {
        let tab = tab(&blocks, &at);
        let key = format!("^{}", tab.as_str().unwrap());
        done(&server, &["rename", &key, name]);
        done(&server, &["lock", &format!("work:{name}")]);
        done(&server, &["unlock", &key]);
        done(&server, &["tag", "add", &key, name]);
        let tagged = phux(&server, &["tag", "ls", "--json", &format!("#{name}")]).json();
        assert_eq!(
            tagged["terminals"].as_array().map(Vec::len),
            Some(1),
            "{tagged}"
        );
    }
    let none = phux(&server, &["rename", "--json", "^777777", "x"]);
    assert_ne!(none.code, Some(0), "{none:?}");
}

/// Only that is ended which the key means, and a session with something in it
/// is not removed.
#[test]
fn a_key_ends_a_tab_and_leaves_the_rest() {
    let server = Server::new();
    let first = with(&server, "work", &["cat"]);
    let second = another(&server, "work");
    with(&server, "other", &["cat"]);
    let session = blocks(&server, "work")[0]["session"].clone();
    let session = format!("^{}", session.as_str().unwrap());
    let key = tab(&blocks(&server, "work"), &second);
    let key = format!("^{}", key.as_str().unwrap());

    let asked = phux(&server, &["kill", &key]);
    assert!(asked.err.contains(&format!("kill tab {key}")), "{asked:?}");
    let asked = phux(&server, &["kill", &session]);
    let whole = format!("kill session {session}");
    assert!(asked.err.contains(&whole), "{asked:?}");
    assert_eq!(blocks(&server, "work").len(), 2);

    done(&server, &["kill", "--yes", &key]);
    let left = || Some(blocks(&server, "work")).filter(|left| left.len() == 1);
    let left = until("one of them ends", left);
    assert_eq!(
        (&left[0]["at"], &left[0]["state"]),
        (&first.into(), &"running".into())
    );

    let refused = phux(&server, &["rm", "--yes", &session]);
    assert_ne!(refused.code, Some(0), "{refused:?}");
    assert_eq!(blocks(&server, "work").len(), 1);
    done(&server, &["kill", "--yes", &session]);
    until("the session ends", || {
        (!phux(&server, &["ls"]).out.contains("work")).then_some(())
    });
    assert_eq!(blocks(&server, "other")[0]["state"], "running");
}

#[test]
fn a_block_has_the_size_it_was_given() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let sized = phux(&server, &["resize", "--json", &at, "100x30"]).json();
    assert_eq!(sized["held"], true, "{sized}");
    let screen = phux(&server, &["snapshot", "--json", &at]).json();
    assert_eq!(
        (&screen["cols"], &screen["rows"]),
        (&100.into(), &30.into())
    );
}

/// In every session, the newest first, and as `grep` ends.
#[test]
fn text_is_found_in_all_sessions() {
    let server = Server::new();
    let say = |name, script| with(&server, name, &["/bin/sh", "-c", script]);
    let far = say("work", "echo needle; echo; echo; echo needle one; cat");
    let near = say("play", "echo; echo; echo; echo; echo a needle; cat");
    shows(&server, &far, "needle one");
    shows(&server, &near, "a needle");
    let found = phux(&server, &["search", "--json", "needle"]).json();
    let hits = found["hits"].as_array().unwrap().iter();
    let hits: Vec<_> = hits
        .map(|hit| [&hit["pane"], &hit["session"], &hit["text"], &hit["nth"]].map(Value::to_string))
        .collect();
    let hit = |at: &str, session: &str, text: &str, nth: u32| {
        [
            format!("{at:?}"),
            format!("{session:?}"),
            format!("{text:?}"),
            nth.to_string(),
        ]
    };
    let wanted = [
        hit(&near, "play", "a needle", 0),
        hit(&far, "work", "needle one", 0),
        hit(&far, "work", "needle", 1),
    ];
    assert_eq!(hits, wanted);
    assert_eq!(phux(&server, &["search", "nowhere"]).code, Some(1));
    assert_eq!(phux(&server, &["search", ""]).code, Some(1));
}

#[test]
fn a_signal_reaches_the_program() {
    let server = Server::new();
    let script = "trap 'echo caught' INT; echo ready; while :; do sleep 0.1; done";
    let at = with(&server, "work", &["/bin/sh", "-c", script]);
    shows(&server, &at, "ready");
    let asks = phux(&server, &["signal", "--json", &at, "interrupt"]).refusal();
    assert_eq!(asks.0, "confirmation_required");
    done(&server, &["signal", "--yes", &at, "interrupt"]);
    shows(&server, &at, "caught");
}

#[test]
fn waiting_ends_when_the_text_is_there_or_the_time_is_up() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    done(&server, &["paste", "--submit", &at, "a word"]);
    done(
        &server,
        &["wait", &at, "--until", "a word", "--timeout", "10s"],
    );
    let never = ["wait", &at, "--until", "never", "--timeout", "1s"];
    assert_eq!(phux(&server, &never).code, Some(124));
}

/// A command is run where a shell waits for one, and nowhere else.
#[test]
fn a_command_runs_in_a_shell_and_its_end_is_told() {
    let server = Server::new();
    let shell = with(&server, "work", &["/bin/sh"]);
    let ran = phux(
        &server,
        &["run", "--json", &shell, "echo", "hi;", "(exit 3)"],
    );
    assert_eq!(ran.code, Some(3), "{ran:?}");
    let ran: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(ran["output"], "hi");
    let cat = another(&server, "work");
    let busy = phux(&server, &["run", "--json", &cat, "echo", "hi"]).refusal();
    assert_eq!(busy.0, "agent_pane_not_available");
}

/// A client that is asked to leave goes, and the one that asks stays.
#[test]
fn clients_are_detached() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let listed = phux(&server, &["ls", "--json"]).json();
    let sessions = listed["sessions"].as_array().unwrap();
    let work = sessions.iter().find(|one| one["name"] == "work").unwrap();
    let mut shown = Client::new(&server.socket());
    shown.send(Showing {
        session: Some(serde_json::from_value(work["key"].clone()).unwrap()),
        tab: None,
        block: None,
        zoomed: None,
        visible: None,
    });
    until("it is counted", || {
        let listed = phux(&server, &["ls", "--json", "work"]).json();
        (listed["sessions"][0]["attached"] == true).then_some(())
    });
    let none = phux(&server, &["detach", "--json", "--yes", "nobody"]).refusal();
    assert_eq!(none.0, "no_such_target");
    let told = phux(&server, &["detach", "--json", "--yes", "work"]).json();
    assert_eq!(told["detached"], 1);
    let ToClient::Detached(bye) = shown.hear() else {
        panic!("it was not told");
    };
    assert_eq!(bye.reason, Some(0), "someone asked for it");
}

#[test]
fn the_server_says_what_it_is_and_ends_when_asked() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let version = phux(&server, &["version", "--json"]).json();
    // Both are of one build, and say the same of themselves.
    assert_eq!(version["server"]["version"], version["client"]["version"]);
    let status = phux(&server, &["status", "--json"]).json();
    assert_eq!(status["server_version"], version["client"]["version"]);
    assert_eq!(version["server"]["protocol"]["major"], 2);
    let status = phux(&server, &["status", "--json"]).json();
    assert_eq!(status["running"], true);
    let sessions = status["sessions"].as_array().unwrap();
    assert!(sessions.iter().any(|one| one["name"] == "work"));
    let who = phux(&server, &["whoami", "--json"]).json();
    assert_eq!(who["pane"], Value::Null);
    done(&server, &["kill", "--server"]);
    until("it is gone", || {
        std::os::unix::net::UnixStream::connect(server.socket())
            .is_err()
            .then_some(())
    });
}

/// 2.0 has nothing for these. Only they send a person back to 1.x.
const GAPS: [&str; 6] = [
    "phux agent display",
    "phux agent surface mirror",
    "phux agent surface standing",
    "phux agent surface targets",
    "phux agent tree mirror",
    "phux credentials",
];

/// Each says that it is gone and what does the same, whatever follows.
#[test]
fn what_1x_had_is_refused_with_what_to_do_instead() {
    let server = Server::new();
    // The same list says what `--help` leaves out.
    for line in include_str!("../../src/tests/refused.txt").lines() {
        // It wants a code first: `run_join_refuses_share_only_before_a_full_code_is_redeemed`.
        if line == "phux host join --share-only" {
            continue;
        }
        let args: Vec<&str> = line.split(' ').skip(1).chain(["box", "--json"]).collect();
        let said = phux(&server, &args);
        assert_eq!(said.refusal().0, "unsupported_server", "{line}: {said:?}");
        let named = line.strip_prefix("phux host ticket ").unwrap_or(line);
        let is_gap = GAPS.contains(&line);
        let how = if is_gap {
            "is not in phux 2.0 yet"
        } else {
            "is gone in phux 2.0"
        };
        assert!(
            said.err.contains(&format!("`{named}` {how}")),
            "{line}: {said:?}"
        );
        assert_eq!(
            said.err
                .contains("phux update --channel stable --version v0.194.0"),
            is_gap,
            "{line}: {said:?}"
        );
        assert!(said.err.contains("\"remedy\":\""), "{line}: {said:?}");
    }
    let follow = phux(&server, &["agent", "tree", "follow", "@1", "--json"]);
    assert!(follow.err.contains("`--until TEXT`"), "{follow:?}");
}

#[test]
fn app_run_outside_a_block_asks_for_a_target() {
    let server = Server::new();
    let app = phux(&server, &["agent", "app", "run", "xterm"]);
    assert_eq!(app.code, Some(2), "{app:?}");
    assert!(app.err.contains("name a block"), "{app:?}");
}

/// It read a plan of 1.x. `restore` has the one of 2.0.
#[test]
fn doctor_says_who_knows_what_a_restart_brings_back() {
    let server = Server::new();
    let said = phux(&server, &["doctor", "--reboot", "--json"]);
    assert_eq!(said.refusal().0, "unsupported_server");
    assert!(said.err.contains("phux restore --dry-run"), "{said:?}");
}

/// For a while, also when the command that took it is over.
#[test]
fn a_person_takes_the_keyboard_and_gives_it_back() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let taken = phux(&server, &["take", "--json", "--ttl", "5m", &at]).json();
    assert_eq!(
        (&taken["held"], &taken["ttl_secs"]),
        (&true.into(), &300.into())
    );
    let mut client = Client::new(&server.socket());
    let listed = blocks(&server, "work")[0]["id"].as_str().unwrap().parse();
    let block = listed.unwrap();
    let session = client.host_view().sessions;
    let session = session.iter().find(|line| line.session.name == "work");
    client.watch(crate::client::same(&session.unwrap().session.key));
    let holds = |client: &Client| {
        let live = client.mirror.view().unwrap().live_of(block).unwrap();
        live.typed_by(None) != phux_client_core::blocks::Holder::Nobody
    };
    assert!(holds(&client));
    done(&server, &["give", &at]);
    client.until("it is free", |client| !holds(client));
}

/// The shell offers what a target may be: the sessions and what is in them.
#[test]
fn tab_completes_sessions_and_blocks() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let both = [at.as_str(), "work"];
    // What takes no pane is offered none.
    for (verb, wanted) in [
        ("kill", &both[..]),
        ("attach", &both),
        ("slot out", &both),
        ("detach", &["work"]),
        ("spawn --session", &["work"]),
    ] {
        let line = format!("phux --socket {} {verb} ", server.socket().display());
        let asked = ["__complete_word__", "--shell", "bash", "--line", &line];
        let said = phux(&server, &asked);
        let offered: Vec<_> = said.out.lines().collect();
        assert_eq!(offered, wanted, "{verb}: {said:?}");
    }
}
