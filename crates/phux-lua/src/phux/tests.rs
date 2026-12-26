//! `PhuxHost` against a real in-process phux server.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;
use crate::host::{EventSink, HostEvent};
use crate::runtime::Inbox;

const DEADLINE: Duration = Duration::from_secs(20);

/// A server on its own thread, stopped on drop.
struct Server {
    socket: PathBuf,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    _dir: tempfile::TempDir,
}

impl Server {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("phux.sock");
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let at = socket.clone();
        let thread = std::thread::spawn(move || {
            phux_server_testkit::run_local(async move {
                let (shutdown, server) = phux_server_testkit::SpawnedServer::builder()
                    .pty()
                    .spawn_at(at);
                let _ = stopped.await;
                phux_server_testkit::join_after_shutdown(shutdown, server).await;
            });
        });
        Self {
            socket,
            stop: Some(stop),
            thread: Some(thread),
            _dir: dir,
        }
    }

    fn host(&self) -> PhuxHost {
        let start = Instant::now();
        loop {
            match PhuxHost::connect(&self.socket) {
                Ok(host) => return host,
                Err(error) if start.elapsed() > DEADLINE => panic!("no server: {error}"),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn args(value: Value) -> Args {
    match value {
        Value::Object(map) => map,
        other => panic!("not a table: {other}"),
    }
}

fn call(host: &PhuxHost, method: &str, value: Value) -> Value {
    host.call(method, args(value))
        .unwrap_or_else(|error| panic!("{method}: {error}"))
}

/// Calls until `done` accepts the answer.
fn eventually(
    host: &PhuxHost,
    method: &str,
    value: &Value,
    done: impl Fn(&Value) -> bool,
) -> Value {
    let start = Instant::now();
    loop {
        let answer = call(host, method, value.clone());
        if done(&answer) {
            return answer;
        }
        assert!(
            start.elapsed() < DEADLINE,
            "{method} never matched: {answer}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The next event named `name`.
fn next_event(events: &mpsc::Receiver<Inbox>, name: &str) -> HostEvent {
    let start = Instant::now();
    loop {
        let left = DEADLINE.saturating_sub(start.elapsed());
        match events.recv_timeout(left) {
            Ok(Inbox::Event(event)) if event.name == name => return event,
            Ok(_) => {}
            Err(error) => panic!("no {name} event: {error}"),
        }
    }
}

fn sh() -> Value {
    json!({"command": ["/bin/sh"], "cwd": "/"})
}

#[test]
#[allow(clippy::too_many_lines)] // One session, walked end to end against a real server.
fn a_script_creates_splits_types_into_and_reads_a_phux_session() {
    let server = Server::start();
    let host = server.host();
    let (sender, events) = mpsc::channel();
    host.listen(&Listen::All, EventSink::new(sender)).unwrap();

    let created = call(
        &host,
        "session.create",
        json!({"label": "lua-test", "initial_windows": [{
            "window_label": "main",
            "layout": {"block": {"label": "left", "options": sh()}},
        }]}),
    );
    let session = created["session_id"].as_str().unwrap().to_owned();
    let first = created["initial_windows"][0]["block_ids"][0]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(session.starts_with("session:"), "{created}");
    let listed = call(&host, "session.list", json!({}));
    assert!(
        listed["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["session_id"] == session.as_str() && entry["label"] == "lua-test")
    );
    // The name is an id too.
    call(
        &host,
        "session.view",
        json!({"session_id": "session:lua-test"}),
    );

    let split = call(
        &host,
        "session.new_split",
        json!({"session_id": session, "anchor_id": first, "direction": "horizontal",
            "side": "after", "ratio": 0.3,
            "layout": {"block": {"label": "right", "options": sh()}}}),
    );
    let second = split["block_ids"][0].as_str().unwrap().to_owned();
    assert!(
        split["split_ids"][0]
            .as_str()
            .unwrap()
            .starts_with("split:"),
        "{split}"
    );

    let view = call(&host, "session.view", json!({"session_id": session}));
    let window = &view["windows"][0];
    assert_eq!(window["label"], "main", "{view}");
    let root = &window["layers"][0]["layout"]["split"];
    assert_eq!(root["direction"], "horizontal", "{view}");
    assert!(
        (root["ratio"].as_f64().unwrap() - 0.3).abs() < 1e-6,
        "{view}"
    );
    assert_eq!(root["before"]["block_id"], first.as_str());
    assert_eq!(root["after"]["block_id"], second.as_str());

    // A block alone finds its session.
    call(
        &host,
        "com.superlogical.terminal.write",
        json!({"block_id": second, "data": "echo LUA_$((40+2))\r"}),
    );
    eventually(
        &host,
        "com.superlogical.terminal.format",
        &json!({"block_id": second}),
        |answer| answer["content"].as_str().unwrap_or("").contains("LUA_42"),
    );
    assert_eq!(
        host.session_of_block(&second).as_deref(),
        Some(session.as_str())
    );

    let blocks = call(&host, "session.list_blocks", json!({"session_id": session}));
    let labels: Vec<&str> = blocks["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["left", "right"], "{blocks}");

    call(
        &host,
        "session.resize_pane",
        json!({"session_id": session, "direction": "horizontal",
            "before_block_id": first, "after_block_id": second, "ratio": 0.6}),
    );
    let view = call(&host, "session.view", json!({"session_id": session}));
    let ratio = view["windows"][0]["layers"][0]["layout"]["split"]["ratio"]
        .as_f64()
        .unwrap();
    assert!((ratio - 0.6).abs() < 1e-6, "{view}");

    let size = call(
        &host,
        "com.superlogical.terminal.size",
        json!({"block_id": second}),
    );
    assert!(size["columns"].as_u64().is_some(), "{size}");
    let focus = host.call("session.focus_block", args(json!({"session_id": session})));
    assert_eq!(focus.unwrap_err().code, "needs_client");

    let created = next_event(&events, "session_created");
    assert_eq!(created.session_id.as_deref(), Some(session.as_str()));
    let block = next_event(&events, "block_created");
    assert!(block.block_id.is_some());

    call(
        &host,
        "block.close",
        json!({"session_id": session, "block_id": second}),
    );
    let closed = next_event(&events, "block_closed");
    assert_eq!(closed.block_id.as_deref(), Some(second.as_str()));
    call(&host, "session.destroy", json!({"session_id": session}));
    eventually(&host, "session.list", &json!({}), |listed| {
        listed["sessions"]
            .as_array()
            .is_some_and(|sessions| sessions.iter().all(|entry| entry["label"] != "lua-test"))
    });
}

fn block_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn windows_nested_layouts_and_detached_blocks_round_trip() {
    let server = Server::start();
    let host = server.host();
    let created = call(&host, "session.create", json!({"label": "shapes"}));
    let session = created["session_id"].as_str().unwrap().to_owned();

    let window = call(
        &host,
        "session.new_window",
        json!({"session_id": session, "window_label": "grid", "layout": {"split": {
            "direction": "vertical", "ratio": 0.25,
            "before": {"block": {"options": sh()}},
            "after": {"split": {"direction": "horizontal",
                "before": {"block": {"options": sh()}},
                "after": {"block": {"label": "corner", "options": sh()}}}},
        }}}),
    );
    let blocks = block_list(&window["block_ids"]);
    assert_eq!(blocks.len(), 3, "{window}");
    let view = call(&host, "session.view", json!({"session_id": session}));
    let shown = view["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shown| shown["window_id"] == window["window_id"])
        .unwrap_or_else(|| panic!("{view}"));
    assert_eq!(shown["label"], "grid");
    let root = &shown["layers"][0]["layout"]["split"];
    assert_eq!(root["direction"], "vertical", "{view}");
    assert_eq!(root["before"]["block_id"], blocks[0].as_str());
    assert_eq!(root["after"]["split"]["direction"], "horizontal");
    assert_eq!(
        root["after"]["split"]["before"]["block_id"],
        blocks[1].as_str()
    );
    assert_eq!(
        root["after"]["split"]["after"]["block_id"],
        blocks[2].as_str()
    );

    let detached = call(
        &host,
        "session.new_block",
        json!({"session_id": session, "flavor": "com.superlogical.terminal.shell",
            "label": "spare", "options": sh()}),
    );
    let spare = detached["block_id"].as_str().unwrap().to_owned();
    let listed = call(&host, "session.list_blocks", json!({"session_id": session}));
    let entry = listed["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|block| block["block_id"] == spare.as_str())
        .unwrap_or_else(|| panic!("{listed}"))
        .clone();
    assert_eq!(entry["placement"], "detached", "{listed}");
    assert_eq!(entry["label"], "spare");

    let moved = call(
        &host,
        "session.move_block",
        json!({"session_id": session, "block_id": spare, "anchor_block_id": blocks[0],
            "direction": "horizontal", "side": "before"}),
    );
    assert!(moved["created_split_id"].is_string(), "{moved}");
    let view = call(&host, "session.view", json!({"session_id": session}));
    let before = format!("\"before\":{{\"block_id\":\"{spare}\"");
    assert!(view.to_string().contains(&before), "{view}");

    call(
        &host,
        "session.swap_blocks",
        json!({"session_id": session, "block_id": blocks[1], "other_block_id": blocks[2]}),
    );
    call(
        &host,
        "session.set_window_label",
        json!({"session_id": session, "window_id": window["window_id"], "label": "renamed"}),
    );
    call(
        &host,
        "session.set_label",
        json!({"session_id": session, "label": "shapes2"}),
    );
    let view = call(&host, "session.view", json!({"session_id": session}));
    assert_eq!(view["label"], "shapes2", "{view}");
    assert!(view.to_string().contains("\"label\":\"renamed\""), "{view}");
    let resolved = call(
        &host,
        "target.resolve",
        json!({"kinds": ["block"], "queries": ["corner"], "context": {"session_id": session}}),
    );
    assert_eq!(
        resolved["results"][0]["target"]["block_id"],
        blocks[2].as_str(),
        "{resolved}"
    );
    call(&host, "session.destroy", json!({"session_id": session}));
}

#[test]
fn a_missing_server_is_an_error_not_a_hang() {
    let error = PhuxHost::connect(Path::new("/nonexistent/phux.sock")).unwrap_err();
    assert_eq!(error.code, "internal");
}

#[test]
fn lua_process_changed_follows_foreground_changes_on_a_live_pane() {
    let server = Server::start();
    let host = server.host();
    let created = call(
        &host,
        "session.create",
        json!({"label": "lua-process", "initial_windows": [{
            "layout": {"block": {"options": {"command": ["/bin/sh", "-i"], "cwd": "/"}}},
        }]}),
    );
    let session = created["session_id"].as_str().unwrap();
    let block = created["initial_windows"][0]["block_ids"][0]
        .as_str()
        .unwrap();
    eventually(
        &host,
        "com.superlogical.terminal.process",
        &json!({"block_id": block}),
        |process| process["foreground"]["name"] == "sh",
    );

    let (sender, events) = mpsc::channel();
    host.listen(
        &Listen::Sessions(vec![session.to_owned()]),
        EventSink::new(sender),
    )
    .unwrap();
    call(
        &host,
        "com.superlogical.terminal.write",
        json!({"block_id": block, "data": "/bin/sleep 3\n"}),
    );
    let started = next_event(&events, "terminal.process_changed");
    assert_eq!(started.session_id.as_deref(), Some(session));
    assert_eq!(started.block_id.as_deref(), Some(block));
    assert_eq!(started.fields["foreground"]["name"], "sleep");
    let returned = next_event(&events, "terminal.process_changed");
    assert_eq!(returned.fields["foreground"]["name"], "sh");
}

/// A block stacked behind another is placed in its window, and closing the
/// window closes it too. It was the session's only window: the session stays.
#[test]
fn closing_a_window_closes_stacked_blocks() -> Result<(), Box<dyn std::error::Error>> {
    use phux_client::layout::LayoutMutation;
    use phux_client::layout_ops::LayoutOps;

    let server = Server::start();
    let host = server.host();
    let created = call(&host, "session.create", json!({"label": "stack"}));
    let session = created["session_id"].clone();
    let window = call(
        &host,
        "session.new_window",
        json!({"session_id": session, "layout": {"split": {
            "direction": "horizontal",
            "before": {"block": {"options": sh()}},
            "after": {"block": {"options": sh()}},
        }}}),
    );
    let blocks = block_list(&window["block_ids"]);
    let stacked = LayoutMutation::SlotAdd {
        pane: ids::parse_block(&blocks[1])?,
        to: ids::parse_block(&blocks[0])?,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut conn = runtime.block_on(phux_client::attach::connection::Connection::connect(
        &server.socket,
    ))?;
    let (arrangement, tab) = runtime.block_on(async {
        let state = phux_client::state::get_state_on(&mut conn).await?;
        let (snapshot, _) = state.into_parts();
        let named = (snapshot.sessions.iter()).find(|session| session.name == "stack");
        let id = named.ok_or("no session")?.id;
        let mut ops = LayoutOps::new(&mut conn, id, 1);
        ops.mutate(stacked).await?;
        let read = ops.read_arrangement().await?;
        let tab = read.document.groups.first().ok_or("no tab")?.id;
        Ok::<_, Box<dyn std::error::Error>>((read.key, tab))
    })?;
    let close = json!({"session_id": session, "window_id": window["window_id"]});

    // Locked, it refuses whole: no block ends first.
    let lock = phux_client::org::lock_group(&mut conn, arrangement, tab, true);
    runtime.block_on(lock)?;
    let refused = host.call("session.close_window", args(close.clone()));
    assert!(refused.is_err_and(|error| error.to_string().contains("locked")));
    let unlock = phux_client::org::lock_group(&mut conn, arrangement, tab, false);
    runtime.block_on(unlock)?;

    let listing = json!({ "session_id": session });
    let listed = call(&host, "session.list_blocks", listing.clone());
    let hidden = (listed["blocks"].as_array().into_iter().flatten())
        .find(|block| block["block_id"] == blocks[1].as_str());
    assert_eq!(
        hidden.map(|block| &block["window_id"]),
        Some(&window["window_id"]),
        "{listed}"
    );
    call(&host, "session.close_window", close);
    eventually(&host, "session.list_blocks", &listing, |listed| {
        !blocks
            .iter()
            .any(|id| listed.to_string().contains(&format!("{id}\"")))
    });
    let sessions = call(&host, "session.list", json!({}));
    assert!(sessions.to_string().contains("\"stack\""), "{sessions}");
    Ok(())
}
