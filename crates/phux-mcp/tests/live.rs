//! Real stdio MCP and a real isolated server, including a held workload grant.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use phux_server::policy::{ConnectionGrant, PolicyEngine};
use phux_server_testkit::{FnPolicy, parse_scopes};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
const DEADLINE: Duration = Duration::from_secs(20);
const KEY: &str = "0123456789abcdef0123456789abcdef";
/// The owner's grant until `held` is set; a held-`signal` grant for every
/// later HELLO.
fn held_signal(held: Arc<AtomicBool>) -> FnPolicy {
    let set = parse_scopes(&["inventory,observe,bind,?signal@global"]);
    FnPolicy::new(move |_, _| {
        Ok(if held.load(Ordering::SeqCst) {
            ConnectionGrant::scoped(set.clone(), None).unwrap()
        } else {
            ConnectionGrant::owner()
        })
    })
}
struct Mcp<I = ChildStdin, O = ChildStdout> {
    /// `None` when a pane runs it.
    child: Option<Child>,
    input: I,
    output: BufReader<O>,
    id: u32,
    catalog: Value,
}
impl Mcp {
    async fn start(socket: &std::path::Path) -> Self {
        Self::start_with_env(socket, &[]).await
    }

    async fn start_with_env(socket: &std::path::Path, extra_env: &[(&str, &str)]) -> Self {
        let mut command = Command::new(program());
        for key in [
            "PHUX_WS_TOKENS",
            "PHUX_WS_TLS_CERT",
            "PHUX_WS_TLS_KEY",
            "PHUX_SERVICE_MANAGED",
            "PHUX_TERMINAL_ID",
            "PHUX_SOCKET",
        ] {
            command.env_remove(key);
        }
        command
            .env("PHUX_SOCKET", socket)
            .env("PHUX_PROFILE", "mcp-ergonomics-test");
        for (key, value) in extra_env {
            command.env(key, value);
        }
        let mut child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        Self::over(Some(child), input, output).await
    }

    async fn stop(mut self) {
        self.child.take().unwrap().kill().await.unwrap();
    }
}

fn program() -> std::ffi::OsString {
    ["CARGO_BIN_EXE_phux-mcp", "NEXTEST_BIN_EXE_phux-mcp"]
        .into_iter()
        .find_map(std::env::var_os)
        .unwrap()
}

/// A pane command that runs the adapter as the pane's own process, its
/// stdio a connection to `at`: phux checks where it runs, so a child of the
/// test cannot stand in for one in a pane.
fn pane_command(at: &std::path::Path) -> Vec<String> {
    let start = "import os, socket, sys
s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
os.dup2(s.fileno(), 0)
os.dup2(s.fileno(), 1)
os.environ['PHUX_PROFILE'] = 'mcp-ergonomics-test'
os.execv(sys.argv[2], sys.argv[2:])";
    let at = at.display().to_string();
    let program = program().into_string().unwrap();
    let argv = ["python3", "-c", start, &at, &program];
    argv.map(str::to_owned).to_vec()
}

async fn in_pane(listener: UnixListener) -> Mcp<OwnedWriteHalf, OwnedReadHalf> {
    let accepted = tokio::time::timeout(DEADLINE, listener.accept()).await;
    let (output, input) = accepted.unwrap().unwrap().0.into_split();
    Mcp::over(None, input, output).await
}

