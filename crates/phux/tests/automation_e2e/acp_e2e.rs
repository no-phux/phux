//! Real CLI, daemon, durable guardian and official Rust ACP connection.
use crate::common;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

fn document(server: &common::ServerGuard, args: &[&str]) -> Value {
    serde_json::from_str(&server.success(args)).unwrap()
}
fn await_value(read: impl FnMut() -> Value, want: impl Fn(&Value) -> bool) -> Value {
    common::await_value("ACP state", Duration::from_secs(30), read, want)
}
fn log(server: &common::ServerGuard, agent: &str) -> Value {
    let (code, stdout, stderr) = server.run(&["agent", "log", agent, "--json"]);
    assert_eq!(
        code,
        0,
        "{stderr}; resources={:?}; guardian={:?}",
        server.run(&["ls", "--json"]),
        server.run(&["snapshot", "@2"])
    );
    serde_json::from_str(&stdout).unwrap()
}
fn latest_view(log: &Value) -> Value {
    log["records"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find_map(|row| {
            let update = &row["data"]["update"];
            (update["type"] == "view").then(|| update["view"].clone())
        })
        .unwrap_or(Value::Null)
}
fn command(
    server: &common::ServerGuard,
    agent: &str,
    activation: &str,
    id: u64,
    intent: &Value,
) -> Value {
    let (status, stdout, stderr) = server.run(&[
        "agent",
        "native-command",
        agent,
        "--activation",
        activation,
        "--operation-id",
        &id.to_string(),
        "--intent",
        &intent.to_string(),
        "--json",
    ]);
    assert!([0, 2].contains(&status), "native command: {stderr}");
    serde_json::from_str(&stdout)
        .unwrap_or_else(|_| panic!("native receipt missing: {stdout} {stderr}"))
}
fn await_view(server: &common::ServerGuard, agent: &str, want: impl Fn(&Value) -> bool) -> Value {
    await_value(|| latest_view(&log(server, agent)), want)
}
fn asking(view: &Value) -> bool {
    view["questions"].as_array().is_some_and(|q| !q.is_empty())
}

#[test]
#[ignore = "real isolated daemon and ACP peer; run via just e2e"]
fn cli_current_questions_and_exact_receipt_across_connections() {
    let root = tempfile::tempdir().unwrap();
    let ledger = root.path().join("peer.jsonl");
    let server = common::ServerGuard::start("exactq");
    profile(&server, root.path(), &ledger);
    let spawned = document(
        &server,
        &["launch", "--acp", "peer", "--session", "work", "--json"],
    );
    let agent = spawned["agent_session_id"].as_str().unwrap();
    let activation = spawned["activation"].as_str().unwrap();
    await_view(&server, agent, |view| view["connected"] == true);
    command(
        &server,
        agent,
        activation,
        90,
        &json!({"type":"prompt","text":"permission"}),
    );
    let current = await_value(|| document(&server, &["agent", "questions", agent]), asking);
    let target = format!(
        "{}/^{}",
        current["authority"].as_str().unwrap(),
        current["resource"].as_str().unwrap()
    );
    assert_eq!(document(&server, &["agent", "questions", &target]), current);
    let question = &current["questions"][0];
    assert_eq!(question["type"], "provider");
    assert_eq!(question["reference"]["activation"], activation);
    let guardian = format!("@{}", spawned["terminal_id"]);
    assert_eq!(
        document(&server, &["agent", "questions", &guardian])["questions"],
        json!([])
    );
    server.success(&["upgrade"]);
    await_value(
        || {
            let (status, output, _) = server.run(&["agent", "questions", &target]);
            if status == 0 {
                serde_json::from_str(&output).unwrap()
            } else {
                Value::Null
            }
        },
        |reconnected| reconnected == &current,
    );

    let reference = &question["reference"];
    assert_stale_question_refused(&server, reference);
    let operation = "18446744073709551615";
    let answer =
        json!({"question":reference,"operation_id":operation,"response":{"option_id":"deny-once"}});
    let sent = document(
        &server,
        &[
            "agent",
            "respond-question",
            "--request-json",
            &answer.to_string(),
        ],
    );
    assert_eq!(sent["disposition"], "queued");
    assert_eq!(sent["awaiting_dispatch"], false);
    await_value(
        || document(&server, &["agent", "questions", &target]),
        |q| q["questions"] == json!([]),
    );
    let receipt = document(
        &server,
        &[
            "agent",
            "question-receipt",
            "--question-json",
            &reference.to_string(),
            "--operation-id",
            operation,
        ],
    );
    assert_eq!(receipt, sent);
    let (missing, stdout, _) = server.run(&[
        "agent",
        "question-receipt",
        "--question-json",
        &reference.to_string(),
        "--operation-id",
        "111",
    ]);
    assert_eq!(missing, 3);
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["disposition"],
        "unknown"
    );
    let calls = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(count(&calls, "\"method\": \"session/prompt\""), 1);
    assert_worker_is_in_pane(&calls, &guardian);
    await_value(
        || log(&server, agent),
        |log| log.to_string().contains("peer result: deny-once"),
    );
}

