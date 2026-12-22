//! Real disposable server + child stdio + native attach/key handlers. No installed
//! server, fixture-only authority, process-global Jobs, or plugin-specific dispatch.
use super::*;
use phux_client::org::OrgInventory;
use phux_plugin::wire::{
    ChildMessage, Effect, EffectReply, EffectResult, EffectValue, PickItem, PluginPanePlacement,
    ResizeDirection,
};
use phux_protocol::wire::frame::{LaunchMode, LaunchSpec, OrgFilter, SessionLifetime};
use phux_server_testkit::{
    SOCKET_CONNECT_DEADLINE, ServerHandles, join_after_shutdown, spawn_server_seed_pty_no_cmd,
    wait_for_raw_socket,
};
#[path = "extensions/completion.rs"]
mod completion;
#[path = "extensions/courier.rs"]
mod courier;
#[path = "extensions/creation.rs"]
mod creation;
#[path = "extensions/find.rs"]
mod find;
#[path = "extensions/geometry.rs"]
mod geometry;
#[path = "extensions/geometry_adoption.rs"]
mod geometry_adoption;
#[path = "extensions/health.rs"]
mod health;
#[path = "extensions/input.rs"]
mod input;
#[path = "extensions/layout_edits.rs"]
mod layout_edits;
#[path = "extensions/legacy.rs"]
mod legacy;
#[path = "extensions/lua.rs"]
mod lua;
#[path = "extensions/path_routing.rs"]
mod path_routing;
#[path = "extensions/presentation.rs"]
mod presentation;
#[path = "extensions/qualification.rs"]
mod qualification;
#[path = "extensions/reads.rs"]
mod reads;
#[path = "extensions/retirement.rs"]
mod retirement;

/// A disposable server listening on a socket in its own temp dir.
struct Server {
    temp: tempfile::TempDir,
    handles: ServerHandles,
}
impl Server {
    /// Start a server on `temp/<socket>` and wait until it accepts.
    async fn start(socket: &str) -> (Self, std::path::PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join(socket);
        let handles = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        (Self { temp, handles }, socket)
    }

    async fn stop(self) {
        let (shutdown, server) = self.handles;
        join_after_shutdown(shutdown, server).await;
    }
}

struct Package {
    dir: tempfile::TempDir,
    config: std::path::PathBuf,
    log: std::path::PathBuf,
}
impl Package {
    fn new(effects: Vec<Effect>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        let log = dir.path().join("replies.jsonl");
        let requests: Vec<_> = effects
            .into_iter()
            .enumerate()
            .map(|(index, effect)| ChildMessage::Request {
                id: index as u64 + 1,
                effect,
            })
            .collect();
        let requests = serde_json::to_string(&requests).unwrap();
        let complete = serde_json::to_string(&ChildMessage::Complete {
            message: "native attach proof".into(),
        })
        .unwrap();
        let script = format!(
            r"import json, sys, os, time
from pathlib import Path
hello = json.loads(sys.stdin.readline())
Path(sys.argv[1] + '.hello').write_text(json.dumps(hello))
courier = Path(hello['invocation_path'])
assert Path(os.environ['PHUX_PLUGIN_INVOCATION']) == courier
(courier / 'context.json').write_text(json.dumps(hello['context']))
while Path(__file__).with_name('hold').exists():
    time.sleep(.005)
last = ''
with open(sys.argv[1], 'w') as log:
    for request in json.loads({requests:?}):
        if request['effect'].get('handle') == '$last':
            request['effect']['handle'] = last
        print(json.dumps(request), flush=True)
        reply = json.loads(sys.stdin.readline())
        log.write(json.dumps(reply) + '\n')
        log.flush()
        value = reply.get('result', {{}}).get('value', {{}})
        if value.get('kind') == 'panes':
            (courier / 'facts.tmp').write_text(json.dumps(value))
            os.replace(courier / 'facts.tmp', courier / 'facts.json')
        last = value.get('handle', last)
print({complete:?}, flush=True)
"
        );
        std::fs::write(dir.path().join("action.py"), script).unwrap();
        let log_arg = toml::Value::String(log.display().to_string());
        let manifest = format!(
            r#"id = "test.native-tui"
name = "Native TUI proof"
version = "0.1.0"
min_phux_version = "0.0.2"
[[actions]]
id = "run"
title = "Portable proof"
shortcut = "ctrl+alt+f"
protocol = "stdio-v1"
capabilities = ["client.pick", "client.input", "panes.read", "paths.read", "panes.focus", "panes.resize", "panes.open", "panes.close", "panes.paste", "client.notify"]
command = ["python3", "action.py", {log_arg}]
[[panes]]
id = "board"
title = "Portable board"
command = ["/bin/cat"]
placement = "overlay"
[[profiles]]
id = "workspace"
title = "Portable workspace"
[[profiles.panes]]
id = "board-role"
pane = "board"
role = "context"
"#
        );
        let path = dir.path().join("phux-plugin.toml");
        std::fs::write(&path, manifest).unwrap();
        let manifest_arg = toml::Value::String(path.display().to_string());
        std::fs::write(&config, format!("[[plugins]]\nmanifest = {manifest_arg}\n")).unwrap();
        Self { dir, config, log }
    }
    fn replies(&self) -> Vec<EffectReply> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let mut value: serde_json::Value = serde_json::from_str(line).ok()?;
                value.as_object_mut()?.remove("type");
                serde_json::from_value(value).ok()
            })
            .collect()
    }
    fn invocation_path(&self) -> std::path::PathBuf {
        let hello: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(format!("{}.hello", self.log.display())).unwrap(),
        )
        .unwrap();
        std::path::PathBuf::from(hello["invocation_path"].as_str().unwrap())
    }

    fn install(&self, state: &mut SessionLoop) {
        state.settings = TuiSettings::load_strict(&self.config).unwrap();
        state.sidebar_painter = state.settings.sidebar_painter();
    }
}

