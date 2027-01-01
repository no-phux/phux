//! `snapshot`, `archive` and `restore`.

use phux_protocol::v2::client::Showing;
use serde_json::Value;

use crate::cli::{phux, shows, with};
use crate::client::{Client, same};
use crate::person::configure;
use crate::server::{Server, built, until};

/// In a block it is about the session that one is in, whatever a person looks
/// at elsewhere.
#[test]
fn a_snapshot_without_a_target_is_of_the_session_one_is_in() {
    let server = Server::new();
    let other = with(&server, "other", &["cat"]);
    let mut person = Client::new(&server.socket());
    let host = person.host_view();
    let line = host
        .sessions
        .iter()
        .find(|line| line.session.name == "other");
    let key = line.unwrap().session.key;
    person.watch(same(&key));
    let block = person.mirror.view().unwrap().blocks().next().unwrap().key;
    person.send(Showing {
        session: Some(key),
        tab: None,
        block: Some(same(&block)),
        zoomed: None,
        visible: None,
    });
    until("it is shown", || {
        let said = phux(&server, &["snapshot", "--json"]);
        let said: Value = serde_json::from_str(&said.out).ok()?;
        (said["pane"].as_u64() == other[1..].parse().ok()).then_some(())
    });

    let phux_path = built("phux").into_string().unwrap();
    let script =
        format!("( {phux_path} snapshot --json > own 2>&1; echo over > done ) & wait; exec cat");
    let at = with(&server, "work", &["/bin/sh", "-c", &script]);
    let read = |name: &str| std::fs::read_to_string(server.home.path().join(name)).ok();
    until("it is done", || read("done"));
    let own = read("own").unwrap();
    let own: Value = serde_json::from_str(&own).expect(&own);
    assert_eq!(own["pane"].to_string(), at[1..]);
}

/// All of a tab, with its colours, and no block gets another size for it.
#[test]
fn a_rendered_snapshot_is_the_session_as_a_client_draws_it() {
    let server = Server::new();
    let red = "printf '\\033[31mred\\033[0m'; exec cat";
    let left = with(&server, "work", &["/bin/sh", "-c", red]);
    let args = [
        "spawn", "--json", "--target", &left, "--split", "vertical", "--",
    ];
    let beside = phux(
        &server,
        &[&args[..], &["sh", "-c", "echo beside; exec cat"]].concat(),
    );
    let right = format!("@{}", beside.json()["terminal_id"]);
    shows(&server, &left, "red");
    shows(&server, &right, "beside");
    let size = || {
        let screen = phux(&server, &["snapshot", "--json", &left]).json();
        (screen["cols"].clone(), screen["rows"].clone())
    };
    let had = size();

    let drawn = [
        "snapshot",
        "--rendered",
        "--cols",
        "90",
        "--rows",
        "20",
        "work",
    ];
    let frame = phux(&server, &[&drawn[..], &["--json"]].concat()).json();
    assert_eq!((&frame["cols"], &frame["rows"]), (&90.into(), &20.into()));
    let is_red = |cell: &Value| cell["grapheme"] == "r" && cell["style"]["fg"] != "default";
    let cells = frame["cells"].as_array().unwrap();
    let cell = cells.iter().find(|cell| cell["grapheme"] == "r").unwrap();
    assert!(cells.iter().any(is_red), "{cell}");
    let plain = phux(&server, &drawn);
    let mut lines = plain.out.lines();
    let row = lines.find(|line| line.contains("red"));
    assert!(row.is_some_and(|row| row.contains("beside")), "{plain:?}");
    assert_eq!(size(), had);

    let gone = phux(&server, &["snapshot", "--rendered", "--json", "gone"]);
    assert_eq!(gone.refusal().0, "no_such_target");
}