/// The worker's own `phux whoami`: its guardian's pane, over the delegated
/// socket.
fn assert_worker_is_in_pane(calls: &str, guardian: &str) {
    let who = calls
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|event| event["whoami"].is_string())
        .unwrap();
    let record: Value =
        serde_json::from_str(who["whoami"].as_str().unwrap()).unwrap_or_else(|_| panic!("{who}"));
    assert_eq!(record["pane"], guardian, "{who}");
}

fn assert_stale_question_refused(server: &common::ServerGuard, reference: &Value) {
    let mut changed = reference.clone();
    changed["revision"] = json!("0".repeat(64));
    let stale =
        json!({"question":changed,"operation_id":"99","response":{"option_id":"allow-once"}});
    let (status, stdout, stderr) = server.run(&[
        "agent",
        "respond-question",
        "--request-json",
        &stale.to_string(),
    ]);
    assert_eq!(status, 1, "{stderr}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["disposition"],
        "refused"
    );
}

fn count(text: &str, needle: &str) -> usize {
    text.lines().filter(|line| line.contains(needle)).count()
}
fn profile(server: &common::ServerGuard, root: &Path, ledger: &Path) {
    profile_mode(server, root, ledger, true);
}
fn profile_mode(server: &common::ServerGuard, root: &Path, ledger: &Path, load_supported: bool) {
    let plugin = root.join("plugin");
    std::fs::create_dir_all(plugin.join("integrations")).unwrap();
    std::fs::write(
        plugin.join("phux-plugin.toml"),
        "id = 'test.acp'\nname = 'ACP proof'\nversion = '1.0.0'\nmin_phux_version = '0.0.2'\n",
    )
    .unwrap();
    let peer = crate::runner::manifest_dir().join("tests/fixtures/acp_peer.py");
    std::fs::write(plugin.join("integrations/peer.toml"), format!("id = 'peer'\n[acp]\nprovider = 'peer'\ncommand = ['python3', {:?}, {:?}, {:?}]\nrequired_executables = ['python3']\n", peer.display().to_string(), ledger.display().to_string(), if load_supported { "load" } else { "no-load" })).unwrap();
    let config = server.xdg.config.join("phux");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        format!(
            "[[plugins]]\nmanifest = {:?}\nenabled = true\n",
            plugin.join("phux-plugin.toml").display().to_string()
        ),
    )
    .unwrap();
}

#[test]
#[ignore = "real isolated daemon and ACP peer; run via just e2e"]
fn cli_acp_permissions_stream_reconnect_and_same_worker_upgrade() {
    let root = tempfile::tempdir().unwrap();
    let ledger = root.path().join("peer.jsonl");
    let server = common::ServerGuard::start("acp");
    profile(&server, root.path(), &ledger);
    let listed = document(&server, &["launch", "--acp", "--list", "--json"]);
    assert!(listed.to_string().contains("peer"));
    let spawned = document(
        &server,
        &["launch", "--acp", "peer", "--session", "work", "--json"],
    );
    let agent = spawned["agent_session_id"].as_str().unwrap();
    let activation = spawned["activation"].as_str().unwrap();
    let view = await_value(
        || {
            let events = log(&server, agent);
            let view = latest_view(&events);
            assert!(
                view["provider_session_id"].is_null() || view["connected"] == true,
                "ACP closed during startup: {events}; guardian={:?}",
                server.run(&["snapshot", "@2"])
            );
            view
        },
        |view| view["connected"] == true,
    );
    assert_eq!(view["provider_session_id"], "peer-stable-session");
    assert_eq!(view["capabilities"]["follow_up"], false);
    permission_rounds(&server, agent, activation);
    // A new CLI connection observes the same activation; upgrade must retain the
    // very same external worker, not reconstruct an ACP client or replay prompts.
    let before = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(count(&before, "started"), 1);
    let turn = upgrade_and_cancel(&server, agent, activation);
    let after = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(count(&after, "started"), 1);
    assert!(!after.contains("\"private_binding\": true"));
    assert_eq!(count(&after, "\"method\": \"initialize\""), 1);
    assert_eq!(count(&after, "\"method\": \"session/prompt\""), 4);
    let duplicate = command(
        &server,
        agent,
        activation,
        41,
        &json!({"type":"interrupt","turn_id":turn}),
    );
    assert_eq!(duplicate["result"]["disposition"], "queued");
    let stale = command(
        &server,
        agent,
        "stale-activation",
        50,
        &json!({"type":"prompt","text":"never send"}),
    );
    assert_eq!(stale["result"]["disposition"], "refused");
    assert!(
        after.contains("-32601"),
        "unsupported callbacks must fail explicitly: {after}"
    );
    server.success(&["kill", agent, "--yes"]);
}