async fn fetch_all(control: &mut Connection, first_request_id: u32) -> OrgInventory {
    phux_client::org::fetch(control, OrgFilter::All, first_request_id)
        .await
        .unwrap()
}

async fn seed(socket: &std::path::Path) -> (ResourceId, ResourceId, ResourceId) {
    seed_at(socket, None).await
}

async fn seed_at(
    socket: &std::path::Path,
    cwd: Option<&std::path::Path>,
) -> (ResourceId, ResourceId, ResourceId) {
    let mut control = Connection::connect(socket).await.unwrap();
    let receipt = phux_client::org::create_session(
        &mut control,
        phux_client::org::mint_operation(),
        "portable".into(),
        SessionLifetime::Persistent,
        Some(Box::new(
            LaunchSpec::new(vec!["/bin/cat".into()])
                .with_cwd(cwd.map(|path| path.display().to_string())),
        )),
    )
    .await
    .unwrap();
    let a = receipt.target.unwrap().resource;
    let session = receipt.session.unwrap();
    let b = phux_client::org::create_resource(
        &mut control,
        session,
        phux_protocol::ResourceKind::Terminal,
        Some(LaunchSpec::new(vec!["/bin/cat".into()])),
        LaunchMode::Immediate,
    )
    .await
    .unwrap()
    .target
    .unwrap()
    .resource;
    let inventory = phux_client::org::fetch(&mut control, OrgFilter::Session(session), 50)
        .await
        .unwrap();
    let live = inventory.session(&session).unwrap().live.unwrap();
    let mut ops = phux_client::layout_ops::LayoutOps::new(&mut control, live, 100);
    let read = ops.read_arrangement().await.unwrap().document;
    let mut workspace = read.clone();
    let state = &mut workspace.groups[0].state;
    state.tree = Some(
        crate::layout::split_at(
            state.tree.as_ref().unwrap(),
            &a,
            &b,
            crate::layout::SplitDir::Horizontal,
            0.5,
        )
        .unwrap(),
    );
    ops.save(&read, &workspace).await.unwrap();
    let foreign = phux_client::org::create_session(
        &mut control,
        phux_client::org::mint_operation(),
        "foreign".into(),
        SessionLifetime::Persistent,
        Some(Box::new(LaunchSpec::new(vec!["/bin/cat".into()]))),
    )
    .await
    .unwrap()
    .target
    .unwrap()
    .resource;
    (a, b, foreign)
}

