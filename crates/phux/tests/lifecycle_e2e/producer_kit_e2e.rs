//! phux-wcjrl.2: the producer kit's CLI contract. `phux agent doc serve`
//! publishes each stdin line, prints each viewer intent as a JSON line,
//! and re-adopts its document across a graceful upgrade; `phux agent doc
//! folder` lists a directory and opens a subdirectory on `navigate`.

use crate::common;

use std::io::{BufReader, Write as _};
use std::process::Stdio;
use std::time::Duration;

use common::ServerGuard;

const SESSION: &str = "work";

fn ok(server: &ServerGuard, args: &[&str]) -> bool {
    server
        .cmd(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn snapshot(server: &ServerGuard, doc: &str) -> String {
    let out = server
        .cmd(&["agent", "doc", "snapshot", doc])
        .stderr(Stdio::null())
        .output()
        .expect("doc snapshot");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn json_line(reader: &mut impl std::io::BufRead) -> serde_json::Value {
    let mut line = String::new();
    reader.read_line(&mut line).expect("a JSON line");
    serde_json::from_str(&line).unwrap_or_else(|_| panic!("JSON line: {line:?}"))
}

fn started(name: &str) -> ServerGuard {
    let server = ServerGuard::builder(name)
        .seed_command("exec sleep 600")
        .start();
    assert!(common::eventually(Duration::from_secs(10), || ok(
        &server,
        &["ls"]
    )));
    server
}

#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn serve_publishes_lines_relays_intents_and_readopts_across_upgrade() {
    let server = started("prodkit");
    let mut serve = server
        .cmd(&[
            "agent",
            "doc",
            "serve",
            "--type",
            "text/markdown",
            "--name",
            "kit",
            "--pane",
            SESSION,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("doc serve");
    let mut stdin = serve.stdin.take().unwrap();
    let mut stdout = BufReader::new(serve.stdout.take().unwrap());
    let opened = json_line(&mut stdout);
    assert_eq!(opened["event"], "opened");
    let doc = opened["resource"].as_str().expect("resource").to_owned();

    writeln!(stdin, r#"{{"text": "first"}}"#).unwrap();
    assert!(common::eventually(Duration::from_secs(10), || snapshot(
        &server, &doc
    ) == "first\n"));
    assert!(ok(&server, &["agent", "page", "navigate", &doc, "next"]));
    let input = json_line(&mut stdout);
    assert_eq!(
        (input["event"].as_str(), input["intent"].as_str()),
        (Some("input"), Some("navigate"))
    );
    assert_eq!(input["url"], "next");

    let pid = server.pid();
    assert!(ok(&server, &["upgrade"]), "`phux upgrade` should ack");
    assert!(common::eventually(
        Duration::from_secs(15),
        || common::process_exists(pid) && ok(&server, &["ls"])
    ));
    writeln!(stdin, r#"{{"base64": "c2Vjb25k"}}"#).unwrap();
    assert!(common::eventually(Duration::from_secs(20), || snapshot(
        &server, &doc
    ) == "second\n"));
    assert!(ok(&server, &["agent", "page", "key", &doc, "Enter"]));
    let input = json_line(&mut stdout);
    assert_eq!(
        (input["intent"].as_str(), input["key"].as_str()),
        (Some("key"), Some("Enter"))
    );

    drop(stdin);
    assert!(serve.wait().unwrap().success(), "stdin's end ends serve");
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn folder_lists_a_directory_and_navigates_into_a_subdirectory() {
    let server = started("prodfold");
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("inner")).unwrap();
    std::fs::write(dir.path().join("top.txt"), b"hi").unwrap();
    let mut folder = server
        .cmd(&[
            "agent",
            "doc",
            "folder",
            "--pane",
            SESSION,
            "--interval",
            "1",
        ])
        .arg(dir.path())
        .stdout(Stdio::piped())
        .spawn()
        .expect("doc folder");
    let opened = json_line(&mut BufReader::new(folder.stdout.take().unwrap()));
    let doc = opened["resource"].as_str().expect("resource").to_owned();
    assert!(common::eventually(Duration::from_secs(10), || {
        let listing = snapshot(&server, &doc);
        listing.contains("| inner/ |") && listing.contains("| top.txt | 2 B |")
    }));
    std::fs::write(dir.path().join("inner/deep.txt"), b"x").unwrap();
    assert!(ok(&server, &["agent", "page", "navigate", &doc, "inner"]));
    assert!(common::eventually(Duration::from_secs(10), || snapshot(
        &server, &doc
    )
    .contains("| deep.txt |")));
    folder.kill().ok();
    folder.wait().ok();
}

/// `phux new -s producer-notes` is a person's session, not a standing one, so
/// it keeps running. A configured producer is still recognized by the server
/// an upgrade starts, which stops it once its entry is removed.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn only_configured_producers_are_stopped_even_after_an_upgrade() {
    const WAIT: Duration = Duration::from_secs(20);
    let builder = ServerGuard::builder("prodown")
        .isolated_home()
        .seed_command("exec sleep 600");
    let config = builder.home().root().join("config/phux/config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let entry = "[[producers]]\nname = \"feed\"\ncommand = [\"/bin/sleep\", \"600\"]\n";
    std::fs::write(&config, entry).unwrap();
    let server = builder.start();
    let lists = |name: &str| {
        let ls = server.json(&["ls", "--json"]);
        let sessions = ls["sessions"].as_array().cloned().unwrap_or_default();
        sessions.iter().any(|session| session["name"] == name)
    };
    assert!(common::eventually(WAIT, || lists("producer-feed")));
    let notes = server.json(&["new", "--json", "-s", "producer-notes"]);
    let notes = format!("@{}", notes["terminal_id"]);

    server.upgrade();
    std::thread::sleep(Duration::from_secs(5));
    assert!(lists("producer-feed"), "the upgrade carries it");
    std::fs::write(&config, "").unwrap();
    server.success(&["config", "reload"]);
    assert!(
        common::eventually(WAIT, || !lists("producer-feed")),
        "the removed entry's session closes"
    );
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(server.run(&["snapshot", &notes]).0, 0, "theirs runs on");
}

/// An entry edited before the server stops and starts, restarts, upgrades, or
/// after that reloads, runs its new command, and the old one is gone.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn an_edited_producer_runs_its_new_command_after_any_restart() {
    const WAIT: Duration = Duration::from_secs(20);
    let dir = common::socket_dir();
    let socket = dir.path().join("phux.sock");
    let log = dir.path().join("runs");
    let config = common::isolated_xdg().config.join("phux/config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let write = |run: &str| {
        let script = format!("echo {run} $$ >> {}; exec sleep 600", log.display());
        let entry = format!(
            "[[producers]]\nname = \"feed\"\ncommand = [\"/bin/sh\", \"-c\", \"{script}\"]\n"
        );
        std::fs::write(&config, entry).unwrap();
    };
    let phux = |args: &[&str]| common::backstopped(&socket, args).ok();
    let pid_of = |run: &str| {
        common::until(WAIT, || {
            let runs = std::fs::read_to_string(&log).ok()?;
            let line = runs.lines().find_map(|line| line.strip_prefix(run))?;
            line.trim().parse::<u32>().ok()
        })
    };

    write("first");
    let _server = common::AutoSpawnedServer::new(crate::runner::phux_bin(), socket.clone());
    phux(&["new", "--json", "-s", "work"]);
    let mut old = pid_of("first").expect("the producer starts");
    for (run, steps) in [
        (
            "cold",
            &[&["kill", "--server"][..], &["new", "--json", "-s", "again"]][..],
        ),
        ("restart", &[&["server", "restart"]]),
        ("upgrade", &[&["upgrade"]]),
        ("reload", &[&["config", "reload"]]),
    ] {
        if run == "reload" {
            // Its server recognizes a pane it didn't start.
            phux(&["upgrade"]);
        }
        write(run);
        for step in steps {
            phux(step);
        }
        let new = pid_of(run).unwrap_or_else(|| panic!("{run}: the edited command never ran"));
        assert!(
            common::eventually(WAIT, || !common::process_exists(old)),
            "{run}: the old command still runs"
        );
        old = new;
    }
    std::fs::write(&config, "").unwrap();
    phux(&["config", "reload"]);
    assert!(common::eventually(WAIT, || !common::process_exists(old)));
}

/// A reload that leaves an entry as it was says so, and names the session in
/// its way. Once that is gone the same reload applies it.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_reload_says_which_producers_it_could_not_apply() {
    let server = ServerGuard::builder("prodsay").isolated_home().start();
    let config = server
        .isolated_home()
        .root()
        .join("config/phux/config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let entry = |name: &str, command: &str| {
        format!("[[producers]]\nname = \"{name}\"\ncommand = [{command}]\n")
    };
    let sleep = r#""/bin/sleep", "600""#;
    let entries = [
        entry("feed", sleep),
        entry("tv", sleep),
        entry("none", r#""""#),
    ];
    server.success(&["new", "--json", "-s", "producer-feed"]);
    std::fs::write(&config, entries.concat()).unwrap();

    let told = server.json(&["config", "reload", "--json"]);
    assert_eq!(told["applied"], false, "{told}");
    let kept = told["not_applied"].as_array().expect("not_applied");
    let names = |name: &str| kept.iter().any(|k| k.as_str().unwrap().starts_with(name));
    assert!(
        names("producer-feed: ") && names("producer-none: "),
        "{told}"
    );
    assert!(!names("producer-tv"), "{told}");
    assert_eq!(told["lines"].as_array().unwrap().len(), 3, "{told}");

    server.success(&["rename", "producer-feed", "mine"]);
    std::fs::write(&config, entries[..2].concat()).unwrap();
    let told = server.json(&["config", "reload", "--json"]);
    assert_eq!(told["applied"], true, "{told}");
    assert_eq!(told["not_applied"], serde_json::json!([]), "{told}");
}