#[test]
#[ignore = "real isolated daemon and ACP peer; run via just e2e"]
fn cli_acp_transport_loss_is_unknown_and_never_replays_prompt() {
    let root = tempfile::tempdir().unwrap();
    let ledger = root.path().join("peer.jsonl");
    let server = common::ServerGuard::start("acploss");
    profile(&server, root.path(), &ledger);
    let spawned = document(
        &server,
        &["launch", "--acp", "peer", "--session", "work", "--json"],
    );
    let agent = spawned["agent_session_id"].as_str().unwrap();
    let activation = spawned["activation"].as_str().unwrap();
    await_view(&server, agent, |view| view["connected"] == true);
    let intent = json!({"type":"prompt","text":"disconnect"});
    command(&server, agent, activation, 90, &intent);
    await_view(&server, agent, |view| view["connected"] == false);
    let receipt = command(&server, agent, activation, 90, &intent);
    assert_eq!(receipt["result"]["disposition"], "unknown");
    let calls = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(count(&calls, "\"method\": \"session/prompt\""), 1);
}

fn upgrade_and_cancel(server: &common::ServerGuard, agent: &str, activation: &str) -> String {
    server.success(&["upgrade"]);
    let view = await_view(server, agent, |view| view["connected"] == true);
    assert_eq!(view["activation"], activation);
    command(
        server,
        agent,
        activation,
        40,
        &json!({"type":"prompt","text":"hold"}),
    );
    let view = await_view(server, agent, asking);
    let turn = view["turn_id"].as_str().unwrap();
    let stopped = command(
        server,
        agent,
        activation,
        41,
        &json!({"type":"interrupt","turn_id":turn}),
    );
    assert_eq!(stopped["result"]["disposition"], "queued");
    await_view(server, agent, |view| {
        view["turn_id"].is_null() && view["questions"].as_array().is_some_and(Vec::is_empty)
    });
    turn.to_owned()
}

