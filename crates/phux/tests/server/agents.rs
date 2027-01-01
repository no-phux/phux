//! `phux agent`'s local work and what it publishes.

use phux_client_core::blocks::{OpenTab, Request};
use phux_protocol::input::key::{ModSet, PhysicalKey};

use crate::cli::{Said, claude, phux, phux_command, shows, with};
use crate::cli_asks::answer;
use crate::client::Client;
use crate::data::read;
use crate::input::{click, key};
use crate::life::{command, made, session};
use crate::server::{Server, until};

#[test]
fn usage_is_collected_here_and_published_to_the_host() {
    let server = Server::new();
    let plain = phux(&server, &["agent", "usage"]);
    assert_eq!(plain.code, Some(0), "{plain:?}");
    assert!(!plain.out.is_empty(), "{plain:?}");
    let json = phux(&server, &["agent", "usage", "--json"]).json();
    assert_eq!(json["schema"], "phux.usage/v1");
    assert!(json["plans"].is_array());

    let published = phux(&server, &["agent", "usage", "--publish", "--refresh"]);
    assert_eq!(published.code, Some(0), "{published:?}");
    assert!(!published.out.is_empty(), "{published:?}");
    let published = phux(
        &server,
        &["agent", "usage", "--publish", "--refresh", "--json"],
    )
    .json();
    assert_eq!(published["schema"], "phux.usage/v1");
    let mut link = Client::new(&server.socket());
    let kept = read(&mut link, "com.phux.usage/v1", false)
        .remove(0)
        .value
        .unwrap();
    let kept: serde_json::Value = serde_json::from_slice(&kept.0).unwrap();
    assert_eq!(kept["schema"], published["schema"]);
}

#[test]
fn a_usage_store_that_cannot_open_is_a_real_error() {
    let server = Server::new();
    let dir = server.home.path().join(".local/state/phux-dev");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("usage"), "not a directory").unwrap();
    let plain = phux(&server, &["agent", "usage"]);
    assert_eq!(plain.code, Some(1), "{plain:?}");
    assert!(plain.err.contains("cannot open usage state"), "{plain:?}");
    let json: Said = phux(&server, &["agent", "usage", "--json"]);
    assert_eq!(json.refusal().0, "transport");
}

#[test]
fn explaining_a_capture_needs_no_server_protocol() {
    let server = Server::new();
    let capture = server.home.path().join("screen.txt");
    std::fs::write(&capture, "a plain screen\n").unwrap();
    let path = capture.to_str().unwrap();
    let plain = phux(
        &server,
        &["agent", "explain", "--file", path, "--kind", "claude"],
    );
    assert_eq!(plain.code, Some(0), "{plain:?}");
    assert!(plain.out.contains("capture"), "{plain:?}");
    let json = phux(
        &server,
        &[
            "agent", "explain", "--file", path, "--kind", "claude", "--json",
        ],
    )
    .json();
    assert_eq!(json["capture"]["format"], "text");
    let refused = phux(
        &server,
        &[
            "agent", "explain", "--file", path, "--kind", "nobody", "--json",
        ],
    );
    assert_eq!(refused.refusal().0, "unknown_agent_kind");
}

#[test]
fn stats_read_its_file_without_a_server_call() {
    let server = Server::new();
    let read = phux(&server, &["agent", "stats"]);
    assert_eq!(read.code, Some(0), "{read:?}");
    let document: serde_json::Value = serde_json::from_str(&read.out).unwrap();
    assert_eq!(document["v"], 1);
    let published = phux(&server, &["agent", "stats", "--publish"]);
    assert_eq!(published.code, Some(0), "{published:?}");
}

/// A program that says itself what it does: it waits, takes a line, works on
/// it, is done and rests a moment.
const AGENT: &str = r#"
says() { printf '\033]7501;state=%s:app=mytool\033\\' "$1"; }
says idle
while read -r line; do says working; echo "did $line"; sleep 0.3; says done; sleep 0.3; done
"#;

fn an_agent(server: &Server) -> String {
    let at = with(server, "work", &["/bin/sh", "-c", AGENT]);
    until("it is seen", || {
        let shown = phux(server, &["agent", "show", "--json", &at]).json();
        (shown["agents"][0]["state"] == "idle").then_some(())
    });
    at
}

