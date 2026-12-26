//! `phux agent start` on a 2.0 server.

use std::fs;

use crate::cli::{Said, claude, phux, shows, with};
use crate::server::{Server, until};

/// A template that starts what phux knows as `claude`, and says so.
fn plugin(server: &Server) {
    let home = server.home.path();
    let root = home.join("plugin");
    let config = home.join(".config/phux");
    fs::create_dir_all(root.join("integrations")).unwrap();
    fs::create_dir_all(&config).unwrap();
    let about = "id = \"test\"\nname = \"Test\"\nversion = \"0.0.1\"\nmin_phux_version = \"0.0.1\"";
    fs::write(root.join("phux-plugin.toml"), about).unwrap();
    let template = format!(
        "id = \"fake\"\ndisplay_name = \"Fake\"\n\n[agent_identity]\nname = \"claude\"\n\
         kind = \"claude\"\n\n[launch]\ncommand = [{:?}, \"-c\", \"echo it-runs; read line\"]\n",
        claude(server)
    );
    fs::write(root.join("integrations/fake.toml"), template).unwrap();
    let plugins = format!(
        "[[plugins]]\nmanifest = {:?}\nenabled = true\n",
        root.join("phux-plugin.toml").display().to_string()
    );
    fs::write(config.join("config.toml"), plugins).unwrap();
}

/// Its conversation can be forked under an id that phux gives.
fn talks(server: &Server) {
    let template = server.home.path().join("plugin/integrations/fake.toml");
    let session = "\n[session_identity]\nmode = \"native-or-phux\"\n\
                   native_env = \"PHUX_CLAUDE_SESSION_ID\"\nrestore = \"external-cli\"\n\
                   resume_args = [\"${PHUX_AGENT_SESSION_ID}\"]\n\
                   fresh_args = [\"--as\", \"${PHUX_AGENT_SESSION_ID}\"]\n\
                   fork_args = [\"--from\", \"${PHUX_AGENT_SESSION_ID}\"]\n";
    let was = fs::read_to_string(&template).unwrap();
    fs::write(&template, was + session).unwrap();
}

fn start(server: &Server, name: &str, at: &str, more: &[&str]) -> Said {
    let args = [
        "agent", "start", name, "--json", "--kind", "claude", "--target", at,
    ];
    phux(server, &[&args, more].concat())
}

fn block(server: &Server, at: &str) -> serde_json::Value {
    let shown = phux(server, &["resource", "show", "--json", at]).json();
    shown["block"].clone()
}

#[test]
fn an_agent_starts_in_a_shell_and_is_waited_for() {
    let server = Server::new();
    plugin(&server);
    let at = with(&server, "work", &["/bin/sh"]);
    let ready = start(&server, "helper", &at, &["--force"]).json();
    assert_eq!(
        (&ready["name"], &ready["ready"]),
        (&"helper".into(), &true.into())
    );
    assert_eq!(
        (&ready["kind"], &ready["terminal"]),
        (&"claude".into(), &at.as_str().into())
    );
    shows(&server, &at, "it-runs");
    let shown = phux(&server, &["agent", "show", "--json", "%helper"]).json();
    assert_eq!(shown["agents"][0]["terminal"], at.as_str());

    // It is there now, and its name is taken.
    let other = with(&server, "other", &["/bin/sh"]);
    let again = start(&server, "second", &at, &["--force"]).refusal();
    assert_eq!(again.0, "agent_pane_busy");
    let taken = start(&server, "helper", &other, &["--force"]).refusal();
    assert_eq!(taken.0, "agent_name_taken");
}

/// The copy runs beside it, or in a tab, with the id of the conversation.
#[test]
fn a_conversation_is_forked_beside_its_agent() {
    let server = Server::new();
    plugin(&server);
    talks(&server);
    let at = with(&server, "work", &["cat"]);
    let fork = |more: &[&str]| {
        let args = ["agent", "fork", "--json", &at];
        phux(&server, &[&args, more].concat())
    };
    let none = fork(&[]).refusal();
    assert_eq!(none.0, "fork_unsupported");
    let open = [
        "agent",
        "session",
        "open",
        "--provider",
        "claude",
        "--native-id",
        "thread-7",
        &at,
    ];
    let opened = phux(&server, &open);
    assert_eq!(opened.code, Some(0), "{opened:?}");

    for (more, place) in [(&[][..], "split"), (&["--tab"], "tab")] {
        let forked = fork(more).json();
        assert_eq!(forked["placement"], place, "{forked}");
        assert_eq!(forked["parent"], at.as_str());
        let argv = forked["argv"].as_array().unwrap();
        let more: Vec<_> = argv[3..].iter().filter_map(|one| one.as_str()).collect();
        assert!(matches!(more[..], ["--from", "thread-7", "--as", id] if id != "thread-7"));
        shows(&server, &format!("@{}", forked["terminal_id"]), "it-runs");
    }
    let tabs = phux(&server, &["ls", "--json", "work"]).json();
    let blocks = tabs["blocks"].as_array().unwrap();
    let in_first = blocks
        .iter()
        .filter(|block| block["place"]["tab"] == blocks[0]["place"]["tab"]);
    assert_eq!(in_first.count(), 2, "{tabs}");
}

/// What is refused has typed nothing and named nothing.
#[test]
fn nothing_is_typed_where_no_shell_waits() {
    let server = Server::new();
    plugin(&server);
    let busy = with(&server, "busy", &["cat"]);
    until("it is known what runs", || {
        let why = start(&server, "helper", &busy, &[]).refusal();
        (why.0 == "agent_pane_not_available").then_some(())
    });
    let moves = r"printf '\033]7;file://localhost/\033\\'; exec cat";
    let elsewhere = with(&server, "elsewhere", &["/bin/sh", "-c", moves]);
    until("it is known where it is", || {
        (block(&server, &elsewhere)["directory"] == "/").then_some(())
    });
    let moved = start(&server, "helper", &elsewhere, &["--force"]).refusal();
    assert_eq!(moved.0, "agent_cwd_mismatch");
    let no_name = start(&server, "Not One", &busy, &["--force"]).refusal();
    assert_eq!(no_name.0, "invalid_agent_name");
    for at in [&busy, &elsewhere] {
        let screen = phux(&server, &["snapshot", at]).out;
        assert!(!screen.contains("it-runs"), "{screen}");
        assert_ne!(block(&server, at)["name"], "helper");
    }
}

/// What doesn't turn up in time is told as that, and keeps its name.
#[test]
fn an_agent_that_is_not_seen_is_said_to_be_missing() {
    let server = Server::new();
    plugin(&server);
    let at = with(&server, "work", &["cat"]);
    let late = start(&server, "helper", &at, &["--force", "--timeout", "1"]);
    assert_eq!(late.code, Some(124), "{late:?}");
    assert_eq!(late.refusal().0, "agent_start_timeout");
    shows(&server, &at, "it-runs");
    assert_eq!(block(&server, &at)["name"], "helper");
}