fn permission_rounds(server: &common::ServerGuard, agent: &str, activation: &str) {
    for (id, response, expected) in [
        (10, json!({"option_id":"allow-once"}), "allow-once"),
        (20, json!({"option_id":"deny-once"}), "deny-once"),
        (30, json!({"cancelled":true}), "cancelled"),
    ] {
        let receipt = command(
            server,
            agent,
            activation,
            id,
            &json!({"type":"prompt","text":"permission"}),
        );
        assert!(matches!(
            receipt["result"]["disposition"].as_str(),
            Some("queued" | "completed")
        ));
        let question_view = await_view(server, agent, asking);
        let question_id = question_view["questions"][0]["id"].as_str().unwrap();
        let intent = json!({"type":"answer","question_id":question_id,"response":response});
        let answers = std::thread::scope(|scope| {
            let first = scope.spawn(|| command(server, agent, activation, id + 1, &intent));
            let second = scope.spawn(|| command(server, agent, activation, id + 2, &intent));
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert_eq!(
            answers
                .iter()
                .filter(|answer| answer["result"]["disposition"] == "queued")
                .count(),
            1
        );
        assert_eq!(
            answers
                .iter()
                .filter(|answer| answer["result"]["disposition"] == "refused")
                .count(),
            1
        );
        let rows = await_value(
            || log(server, agent),
            |log| {
                log.to_string()
                    .contains(&format!("peer result: {expected}"))
            },
        );
        assert!(rows.to_string().contains("inert tool"));
        await_view(server, agent, |view| view["turn_id"].is_null());
    }
}

fn restored_agent(server: &common::ServerGuard) -> String {
    let listed = await_value(
        || document(server, &["ls", "--json"]),
        |doc| {
            doc["resources"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["kind"] == "agent_session"))
        },
    );
    listed["resources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == "agent_session")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// `phux restore work` on a host with no current template for the archived
/// ACP recipe: refused with the exact review command, and the peer is never
/// started again. Returns the key the review command names.
fn restore_refuses_untrusted_peer(dest: &common::ServerGuard, ledger: &Path) -> String {
    let (code, stdout, stderr) = dest.run(&["restore", "work"]);
    assert_eq!(
        code, 2,
        "an untrusted ACP recipe must be refused: {stdout} {stderr}"
    );
    assert!(
        stdout.contains("refused: phux won't start this saved agent again until you approve it"),
        "{stdout}"
    );
    let calls = std::fs::read_to_string(ledger).unwrap();
    assert_eq!(count(&calls, "\"method\": \"session/new\""), 1, "{calls}");
    assert_eq!(count(&calls, "\"method\": \"session/load\""), 0, "{calls}");
    stdout
        .lines()
        .find_map(|line| {
            line.split_once("review and approve it: phux relaunch ")?
                .1
                .strip_suffix(" --approve-raw")
        })
        .unwrap_or_else(|| panic!("restore must name the exact review command: {stdout}"))
        .to_owned()
}

#[test]
#[ignore = "real isolated daemon and ACP peer; run via just e2e"]
fn cli_acp_archive_load_is_capability_gated_and_history_is_finalized() {
    for supports_load in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let ledger = root.path().join("peer.jsonl");
        let archive = root.path().join("archive.json");
        let source = common::ServerGuard::start("acpload");
        profile_mode(&source, root.path(), &ledger, supports_load);
        let spawned = document(
            &source,
            &["launch", "--acp", "peer", "--session", "work", "--json"],
        );
        let source_agent = spawned["agent_session_id"].as_str().unwrap();
        await_view(&source, source_agent, |view| view["connected"] == true);
        source.success(&["archive", "export", "--output", archive.to_str().unwrap()]);
        let saved = std::fs::read_to_string(&archive).unwrap();
        assert!(saved.contains("peer-stable-session"));
        assert!(!saved.contains("PHUX_NATIVE_BINDING"));
        drop(source);
        let dest = common::raw_review::hermetic_server(
            common::ServerGuard::builder("acpload").session("destination"),
        )
        .start();
        dest.success(&["archive", "import", archive.to_str().unwrap()]);
        let key = restore_refuses_untrusted_peer(&dest, &ledger);
        if supports_load {
            // The destination host's own current template admits the resume.
            profile_mode(&dest, root.path(), &ledger, supports_load);
            dest.success(&["restore", "work"]);
        } else {
            // Without one, only the exact local-owner review of the recipe does.
            common::raw_review::approve(&dest.socket, &key);
        }
        let agent = restored_agent(&dest);
        if supports_load {
            let view = await_view(&dest, &agent, |view| view["connected"] == true);
            assert_eq!(view["provider_session_id"], "peer-stable-session");
            let activation = view["activation"].as_str().unwrap();
            command(
                &dest,
                &agent,
                activation,
                70,
                &json!({"type":"prompt","text":"resumed"}),
            );
            let view = await_view(&dest, &agent, asking);
            let question = view["questions"][0]["id"].as_str().unwrap();
            command(
                &dest,
                &agent,
                activation,
                71,
                &json!({"type":"answer","question_id":question,"response":{"option_id":"deny-once"}}),
            );
            let events = await_value(
                || log(&dest, &agent),
                |log| log.to_string().contains("peer result: deny-once"),
            );
            assert!(events.to_string().contains("historical assistant"));
            assert!(!events.to_string().contains("historical assistantstreamed"));
        } else {
            await_value(
                || log(&dest, &agent),
                |log| log.to_string().contains("does not advertise session/load"),
            );
        }
        let calls = std::fs::read_to_string(&ledger).unwrap();
        assert_eq!(count(&calls, "\"method\": \"session/new\""), 1);
        assert_eq!(
            count(&calls, "\"method\": \"session/load\""),
            usize::from(supports_load)
        );
    }
}