#[test]
fn an_agent_is_given_work_and_its_end_is_waited_for() {
    let server = Server::new();
    let at = an_agent(&server);
    let prompt = [
        "agent",
        "prompt",
        "--json",
        "--wait",
        "--until",
        "done",
        "--timeout",
        "30s",
        &at,
        "sweep",
    ];
    let done = phux(&server, &prompt).json();
    assert_eq!(done["delivery"], "acked", "{done}");
    assert_eq!(done["transition_observed"], true, "{done}");
    assert_eq!(done["edge"]["to"], "done", "{done}");
    assert_eq!(done["agent"]["kind"], "mytool", "{done}");
    shows(&server, &at, "did sweep");

    // It rests in that state, which is no transition.
    let wait = [
        "agent",
        "wait",
        "--json",
        "--until",
        "done",
        "--timeout",
        "1s",
    ];
    let rests = phux(&server, &[&wait[..], &[&at]].concat());
    assert_eq!(rests.code, Some(124), "{rests:?}");

    let any = [
        "agent",
        "wait",
        "--any",
        "--json",
        "--until",
        "done",
        "--timeout",
        "30s",
    ];
    let keys = [
        "agent",
        "send-keys",
        "--expect-agent",
        "mytool",
        &at,
        "mop",
        "Enter",
    ];
    let waiting = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| phux(&server, &any).json());
        // Nothing tells when the other one waits, so it gets work until it ends.
        until("one is done", || {
            let sent = phux(&server, &keys);
            assert_eq!(sent.code, Some(0), "{sent:?}");
            waiting.is_finished().then_some(())
        });
        waiting.join().unwrap()
    });
    assert_eq!(waiting["terminal"], at, "{waiting}");
}

#[test]
fn work_for_another_agent_or_for_none_is_not_typed() {
    let server = Server::new();
    let at = an_agent(&server);
    let other = [
        "agent",
        "prompt",
        "--json",
        "--expect-agent",
        "other",
        &at,
        "sweep",
    ];
    assert_eq!(phux(&server, &other).refusal().0, "agent_mismatch");
    let keys = [
        "agent",
        "send-keys",
        "--json",
        "--expect-kind",
        "other",
        &at,
        "Enter",
    ];
    assert_eq!(phux(&server, &keys).refusal().0, "agent_mismatch");
    let lines = ["agent", "prompt", "--json", &at, "two\nlines"];
    assert_eq!(phux(&server, &lines).refusal().0, "prompt_multiline");

    let plain = with(&server, "plain", &["cat"]);
    for args in [
        &["agent", "prompt", "--json", &plain, "sweep"][..],
        &["agent", "wait", "--json", &plain],
    ] {
        assert_eq!(
            phux(&server, args).refusal().0,
            "no_agent_record",
            "{args:?}"
        );
    }
    for at in [&at, &plain] {
        let screen = phux(&server, &["snapshot", at]).out;
        assert!(!screen.contains("sweep"), "{screen}");
    }
}

/// Nothing on the screen says it too, so only a person's hand or the next hook
/// ends it.
#[test]
fn a_hook_says_what_the_agent_does() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let opening = command(&[&claude(&server), "-c", "stty -icanon; cat; :"]);
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    let view = client.open_view(block, Some((80, 24)));
    let alias = client.mirror.view().unwrap().block(block).unwrap().alias;
    let at = format!("@{}", alias.0);
    let is = |state: &str| {
        let shown = phux(&server, &["agent", "show", "--json", &at]).json();
        let agent = &shown["agents"][0];
        (agent["agent"]["id"] == "claude" && agent["state"] == state).then_some(())
    };
    let waits = || {
        let report = ["agent", "report-state", &at, "blocked", "--json"];
        let said = phux(&server, &report).json();
        assert_eq!(said["ok"], true, "{said}");
        until("its state is what the hook said", || is("blocked"));
    };
    until("it is seen", || is("idle"));

    waits();
    let wait = ["agent", "wait", "--until", "idle", "--timeout", "1", &at];
    assert_eq!(phux(&server, &wait).code, Some(124), "it stays");
    assert_eq!(is("blocked"), Some(()));
    client.type_in(view, "y");
    client.shows(view, "y");
    until("somebody typed", || is("idle"));

    waits();
    // Its screen was read by then, and nothing is printed after the answer.
    assert_eq!(phux(&server, &wait).code, Some(124), "it stays");
    phux(&server, &["ask", "--id", "go", &at, "Go?"]).ok();
    answer(&server, &at, "go", "yes").ok();
    until("it was answered", || is("idle"));

    waits();
    phux(&server, &["agent", "report-state", &at, "done"]).ok();
    until("the next hook", || is("done"));
}