impl<I: AsyncWrite + Unpin, O: AsyncRead + Unpin> Mcp<I, O> {
    async fn over(child: Option<Child>, input: I, output: O) -> Self {
        let mut mcp = Self {
            child,
            input,
            output: BufReader::new(output),
            id: 0,
            catalog: Value::Null,
        };
        let initialized = mcp
            .request("initialize", json!({"protocolVersion":"2025-06-18"}))
            .await;
        assert_eq!(initialized["protocolVersion"], "2025-06-18");
        mcp.catalog = mcp.request("tools/list", json!({})).await["tools"].clone();
        mcp
    }
    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let message = json!({"jsonrpc":"2.0", "id":self.id, "method":method, "params":params});
        self.input
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
        self.input.flush().await.unwrap();
        let mut line = String::new();
        tokio::time::timeout(DEADLINE, self.output.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], self.id);
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }
    async fn call(&mut self, name: &str, args: Value) -> Value {
        let result = self
            .request("tools/call", json!({"name":name,"arguments":args}))
            .await;
        let document = &result["structuredContent"];
        assert!(document.is_object(), "{result}");
        assert_eq!(
            serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(),
            *document
        );
        if result["isError"] == false {
            let tool = self
                .catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap();
            let validator = jsonschema::validator_for(&tool["outputSchema"]).unwrap();
            assert!(validator.is_valid(document), "{name}: {document}");
        }
        result
    }
}
#[test]
fn stdio_mutation_returns_without_human_wait_and_only_authorized_approval_releases_it() {
    phux_server_testkit::run_local(async {
        tokio::time::timeout(Duration::from_secs(60), async {
            let temp = tempfile::tempdir().unwrap();
            let socket = temp.path().join("mcp.sock");
            let held = Arc::new(AtomicBool::new(false));
            let engine: Arc<dyn PolicyEngine> = Arc::new(held_signal(Arc::clone(&held)));
            let (shutdown, server) = phux_server_testkit::spawn_server_with(socket.clone(), Some("main"), move |cfg| cfg.policy_engine = Some(engine));
            drop(phux_server_testkit::wait_for_socket(&socket, DEADLINE).await);
            let mut owner = phux_client::attach::connection::Connection::connect(&socket).await.unwrap();
            let mut mcp = Mcp::start(&socket).await;
            let spawned = mcp.call("phux_spawn", json!({"command":["sh", "-c", "printf MCP_READY; exec sleep 3600"]})).await;
            assert_eq!(spawned["isError"], false, "{spawned}");
            let resource = spawned["structuredContent"]["resource_id"].as_str().unwrap().to_owned();
            let ready = mcp.call("phux_wait", json!({"resource_id":resource,"until":"MCP_READY","timeout_secs":20})).await;
            assert_eq!(ready["structuredContent"]["outcome"], "met", "wait for the actual child, not just its spawn receipt: {ready}");
            let screen = mcp.call("phux_snapshot", json!({"resource_id":resource})).await;
            assert_eq!(screen["isError"], false, "{screen}");
            let confirmation = mcp.call("phux_signal", json!({"resource_id":resource,"signal":"kill"})).await;
            assert_eq!(confirmation["isError"], true);
            assert_eq!(confirmation["structuredContent"]["error"]["code"], "confirmation_required");
            held.store(true, Ordering::SeqCst);
            let args = json!({"resource_id":resource,"signal":"kill","confirm":true,"idempotency_key":KEY,"background":true});
            let pending = mcp.call("phux_signal", args.clone()).await;
            assert_eq!(pending["structuredContent"]["state"], "pending");
            let replay = mcp.call("phux_signal", args.clone()).await;
            assert_eq!(replay["structuredContent"]["operation_id"], KEY);
            let approvals = tokio::time::timeout(DEADLINE, async {
                loop {
                    let approvals = phux_client::approvals::list(&mut owner).await.unwrap();
                    if !approvals.is_empty() { break approvals; }
                    let status = mcp.call("phux_operation_status", json!({"idempotency_key":KEY})).await;
                    assert_eq!(status["structuredContent"]["state"], "pending", "mutation before approval: {status}");
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }).await.unwrap();
            assert_eq!(approvals.len(), 1, "one invocation and one approval despite a retry");
            let id = approvals[0].id.as_str();
            let listed = mcp.call("phux_approvals", json!({})).await;
            assert_eq!(listed["isError"], false, "{listed}");
            assert_eq!(listed["structuredContent"]["approvals"][0]["id"], id);
            let refused = mcp.call("phux_approve", json!({"id":id,"decision":"approve","confirm":true})).await;
            assert_eq!(refused["isError"], true, "held workloads must not approve themselves");
            assert_eq!(refused["structuredContent"]["error"]["code"], "approval_refused");
            let status = mcp.call("phux_operation_status", json!({"idempotency_key":KEY})).await;
            assert_eq!(status["structuredContent"]["state"], "pending");
            // The policy change admits the separate approver's future connections;
            // it never changes the original requester's already-minted held grant.
            held.store(false, Ordering::SeqCst);
            let mut approver = Mcp::start(&socket).await;
            let visible = approver.call("phux_approvals", json!({})).await;
            assert_eq!(visible["structuredContent"]["approvals"][0]["id"], id);
            let decision = approver.call("phux_approve", json!({"id":id,"decision":"approve","confirm":true})).await;
            assert_eq!(decision["isError"], false, "{decision}");
            let completed = tokio::time::timeout(DEADLINE, async {
                loop {
                    let status = mcp.call("phux_operation_status", json!({"idempotency_key":KEY})).await;
                    if status["structuredContent"]["state"] != "pending" { break status; }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }).await.unwrap();
            assert_eq!(completed["structuredContent"]["state"], "completed", "{completed}");
            assert_eq!(completed["structuredContent"]["result"]["signaled"], true);
            let mut foreground = args;
            foreground["background"] = json!(false);
            let replay = mcp.call("phux_signal", foreground).await;
            assert_eq!(replay["isError"], false, "replay succeeds even after its target exited");
            approver.stop().await;
            mcp.stop().await;
            owner.shutdown().await;
            drop(shutdown);
            server.await.unwrap().unwrap();
        }).await.expect("bounded MCP approval scenario");
    });
}

async fn create_named_session(
    conn: &mut phux_client::attach::connection::Connection,
    name: &str,
    cwd: &str,
    command: Vec<String>,
) -> u64 {
    let env = std::collections::BTreeMap::new();
    let request = phux_client::session::CreateSessionRequest {
        name,
        command: Some(&command),
        cwd: Some(cwd),
        env: &env,
        agent_session: None,
        idempotency_key: None,
        lifetime: phux_protocol::wire::frame::SessionLifetime::Persistent,
        attrs: &[],
    };
    let mut notices = Vec::new();
    match phux_client::session::create_session(conn, &request, &mut notices)
        .await
        .unwrap()
    {
        phux_client::session::CreateOutcome::Created(id) => id,
        other => panic!("unexpected create_session outcome for {name}: {other:?}"),
    }
}

async fn parent_of<I: AsyncWrite + Unpin, O: AsyncRead + Unpin>(
    mcp: &mut Mcp<I, O>,
    resource_id: &str,
    socket: Option<&str>,
) -> Value {
    let args = socket.map_or_else(|| json!({}), |path| json!({"socket": path}));
    let listed = mcp.call("phux_ls", args).await;
    assert_eq!(listed["isError"], false, "{listed}");
    listed["structuredContent"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == resource_id)
        .unwrap_or_else(|| panic!("{resource_id} missing from ls: {listed}"))["parent"]
        .clone()
}

async fn spawn_and_show<I: AsyncWrite + Unpin, O: AsyncRead + Unpin>(
    mcp: &mut Mcp<I, O>,
    spawn_args: Value,
    socket: Option<&str>,
) -> (String, Value) {
    let spawned = mcp.call("phux_spawn", spawn_args).await;
    assert_eq!(spawned["isError"], false, "{spawned}");
    let resource_id = spawned["structuredContent"]["resource_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut show_args = json!({"resource_id": resource_id});
    if let Some(path) = socket {
        show_args["socket"] = json!(path);
    }
    let shown = mcp.call("phux_resource_show", show_args).await;
    assert_eq!(shown["isError"], false, "{shown}");
    (resource_id, shown["structuredContent"].clone())
}

async fn touch_session(socket: &std::path::Path, name: &str) {
    let (mut viewer, _) = phux_server_testkit::connect_as(
        socket,
        "viewer",
        phux_protocol::caps::ClientCapabilities::default(),
    )
    .await;
    phux_server_testkit::send_frame(&mut viewer, &phux_server_testkit::attach_by_name(name)).await;
    phux_server_testkit::recv_until(&mut viewer, |_, frame| {
        matches!(
            frame,
            phux_protocol::wire::frame::FrameKind::Attached { .. }
        )
        .then_some(())
    })
    .await;
}

#[test]
fn phux_spawn_follows_its_caller_session_and_directory() {
    phux_server_testkit::run_local(async {
        tokio::time::timeout(Duration::from_secs(60), async {
            let temp = tempfile::tempdir().unwrap();
            let socket = temp.path().join("mcp-spawn.sock");
            let other_socket = temp.path().join("other.sock");
            let alpha_dir = temp.path().join("alpha");
            let beta_dir = temp.path().join("beta");
            std::fs::create_dir(&alpha_dir).unwrap();
            std::fs::create_dir(&beta_dir).unwrap();
            let alpha_cwd = alpha_dir.canonicalize().unwrap();
            let beta_cwd = beta_dir.canonicalize().unwrap();
            let alpha_cwd = alpha_cwd.to_str().unwrap();
            let beta_cwd = beta_cwd.to_str().unwrap();

            let (shutdown, server) =
                phux_server_testkit::spawn_server_seed_pty_no_cmd(socket.clone(), Some("seed"));
            drop(phux_server_testkit::wait_for_socket(&socket, DEADLINE).await);

            let mut owner = phux_client::attach::connection::Connection::connect(&socket)
                .await
                .unwrap();
            let stdio = temp.path().join("stdio.sock");
            let listener = UnixListener::bind(&stdio).unwrap();
            let sleep = vec!["sleep".to_owned(), "600".to_owned()];
            let alpha_pane =
                create_named_session(&mut owner, "alpha", alpha_cwd, pane_command(&stdio)).await;
            let beta_pane = create_named_session(&mut owner, "beta", beta_cwd, sleep).await;
            let alpha_id = alpha_pane.to_string();
            let alpha_selector = format!("@{alpha_pane}");
            let beta_selector = format!("@{beta_pane}");

            // Touch beta so unowned spawns fall back to beta while callers in alpha join alpha.
            touch_session(&socket, "beta").await;

            // Caller inside alpha spawns without target/cwd: joins alpha, inherits cwd, records parent.
            let mut in_alpha = in_pane(listener).await;
            let (child_id, shown) =
                spawn_and_show(&mut in_alpha, json!({"command": ["sleep", "600"]}), None).await;
            assert_eq!(shown["session"], "alpha", "{shown}");
            assert_eq!(shown["cwd"], alpha_cwd, "{shown}");
            assert_eq!(
                parent_of(&mut in_alpha, &child_id, None).await,
                alpha_selector
            );

            // Explicit target places beside beta while still folding under the caller as parent.
            let (placed_id, shown_placed) = spawn_and_show(
                &mut in_alpha,
                json!({"target": beta_selector, "command": ["sleep", "600"]}),
                None,
            )
            .await;
            assert_eq!(shown_placed["session"], "beta", "{shown_placed}");
            assert_eq!(
                parent_of(&mut in_alpha, &placed_id, None).await,
                alpha_selector
            );

            // One told it is in alpha that is not running there is not taken for it.
            let mut detached =
                Mcp::start_with_env(&socket, &[("PHUX_TERMINAL_ID", &alpha_id)]).await;
            let (stray_id, shown_stray) =
                spawn_and_show(&mut detached, json!({"command": ["sleep", "600"]}), None).await;
            assert_eq!(shown_stray["session"], "beta", "{shown_stray}");
            assert_eq!(parent_of(&mut detached, &stray_id, None).await, Value::Null);

            // Nor is the person's inbox its own.
            for args in [json!({}), json!({"all": true, "peek": true})] {
                let refused = detached.call("phux_mail_read", args).await;
                let error = &refused["structuredContent"];
                assert_eq!(error["error"]["code"], "usage_error", "{refused}");
                assert!(
                    error["remedy"].as_str().unwrap().contains("`as`"),
                    "{refused}"
                );
            }

            // A caller whose pane already exited is not refused; spawn falls back cleanly.
            let mut outlived = Mcp::start_with_env(&socket, &[("PHUX_TERMINAL_ID", "9999")]).await;
            let (_, shown_orphan) =
                spawn_and_show(&mut outlived, json!({"command": ["sleep", "600"]}), None).await;
            assert_eq!(shown_orphan["session"], "beta", "{shown_orphan}");

            // A pane id from a different PHUX_SOCKET must never cross onto an explicit socket.
            let socket_str = socket.to_str().unwrap();
            let other_str = other_socket.to_str().unwrap();
            let mut cross_server = Mcp::start_with_env(
                &socket,
                &[("PHUX_SOCKET", other_str), ("PHUX_TERMINAL_ID", &alpha_id)],
            )
            .await;
            let (cross_id, shown_cross) = spawn_and_show(
                &mut cross_server,
                json!({"command": ["sleep", "600"], "socket": socket_str}),
                Some(socket_str),
            )
            .await;
            assert_eq!(shown_cross["session"], "beta", "{shown_cross}");
            assert_eq!(
                parent_of(&mut cross_server, &cross_id, Some(socket_str)).await,
                Value::Null
            );

            cross_server.stop().await;
            outlived.stop().await;
            detached.stop().await;
            drop(in_alpha);
            owner.shutdown().await;
            drop(shutdown);
            server.await.unwrap().unwrap();
        })
        .await
        .expect("bounded MCP spawn ownership scenario");
    });
}