async fn open(socket: &std::path::Path) -> (SessionLoop, Connection, Vec<u8>) {
    Box::pin(open_target(socket, "portable")).await
}

async fn open_target(socket: &std::path::Path, name: &str) -> (SessionLoop, Connection, Vec<u8>) {
    use crate::attach::driver::session_io::{attach_client_caps, send_attach, wait_for_attached};
    let dial = crate::attach::Dial::uds(socket);
    let caps = attach_client_caps(None, &dial);
    let mut client = Connection::connect_with_hello(socket, "tui-portable-live-test".into(), caps)
        .await
        .unwrap();
    let negotiated = client.negotiated_bootstrap().unwrap();
    let attach = send_attach(&mut client, AttachTarget::ByName(name.into()))
        .await
        .unwrap();
    let attached = wait_for_attached(&mut client, attach).await.unwrap();
    let mut state = SessionLoop::new(
        negotiated,
        crate::settings::TuiSettings::load_tolerant(),
        None,
        EntryPick::default(),
        None,
    )
    .unwrap();
    state.set_control_dial(dial);
    let mut out = Vec::new();
    state
        .bootstrap(&mut client, &mut out, attached, None)
        .await
        .unwrap();
    state
        .emit_deferred_bootstrap_outbound(&mut client)
        .await
        .unwrap();
    drive(&mut state, &mut client, &mut out, |state| {
        state.layout_read_complete && state.mirror.engine_kernel.attach_ready_pending().is_none()
    })
    .await;
    state.arrangement_read_owed = true;
    settle_read(&mut state, &mut client, &mut out).await;
    (state, client, out)
}

async fn drive(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    ready: impl Fn(&SessionLoop) -> bool,
) {
    drive_with_output(state, client, out, |state, _| ready(state)).await;
}

async fn drive_with_output(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    ready: impl Fn(&SessionLoop, &[u8]) -> bool,
) {
    tokio::time::timeout(Duration::from_secs(12), async {
        while !ready(state, out) {
            let sidebar = state.sidebar();
            tokio::select! {
                frame = client.recv() => { state.on_server_frame(client, out, sidebar, frame).await.unwrap(); }
                () = state.lua.owner.woken() => { state.on_lua(client, out, sidebar).await.unwrap(); }
                () = tokio::time::sleep(Duration::from_millis(5)) => { state.dispatch_batch(client, out, sidebar, Vec::new()).await.unwrap(); }
            }
        }
    }).await.unwrap_or_else(|_| panic!("portable attach did not reach expected state; busy={}, asking={}, output={}", state.plugin_sessions.busy(), state.overlays.asking(), String::from_utf8_lossy(out)));
}

/// Drive until a plugin dialog is asking.
async fn until_asking(state: &mut SessionLoop, client: &mut Connection, out: &mut Vec<u8>) {
    drive(state, client, out, |state| state.overlays.asking()).await;
}

/// Drive until no plugin session is busy.
async fn until_idle(state: &mut SessionLoop, client: &mut Connection, out: &mut Vec<u8>) {
    drive(state, client, out, |state| !state.plugin_sessions.busy()).await;
}