/// Its title is still the one from before the hook, or comes late.
#[test]
fn a_busy_title_takes_back_that_an_agent_waits_only_once_somebody_saw_to_it() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let busy = "while :; do printf '\\033]0;◐ a\\007'; sleep 0.1; printf '\\033]0;◑ a\\007'; sleep 0.1; done";
    let opening = OpenTab::of(command(&[&claude(&server), "-c", busy]));
    let block = made(&client.done(&Request::open_tab(work, None, &opening)));
    let view = client.open_view(block, Some((80, 24)));
    let alias = client.mirror.view().unwrap().block(block).unwrap().alias;
    let at = format!("@{}", alias.0);
    let is = |state: &str| {
        let shown = phux(&server, &["agent", "show", "--json", &at]).json();
        (shown["agents"][0]["state"] == state).then_some(())
    };
    until("its title is read", || is("working"));

    let one = key(PhysicalKey::Digit1, ModSet::empty(), Some('1'));
    for (way, event) in [
        ("a key", Some(one)),
        ("a click", Some(click())),
        ("a program", None),
    ] {
        phux(&server, &["agent", "report-state", &at, "blocked"]).ok();
        until("the hook was heard", || is("blocked"));
        let wait = ["agent", "wait", "--until", "working", "--timeout", "1", &at];
        assert_eq!(
            phux(&server, &wait).code,
            Some(124),
            "it stays, before {way}"
        );
        match event {
            Some(event) => client.event_in(view, &event),
            None => phux(&server, &["send-keys", &at, "1"]).ok(),
        }
        until(way, || is("working"));
    }
}

/// Its hook says no more than how a turn ended, and nothing on the screen says
/// it. The same word again ends the turn that was asked for.
#[test]
fn a_prompt_hears_the_same_word_again() {
    let server = Server::new();
    let at = with(
        &server,
        "work",
        &[&claude(&server), "-c", "stty -icanon; cat; :"],
    );
    let state = || {
        let shown = phux(&server, &["agent", "show", "--json", &at]).json();
        shown["agents"][0]["state"].clone()
    };
    until("it is seen", || (state() == "idle").then_some(()));
    for word in ["done", "blocked"] {
        let hook = || phux(&server, &["agent", "report-state", &at, word]).ok();
        hook();
        until("the hook was heard", || (state() == word).then_some(()));
        let prompt = ["agent", "prompt", &at, word, "--wait", "--timeout", "30"];
        let mut asked = phux_command(server.home.path(), &server.socket());
        let mut asked = asked.args(prompt).spawn().unwrap();
        shows(&server, &at, word);
        assert_eq!(state(), word, "a prompt alone changes nothing");
        hook();
        assert_eq!(asked.wait().unwrap().code(), Some(0), "{word}");
        assert_eq!(state(), word);
    }
}

/// The next server knows neither from the screen.
#[test]
fn what_a_hook_said_and_who_waits_for_more_outlast_an_upgrade() {
    let server = Server::new();
    let at = with(
        &server,
        "work",
        &[&claude(&server), "-c", "stty -icanon; cat; :"],
    );
    let state = || {
        let shown = phux(&server, &["agent", "show", "--json", &at]).json();
        shown["agents"][0]["state"].clone()
    };
    until("it is seen", || (state() == "idle").then_some(()));
    for (word, is_late) in [("done", false), ("blocked", true)] {
        let hook = || phux(&server, &["agent", "report-state", &at, word]).ok();
        hook();
        until("the hook was heard", || (state() == word).then_some(()));
        let mut asked = phux_command(server.home.path(), &server.socket());
        let asked = asked.args(["agent", "prompt", &at, word, "--wait", "--timeout", "30"]);
        let mut asked = asked.spawn().unwrap();
        shows(&server, &at, word);
        phux(&server, &["upgrade", "--json"]).ok();
        if is_late {
            // Longer than a program that just started is given to say something.
            let idle = ["agent", "wait", "--until", "idle", "--timeout", "6", &at];
            assert_eq!(phux(&server, &idle).code, Some(124), "it stays");
            assert!(asked.try_wait().unwrap().is_none(), "nobody answered yet");
        }
        hook();
        assert_eq!(asked.wait().unwrap().code(), Some(0), "{word}");
        assert_eq!(state(), word);
    }
}