#[test]
fn a_snapshot_reads_what_ended_and_is_kept() {
    let server = Server::new();
    phux(&server, &["new", "--json", "--empty", "-s", "work"]).json();
    let program = "seq 1 123; printf '\\033[32mkept\\033[0m'";
    let args = ["spawn", "--retain", "--session", "work", "--"];
    let made = phux(&server, &[&args[..], &["/bin/sh", "-c", program]].concat());
    let at = made.out.trim();
    let ended = phux(&server, &["resource", "wait", "--json", at]).json();
    assert_eq!(ended["outcome"], "exited", "{ended}");
    let screen = phux(&server, &["snapshot", "--json", at]).json();
    assert!(screen["lines"].to_string().contains("kept"), "{screen}");
    let older = phux(&server, &["snapshot", "--json", "--scrollback=2", at]).json();
    assert_eq!(
        older["scrollback"],
        serde_json::json!(["99", "100"]),
        "{older}"
    );
    let page = phux(&server, &["snapshot", "--json", "--format", "html", at]);
    // A server may say that it has no more than the text.
    let has_page = page.out.contains("kept") || page.err.contains("its program is gone");
    assert!(has_page, "{page:?}");
    let drawn = phux(&server, &["snapshot", "--rendered", at]);
    let is_drawn = drawn.out.contains("\n122\n") && drawn.out.contains("This ended.");
    assert!(is_drawn, "{drawn:?}");
}

#[test]
fn a_terminal_is_no_document() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let out = phux(&server, &["snapshot", "--json", "--out", "file", &at]);
    assert_eq!(out.refusal().0, "usage_error");
    assert!(!server.home.path().join("file").exists());
    let since = phux(&server, &["snapshot", "--json", "--since-agent", &at]);
    assert_eq!(since.refusal().0, "no_agent_record");
}

/// What a file brings is there and does not run, until someone wants it to.
#[test]
fn an_archive_brings_its_sessions_to_another_server() {
    let server = Server::new();
    let at = with(&server, "work", &["sh", "-c", "cd /; echo here; exec cat"]);
    let args = [
        "spawn", "--json", "--target", &at, "--split", "vertical", "--",
    ];
    phux(&server, &[&args[..], &["cat"]].concat()).json();
    phux(&server, &["new", "--json", "--empty", "-s", "empty"]).json();
    // What it writes is seen before the folder that it went to.
    let printed = until("it is in /", || {
        let printed = phux(&server, &["archive", "export"]).json();
        let sessions = printed["sessions"].as_array()?;
        let work = sessions.iter().find(|one| one["name"] == "work")?;
        let panes = work["windows"][0]["panes"].as_array()?;
        let is_there = panes.iter().any(|pane| pane["cwd"] == "/");
        is_there.then_some(printed)
    });
    let saved = phux(&server, &["archive", "export", "--output", "all.json"]);
    assert_eq!((saved.code, saved.out.as_str()), (Some(0), ""), "{saved:?}");
    let file = server.home.path().join("all.json");
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), printed);
    let sessions = printed["sessions"].as_array().unwrap();
    let work = sessions.iter().find(|one| one["name"] == "work").unwrap();
    let window = &work["windows"][0];
    assert_eq!(window["panes"].as_array().unwrap().len(), 2, "{printed}");
    assert_eq!(window["layout"]["ratio"], 0.5, "{printed}");
    assert!(!text.contains("exec cat"), "what runs is private");

    let same = phux(&server, &["archive", "import", "all.json"]).json();
    assert_eq!(same["restored"], serde_json::json!([]));
    assert_eq!(same["skipped_existing"].as_array().unwrap().len(), 2);

    let other = Server::new();
    let file = file.to_str().unwrap();
    let brought = phux(&other, &["archive", "import", "--json", file]).json();
    assert_eq!(brought["restored"].as_array().unwrap().len(), 2);
    let listed = phux(&other, &["ls", "--json", "work"]).json();
    let blocks = listed["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 2, "{listed}");
    let sleeps = |block: &Value| block["state"] == "not_started";
    assert!(blocks.iter().all(sleeps), "{listed}");
    let started = phux(&other, &["restore", "-v"]);
    assert_eq!(started.code, Some(0), "{started:?}");
    assert!(
        started.out.starts_with("relaunched 2 panes\n"),
        "{started:?}"
    );
    let again = phux(&other, &["archive", "export"]).json();
    let layout = |archive: &Value| {
        let sessions = archive["sessions"].as_array().unwrap();
        let work = sessions.iter().find(|one| one["name"] == "work").unwrap();
        work["windows"][0]["layout"].clone()
    };
    assert_eq!(layout(&again), layout(&printed));
}