async fn assert_screen_contains(control: &mut Connection, id: &ResourceId, text: &str) {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let result = control
                .request(
                    800,
                    Command::GetScreen {
                        terminal_id: id.clone(),
                        request_scrollback: None,
                        cells: false,
                        format: 0,
                    },
                )
                .await
                .unwrap()
                .into_parts()
                .0;
            // A pane narrower than the line soft-wraps it: match across rows.
            if format!("{result:?}").replace(r#"\",\""#, "").contains(text) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("paste reached the original real PTY");
}

async fn key(state: &mut SessionLoop, client: &mut Connection, out: &mut Vec<u8>, chord: &str) {
    state
        .dispatch_batch(client, out, state.sidebar(), vec![chord_press(chord)])
        .await
        .unwrap();
}
async fn palette_find(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    query: &str,
) {
    key(state, client, out, "C-a").await;
    key(state, client, out, "Space").await;
    for character in query.chars() {
        key(state, client, out, &character.to_string()).await;
    }
    key(state, client, out, "Enter").await;
}

fn first_group_panes(state: &SessionLoop) -> usize {
    crate::layout::leaves(
        state.mirror.workspace.groups[0]
            .state
            .tree
            .as_ref()
            .unwrap(),
    )
    .len()
}

fn pick() -> Effect {
    Effect::Pick {
        title: "Pick a stable row".into(),
        items: vec![
            PickItem {
                id: "stable-a".into(),
                label: "Alpha".into(),
                detail: String::new(),
            },
            PickItem {
                id: "stable-b".into(),
                label: "Beta".into(),
                detail: "not the returned ID".into(),
            },
        ],
    }
}

#[test]
fn portable_real_attach_keys_dialogs_scope_and_disposable_panes() {
    phux_server_testkit::run_local(async {
        let (server, socket) = Server::start("portable.sock").await;
        let (a, b, foreign) = seed(&socket).await;
        let package = Package::new(qualification::effects(&b, &foreign));
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        let (mut observer, mut observer_client, mut observer_out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        until_asking(&mut state, &mut client, &mut out).await;
        key(&mut state, &mut client, &mut out, "b").await;
        key(&mut state, &mut client, &mut out, "Enter").await;
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
                || (package.replies().len() == 1 && state.overlays.asking())
        })
        .await;
        assert!(
            state.overlays.asking(),
            "child unexpectedly retired: {:?}",
            package.replies()
        );
        key(&mut state, &mut client, &mut out, "x").await;
        key(&mut state, &mut client, &mut out, "Enter").await;
        until_idle(&mut state, &mut client, &mut out).await;
        qualification::assert_replies(&package, &a);
        assert_eq!(first_group_panes(&state), 2);
        assert!(crate::attach::floating::floating_pane(&state.mirror.panes).is_none());
        assert_eq!(state.mirror.focused_resource, Some(b.clone()));
        // The real second client adopts the latest shared layout without adopting focus.
        observer.arrangement_read_owed = true;
        settle_read(&mut observer, &mut observer_client, &mut observer_out).await;
        assert_eq!(observer.mirror.focused_resource, Some(a.clone()));
        let mut control = Connection::connect(&socket).await.unwrap();
        let inventory = fetch_all(&mut control, 500).await;
        assert!(
            inventory.resource_by_live(&a).is_some() && inventory.resource_by_live(&b).is_some()
        );
        assert_eq!(
            inventory.resources.len(),
            3,
            "all four disposable executions were exactly retired"
        );
        assert_screen_contains(&mut control, &a, "literal-original-target").await;
        let screen_b = control
            .request(
                801,
                Command::GetScreen {
                    terminal_id: b,
                    request_scrollback: None,
                    cells: false,
                    format: 0,
                },
            )
            .await
            .unwrap()
            .into_parts()
            .0;
        assert!(
            !format!("{screen_b:?}").contains("literal-original-target"),
            "paste must not follow focus"
        );
        state.retire_extensions().await;
        drop((
            state,
            observer,
            client,
            observer_client,
            control,
            package.dir,
        ));
        server.stop().await;
    });
}

#[test]
fn portable_real_attach_escape_and_catalog_retirement_remove_only_owned_dialogs() {
    phux_server_testkit::run_local(async {
        let (server, socket) = Server::start("cancel.sock").await;
        seed(&socket).await;
        let package = Package::new(vec![pick()]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        palette_find(&mut state, &mut client, &mut out, "portableproof").await;
        until_asking(&mut state, &mut client, &mut out).await;
        key(&mut state, &mut client, &mut out, "Escape").await;
        until_idle(&mut state, &mut client, &mut out).await;
        assert!(matches!(
            package.replies()[0].result,
            EffectResult::Cancelled { .. }
        ));
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        until_asking(&mut state, &mut client, &mut out).await;
        state.settings.catalog.generation += 1;
        state
            .dispatch_batch(&mut client, &mut out, None, Vec::new())
            .await
            .unwrap();
        assert!(!state.plugin_sessions.busy() && !state.overlays.asking());
        assert_eq!(first_group_panes(&state), 2);
        drop((state, client));
        server.stop().await;
    });
}