/// `:q` is a command to an editor, which takes a paste for text. An agent has
/// to get one, as it takes an Enter that comes at once with text for a line.
#[test]
fn text_is_typed_and_only_an_agent_gets_it_as_a_paste() {
    let server = Server::new();
    let claude = claude(&server);
    let script = "stty raw -echo; printf '\\033[?2004hready'; cat -v; true";
    for (session, program, is_agent) in [
        ("editor", "/bin/sh", false),
        ("agent", claude.as_str(), true),
    ] {
        let at = with(&server, session, &[program, "-c", script]);
        shows(&server, &at, "ready");
        until("it is known what runs", || {
            let shown = phux(&server, &["agent", "show", "--json", &at]).json();
            (is_agent == (shown["agents"][0]["agent"]["id"] == "claude")).then_some(())
        });
        phux(&server, &["send-keys", &at, ":q", "Enter"]).ok();
        let typed = if is_agent {
            "^[[200~:q^[[201~^M"
        } else {
            "ready:q^M"
        };
        shows(&server, &at, typed);
        phux(&server, &["send-keys", &at, "two\nlines", "Enter"]).ok();
        shows(&server, &at, "^[[200~two");
    }
}

/// Two of the same kind come and go, and one of another kind is there for a
/// while. Each says what it is as its hooks do.
#[test]
fn a_name_that_somebody_chose_stays_until_somebody_takes_it_away() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let hook = |kind: &str, args: &[&str]| {
        let mut hook = phux_command(server.home.path(), &server.socket());
        hook.env("PHUX_AGENT_KIND", kind).args(args);
        assert!(hook.status().unwrap().success(), "{kind} {args:?}");
    };
    let comes = |kind: &str| {
        let set = ["agent", "set", &at, "--name", kind, "--kind", kind];
        hook(kind, &[&set[..], &["--session", "one"]].concat());
    };
    let record = || {
        let shown = phux(&server, &["agent", "show", "--json", &at]).json();
        let pane = &shown["agents"][0];
        let said = pane["sources"][0]["observed"].as_str().unwrap_or("{}");
        let said: serde_json::Value = serde_json::from_str(said).unwrap();
        let word = |name: &str| said[name].as_str().unwrap_or_default().to_owned();
        (word("name"), word("kind"), word("attention"))
    };
    let is = |name: &str, kind: &str, attention: &str| {
        let wanted = (name.to_owned(), kind.to_owned(), attention.to_owned());
        assert_eq!(record(), wanted);
    };
    // A name that is not a word of its kind, nor an address, counts as well.
    for name in ["reviewer", "My Reviewer"] {
        // Also from a shell that has the variable, which is a setting of the wrapper.
        hook(
            "claude",
            &["agent", "set", &at, "--name", name, "--attention", "high"],
        );
        comes("claude");
        is(name, "claude", "high");
        comes("codex");
        is(name, "codex", "high");
        hook("codex", &["agent", "clear", &at]);
        is(name, "", "high");
        comes("claude");
        hook("claude", &["agent", "clear", &at]);
        is(name, "", "high");
        phux(&server, &["agent", "clear", &at]).ok();
        is("", "", "");
    }
    // A wrapper's name goes with its agent, and is not put over a chosen one.
    let fox = ["agent", "set", &at, "--name", "fox"];
    let wrapped = [
        ("fox", &fox[..]),
        ("claude", &[&fox[..], &["--kind", "claude"]].concat()),
    ];
    for (kind, set) in wrapped {
        hook(kind, set);
        assert_eq!(record().0, "fox");
        hook(kind, &["agent", "clear", &at]);
        is("", "", "");
        comes("codex");
        is("codex", "codex", "");
        phux(&server, &["agent", "clear", &at]).ok();
        phux(&server, &["agent", "set", &at, "--name", "reviewer"]).ok();
        hook(kind, set);
        assert_eq!(record().0, "reviewer");
        phux(&server, &["agent", "clear", &at]).ok();
    }
    // Nobody chose this one.
    comes("claude");
    is("claude", "claude", "");
    // Somebody names it while the agent is there.
    phux(&server, &["agent", "set", &at, "--name", "critic"]).ok();
    is("critic", "claude", "");
    phux(&server, &["agent", "clear", &at]).ok();
    comes("claude");
    comes("codex");
    is("codex", "codex", "");
    hook("codex", &["agent", "clear", &at]);
    is("", "", "");
}