#[test]
fn an_archive_that_is_none_is_refused() {
    let server = Server::new();
    let none = phux(&server, &["archive", "import", "none.json"]);
    assert_eq!((none.code, none.out.as_str()), (Some(1), ""), "{none:?}");
    let agent = r#"{"schema_version": 3, "sessions": [{"name": "old", "windows": [{"name": "",
        "panes": [{"cwd": "/", "agent_session":
            {"plugin_id": "a", "integration_id": "b", "native_id": "c"}}]}]}]}"#;
    std::fs::write(server.home.path().join("old.json"), agent).unwrap();
    let brought = phux(&server, &["archive", "import", "old.json"]).json();
    assert_eq!(brought["restored"][0], "old");
    assert_eq!(brought["warnings"][0]["session"], "old");
}

/// Shells start again, and what ran a command waits for a person.
#[test]
fn what_a_restart_ended_is_started_again() {
    let home = tempfile::tempdir().unwrap();
    configure(
        home.path(),
        "[defaults]\nshell = \"/bin/sh\"\n[restore]\non-start = false\n",
    )
    .unwrap();
    let mut server = Server::at(home);
    let shell = phux(&server, &["new", "--json", "-s", "work"]).json();
    let shell = format!("@{}", shell["terminal_id"]);
    let args = [
        "spawn", "--json", "--target", &shell, "--split", "vertical", "--",
    ];
    let command = phux(&server, &[&args[..], &["cat"]].concat()).json();
    server.restart();
    let ended = phux(&server, &["ls", "--json", "work"]).json();
    let ended = ended["blocks"].as_array().unwrap().iter();
    assert!(ended.clone().all(|block| block["state"] == "ended"));

    let gone = phux(&server, &["restore", "--json", "gone"]);
    assert_eq!(gone.refusal().0, "no_such_target");
    let dry = phux(&server, &["restore", "--dry-run"]);
    assert!(
        dry.out.starts_with("would relaunch 1 of 2 panes\n"),
        "{dry:?}"
    );

    let restored = phux(&server, &["restore", "--json"]);
    assert_eq!(restored.code, Some(2), "{restored:?}");
    let restored: Value = serde_json::from_str(&restored.out).unwrap();
    let all = restored["restored"].as_array().unwrap();
    let of = |result: &str| all.iter().find(|one| one["result"] == result).unwrap();
    assert_eq!(all.len(), 2, "{restored}");
    assert_eq!(of("relaunched")["terminal_id"], shell.as_str());
    let why = of("refused")["message"].to_string();
    let command = format!("@{} ", command["terminal_id"]);
    assert!(why.contains(&command), "{why}");
    let typed = phux(&server, &["send-keys", &shell, "echo $((40+2))", "Enter"]);
    assert_eq!(typed.code, Some(0), "{typed:?}");
    shows(&server, &shell, "42");

    let plain = phux(&server, &["restore", "work"]);
    assert_eq!(plain.code, Some(2), "{plain:?}");
    assert!(
        plain.out.starts_with("relaunched 0 of 1 pane in work\n"),
        "{plain:?}"
    );
    phux(&server, &["kill", "--yes", command.trim()]);
    let none = phux(&server, &["restore"]);
    assert_eq!(none.code, Some(0), "{none:?}");
    assert!(none.out.starts_with("Nothing to restore"), "{none:?}");
}

/// It is not kept over a restart, and that is said in words, whatever is
/// asked for.
#[test]
fn what_is_left_of_nothing_is_said() {
    let mut server = Server::new();
    phux(&server, &["new", "--json", "--empty", "-s", "work"]).json();
    let args = ["spawn", "--retain", "--session", "work", "--", "echo", "hi"];
    let made = phux(&server, &args);
    let at = made.out.trim();
    phux(&server, &["resource", "wait", at]);
    server.restart();
    for verb in [
        &["snapshot", at][..],
        &["rec", "-o", "a.cast", at],
        &["send-keys", at, "hi"],
    ] {
        let said = phux(&server, verb);
        assert_ne!(said.code, Some(0), "{said:?}");
        for part in ["it has ended", "`phux relaunch --help`"] {
            assert!(said.err.contains(part), "{said:?}");
        }
    }
}
