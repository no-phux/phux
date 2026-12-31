//! `phux agent start`.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use crate::cli::{Said, claude_in, phux, shows, with};
use crate::server::{Server, until};

/// A template that starts what phux knows as `claude`, and says so.
pub fn plugin(server: &Server) {
    let home = server.home.path();
    let config = home.join(".config/phux");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.toml"), plugin_in(home)).unwrap();
}

/// The same in that home. Says what the config has to say of it.
pub fn plugin_in(home: &Path) -> String {
    let root = home.join("plugin");
    fs::create_dir_all(root.join("integrations")).unwrap();
    let about = "id = \"test\"\nname = \"Test\"\nversion = \"0.0.1\"\nmin_phux_version = \"0.0.1\"";
    fs::write(root.join("phux-plugin.toml"), about).unwrap();
    let template = format!(
        "id = \"fake\"\ndisplay_name = \"Fake\"\n\n[agent_identity]\nname = \"claude\"\n\
         kind = \"claude\"\n\n[launch]\ncommand = [{:?}, \"-c\", \"echo it-runs; read line\"]\n",
        claude_in(home)
    );
    fs::write(root.join("integrations/fake.toml"), template).unwrap();
    format!(
        "[[plugins]]\nmanifest = {:?}\nenabled = true\n",
        root.join("phux-plugin.toml").display().to_string()
    )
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
    let moves = "cd /; echo there; exec cat";
    let elsewhere = with(&server, "elsewhere", &["/bin/sh", "-c", moves]);
    until("it is known where it is", || {
        (block(&server, &elsewhere)["directory"] == "/").then_some(())
    });
    let not_there = start(&server, "helper", &elsewhere, &["--force"]).refusal();
    assert_eq!(not_there.0, "agent_cwd_mismatch");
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

/// What runs in place of Claude: it calls the hook that each line names, with
/// the rest of the line for what Claude tells it. `mail` names the event whose
/// mail it takes, and what the hook answers is on the screen.
const HOOKS: &str = "#!/bin/sh
while read -r arm told; do
  if [ \"$arm\" = mail ]; then
    \"$HOME/.local/share/phux/shims/claude\" --phux-mail \"$told\"
    echo \"answered-$told\"
    continue
  fi
  printf %s \"$told\" | \"$HOME/.local/share/phux/shims/claude\" --phux-hook \"$arm\"
done
";

/// The wrapper that `install-claude` writes, in a block of its own.
#[test]
fn the_wrapper_of_claude_tells_what_claude_does() {
    let server = Server::new();
    let real = server.home.path().join("claude");
    fs::write(&real, HOOKS).unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).unwrap();
    let real = real.to_str().unwrap();
    let install = ["agent", "install-claude", "--shell", "bash", "--real", real];
    phux(&server, &install).ok();
    let runs = "\"$HOME/.local/share/phux/shims/claude\"; echo it-is-over; exec cat";
    let at = with(&server, "work", &["/bin/sh", "-c", runs]);
    let agent = || phux(&server, &["agent", "show", "--json", &at]).json()["agents"][0].clone();
    let hook = |arm: &str, told: &str| {
        let line = format!("{arm} {told}");
        phux(&server, &["send-keys", &at, &line, "Enter"]).ok();
    };
    let is = |state: &str| until(state, || (agent()["state"] == state).then_some(()));
    let asks = || {
        let asked = phux(&server, &["agent", "questions", &at]).json();
        asked["questions"][0]["question"]
            .as_str()
            .map(str::to_owned)
    };

    until("it has its name", || {
        (agent()["agent"]["label"] == "claude").then_some(())
    });
    hook("start", r#"{"session_id":"abc","source":"startup"}"#);
    until("its session is open", || {
        (agent()["agent_session"]["native_id"] == "abc").then_some(())
    });
    hook("working", r#"{"prompt":"go"}"#);
    is("working");
    let waits = r#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#;
    hook("blocked", waits);
    is("blocked");
    until("it asks", || {
        (asks()? == "Claude needs attention").then_some(())
    });
    hook("done", r#"{"hook_event_name":"Stop"}"#);
    is("done");
    assert_eq!(asks(), None);

    // Its mail is what the next hook answers, once.
    let body = "rebase-it";
    let send = [
        "mail", "send", &at, "-t", "pr-1", "-m", body, "--as", "@749",
    ];
    phux(&server, &send).ok();
    hook("mail", "Stop");
    shows(&server, &at, "answered-Stop");
    let screen = || phux(&server, &["snapshot", &at]).out;
    assert_eq!(screen().matches(body).count(), 1, "{}", screen());
    hook("mail", "PostToolUse");
    shows(&server, &at, "answered-PostToolUse");
    assert_eq!(screen().matches(body).count(), 1, "{}", screen());

    let log = phux(&server, &["agent", "log", "--json", &at]).json();
    let records = log["records"].as_array().unwrap().iter();
    let kinds: Vec<_> = records.filter_map(|one| one["type"].as_str()).collect();
    for kind in ["session_start", "prompt", "notification", "stop"] {
        assert!(kinds.contains(&kind), "{kind}: {log}");
    }

    phux(&server, &["send-keys", &at, "C-d"]).ok();
    shows(&server, &at, "it-is-over");
    let gone = phux(&server, &["agent", "log", "--json", &at]).refusal();
    assert_eq!(gone.0, "no_agent_session");
    assert_ne!(agent()["agent"]["label"], "claude");
}
